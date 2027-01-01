//go:build !js && goindex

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
