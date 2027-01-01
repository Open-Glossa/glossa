//go:build js

package rustcore

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
)

// Core stands in where there are no connections in the Rust core: the web version, which has no
// keychain, and API.Bible does not let a web page read from it (docs/web.md).
type Core struct{}

// New makes one.
func New() *Core { return &Core{} }

// Call refuses.
func (*Core) Call(context.Context, map[string]any, any) error {
	return command.Errorf("unsupported", "This is not in the web version of OpenGlossa.")
}
