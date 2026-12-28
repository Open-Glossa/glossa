//go:build !js

// Package sqldriver registers the SQLite driver Glossa uses as "sqlite". Desktop and phone builds use
// modernc.org/sqlite, which does not build for WebAssembly, so the web build (js) uses ncruces/go-sqlite3.
package sqldriver

import (
	"database/sql/driver"

	"modernc.org/sqlite"
)

// RegisterFunc adds a deterministic one-argument SQL function to every connection opened afterwards.
func RegisterFunc(name string, fn func(arg any) (any, error)) error {
	return sqlite.RegisterDeterministicScalarFunction(name, 1,
		func(_ *sqlite.FunctionContext, args []driver.Value) (driver.Value, error) { return fn(args[0]) })
}
