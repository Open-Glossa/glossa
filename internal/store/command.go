package store

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"

	"github.com/Perlsowisdom/glossa/internal/sqldriver"
)

// CoreError is a command in the Rust core saying why it did not do what was asked. Code is one of
// internal/command's error codes.
type CoreError struct{ Code, Message string }

func (e *CoreError) Error() string { return e.Message }

// ReadCommand runs a command of the Rust core that changes nothing and puts its answer in out.
func (s *Store) ReadCommand(ctx context.Context, name string, params, out any) error {
	conn, err := s.db.Conn(ctx)
	if err != nil {
		return err
	}
	defer conn.Close()
	return s.command(ctx, conn, name, name, params, out)
}

// WriteCommand runs a command of the Rust core in one transaction. Every change it makes is logged
// under its name, as Write's are.
func (s *Store) WriteCommand(ctx context.Context, name string, params, out any) error {
	return s.WriteCommandAs(ctx, name, name, params, out)
}

// WriteCommandAs runs a command that is one step of another, logging its changes under logged.
func (s *Store) WriteCommandAs(ctx context.Context, logged, name string, params, out any) error {
	tx, err := s.begin(ctx)
	if err != nil {
		return err
	}
	if err := s.command(ctx, tx.conn, name, logged+SourceSuffix(ctx), params, out); err != nil {
		tx.Rollback()
		return err
	}
	return tx.Commit()
}

func (s *Store) command(ctx context.Context, conn *sql.Conn, name, logged string, params, out any) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	// The clock is read here, inside the transaction, so the entries the core writes are later than
	// any already committed.
	request, err := json.Marshal(map[string]any{"name": name, "params": params, "context": map[string]any{
		"device": s.device, "command": logged, "now": nowMS(), "hlc": s.clock.Now(), "deleted": s.deletedMS(),
	}})
	if err != nil {
		return err
	}
	raw, err := sqldriver.Command(conn, request)
	if err != nil {
		return err
	}
	var reply struct {
		OK   json.RawMessage `json:"ok"`
		HLC  string          `json:"hlc"`
		Err  *string         `json:"err"`
		Code string          `json:"code"`
	}
	if err := json.Unmarshal([]byte(raw), &reply); err != nil {
		return err
	}
	if reply.Err != nil {
		if reply.Code == "" {
			return errors.New(*reply.Err)
		}
		return &CoreError{reply.Code, *reply.Err}
	}
	if reply.HLC != "" {
		if err := s.clock.Observe(reply.HLC); err != nil {
			return err
		}
	}
	if out == nil {
		return nil
	}
	return json.Unmarshal(reply.OK, out)
}

// Read is ReadCommand returning the answer.
func Read[T any](ctx context.Context, s *Store, name string, params any) (T, error) {
	var out T
	err := s.ReadCommand(ctx, name, params, &out)
	return out, err
}

// Write is WriteCommand returning the answer.
func Write[T any](ctx context.Context, s *Store, name string, params any) (T, error) {
	var out T
	err := s.WriteCommand(ctx, name, params, &out)
	return out, err
}

// Pure runs a command of the Rust core that needs no library.
func Pure[T any](name string, params any) (T, error) {
	var out T
	request, err := json.Marshal(map[string]any{"name": name, "params": params, "context": map[string]any{
		"device": "", "command": name, "now": 0, "hlc": "", "deleted": 0,
	}})
	if err != nil {
		return out, err
	}
	raw, err := sqldriver.Command(nil, request)
	if err != nil {
		return out, err
	}
	var reply struct {
		OK   T       `json:"ok"`
		Err  *string `json:"err"`
		Code string  `json:"code"`
	}
	if err := json.Unmarshal([]byte(raw), &reply); err != nil {
		return out, err
	}
	if reply.Err != nil {
		if reply.Code == "" {
			return out, errors.New(*reply.Err)
		}
		return out, &CoreError{reply.Code, *reply.Err}
	}
	return reply.OK, nil
}
