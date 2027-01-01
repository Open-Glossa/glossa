package reader

import (
	"context"
	"encoding/json"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// A highlight or note made in a book typed Bible also records the verses it falls in, so it shows
// in passage reports, "Notes on this passage" and the Highlights panel for them. The book's own
// locator is kept.

func (s *service) isBibleBook(ctx context.Context, env *command.Env, itemID string) bool {
	var n int
	err := env.Store.QueryRow(ctx, `SELECT COUNT(*) FROM item_facets WHERE item_id = ? AND facet = 'type' AND value = 'Bible'`, itemID).Scan(&n)
	return err == nil && n > 0
}

// bookVerses gives the verses a place in a Bible-type book covers, or false when the book is not a
// Bible, cannot be mapped, or the place lies outside any mapped chapter.
func (s *service) bookVerses(ctx context.Context, env *command.Env, itemID string, a Anchor) (verse.Range, bool) {
	if env.Store == nil || a.Para < 1 || a.Page > 0 || !s.isBibleBook(ctx, env, itemID) {
		return verse.Range{}, false
	}
	b, err := s.open(ctx, env, itemID, "")
	if err != nil {
		return verse.Range{}, false
	}
	m, err := s.bibleMap(ctx, env, BookParams{ItemID: itemID, FileID: b.file.ID})
	if err != nil || len(m.Entries) == 0 {
		return verse.Range{}, false
	}
	ep, eo := a.EndPara, a.EndOffset
	if ep == 0 {
		ep, eo = a.Para, a.Offset
	}
	if eo == 0 && ep > a.Para {
		ep, eo = ep-1, 1<<30 // a selection that ends at the start of a paragraph stops before it
	}
	got, err := store.Pure[*struct {
		Start verse.ID `json:"start"`
		End   verse.ID `json:"end"`
	}]("reader.place_verses", map[string]any{"path": b.file.Path, "format": b.file.Format, "section": a.Section,
		"entries": m.Entries, "para": a.Para, "place": a.Offset, "end_para": ep, "end_place": eo})
	if err != nil || got == nil {
		return verse.Range{}, false
	}
	return verse.Range{Start: got.Start, End: got.End}, true
}

// BookVerses is the command package's book linker: the locator is a note's or highlight's book place as JSON.
func (s *service) BookVerses(ctx context.Context, env *command.Env, itemID, locator string) (verse.Range, bool) {
	var a Anchor
	if json.Unmarshal([]byte(locator), &a) != nil {
		return verse.Range{}, false
	}
	return s.bookVerses(ctx, env, itemID, a)
}
