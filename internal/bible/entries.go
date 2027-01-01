package bible

import (
	"context"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/verse"
)

// Entry is one entry of a verse-keyed source such as a SWORD module: a verse's markup, or an
// introduction (module, testament, book or chapter) that comes before the next verse.
type Entry struct {
	ID     verse.ID `json:"id"` // the verse; for an introduction, the verse it comes before
	Intro  bool     `json:"intro"`
	Markup string   `json:"markup"`
}

// EntryMarkup names the markup of entries: osis, thml, gbf or plaintext.
type EntryMarkup string

// InstallEntries makes a module from verse entries. walk calls emit for every entry in canonical
// order. Headings in introductions are kept before the next verse; other introduction text is
// dropped. The Rust core turns the markup into verses (core/src/bible/entries.rs).
func (l *Library) InstallEntries(ctx context.Context, o InstallOptions, markup EntryMarkup,
	walk func(emit func(Entry) error) error) (Meta, []string, error) {
	entries := []Entry{}
	err := walk(func(e Entry) error {
		entries = append(entries, e)
		return ctx.Err()
	})
	if err != nil {
		return Meta{}, nil, err
	}
	return l.finishCore(ctx, o, map[string]any{"op": "entries", "markup": strings.TrimSpace(string(markup)), "entries": entries}, nil)
}
