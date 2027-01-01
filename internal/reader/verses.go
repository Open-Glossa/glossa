package reader

// Verse numbers inside a Bible-type book, as the Rust core finds them (core/src/reader/sanitize.rs).
// Positions are a paragraph number and a count of UTF-16 units of text after that paragraph's
// marker, as highlights count them.

type verseMark struct {
	N      int  `json:"n"`
	Para   int  `json:"para"`
	Offset int  `json:"offset"`
	Skip   int  `json:"skip"`   // units of the number and the space after it, which are not verse text
	Strong bool `json:"strong"` // class, id or a number alone in a span; superscripts and leading digits are weaker
}

func utf16Len(s string) int {
	n := 0
	for _, r := range s {
		n++
		if r > 0xFFFF {
			n++
		}
	}
	return n
}

// pickVerse finds verse v among the marks that lie in paragraphs [from, to). Marks are accepted
// in order as a run of rising numbers starting at 1 or 2, so footnote numbers and stray digits are
// passed over. to == 0 means to the end of the section.
func acceptedMarks(marks []verseMark, from, to int) []verseMark {
	var out []verseMark
	last := 0
	for _, m := range marks {
		if m.Para < from || to > 0 && m.Para >= to {
			continue
		}
		if m.N > last && (m.Strong || (last == 0 && m.N <= 2) || (last > 0 && m.N <= last+3)) {
			last = m.N
			out = append(out, m)
		}
	}
	return out
}

func pickVerse(marks []verseMark, from, to, v int) (verseMark, bool) {
	for _, m := range acceptedMarks(marks, from, to) {
		if m.N == v {
			return m, true
		}
	}
	return verseMark{}, false
}

// renderedSection sanitises one section of a reflowable book again, for its verse marks.
func renderedSection(f book, n int) (rendered, bool) {
	if f.file.Format != "epub" && f.file.Format != "html" {
		return rendered{}, false
	}
	r, err := text(f.file.Path, f.file.Format, n, renderOptions{})
	return r, err == nil
}

// chapterBounds gives the paragraphs [from, to) that entries[i] covers in its section; ok is false
// when they cannot be told (another chapter shares the section without a findable anchor).
func chapterBounds(r rendered, entries []MapEntry, i int) (from, to int, ok bool) {
	e := entries[i]
	if e.Anchor != "" {
		if from = r.IDs[e.Anchor]; from == 0 {
			return 0, 0, false
		}
	}
	for j, o := range entries {
		if j == i || o.Section != e.Section || o.Chapter == 0 && o.Book == e.Book && o.Anchor == "" {
			continue
		}
		p := r.IDs[o.Anchor]
		switch {
		case o.Anchor == "" || p == 0:
			return 0, 0, false
		case p > from && (to == 0 || p < to):
			to = p
		}
	}
	return from, to, true
}

func verseAt(r rendered, entries []MapEntry, i, v int) (verseMark, bool) {
	from, to, ok := chapterBounds(r, entries, i)
	if !ok {
		return verseMark{}, false
	}
	return pickVerse(r.Marks, from, to, v)
}
