package reader

// An EPUB CFI names a place by steps down the document's own elements (see internal/annotations).
// The Rust core gives each piece of text its path next to the paragraph position the reader uses
// (core/src/reader/cfipath.rs).

// textRun is one run of text: where it is in the paragraph numbering, and where it is in the element tree.
type textRun struct {
	Para  int   `json:"para"` // the paragraph, and UTF-16 units into it where the run starts
	Off   int   `json:"off"`
	Len   int   `json:"len"`   // UTF-16 units
	Path  []int `json:"path"`  // the steps down from the chapter's root element's children, the last one the text's own (odd)
	Chunk int   `json:"chunk"` // UTF-16 units into that text where the run starts (CFI counts text between elements as one)
	Raw   int   `json:"raw"`   // UTF-16 units into the chapter's body text (every text node under <body> joined) where the run starts
}

func samePath(a, b []int) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

// cfiAt gives the place in the element tree of a paragraph position. For the end of a range (end true) a position
// at the very end of a run belongs to that run.
func cfiAt(runs []textRun, para, off int, end bool) (path []int, offset int, ok bool) {
	for _, r := range runs {
		if r.Para != para {
			continue
		}
		in := off >= r.Off && off < r.Off+r.Len
		if end {
			in = off > r.Off && off <= r.Off+r.Len
		}
		if in {
			return r.Path, r.Chunk + off - r.Off, true
		}
	}
	return nil, 0, false
}

// positionOf is the inverse: the paragraph position of a place in the element tree.
func positionOf(runs []textRun, path []int, offset int, end bool) (para, off int, ok bool) {
	for _, r := range runs {
		if !samePath(r.Path, path) {
			continue
		}
		in := offset >= r.Chunk && offset < r.Chunk+r.Len
		if end {
			in = offset > r.Chunk && offset <= r.Chunk+r.Len
		}
		if in {
			return r.Para, r.Off + offset - r.Chunk, true
		}
	}
	return 0, 0, false
}

// rawAt gives the place of a paragraph position in the chapter's body text, in UTF-16 units. For the end of a range (end
// true) a position at the very end of a run belongs to that run.
func rawAt(runs []textRun, para, off int, end bool) (int, bool) {
	for _, r := range runs {
		if r.Para != para || r.Raw < 0 {
			continue
		}
		in := off >= r.Off && off < r.Off+r.Len
		if end {
			in = off > r.Off && off <= r.Off+r.Len
		}
		if in {
			return r.Raw + off - r.Off, true
		}
	}
	return 0, false
}

// paraOfRaw is the inverse: the paragraph position of a place in the chapter's body text.
func paraOfRaw(runs []textRun, raw int, end bool) (para, off int, ok bool) {
	for _, r := range runs {
		if r.Raw < 0 {
			continue
		}
		in := raw >= r.Raw && raw < r.Raw+r.Len
		if end {
			in = raw > r.Raw && raw <= r.Raw+r.Len
		}
		if in {
			return r.Para, r.Off + raw - r.Raw, true
		}
	}
	return 0, 0, false
}
