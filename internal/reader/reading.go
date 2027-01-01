package reader

import (
	"context"
	"errors"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// Reading sessions and the reading place, for the plugins that have the "reading" permission (T68a, ADR 0017 addendum, ADR 0009
// note). The interface sends a beat every few seconds while a book is open, the window has focus and the person did something in the
// last few minutes. A beat is the whole of what Glossa knows about when someone read: it never says what was read.

// BeatParams is what book.reading_beat takes.
type BeatParams struct {
	ItemID string `json:"item_id" required:"true" desc:"The library book that is open and being read"`
}

// beatCmd adds the time since the last beat to the book's reading session.
func (s *service) beatCmd(ctx context.Context, env *command.Env, p BeatParams) (store.ReadingSession, error) {
	if env.Store == nil {
		return store.ReadingSession{}, command.Errorf("unavailable", "no library is open")
	}
	var out store.ReadingSession
	err := env.Store.WriteCommandAs(ctx, "book.reading_beat", "reading.beat", map[string]any{"item_id": p.ItemID, "ms": s.ms()}, &out)
	return out, err
}

// SessionsParams is what book.reading_sessions takes.
type SessionsParams struct {
	Since int64 `json:"since,omitempty" desc:"Only sessions that ended at or after this time, in Unix milliseconds"`
	Limit int   `json:"limit,omitempty" desc:"At most this many, oldest first (default 1000)"`
}

func (s *service) sessionsCmd(ctx context.Context, env *command.Env, p SessionsParams) ([]store.ReadingSession, error) {
	return read[[]store.ReadingSession](ctx, env, "reading.sessions", p)
}

// Place is where a book is open, in the terms other reading apps use: the chapter or page counted from 0 and, for an EPUB, a CFI.
type Place struct {
	ItemID    string `json:"item_id"`
	Saved     bool   `json:"saved" desc:"Whether a position has been saved for the book"`
	Format    string `json:"format,omitempty" enum:"epub,pdf,other" desc:"epub, pdf, or other for the formats with one section"`
	Spine     *int   `json:"spine,omitempty" desc:"EPUB: the chapter's place in the reading order, from 0"`
	CFI       string `json:"cfi,omitempty" desc:"EPUB: the place as an EPUB CFI, with the chapter's own part"`
	Page      *int   `json:"page,omitempty" desc:"PDF: the page, from 0"`
	Para      int    `json:"para,omitempty" desc:"OpenGlossa's own paragraph number at the top of the view, 0 for the start of the section"`
	UpdatedAt int64  `json:"updated_at,omitempty" desc:"When the position was saved, in Unix milliseconds"`
}

func (s *service) placeCmd(ctx context.Context, env *command.Env, p BookParams) (Place, error) {
	b, err := s.open(ctx, env, p.ItemID, p.FileID)
	if err != nil {
		return Place{}, err
	}
	pos, err := loadPosition(ctx, env.Store, b.item.ID)
	if err != nil {
		return Place{}, err
	}
	return s.placeOf(b, pos), nil
}

// placeOf describes a saved position. A chapter that cannot be read still gives its number.
func (s *service) placeOf(b book, pos *Position) Place {
	out := Place{ItemID: b.item.ID}
	if pos == nil || pos.Section < 1 {
		return out
	}
	out.Saved, out.UpdatedAt, out.Para = true, pos.UpdatedAt, pos.Para
	switch b.file.Format {
	case "pdf":
		out.Format = "pdf"
		pg := pos.Section - 1
		out.Page = &pg
	case "epub":
		out.Format = "epub"
		sp := pos.Section - 1
		out.Spine = &sp
		if c, err := store.Pure[struct {
			CFI string `json:"cfi"`
		}]("reader.epub_place", map[string]any{"path": b.file.Path, "section": pos.Section, "para": pos.Para}); err == nil {
			out.CFI = c.CFI
		}
	default:
		out.Format = "other"
	}
	return out
}

// SetPlaceParams is what book.set_place takes.
type SetPlaceParams struct {
	BookParams
	Spine *int   `json:"spine,omitempty" desc:"EPUB: the chapter's place in the reading order, from 0"`
	CFI   string `json:"cfi,omitempty" desc:"EPUB: an EPUB CFI; it finds the paragraph, and the chapter when spine is not given"`
	Page  *int   `json:"page,omitempty" desc:"PDF: the page, from 0"`
	// AskedAt is when whoever wants the move asked for it, in Unix milliseconds. An open book follows the move only if the
	// person has not moved since; the reader's own events carry this time.
	AskedAt int64 `json:"asked_at,omitempty" desc:"When the move was asked for, in Unix milliseconds; an open book follows it only if the person has not moved since"`
}

// setPlaceCmd moves the saved position the way the reader does (book.set_position, logged like any change). It does not know
// whether the book is open in a window: the caller says so with an event, and the reader decides whether to follow.
func (s *service) setPlaceCmd(ctx context.Context, env *command.Env, p SetPlaceParams) (Place, error) {
	b, err := s.open(ctx, env, p.ItemID, p.FileID)
	if err != nil {
		return Place{}, err
	}
	section, para := 1, 0
	switch b.file.Format {
	case "pdf":
		if p.Page == nil {
			return Place{}, command.Errorf("bad_params", "give the page")
		}
		n, err := pdfPages(b.file.Path)
		if err != nil {
			return Place{}, unreadable(err)
		}
		if *p.Page < 0 || *p.Page >= n {
			return Place{}, command.Errorf("not_found", "the book has no page %d (the first is 0)", *p.Page)
		}
		section = *p.Page + 1
	case "epub":
		section, para, err = s.epubTarget(b, p)
		if err != nil {
			return Place{}, err
		}
	}
	pos, err := s.setPositionCmd(ctx, env, SetPositionParams{BookParams: BookParams{ItemID: b.item.ID, FileID: b.file.ID}, Section: section, Para: para})
	if err != nil {
		return Place{}, err
	}
	return s.placeOf(b, &pos), nil
}

// epubTarget turns a spine number and a CFI into the section and paragraph the reader keeps. A CFI that does not fit the
// chapter still moves to the chapter.
func (s *service) epubTarget(b book, p SetPlaceParams) (section, para int, err error) {
	at, err := store.Pure[struct {
		Section int `json:"section"`
		Para    int `json:"para"`
	}]("reader.epub_target", map[string]any{"path": b.file.Path, "spine": p.Spine, "cfi": p.CFI})
	var ce *store.CoreError
	if errors.As(err, &ce) {
		err = command.Errorf(ce.Code, "%s", ce.Message)
	}
	return at.Section, at.Para, err
}
