// Package corecmd puts the commands written in the Rust core (core/src/command) in the command
// registry, so that the app, the CLI, MCP and plugins use them as they use any other.
//
// Their results are json.RawMessage: Go code that calls one decodes it.
package corecmd

import (
	"context"
	"database/sql"
	"encoding/json"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/sqldriver"
)

// Register adds every Rust command to r. dataDir is the folder holding library.db.
func Register(r *command.Registry, dataDir string) {
	var list []command.Description
	if err := json.Unmarshal([]byte(sqldriver.Commands()), &list); err != nil {
		panic("corecmd: " + err.Error())
	}
	for _, d := range list {
		r.Add(command.Described(d, func(ctx context.Context, env *command.Env, params json.RawMessage) (any, error) {
			return Call(ctx, env, d.ID, d.Writes, dataDir, params)
		}))
	}
}

// Call runs the Rust command id. A command that stays registered in Go (hidden in the core) uses it
// to do its work there; params is then the command's own JSON. writes must say what the core says.
// A row that is not there comes back as a command.Error with code not_found, not store.ErrNotFound.
func Call(ctx context.Context, env *command.Env, id string, writes bool, dataDir string, params json.RawMessage) (json.RawMessage, error) {
	var result json.RawMessage
	call := func(conn *sql.Conn, meta map[string]any) (string, error) {
		request := map[string]any{"id": id, "params": params, "data_dir": dataDir}
		if len(params) == 0 {
			delete(request, "params")
		}
		for k, v := range meta {
			request[k] = v
		}
		raw, err := json.Marshal(request)
		if err != nil {
			return "", err
		}
		reply, err := sqldriver.Command(conn, raw)
		if err != nil {
			return "", err
		}
		var got struct {
			OK    json.RawMessage `json:"ok"`
			Clock string          `json:"clock"`
			Error *command.Error  `json:"error"`
		}
		if err := json.Unmarshal([]byte(reply), &got); err != nil {
			return "", err
		}
		if got.Error != nil {
			return "", got.Error
		}
		result = got.OK
		return got.Clock, nil
	}
	var err error
	if env.Store == nil && writes {
		return nil, command.Errorf("unavailable", "%s needs an open library", id)
	}
	if env.Store == nil {
		_, err = call(nil, nil)
	} else {
		err = env.Store.RunCore(ctx, id, writes, call)
	}
	if err != nil {
		return nil, err
	}
	return result, nil
}
