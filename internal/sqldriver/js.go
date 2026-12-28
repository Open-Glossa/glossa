//go:build js

package sqldriver

import (
	"database/sql"
	sqldrv "database/sql/driver"
	"fmt"
	"strings"

	"github.com/ncruces/go-sqlite3"
	"github.com/ncruces/go-sqlite3/driver"
	"github.com/ncruces/go-sqlite3/ext/fts5"
)

// The web build needs the sqlite3_dotlk build tag: a browser has no file locks or shared memory.

func init() {
	sqlite3.AutoExtension(fts5.Register)
	sql.Register("sqlite", webDriver{})
}

// webDriver takes the data source names Glossa writes for modernc.org/sqlite (a path, then options),
// which ncruces reads only in "file:" form.
type webDriver struct{}

func (webDriver) Open(name string) (sqldrv.Conn, error) {
	return (&driver.SQLite{}).Open(fileURI(name))
}

func (webDriver) OpenConnector(name string) (sqldrv.Connector, error) {
	return (&driver.SQLite{}).OpenConnector(fileURI(name))
}

func fileURI(name string) string {
	if strings.HasPrefix(name, "file:") || name == ":memory:" {
		return name
	}
	path, options, found := strings.Cut(name, "?")
	path = strings.NewReplacer("%", "%25", "#", "%23").Replace(path)
	if found {
		path += "?" + options
	}
	return "file:" + path
}

// RegisterFunc adds a deterministic one-argument SQL function to every connection opened afterwards.
func RegisterFunc(name string, fn func(arg any) (any, error)) error {
	sqlite3.AutoExtension(func(c *sqlite3.Conn) error {
		// Innocuous: a view may call it (search index files).
		return c.CreateFunction(name, 1, sqlite3.DETERMINISTIC|sqlite3.INNOCUOUS, func(ctx sqlite3.Context, args ...sqlite3.Value) {
			var arg any
			switch args[0].Type() {
			case sqlite3.NULL:
			case sqlite3.BLOB:
				arg = args[0].Blob(nil)
			default:
				arg = args[0].Text()
			}
			out, err := fn(arg)
			switch v := out.(type) {
			case nil:
				if err != nil {
					ctx.ResultError(err)
					return
				}
				ctx.ResultNull()
			case string:
				if err != nil {
					ctx.ResultError(err)
					return
				}
				ctx.ResultText(v)
			default:
				ctx.ResultError(fmt.Errorf("%s: unexpected result %T", name, out))
			}
		})
	})
	return nil
}
