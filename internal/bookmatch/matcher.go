// Package bookmatch matches a book, by its title, authors and abbreviation only, to items Glossa already knows: free
// texts in catalogues, or books in the library. From Logos and highlight import both use it.
package bookmatch

import (
	"log/slog"

	"github.com/Perlsowisdom/glossa/internal/corecmd"
)

// The matching itself is in the Rust core (core/src/bookmatch.rs).

// Matching a public-domain Logos book to a free copy Glossa already knows how to get. Only titles,
// authors and abbreviations from the catalogue's metadata are compared; nothing of a book's
// content is read. A match is "certain" when the titles are the same once edition notes, small
// words and accents are set aside, and "likely" when they are close or only the short name agrees.

// Confidence of a match.
const (
	Certain = "certain"
	Likely  = "likely"
)

// FreeItem is one free text a catalogue offers, as much as matching needs.
type FreeItem struct {
	Source       string
	ID           string
	Name         string
	Abbreviation string
	About        string
	Language     string
	Kind         string // bible, commentary, dictionary or book
	Installed    bool
	// PD is true when the source's own record says the text is public domain (a Gutenberg book, a
	// module with a public-domain licence). CCEL's list does not say; its rights are checked at download.
	PD   bool
	Size int64
}

// Book is the part of a Logos book that matching uses.
type Book struct {
	Title        string
	Abbreviation string
	Authors      string
	Type         string
	Languages    string // codes separated by commas
	// Published and Rights are the catalogue's date and copyright note; PublicDomain is true when Logos's
	// own record says public domain. They only decide whether a book is clearly a modern work.
	Published    string
	Rights       string
	PublicDomain bool
}

// Match is a free copy for one book.
type Match struct {
	Item       FreeItem
	Confidence string
	Score      float64
}

// FreeKinds are the kinds of free text matching looks at, for asking the catalogues.
var FreeKinds = []string{"bible", "commentary", "dictionary", "book"}

// MatchAllSources gives, for each book (keyed by its index in books), the best free copy from each
// source, the preferred first.
func MatchAllSources(books []Book, items []FreeItem) map[int][]Match {
	out := map[int][]Match{}
	if len(books) == 0 || len(items) == 0 {
		return out
	}
	var got []struct {
		Book    int `json:"book"`
		Matches []struct {
			Item       int     `json:"item"`
			Confidence string  `json:"confidence"`
			Score      float64 `json:"score"`
		} `json:"matches"`
	}
	if err := corecmd.Pure("core.bookmatch", map[string]any{"books": books, "items": items}, &got); err != nil {
		slog.Error("book matching failed", "error", err)
		return out
	}
	for _, b := range got {
		for _, m := range b.Matches {
			out[b.Book] = append(out[b.Book], Match{Item: items[m.Item], Confidence: m.Confidence, Score: m.Score})
		}
	}
	return out
}

// MatchAll gives the preferred free copy for each book, keyed by the book's index in books.
func MatchAll(books []Book, items []FreeItem) map[int]Match {
	out := map[int]Match{}
	for i, ms := range MatchAllSources(books, items) {
		out[i] = ms[0]
	}
	return out
}
