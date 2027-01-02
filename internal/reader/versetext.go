package reader

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

type VerseTextParams struct {
	BookParams
	Ref string `json:"ref" required:"true" desc:"The verses, within one chapter, e.g. Psalm 84:3-5 or Psalm 84"`
}

type VerseText struct {
	Found   bool   `json:"found"`
	Reason  string `json:"reason,omitempty" desc:"Why no text was found"`
	Text    string `json:"text,omitempty" desc:"The verses' text without verse numbers"`
	Display string `json:"display,omitempty" desc:"The reference as written in a quotation"`
	Title   string `json:"title,omitempty" desc:"The book's title"`
	OSIS    string `json:"osis,omitempty"`
}

func (s *service) verseTextCmd(ctx context.Context, env *command.Env, p VerseTextParams) (VerseText, error) {
	r, err := verse.Parse(p.Ref)
	if err != nil {
		return VerseText{}, command.Errorf("bad_params", "%v", err)
	}
	out := VerseText{Display: r.String(), OSIS: r.Start.OSIS()}
	if r.End != r.Start {
		out.OSIS += "-" + r.End.OSIS()
	}
	b, err := s.open(ctx, env, p.ItemID, p.FileID)
	if err != nil {
		return VerseText{}, err
	}
	out.Title = b.item.Title
	no := func(why string) (VerseText, error) { out.Reason = why; return out, nil }
	if r.Start.Book() != r.End.Book() || r.Start.Chapter() != r.End.Chapter() || r.Start.Chapter() == 0 {
		return no("a quotation from a book is of verses in one chapter")
	}
	m, err := s.bibleMap(ctx, env, BookParams{ItemID: p.ItemID, FileID: b.file.ID})
	if err != nil {
		return VerseText{}, err
	}
	idx := -1
	for i, e := range m.Entries {
		if e.Book == r.Start.Book() && e.Chapter == r.Start.Chapter() {
			idx = i
			break
		}
	}
	if idx < 0 {
		return no(out.Title + " does not hold " + r.String())
	}
	got, err := store.Pure[struct {
		Text string `json:"text"`
		Why  string `json:"why"`
	}]("reader.verse_text", map[string]any{"path": b.file.Path, "format": b.file.Format,
		"section": m.Entries[idx].Section, "entries": m.Entries, "index": idx,
		"first": r.Start.Verse(), "last": r.End.Verse()})
	switch {
	case err != nil || got.Why == "format":
		return no(out.Title + " is not a kind of book whose verses can be read")
	case got.Why == "unclear":
		return no("the chapter's place in " + out.Title + " is not clear")
	case got.Why == "numbers":
		return no(out.Title + " has no verse numbers to find " + r.String() + " by")
	case got.Why != "":
		return no("no text was found for " + r.String())
	}
	out.Found, out.Text = true, got.Text
	return out, nil
}
