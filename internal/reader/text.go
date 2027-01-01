package reader

// The files of books are read by the Rust core (core/src/reader): this is what it answers.

import (
	"fmt"

	"github.com/Perlsowisdom/glossa/internal/store"
)

// TOCEntry is one line of a table of contents.
type TOCEntry struct {
	Title   string `json:"title"`
	Section int    `json:"section" desc:"Section (EPUB chapter) the entry opens"`
	Anchor  string `json:"anchor,omitempty" desc:"Element ID within the section's HTML to scroll to"`
	Level   int    `json:"level" desc:"1 for top-level entries"`
}

// epub is what an EPUB's package says: its chapters in reading order.
type epub struct {
	Spine    []spineItem `json:"spine"`
	CFIs     []string    `json:"cfis"`
	TOC      []TOCEntry  `json:"toc"`
	Narrated bool        `json:"narrated"`
}

type spineItem struct {
	Href string `json:"href"`
	Path string `json:"path"`
	HTML bool   `json:"html"`
}

// openEPUB reads an EPUB's outline, with its table of contents when asked.
func openEPUB(file string, toc bool) (*epub, error) {
	e, err := store.Pure[epub]("reader.outline", map[string]any{"path": file, "toc": toc})
	if err != nil {
		return nil, err
	}
	return &e, nil
}

// cfi is the canonical fragment identifier of a spine item, as search locators give it.
func (e *epub) cfi(section int) string { return e.CFIs[section-1] }

// rendered is a sanitised section.
type rendered struct {
	HTML    string         `json:"html"`
	Paras   int            `json:"paras"`
	Heading string         `json:"heading"`
	Marks   []verseMark    `json:"marks"`
	IDs     map[string]int `json:"ids"`
	Runs    []textRun      `json:"runs"`     // only when asked for
	Texts   []string       `json:"texts"`    // the text of each numbered paragraph
	Href    string         `json:"href"`     // EPUB: the chapter's path as the package lists it
	CFI     string         `json:"cfi"`      // EPUB: the chapter's own CFI
	Count   int            `json:"sections"` // sections in the book
	NoText  bool           `json:"no_text"`  // an EPUB spine entry that is not a text
}

// renderOptions asks for the places of text in the element tree, or leaves out the bytes of images.
type renderOptions struct{ runs, noData bool }

// render sanitises one section of a reflowable book.
func render(file, format string, section int, o renderOptions) (rendered, error) {
	return store.Pure[rendered]("reader.section", map[string]any{"path": file, "format": format, "section": section,
		"runs": o.runs, "no_data": o.noData})
}

// text is render for a section that must have text.
func text(file, format string, section int, o renderOptions) (rendered, error) {
	r, err := render(file, format, section, o)
	if err == nil && r.NoText {
		err = fmt.Errorf("section %d has no text", section)
	}
	return r, err
}
