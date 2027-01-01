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
	return s.command(ctx, name, name, false, params, out)
}

// WriteCommand runs a command of the Rust core in one transaction. Every change it makes is logged
// under its name, as Write's are.
func (s *Store) WriteCommand(ctx context.Context, name string, params, out any) error {
	return s.command(ctx, name, name, true, params, out)
}

// WriteCommandAs runs a command that is one step of another, logging its changes under logged.
func (s *Store) WriteCommandAs(ctx context.Context, logged, name string, params, out any) error {
	return s.command(ctx, name, logged, true, params, out)
}

func (s *Store) command(ctx context.Context, name, logged string, writes bool, params, out any) error {
	return s.RunCore(ctx, logged, writes, func(c *sql.Conn, meta map[string]string) (string, error) {
		request := map[string]any{"id": name, "params": params}
		for k, v := range meta {
			request[k] = v
		}
		// The time is read here, inside the transaction.
		request["now"], request["deleted"] = nowMS(), s.deletedMS()
		return run(c, request, out)
	})
}

func run(c *sql.Conn, request map[string]any, out any) (string, error) {
	raw, err := json.Marshal(request)
	if err != nil {
		return "", err
	}
	answer, err := sqldriver.Command(c, raw)
	if err != nil {
		return "", err
	}
	var reply struct {
		OK    json.RawMessage `json:"ok"`
		Clock string          `json:"clock"`
		Error *struct {
			Code    string `json:"code"`
			Message string `json:"message"`
		} `json:"error"`
	}
	if err := json.Unmarshal([]byte(answer), &reply); err != nil {
		return "", err
	}
	if e := reply.Error; e != nil {
		// "failed" is a fault rather than an answer to the caller.
		if e.Code == "failed" {
			return "", errors.New(e.Message)
		}
		return "", &CoreError{e.Code, e.Message}
	}
	if out == nil {
		return reply.Clock, nil
	}
	return reply.Clock, json.Unmarshal(reply.OK, out)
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
	_, err := run(nil, map[string]any{"id": name, "params": params}, &out)
	return out, err
}
