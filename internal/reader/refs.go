package reader

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

type RefsParams struct {
	Texts []string `json:"texts" required:"true" desc:"Pieces of text, such as the lines of a PDF page"`
}

// FoundRef is one Bible reference in a piece of text. Start and End count UTF-16 code units, as
// JavaScript strings do, so the interface can mark the reference without converting.
type FoundRef struct {
	Start int    `json:"start"`
	End   int    `json:"end"`
	Ref   string `json:"ref" desc:"The reference as OSIS, e.g. Rom.8.28"`
}

// refsCmd finds Bible references in text the core did not render itself, such as a PDF's text
// layer, using the same rules as EPUB chapters and the search index.
func (s *service) refsCmd(_ context.Context, _ *command.Env, p RefsParams) ([][]FoundRef, error) {
	return store.Pure[[][]FoundRef]("reader.refs", map[string]any{"texts": p.Texts})
}
