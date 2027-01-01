package reader

// Highlights and PDF ink are made, split and read by the Rust core (core/src/commands/highlights.rs);
// this file describes the commands to the app and gathers what the core cannot see yet: the verses a
// passage of a Bible-type book covers, and the words of a Bible.

import (
	"context"
	"encoding/json"
	"fmt"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/passage"
	"github.com/Perlsowisdom/glossa/internal/store"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// Anchor is a place in a book, stored as an anchor's locator_json. Reflowable books are anchored
// by chapter and by paragraph markers (book.section's data-p) with character offsets into the
// paragraph's text; PDF pages by rectangles on the page.
type Anchor struct {
	Section   int          `json:"section" desc:"Section: EPUB chapter in reading order, PDF page, or 1"`
	CFI       string       `json:"cfi,omitempty" desc:"EPUB: the chapter's canonical fragment identifier"`
	Para      int          `json:"para,omitempty" desc:"Paragraph where the passage starts"`
	Offset    int          `json:"offset,omitempty" desc:"Characters into that paragraph's text"`
	EndPara   int          `json:"end_para,omitempty" desc:"Paragraph where the passage ends"`
	EndOffset int          `json:"end_offset,omitempty" desc:"Characters into that paragraph's text"`
	Page      int          `json:"page,omitempty" desc:"PDF: 1-based page"`
	Rects     [][4]float64 `json:"rects,omitempty" desc:"PDF: [x, y, width, height] boxes as fractions of the page size"`
	Text      string       `json:"text,omitempty" desc:"The passage's text, to find it again if the book changes"`
	Ink       *PageInk     `json:"ink,omitempty" desc:"PDF: the strokes of an ink annotation (see ink.page.set)"`
}

type HighlightCreateParams struct {
	ItemID        string  `json:"item_id,omitempty" desc:"The book; give it with locator"`
	Locator       *Anchor `json:"locator,omitempty" desc:"Where in the book"`
	Ref           string  `json:"ref,omitempty" desc:"Or Bible verses to highlight, e.g. \"John 3:16\""`
	Start         int     `json:"verse_start,omitempty" desc:"Or the first verse ID (BBCCCVVV), with verse_end"`
	End           int     `json:"verse_end,omitempty" desc:"The last verse ID"`
	Versification string  `json:"versification,omitempty" enum:"english,hebrew" desc:"Numbering of the verses given; default english. Highlights are kept in English numbering and show in every Bible"`
	Style         string  `json:"style,omitempty" enum:"yellow,green,blue,pink,purple,orange,underline,yellow-underline,green-underline,blue-underline,pink-underline,purple-underline,orange-underline,yellow-strikethrough,green-strikethrough,blue-strikethrough,pink-strikethrough,purple-strikethrough,orange-strikethrough,yellow-outline,green-outline,blue-outline,pink-outline,purple-outline,orange-outline" desc:"Default yellow. A colour with -underline, -strikethrough or -outline is marked that way in that colour; underline alone is a yellow underline"`
	RangeParams
}

// RangeParams give a Bible highlight exact words instead of whole verses.
type RangeParams struct {
	Range  *VerseRange `json:"range,omitempty" desc:"Bible: only these words, from a character in one verse to one in the same or a later verse (English numbering). The verses are taken from it. Overlapped parts of other highlights in the same Bible are taken out of them"`
	Module string      `json:"module,omitempty" desc:"With range: the Bible the offsets count in"`
	Parts  []QuotePart `json:"parts,omitempty" desc:"With range: each verse's highlighted words, as shown"`
	Quote  string      `json:"quote,omitempty" desc:"With range and no parts: the highlighted words"`
}

type Highlight struct {
	ID        string      `json:"id"`
	ItemID    string      `json:"item_id,omitempty"`
	Locator   *Anchor     `json:"locator,omitempty"`
	Ref       string      `json:"ref,omitempty" desc:"The highlighted verses, for a Bible highlight"`
	Start     int64       `json:"verse_start,omitempty" desc:"First highlighted verse ID, in English numbering"`
	End       int64       `json:"verse_end,omitempty" desc:"Last highlighted verse ID"`
	Style     string      `json:"style"`
	CreatedAt int64       `json:"created_at"`
	ItemTitle string      `json:"item_title,omitempty" desc:"The book's title, for a book highlight"`
	Text      string      `json:"text,omitempty" desc:"The highlighted words: a book highlight's own, a ranged Bible highlight's exact words, or a whole-verse highlight's verses in the module asked for"`
	Range     *VerseRange `json:"range,omitempty" desc:"A Bible highlight on exact words: where they start and end"`
	Module    string      `json:"module,omitempty" desc:"The Bible the range was made in; other Bibles show the whole verses"`
	Parts     []QuotePart `json:"parts,omitempty" desc:"Each verse's highlighted words"`
	Note      string      `json:"note,omitempty" desc:"A note that came with an imported highlight, as Markdown"`
	Tags      []string    `json:"tags,omitempty" desc:"Tags that came with an imported highlight"`
	// AnnotationID is the id the highlight had in the file it was imported from; a highlight made in Glossa has none until it is exported.
	AnnotationID string `json:"annotation_id,omitempty" desc:"The id the highlight had in the file it was imported from"`
	// UpdatedAt is when its note was last set (milliseconds); 0 when it has none.
	UpdatedAt int64 `json:"updated_at,omitempty" desc:"When the note kept with the highlight was last set, in milliseconds since 1970"`
}

type HighlightListParams struct {
	ItemID  string `json:"item_id,omitempty" desc:"Only highlights in this book"`
	Section int    `json:"section,omitempty" desc:"With item_id, only this section or PDF page"`
	Ref     string `json:"ref,omitempty" desc:"Only highlights on verses overlapping this reference"`
	Book    string `json:"book,omitempty" desc:"Only highlights in this book of the Bible, e.g. \"John\""`
	On      string `json:"on,omitempty" enum:"verses,books" desc:"Only highlights made on Bible verses, or only those made in library books (a Bible-type book's also have verses)"`
	Colour  string `json:"colour,omitempty" enum:"yellow,green,blue,pink,purple,orange" desc:"Only highlights of this colour, however marked"`
	Module  string `json:"module,omitempty" desc:"A Bible (bible.modules) to give Bible highlights' text from"`
	Query   string `json:"query,omitempty" desc:"Only highlights whose text, place or book title has all these words"`
	Newest  bool   `json:"newest,omitempty" desc:"Newest first; otherwise in reading order (verse order, then by book and place)"`
	Limit   int    `json:"limit,omitempty" desc:"Most highlights to return (default 500)"`
}

type HighlightUpdateParams struct {
	ID    string `json:"id" required:"true" desc:"The highlight's id"`
	Style string `json:"style,omitempty" enum:"yellow,green,blue,pink,purple,orange,underline,yellow-underline,green-underline,blue-underline,pink-underline,purple-underline,orange-underline,yellow-strikethrough,green-strikethrough,blue-strikethrough,pink-strikethrough,purple-strikethrough,orange-strikethrough,yellow-outline,green-outline,blue-outline,pink-outline,purple-outline,orange-outline" desc:"The new colour, with -underline, -strikethrough or -outline to mark it that way"`
	RangeParams
}

type HighlightNoteParams struct {
	ID   string `json:"id" required:"true" desc:"The highlight's id"`
	Note string `json:"note" desc:"The note kept with the highlight, as Markdown; empty clears it"`
}

type IDParams struct {
	ID string `json:"id" required:"true" desc:"The highlight's id"`
}

// A Bible highlight may cover exact words: a range from a character in one verse to a character in
// the same or a later verse. Offsets count characters (Unicode code points) of the verse's plain
// text as the app draws it, without verse numbers or notes, so they depend on the Bible the range
// was made in; it is kept with the range. The range is stored in the anchor's locator_json, and
// the anchor's verse_start and verse_end still name the verses, so lookups by verse keep working.
// Highlights without a range cover whole verses, as before.

// TextPoint is a place in a verse's text.
type TextPoint struct {
	Verse  int64 `json:"verse" desc:"Verse ID (BBCCCVVV), in English numbering"`
	Offset int   `json:"offset" desc:"Characters into the verse's text"`
}

// VerseRange is the exact words of a Bible highlight: from Start up to, not including, End.
type VerseRange struct {
	Start TextPoint `json:"start" desc:"The first verse, as a verse id"`
	End   TextPoint `json:"end" desc:"The last verse, as a verse id"`
}

// verseLocator is what a ranged Bible highlight keeps in locator_json.
type verseLocator struct {
	Range  VerseRange  `json:"range"`
	Module string      `json:"module"`
	Quote  string      `json:"quote,omitempty"`
	Parts  []QuotePart `json:"parts,omitempty"`
}

// QuotePart is the highlighted words of one verse.
type QuotePart struct {
	Verse int64  `json:"verse" desc:"Verse ID"`
	Text  string `json:"text" desc:"The highlighted words of that verse, exactly as shown"`
}

// Ink on a PDF page is one annotation per (book, page): a highlights row with the style "ink" whose
// anchor's locator_json holds the page and its strokes, so it is listed, backed up, exported and
// restored from history like any highlight. One row per page, not per stroke, keeps a page of
// handwriting to one row to list and one change to undo; the whole page of strokes is a few kilobytes.
// Points are fractions of the page box: x of its width, y of its height, so strokes line up at every
// zoom. The book file never changes.

// InkStroke is one pen or highlighter line. T is "pen" or "hl", C a colour name, W a width step.
type InkStroke struct {
	T string       `json:"t" desc:"pen or hl (highlighter)"`
	C string       `json:"c" desc:"ink, yellow, green, blue, pink or purple"`
	W int          `json:"w" desc:"Width step, 1 to 3"`
	P [][3]float64 `json:"p" desc:"Points [x, y, pressure]: x and y as fractions of the page's width and height; pressure 0 to 1, or 0 when the device gave none"`
}

// PageInk is the ink on one PDF page. In listings Strokes is left out and Count says how many.
type PageInk struct {
	Aspect  float64     `json:"aspect" desc:"The page's height divided by its width"`
	Strokes []InkStroke `json:"strokes,omitempty" desc:"The pen strokes on the page"`
	Count   int         `json:"count,omitempty" desc:"Number of strokes (listings leave the strokes out)"`
}

type InkGetParams struct {
	ItemID string `json:"item_id" required:"true" desc:"The PDF book"`
	Page   int    `json:"page" required:"true" desc:"1-based page"`
}

type InkSetParams struct {
	ItemID  string      `json:"item_id" required:"true" desc:"The PDF book"`
	Page    int         `json:"page" required:"true" desc:"1-based page"`
	Aspect  float64     `json:"aspect" required:"true" desc:"The page's height divided by its width"`
	Strokes []InkStroke `json:"strokes" desc:"All the strokes now on the page, replacing what was there; none clears the page"`
}

type InkPage struct {
	ID   string  `json:"id,omitempty" desc:"The ink annotation, for highlight.delete; empty when the page has no ink"`
	Page int     `json:"page"`
	Ink  PageInk `json:"ink"`
}

// read and write run a command in the Rust core.
func read[T any](ctx context.Context, env *command.Env, name string, params any) (T, error) {
	if env.Store == nil {
		var none T
		return none, command.Errorf("unavailable", "no library is open")
	}
	return store.Read[T](ctx, env.Store, name, params)
}

func write[T any](ctx context.Context, env *command.Env, name string, params any) (T, error) {
	if env.Store == nil {
		var none T
		return none, command.Errorf("unavailable", "no library is open")
	}
	return store.Write[T](ctx, env.Store, name, params)
}

func (s *service) highlightCreate(ctx context.Context, env *command.Env, p HighlightCreateParams) (Highlight, error) {
	if p.Locator != nil && p.Locator.Ink != nil {
		return Highlight{}, command.Errorf("bad_params", "highlight.create: ink goes through ink.page.set")
	}
	r, haveVerses, err := passage.Resolve("highlight.create", p.Ref, p.Start, p.End, p.Versification)
	if err != nil {
		return Highlight{}, err
	}
	params := struct {
		HighlightCreateParams
		LocatorJSON string `json:"locator_json,omitempty"`
		HasVerses   bool   `json:"has_verses"`
		BookStart   int    `json:"book_start,omitempty"`
		BookEnd     int    `json:"book_end,omitempty"`
	}{HighlightCreateParams: p, HasVerses: haveVerses}
	params.Start, params.End = int(r.Start), int(r.End)
	if p.Locator != nil {
		raw, err := json.Marshal(p.Locator)
		if err != nil {
			return Highlight{}, command.Errorf("bad_params", "highlight.create: the locator is not valid")
		}
		params.LocatorJSON = string(raw)
		if p.ItemID != "" && !haveVerses && p.Range == nil {
			if vr, ok := s.bookVerses(ctx, env, p.ItemID, *p.Locator); ok {
				params.BookStart, params.BookEnd = int(vr.Start), int(vr.End)
			}
		}
	}
	return write[Highlight](ctx, env, "highlight.create", params)
}

func (s *service) highlightList(ctx context.Context, env *command.Env, p HighlightListParams) ([]Highlight, error) {
	params := struct {
		HighlightListParams
		Texts map[string]string `json:"texts,omitempty"`
	}{HighlightListParams: p}
	if p.Module != "" {
		refs, err := read[[]string](ctx, env, "highlight.untexted", p)
		if err != nil {
			return nil, err
		}
		params.Texts = s.refTexts(ctx, env, p.Module, refs)
	}
	return read[[]Highlight](ctx, env, "highlight.list", params)
}

// refTexts reads the words of each reference from a Bible, when it is installed and has them.
func (s *service) refTexts(ctx context.Context, env *command.Env, module string, refs []string) map[string]string {
	out := map[string]string{}
	for _, ref := range refs {
		raw, err := json.Marshal(map[string]any{"module": module, "ref": ref})
		if err != nil {
			continue
		}
		res, err := s.reg.Run(ctx, env, "bible.read", raw)
		if err != nil {
			continue
		}
		b, err := json.Marshal(res)
		if err != nil {
			continue
		}
		var pas struct {
			Verses []struct {
				Text string `json:"text"`
			} `json:"verses"`
		}
		if json.Unmarshal(b, &pas) != nil {
			continue
		}
		words := make([]string, 0, len(pas.Verses))
		for _, v := range pas.Verses {
			words = append(words, strings.Join(strings.Fields(v.Text), " "))
		}
		out[ref] = strings.Join(words, " ")
	}
	return out
}

func (s *service) highlightUpdate(ctx context.Context, env *command.Env, p HighlightUpdateParams) (Highlight, error) {
	return write[Highlight](ctx, env, "highlight.update", p)
}

func (s *service) highlightSetNote(ctx context.Context, env *command.Env, p HighlightNoteParams) (Highlight, error) {
	return write[Highlight](ctx, env, "highlight.set_note", p)
}

func (s *service) highlightDelete(ctx context.Context, env *command.Env, p IDParams) (struct{}, error) {
	return write[struct{}](ctx, env, "highlight.delete", p)
}

// coreInk is a page's ink annotation as the core reads it.
type coreInk struct {
	ID  string   `json:"id"`
	Ink *PageInk `json:"ink"`
}

func inkPage(id string, page int, ink PageInk) InkPage {
	ink.Count = len(ink.Strokes)
	if ink.Strokes == nil {
		ink.Strokes = []InkStroke{}
	}
	return InkPage{ID: id, Page: page, Ink: ink}
}

func (s *service) inkGet(ctx context.Context, env *command.Env, p InkGetParams) (InkPage, error) {
	found, err := read[coreInk](ctx, env, "ink.page.get", p)
	if err != nil {
		return InkPage{}, err
	}
	if found.Ink == nil {
		found.Ink = &PageInk{}
	}
	return inkPage(found.ID, p.Page, *found.Ink), nil
}

func (s *service) inkSet(ctx context.Context, env *command.Env, p InkSetParams) (InkPage, error) {
	ink := PageInk{Aspect: p.Aspect, Strokes: p.Strokes}
	raw, err := json.Marshal(Anchor{Section: p.Page, Page: p.Page, Text: fmt.Sprintf("Ink · page %d", p.Page), Ink: &ink})
	if err != nil {
		return InkPage{}, command.Errorf("bad_params", "ink.page.set: a point is not a number")
	}
	id, err := write[string](ctx, env, "ink.page.set", struct {
		InkSetParams
		LocatorJSON string `json:"locator_json"`
	}{p, string(raw)})
	if err != nil {
		return InkPage{}, err
	}
	return inkPage(id, p.Page, ink), nil
}

// The rest of this file serves highlight import and export, which are still in Go.

const inkStyle = "ink"

func before(a, b TextPoint) bool {
	return a.Verse < b.Verse || (a.Verse == b.Verse && a.Offset < b.Offset)
}

// empty reports whether the range covers no characters.
func (r VerseRange) empty() bool { return !before(r.Start, r.End) }

// overlaps reports whether two ranges share a character.
func (r VerseRange) overlaps(o VerseRange) bool {
	return before(r.Start, o.End) && before(o.Start, r.End)
}

// validRange checks a range given to highlight.create or highlight.update.
func validRange(id string, r VerseRange, module, quote string) error {
	switch {
	case !verse.ID(r.Start.Verse).Valid() || !verse.ID(r.End.Verse).Valid():
		return command.Errorf("bad_params", "%s: the range needs verse IDs (BBCCCVVV)", id)
	case r.Start.Offset < 0 || r.End.Offset < 0:
		return command.Errorf("bad_params", "%s: a range's offsets cannot be negative", id)
	case r.empty():
		return command.Errorf("bad_params", "%s: the range must end after it starts", id)
	case verse.ID(r.Start.Verse).Book() != verse.ID(r.End.Verse).Book():
		return command.Errorf("bad_params", "%s: a range stays within one book of the Bible", id)
	case module == "":
		return command.Errorf("bad_params", "%s: give the Bible (module) the range was made in", id)
	case len(quote) > 20000:
		return command.Errorf("bad_params", "%s: the quoted words are too long", id)
	}
	return nil
}

// joinParts is the quote of a range's words: the verses' words with their spacing tidied.
func joinParts(parts []QuotePart) string {
	words := make([]string, 0, len(parts))
	for _, p := range parts {
		if t := strings.Join(strings.Fields(p.Text), " "); t != "" {
			words = append(words, t)
		}
	}
	return strings.Join(words, " ")
}

type bookPoint struct{ para, off int }

func (a bookPoint) before(b bookPoint) bool {
	return a.para < b.para || (a.para == b.para && a.off < b.off)
}

type bookSpan struct{ start, end bookPoint }

func (s bookSpan) empty() bool { return !s.start.before(s.end) }

func (s bookSpan) overlaps(o bookSpan) bool { return s.start.before(o.end) && o.start.before(s.end) }

// span gives the words an anchor covers; ok is false for PDF boxes and for an anchor without an end.
func (a Anchor) span() (bookSpan, bool) {
	if a.Page > 0 || a.Para < 1 {
		return bookSpan{}, false
	}
	endPara, endOff := a.EndPara, a.EndOffset
	if endPara == 0 {
		endPara, endOff = a.Para, a.EndOffset
	}
	s := bookSpan{start: bookPoint{a.Para, a.Offset}, end: bookPoint{endPara, endOff}}
	return s, !s.empty()
}

// bibleHighlights lists the highlights made on Bible verses that share a verse with r.
func bibleHighlights(ctx context.Context, env *command.Env, r verse.Range) ([]Highlight, error) {
	return read[[]Highlight](ctx, env, "highlight.list", map[string]any{
		"on": "verses", "ref": r.Start.OSIS() + "-" + r.End.OSIS(), "limit": 1 << 30,
	})
}
