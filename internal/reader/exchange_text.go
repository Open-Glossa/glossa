package reader

import "fmt"

// Saved places and EPUB CFIs need the words of a book as the reader numbers them.

// chapView is one section of a book.
type chapView struct {
	r rendered
}

// bookText reads a book's sections, each once.
type bookText struct {
	b     book
	e     *epub
	chaps map[int]*chapView
}

func openText(b book) (*bookText, error) {
	t := &bookText{b: b, chaps: map[int]*chapView{}}
	if b.file.Format == "epub" {
		e, err := openEPUB(b.file.Path, false)
		if err != nil {
			return nil, err
		}
		t.e = e
	}
	return t, nil
}

// sections is the number of chapters of an EPUB, or 1.
func (t *bookText) sections() int {
	if t.e != nil {
		return len(t.e.Spine)
	}
	return 1
}

// chapter gives a reflowable book's section. EPUB sections carry the element paths for CFIs.
func (t *bookText) chapter(n int) (*chapView, error) {
	if c, ok := t.chaps[n]; ok {
		return c, nil
	}
	if t.b.file.Format == "pdf" {
		return nil, fmt.Errorf("a PDF has pages, not chapters")
	}
	r, err := text(t.b.file.Path, t.b.file.Format, n, renderOptions{runs: t.e != nil, noData: true})
	if err != nil {
		return nil, err
	}
	c := chapView{r: r}
	t.chaps[n] = &c
	return &c, nil
}
