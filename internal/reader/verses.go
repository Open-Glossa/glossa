package reader

import "github.com/Perlsowisdom/glossa/internal/store"

// Verse numbers inside a Bible-type book, as the Rust core finds them (core/src/reader). Positions
// are a paragraph number and a count of UTF-16 units of text after that paragraph's marker, as
// highlights count them.

type verseMark struct {
	N      int  `json:"n"`
	Para   int  `json:"para"`
	Offset int  `json:"offset"`
	Skip   int  `json:"skip"`   // units of the number and the space after it, which are not verse text
	Strong bool `json:"strong"` // class, id or a number alone in a span; superscripts and leading digits are weaker
}

// pickVerse finds verse v among the marks in paragraphs [from, to) that are accepted as verse
// numbers. to == 0 means to the end of the section.
func pickVerse(marks []verseMark, from, to, v int) (verseMark, bool) {
	m, err := store.Pure[*verseMark]("reader.pick_verse", map[string]any{"marks": marks, "from": from, "to": to, "verse": v})
	if err != nil || m == nil {
		return verseMark{}, false
	}
	return *m, true
}
