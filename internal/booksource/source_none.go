//go:build js || goindex

package booksource

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
)

// Source stands in where there is no Rust core for the sources: the web version, which leaves free
// books out because a web page may not read these sites (docs/web.md), and goindex builds.
type Source struct{}

func Open(_, _ string) *Source { return &Source{} }

// Call answers that the source is off and empty, and refuses anything else.
func (*Source) Call(_ context.Context, req map[string]any, _ any) error {
	if req["op"] == "items" || req["op"] == "settings" && req["enable"] == (*bool)(nil) {
		return nil
	}
	return command.Errorf("unsupported", "Free books are not in this version of OpenGlossa.")
}
