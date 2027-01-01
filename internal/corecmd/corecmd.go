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
			return run(ctx, env, d, dataDir, params)
		}))
	}
}

func run(ctx context.Context, env *command.Env, d command.Description, dataDir string, params json.RawMessage) (any, error) {
	var result json.RawMessage
	call := func(conn *sql.Conn, meta map[string]string) (string, error) {
		request := map[string]any{"id": d.ID, "params": params, "data_dir": dataDir}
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
	if env.Store == nil {
		_, err = call(nil, nil)
	} else {
		err = env.Store.RunCore(ctx, d.ID, d.Writes, call)
	}
	if err != nil {
		return nil, err
	}
	return result, nil
}
