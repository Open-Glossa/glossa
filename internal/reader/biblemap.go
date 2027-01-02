package reader

import (
	"context"
	"strconv"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// A book whose type is Bible is read like a Bible: a reference goes to its place in the book. The
// place is found from the book's contents and headings, once per file version.

// MapEntry is one place in a book that holds a chapter of the Bible.
type MapEntry struct {
	Book    int    `json:"book" desc:"Bible book number, 1 to 66"`
	Chapter int    `json:"chapter" desc:"Chapter; 0 for the start of the book"`
	Section int    `json:"section"`
	Anchor  string `json:"anchor,omitempty"`
	Title   string `json:"title" desc:"The contents entry it was read from"`
}

type BibleMap struct {
	ItemID   string     `json:"item_id"`
	FileID   string     `json:"file_id"`
	Entries  []MapEntry `json:"entries"`
	Unmapped []string   `json:"unmapped" desc:"Contents entries that could not be placed in the Bible"`
}

// buildBibleMap reads a book's contents in order. A bare chapter number belongs to the book named
// by the entry before it.
func buildBibleMap(toc []TOCEntry) (entries []MapEntry, unmapped []string) {
	got, err := store.Pure[struct {
		Entries  []MapEntry `json:"entries"`
		Unmapped []string   `json:"unmapped"`
	}]("reader.bible_map", map[string]any{"toc": toc})
	if err != nil {
		return nil, nil
	}
	return got.Entries, got.Unmapped
}

func (s *service) bibleMap(ctx context.Context, env *command.Env, p BookParams) (BibleMap, error) {
	b, err := s.open(ctx, env, p.ItemID, p.FileID)
	if err != nil {
		return BibleMap{}, err
	}
	key := b.file.ID + "@" + b.file.SHA256
	s.mu.Lock()
	m, ok := s.bibleMaps[key]
	s.mu.Unlock()
	if ok {
		return m, nil
	}
	book, err := s.openCmd(ctx, env, BookParams{ItemID: p.ItemID, FileID: b.file.ID})
	if err != nil {
		return BibleMap{}, err
	}
	m = BibleMap{ItemID: b.item.ID, FileID: b.file.ID, Entries: []MapEntry{}, Unmapped: []string{}}
	if b.file.Format != "pdf" {
		e, u := buildBibleMap(book.TOC)
		m.Entries = append(m.Entries, e...)
		m.Unmapped = append(m.Unmapped, u...)
	}
	s.mu.Lock()
	if len(s.bibleMaps) > 64 {
		clear(s.bibleMaps)
	}
	s.bibleMaps[key] = m
	s.mu.Unlock()
	return m, nil
}

func (s *service) bibleMapCmd(ctx context.Context, env *command.Env, p BookParams) (BibleMap, error) {
	return s.bibleMap(ctx, env, p)
}

type AtRefParams struct {
	BookParams
	Ref string `json:"ref" required:"true" desc:"A Bible reference, e.g. Psalm 84 or John 3:16"`
}

type AtRef struct {
	FileID  string `json:"file_id"`
	Section int    `json:"section"`
	Anchor  string `json:"anchor,omitempty"`
	Found   string `json:"found" enum:"verse,chapter,book,none" desc:"verse: the verse's own place; chapter: the chapter's place; book: only the start of the book was found; none: the book does not hold it"`
	Para    int    `json:"para,omitempty" desc:"With found verse: the paragraph the verse starts in"`
	Offset  int    `json:"offset,omitempty" desc:"With found verse: characters into that paragraph"`
	Title   string `json:"title,omitempty" desc:"The contents entry opened"`
}

func (s *service) atRefCmd(ctx context.Context, env *command.Env, p AtRefParams) (AtRef, error) {
	r, err := verse.Parse(p.Ref)
	if err != nil {
		if b, ok := verse.LookupBook(p.Ref); ok {
			r = verse.Range{Start: verse.ID(b.Number * 1_000_000), End: verse.ID(b.Number*1_000_000 + 999_999)}
		} else {
			return AtRef{}, command.Errorf("bad_params", "%v", err)
		}
	}
	m, err := s.bibleMap(ctx, env, p.BookParams)
	if err != nil {
		return AtRef{}, err
	}
	out := AtRef{FileID: m.FileID, Found: "none"}
	var book *MapEntry
	for i, e := range m.Entries {
		if e.Book != r.Start.Book() {
			continue
		}
		if e.Chapter == r.Start.Chapter() && e.Chapter > 0 {
			out.Section, out.Anchor, out.Found, out.Title = e.Section, e.Anchor, "chapter", e.Title
			if v := r.Start.Verse(); v > 0 && !(v == 1 && r.End.Verse() == verse.EndOfChapter) {
				s.verseInto(ctx, env, p.BookParams, m.Entries, i, v, &out)
			}
			return out, nil
		}
		if book == nil || e.Chapter == 0 {
			book = &m.Entries[i]
		}
	}
	if book != nil {
		out.Section, out.Anchor, out.Found, out.Title = book.Section, book.Anchor, "book", book.Title
	}
	return out, nil
}

// verseInto moves a chapter result to the verse when the text shows where it starts.
func (s *service) verseInto(ctx context.Context, env *command.Env, p BookParams, entries []MapEntry, i, v int, out *AtRef) {
	b, err := s.open(ctx, env, p.ItemID, out.FileID)
	if err != nil {
		return
	}
	m, err := store.Pure[*verseMark]("reader.verse_at", map[string]any{"path": b.file.Path, "format": b.file.Format,
		"section": entries[i].Section, "entries": entries, "index": i, "first": v})
	if err == nil && m != nil {
		out.Found, out.Para, out.Offset = "verse", m.Para, m.Offset
		out.Anchor = "bp-" + strconv.Itoa(m.Para)
	}
}
