package store

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"strings"
)

// ErrNotFound is returned when a keyed row does not exist.
var ErrNotFound = errors.New("not found")

// Tx is one logged write transaction, made by one command.
type Tx struct {
	s       *Store
	tx      transaction
	ctx     context.Context
	command string
}

type sourceKey struct{}

// WithSource marks writes made under ctx as made for another app: each change is logged under the command
// ID followed by " via <name>", so the change history shows which app made it. No schema change: the
// command column is free text that nothing parses.
func WithSource(ctx context.Context, name string) context.Context {
	return context.WithValue(ctx, sourceKey{}, name)
}

// SourceSuffix is the text a change's command carries when an app made it (" via Name"), or "".
func SourceSuffix(ctx context.Context) string {
	if n, _ := ctx.Value(sourceKey{}).(string); n != "" {
		return " via " + n
	}
	return ""
}

// Write runs fn in a transaction. Every change fn makes is logged under the command ID.
func (s *Store) Write(ctx context.Context, command string, fn func(*Tx) error) error {
	if command == "" {
		return errors.New("store: write without a command ID")
	}
	command += SourceSuffix(ctx)
	tx, err := s.begin(ctx)
	if err != nil {
		return err
	}
	if err := fn(&Tx{s: s, tx: tx, ctx: ctx, command: command}); err != nil {
		tx.Rollback()
		return err
	}
	return tx.Commit()
}

// run sends the core a change to make to a table, with the key or row it needs.
func (t *Tx) run(op, name string, tb table, out any, args map[string]any) error {
	req := map[string]any{"op": op, "table": tb.describe(name)}
	for k, v := range args {
		if row, ok := v.(Row); ok {
			w, err := toWire(row)
			if err != nil {
				return err
			}
			v = w
		}
		req[k] = v
	}
	return t.tx.call(t.ctx, req, out)
}

// meta is who is changing what, with an ID and clock value for each of the n history entries.
func (t *Tx) meta(n int) map[string]any {
	stamps := make([]map[string]string, n)
	for i := range stamps {
		stamps[i] = map[string]string{"id": NewID(), "hlc": t.s.clock.Now()}
	}
	return map[string]any{"device": t.s.device, "command": t.command, "now": nowMS(), "stamps": stamps}
}

func notFound(err error, name string, key Row) error {
	if errors.Is(err, ErrNotFound) {
		return fmt.Errorf("%s %v: %w", name, key, ErrNotFound)
	}
	return err
}

// Create inserts a row and logs it. Columns left out take their defaults.
func (t *Tx) Create(name string, row Row) error {
	tb, err := t.table(name, row)
	if err != nil {
		return err
	}
	return t.run("create", name, tb, nil, map[string]any{"row": row, "meta": t.meta(1)})
}

// Update sets fields on the row with key and logs one change per field whose value changed.
func (t *Tx) Update(name string, key, fields Row) error {
	tb, err := t.table(name, fields)
	if err != nil {
		return err
	}
	err = t.run("update", name, tb, nil, map[string]any{"key": key, "fields": fields, "meta": t.meta(len(fields))})
	return notFound(err, name, key)
}

// Delete removes the row with key and logs it. Tables with deleted_at are soft-deleted, so the row
// can be restored and the deletion can reach other devices.
func (t *Tx) Delete(name string, key Row) error {
	tb, err := t.table(name, nil)
	if err != nil {
		return err
	}
	var deleted int64
	if tb.soft {
		deleted = t.s.deletedMS()
	}
	err = t.run("delete", name, tb, nil, map[string]any{"key": key, "deleted": deleted, "meta": t.meta(1)})
	return notFound(err, name, key)
}

// Purge removes the row with key for good, even from a table with deleted_at. Earlier changes to
// the row stay in the history, so other devices still learn of it, but lose their values: what is
// deleted for good cannot be read back from the history either. The purge is logged as a delete
// whose field is "purge".
func (t *Tx) Purge(name string, key Row) error {
	tb, err := t.table(name, nil)
	if err != nil {
		return err
	}
	err = t.run("purge", name, tb, nil, map[string]any{"key": key, "meta": t.meta(1)})
	return notFound(err, name, key)
}

// Get reads one row inside the transaction.
func (t *Tx) Get(name string, key Row) (Row, error) {
	tb, err := t.table(name, nil)
	if err != nil {
		return nil, err
	}
	var got map[string]any
	if err := t.run("get", name, tb, &got, map[string]any{"key": key}); err != nil {
		return nil, notFound(err, name, key)
	}
	return fromWire(got)
}

func (t *Tx) table(name string, row Row) (table, error) {
	tb, ok := t.s.tables[name]
	if !ok || name == "changes" || name == "devices" {
		return table{}, fmt.Errorf("store: unknown table %q", name)
	}
	for c := range row {
		if !tb.columns[c] {
			return table{}, fmt.Errorf("store: unknown column %s.%s", name, c)
		}
	}
	return tb, nil
}

// objectID is the id column for ordinary tables, or the key values as a JSON array otherwise.
func objectID(tb table, key Row) string {
	if len(tb.pk) == 1 && tb.pk[0] == "id" {
		if s, ok := key["id"].(string); ok {
			return s
		}
	}
	vals := make([]any, len(tb.pk))
	for i, c := range tb.pk {
		vals[i] = key[c]
	}
	out, _ := json.Marshal(vals)
	return string(out)
}

func keyClause(tb table, key Row) (string, []any) {
	parts := make([]string, len(tb.pk))
	args := make([]any, len(tb.pk))
	for i, c := range tb.pk {
		parts[i] = c + " = ?"
		args[i] = key[c]
	}
	return strings.Join(parts, " AND "), args
}

func normalize(v any) any {
	switch x := v.(type) {
	case int:
		return int64(x)
	case bool:
		if x {
			return int64(1)
		}
		return int64(0)
	case json.Number:
		if i, err := x.Int64(); err == nil {
			return i
		}
		f, _ := x.Float64()
		return f
	}
	return v
}

func decode(s sql.NullString) (any, error) {
	if !s.Valid {
		return nil, nil
	}
	d := json.NewDecoder(strings.NewReader(s.String))
	d.UseNumber()
	var v any
	if err := d.Decode(&v); err != nil {
		return nil, err
	}
	if m, ok := v.(map[string]any); ok {
		r := Row{}
		for k, x := range m {
			r[k] = normalize(x)
		}
		return r, nil
	}
	return normalize(v), nil
}

func isKey(tb table, col string) bool {
	for _, c := range tb.pk {
		if c == col {
			return true
		}
	}
	return false
}
