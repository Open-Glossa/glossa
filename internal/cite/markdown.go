package cite

import (
	"strings"

	"github.com/Perlsowisdom/glossa/internal/csl"
)

// Cite is one citation of one source, as it is written in a document.
type Cite struct {
	Key            string `json:"key" required:"true" desc:"The source: lib:<book>, bible:<version>, zotero:<key> or manual:<id>"`
	Label          string `json:"label,omitempty" desc:"What the locator is: page (default), chapter, section, verse, paragraph, figure, note, volume, column, line or article. Not used for a Bible"`
	Locator        string `json:"locator,omitempty" desc:"A page, chapter or section number; for a Bible, the passage, e.g. Rom 8:28-30"`
	Prefix         string `json:"prefix,omitempty" desc:"Words before the citation, e.g. see"`
	Suffix         string `json:"suffix,omitempty" desc:"Words after the citation, e.g. for more"`
	SuppressAuthor bool   `json:"suppress_author,omitempty" desc:"Leave out the author (when the sentence names them)"`
	Note           int    `json:"note,omitempty" desc:"The footnote it is in, for a note style, when the document has footnotes of its own; citations in one footnote share its number"`
}

// IsBible reports whether the citation is of a Bible version.
func (c Cite) IsBible() bool { return strings.HasPrefix(c.Key, "bible:") }

// Labels lists the locator labels, in the order a picker offers them.
var Labels = []string{"page", "chapter", "section", "verse", "paragraph", "figure", "note", "volume", "column", "line", "article"}

// The form a citation takes in a document's Markdown is read and written by the Rust core
// (core/src/csl/cite/markdown.rs).

// closing is the length of s up to and including the first ] that no backslash escapes, and a
// ( that follows it, which is as far as a citation at the start of s can matter. 0 if there is none.
func closing(s string) int {
	for i := 1; i < len(s); i++ {
		switch s[i] {
		case 0x5c:
			i++
		case ']':
			if i+1 < len(s) && s[i+1] == '(' {
				return i + 2
			}
			return i + 1
		}
	}
	return 0
}

// ParseInline reads a citation at the start of s, and says how many bytes it took.
func ParseInline(s string) (Cite, int, bool) {
	if len(s) == 0 || s[0] != '[' {
		return Cite{}, 0, false
	}
	n := closing(s)
	if n == 0 {
		return Cite{}, 0, false
	}
	var got *struct {
		Cite Cite `json:"cite"`
		Len  int  `json:"len"`
	}
	if err := csl.AskCite("parse", nil, map[string]any{"text": s[:n]}, &got); err != nil || got == nil || got.Len > len(s) {
		return Cite{}, 0, false
	}
	return got.Cite, got.Len, true
}

// Format writes a citation as ParseInline reads it.
func Format(c Cite) string {
	var out string
	if err := csl.AskCite("format", nil, map[string]any{"cite": c}, &out); err != nil {
		panic(err) // every Cite can be written
	}
	return out
}

// Extract lists the citations in a Markdown text, in order.
func Extract(md string) []Cite {
	var out []Cite
	if err := csl.AskCite("extract", nil, map[string]any{"text": md}, &out); err != nil {
		panic(err) // any text can be read
	}
	if len(out) == 0 {
		return nil
	}
	return out
}

// BibliographyMarker is the line in a document where its bibliography goes.
const BibliographyMarker = "<!-- bibliography -->"
