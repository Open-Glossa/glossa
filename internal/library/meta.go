package library

import (
	"archive/zip"
	"errors"
	"fmt"
	"io"
	"path/filepath"
	"regexp"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/store"
)

// Meta is what a book file says about itself. The Rust core reads it; PDF files are still read
// here.
type Meta struct {
	Title     string
	Subtitle  string
	Language  string
	Year      int
	Publisher string
	ISBN      string
	Series    string
	SeriesNo  string
	Rights    string
	People    []Person
	Subjects  []string
}

// Person is a name credited in a file's metadata.
type Person struct {
	Name     string
	SortName string
	Role     string // author, editor, translator
}

// formats maps file extensions to the format names stored in files.format.
var formats = map[string]string{
	".epub": "epub", ".pdf": "pdf", ".docx": "docx", ".html": "html", ".htm": "html",
	".xhtml": "html", ".md": "md", ".markdown": "md", ".txt": "txt",
}

func formatOf(name string) string { return formats[strings.ToLower(filepath.Ext(name))] }

type extracted struct {
	Meta  Meta   `json:"meta"`
	Error string `json:"error"`
}

// extractWith asks the core for a file's details. When read is given it is only tidied.
func extractWith(file, format string, read *Meta) (Meta, error) {
	out, err := store.Pure[extracted]("meta.extract", map[string]any{"path": file, "format": format, "meta": read})
	if err == nil && out.Error != "" {
		err = errors.New(out.Error)
	}
	return out.Meta, err
}

// extract reads metadata from a file. It always returns a title, falling back to the file name.
func extract(file, format string) (Meta, error) {
	if format != "pdf" {
		return extractWith(file, format, nil)
	}
	read, err := pdfMeta(file)
	m, coreErr := extractWith(file, format, &read)
	return m, errors.Join(err, coreErr)
}

// sortName is "John Calvin" as "Calvin, John". Names that already have a comma are kept.
func sortName(name string) string {
	out, err := store.Pure[string]("meta.sort_name", map[string]any{"name": name})
	if err != nil {
		return name
	}
	return out
}

var yearRe = regexp.MustCompile(`(?:^|\D)(\d{4})`)

func yearOf(date string) int {
	y := 0
	if m := yearRe.FindStringSubmatch(date); m != nil {
		fmt.Sscanf(m[1], "%d", &y)
	}
	return y
}

func splitList(s string) []string {
	return strings.FieldsFunc(s, func(r rune) bool { return r == ',' || r == ';' })
}

func zipEntry(zr *zip.Reader, name string) ([]byte, error) {
	for _, f := range zr.File {
		if f.Name == name {
			rc, err := f.Open()
			if err != nil {
				return nil, err
			}
			defer rc.Close()
			return io.ReadAll(io.LimitReader(rc, 4<<20))
		}
	}
	return nil, fmt.Errorf("%s not found", name)
}
