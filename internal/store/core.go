package store

import (
	"bytes"
	"context"
	"database/sql"
	"database/sql/driver"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"

	"github.com/Perlsowisdom/glossa/internal/sqldriver"
)

// Saving and merging are in the Rust core (core/src/store). This file calls it, on the connection
// that holds the transaction.

// transaction is a transaction on a connection of its own, which the core can be given.
type transaction struct {
	*sql.Tx
	conn *sql.Conn
}

func (s *Store) begin(ctx context.Context) (transaction, error) {
	conn, err := s.db.Conn(ctx)
	if err != nil {
		return transaction{}, err
	}
	tx, err := conn.BeginTx(ctx, nil)
	if err != nil {
		conn.Close()
		return transaction{}, err
	}
	return transaction{tx, conn}, nil
}

func (t transaction) Commit() error {
	defer t.conn.Close()
	return t.Tx.Commit()
}

func (t transaction) Rollback() error {
	defer t.conn.Close()
	return t.Tx.Rollback()
}

// call runs one request in the transaction and puts the answer in out.
func (t transaction) call(ctx context.Context, request map[string]any, out any) error {
	return call(ctx, t.conn, request, out)
}

// pure runs a request that only works on what it is given, outside any transaction.
func (s *Store) pure(ctx context.Context, request map[string]any, out any) error {
	conn, err := s.db.Conn(ctx)
	if err != nil {
		return err
	}
	defer conn.Close()
	return call(ctx, conn, request, out)
}

func call(ctx context.Context, conn *sql.Conn, request map[string]any, out any) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	raw, err := json.Marshal(request)
	if err != nil {
		return err
	}
	reply, err := sqldriver.Store(conn, raw)
	if err != nil {
		return err
	}
	var v struct {
		OK       json.RawMessage `json:"ok"`
		NotFound bool            `json:"not_found"`
		Err      string          `json:"err"`
	}
	if err := json.Unmarshal([]byte(reply), &v); err != nil {
		return err
	}
	switch {
	case v.NotFound:
		return ErrNotFound
	case v.Err != "":
		return errors.New(v.Err)
	case out == nil:
		return nil
	}
	d := json.NewDecoder(bytes.NewReader(v.OK))
	d.UseNumber()
	return d.Decode(out)
}

// describe is a table as the core takes it.
func (tb table) describe(name string) map[string]any {
	columns := make([]string, 0, len(tb.columns))
	for c := range tb.columns {
		columns = append(columns, c)
	}
	return map[string]any{"name": name, "columns": columns, "pk": tb.pk, "soft": tb.soft}
}

// toWire writes a row's values so that the core gets them as the database driver would.
func toWire(r Row) (map[string]any, error) {
	out := make(map[string]any, len(r))
	for c, v := range r {
		x, err := driver.DefaultParameterConverter.ConvertValue(v)
		if err != nil {
			return nil, fmt.Errorf("store: column %s: %w", c, err)
		}
		switch x := x.(type) {
		case float64:
			out[c] = map[string]any{"f": x}
		case []byte:
			if x == nil {
				out[c] = nil
				continue
			}
			out[c] = map[string]any{"b": x}
		default:
			out[c] = x
		}
	}
	return out, nil
}

// fromWire is the inverse of toWire, for a row the core read.
func fromWire(m map[string]any) (Row, error) {
	r := make(Row, len(m))
	for c, v := range m {
		tagged, ok := v.(map[string]any)
		if !ok {
			r[c] = normalize(v)
			continue
		}
		if f, ok := tagged["f"].(json.Number); ok {
			x, err := f.Float64()
			if err != nil {
				return nil, err
			}
			r[c] = x
			continue
		}
		s, _ := tagged["b"].(string)
		b, err := base64.StdEncoding.DecodeString(s)
		if err != nil {
			return nil, err
		}
		r[c] = b
	}
	return r, nil
}

// decoded gives a value from a change the form reading the history gives it: a Row for an object.
func decoded(v any) any {
	m, ok := v.(map[string]any)
	if !ok {
		return normalize(v)
	}
	r := Row{}
	for k, x := range m {
		r[k] = normalize(x)
	}
	return r
}

// RunCore runs fn with a connection to the library, for a command of the Rust core (internal/corecmd).
// A command that writes gets a write transaction, which is committed only if fn succeeds, and meta
// tells it who is writing: this device, the command ID to log under and the clock's latest value. fn
// returns the last clock value the command used, or "". meta also has the time ("now") and the
// deleted_at to give what the command deletes ("deleted").
func (s *Store) RunCore(ctx context.Context, command string, writes bool, fn func(c *sql.Conn, meta map[string]any) (clock string, err error)) error {
	if !writes {
		conn, err := s.db.Conn(ctx)
		if err != nil {
			return err
		}
		defer conn.Close()
		_, err = fn(conn, nil)
		return err
	}
	tx, err := s.begin(ctx)
	if err != nil {
		return err
	}
	// The transaction holds the write lock, so no other write takes a clock value until it ends.
	clock, err := fn(tx.conn, map[string]any{"device": s.device, "command": command + SourceSuffix(ctx), "clock": s.clock.latest(),
		"now": nowMS(), "deleted": s.deletedMS()})
	if err == nil && clock != "" {
		err = s.clock.Observe(clock)
	}
	if err != nil {
		tx.Rollback()
		return err
	}
	return tx.Commit()
}
