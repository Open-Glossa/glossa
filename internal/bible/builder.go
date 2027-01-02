package bible

import (
	"strings"

	"github.com/Perlsowisdom/glossa/internal/verse"
)

// Source formats are read into verses in the Rust core (core/src/bible). These are the types it
// fills and the markup helpers the remaining Go readers use.

// Verse is one verse, or several combined verses, as stored in a module.
type Verse struct {
	ID      verse.ID `json:"id"`
	End     verse.ID `json:"end,omitempty"` // last verse of a combined verse such as "1-2"
	Text    string   `json:"text"`
	Markup  string   `json:"markup,omitempty"`
	Strongs []string `json:"-"`
}

// Doc is what an importer reads from source files.
type Doc struct {
	Name     string // title found in the source, if any
	Language string
	Verses   []Verse
	Warnings []string
}

// squeeze collapses runs of white space and trims the ends.
func squeeze(s string) string {
	var out strings.Builder
	space := false
	for _, r := range s {
		if r == ' ' || r == '\n' || r == '\t' || r == '\r' {
			space = true
			continue
		}
		if space && out.Len() > 0 {
			out.WriteByte(' ')
		}
		space = false
		out.WriteRune(r)
	}
	return out.String()
}

var escaper = strings.NewReplacer("&", "&amp;", "<", "&lt;", ">", "&gt;", `"`, "&quot;")

func esc(s string) string { return escaper.Replace(s) }

func attr(name, value string) string {
	if value == "" {
		return ""
	}
	return " " + name + `="` + esc(value) + `"`
}

// stripTags removes markup elements, leaving their text.
func stripTags(m string) string {
	var out strings.Builder
	in := false
	for _, r := range m {
		switch {
		case r == '<':
			in = true
		case r == '>':
			in = false
		case !in:
			out.WriteRune(r)
		}
	}
	return out.String()
}

// normStrong turns "strong:H07225" or "h7225" into "H7225"; it returns "" for other values.
func normStrong(s string) string {
	s = strings.TrimPrefix(strings.TrimSpace(s), "strong:")
	if len(s) < 2 {
		return ""
	}
	p := strings.ToUpper(s[:1])
	if p != "H" && p != "G" {
		return ""
	}
	n := strings.TrimLeft(s[1:], "0")
	if n == "" || n[0] < '0' || n[0] > '9' {
		return ""
	}
	return p + n
}
