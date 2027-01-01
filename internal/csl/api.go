package csl

import (
	"encoding/json"
	"fmt"

	"github.com/Perlsowisdom/glossa/internal/connect/csljson"
)

// The types and helpers both engines share. The apps render with the Rust one (engine_rust.go,
// core/src/csl); the web build and -tags goindex use the Go one. A change to either engine must
// be made to both.

// CiteItem is one cited source inside a cluster.
type CiteItem struct {
	ID             string
	Locator, Label string // Label is a locator term: page, chapter, verse, section ...
	Prefix, Suffix string
	SuppressAuthor bool
	AuthorOnly     bool
	// Position forces a position (0 first, 1 subsequent, 2 ibid, 3 ibid-with-locator).
	Position *int
	NearNote *bool
}

// Cluster is one citation: the cites that appear together (in one footnote or one pair of
// brackets).
type Cluster struct {
	ID    string
	Items []CiteItem
	// NoteIndex is the footnote number of a note style. Zero means the next number in order;
	// clusters in one note share a number.
	NoteIndex int
}

// Citation is a rendered cluster.
type Citation struct {
	ClusterID  string
	NoteNumber int // zero for in-text styles
	Output     Output
	Positions  []string // first, subsequent, ibid, ibid-with-locator, one per cite
}

// Entry is one rendered bibliography entry.
type Entry struct {
	ID     string
	Output Output
}

// Option adjusts a Processor.
type Option func(*Processor)

// WithLang sets the language for terms and dates, overriding the style's default locale.
func WithLang(lang string) Option { return func(p *Processor) { p.lang = lang } }

// WithItemPositions makes the processor skip position tracking: every cite is "first" unless it
// says otherwise. The CSL test suite uses this for its CITATION-ITEMS fixtures.
func WithoutPositionTracking() Option { return func(p *Processor) { p.noPositions = true } }

// Run is a stretch of text with one set of styling, the form exporters map from.
type Run struct {
	Text                                           string
	Italic, Bold, SmallCaps, Underline, Super, Sub bool
	Display                                        string
}

// Output is rendered text in the three forms callers need.
type Output struct {
	Text string // plain text
	HTML string
	Runs []Run
}

// IsEmpty is true when nothing was rendered.
func (o Output) IsEmpty() bool { return o.Text == "" }

// Name is one person or organisation.
type Name struct {
	Family, Given, Suffix         string
	DroppingParticle, NonDropping string
	CommaSuffix, StaticOrdering   bool
	Literal                       string
}

// Date is a CSL date: parts, an optional end of a range, a season, "circa", or free text.
type Date struct {
	Y, M, D    int
	EndY       int
	EndM, EndD int
	HasEnd     bool // a range; with EndY == 0 it is open-ended
	Season     int  // 1..4
	EndSeason  int
	Circa      bool
	Literal    string
}

// IsEmpty is true when the date says nothing.
func (d *Date) IsEmpty() bool {
	return d == nil || (d.Y == 0 && d.M == 0 && d.D == 0 && d.Season == 0 && d.Literal == "" && !d.HasEnd)
}

// Item is one source as the engine reads it: text and number variables, names and dates by their
// CSL variable names.
type Item struct {
	ID    string
	Type  string
	Vars  map[string]string
	Names map[string][]Name
	Dates map[string]*Date
}

// NewItem makes an empty item.
func NewItem(id, typ string) *Item {
	return &Item{ID: id, Type: typ, Vars: map[string]string{}, Names: map[string][]Name{}, Dates: map[string]*Date{}}
}

// ItemFromCSLJSON converts the connections' item type to the engine's.
func ItemFromCSLJSON(it csljson.Item) (*Item, error) {
	b, err := json.Marshal(it)
	if err != nil {
		return nil, err
	}
	return ParseItem(b)
}

// ParseItems reads a CSL-JSON array of items.
func ParseItems(b []byte) ([]*Item, error) {
	var raws []json.RawMessage
	if err := json.Unmarshal(b, &raws); err != nil {
		return nil, fmt.Errorf("csl: items: %w", err)
	}
	var out []*Item
	for _, r := range raws {
		it, err := ParseItem(r)
		if err != nil {
			return nil, err
		}
		out = append(out, it)
	}
	return out, nil
}

// IsNote reports whether this is a note style (citations become footnotes or endnotes).
func (s *Style) IsNote() bool { return s.Class == "note" }
