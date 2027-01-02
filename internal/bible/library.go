package bible

import (
	"context"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
	"sync"

	"github.com/Perlsowisdom/glossa/internal/licence"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// ErrNoModule is returned for a module that is not installed.
var ErrNoModule = errors.New("bible: no such module")

// Library is a folder of module files. Modules open on first use and stay open until removed.
type Library struct {
	installing sync.Mutex // held while a module is read in and written
	dir        string
	mu         sync.Mutex
	open       map[string]*Module
}

func NewLibrary(dir string) *Library { return &Library{dir: dir, open: map[string]*Module{}} }

var validID = regexp.MustCompile(`^[a-z0-9][a-z0-9_-]{0,63}$`)

func (l *Library) path(id string) string { return filepath.Join(l.dir, id+".db") }

// Get returns an open module.
func (l *Library) Get(id string) (*Module, error) {
	if !validID.MatchString(id) {
		return nil, fmt.Errorf("%w %q", ErrNoModule, id)
	}
	l.mu.Lock()
	defer l.mu.Unlock()
	if m, ok := l.open[id]; ok {
		return m, nil
	}
	if _, err := os.Stat(l.path(id)); err != nil {
		return nil, fmt.Errorf("%w %q", ErrNoModule, id)
	}
	m, err := openModule(l.path(id))
	if err != nil {
		return nil, err
	}
	l.open[id] = m
	return m, nil
}

// List describes every installed module, sorted by ID. Files that cannot be read are skipped.
func (l *Library) List() ([]Meta, error) {
	entries, err := os.ReadDir(l.dir)
	if errors.Is(err, fs.ErrNotExist) {
		return []Meta{}, nil
	}
	if err != nil {
		return nil, err
	}
	out := []Meta{}
	for _, e := range entries {
		id, ok := strings.CutSuffix(e.Name(), ".db")
		if !ok || e.IsDir() {
			continue
		}
		if m, err := l.Get(id); err == nil {
			out = append(out, m.Meta)
		}
	}
	sort.Slice(out, func(i, j int) bool { return out[i].ID < out[j].ID })
	return out, nil
}

// closed closes a module and keeps it closed while f changes its file.
func (l *Library) closed(id string, f func() error) error {
	l.mu.Lock()
	defer l.mu.Unlock()
	if m, ok := l.open[id]; ok {
		m.Close()
		delete(l.open, id)
	}
	return f()
}

// Close closes every open module.
func (l *Library) Close() {
	l.mu.Lock()
	defer l.mu.Unlock()
	for id, m := range l.open {
		m.Close()
		delete(l.open, id)
	}
	release(l.dir)
}

// InstallOptions describe a module to create. The licence is the one the user stated.
type InstallOptions struct {
	Kind          string // bible (default), commentary, crossref, dictionary or lexicon
	Path          string // a file, or a folder of files
	Format        string // osis, usfm or usx; empty to detect from each file
	ID            string
	Name          string
	Abbreviation  string
	Language      string
	Versification string
	Source        string
	Version       string
	Licence       licence.Licence
	MappingFile   string    // optional full versification table
	Mappings      []Mapping // versification rows supplied by the importer, such as a SWORD numbering's
	Replace       bool
}

// Install imports source files, a folder of them or a .zip archive of them into a new module and
// returns its description and any warnings.
func (l *Library) Install(ctx context.Context, o InstallOptions) (Meta, []string, error) {
	if strings.EqualFold(filepath.Ext(o.Path), ".zip") {
		dir, err := unzipTemp(o.Path)
		if err != nil {
			return Meta{}, nil, fmt.Errorf("bible: %s: %w", filepath.Base(o.Path), err)
		}
		defer os.RemoveAll(dir)
		o.Path = contentDir(dir)
	}
	files, err := sourceFiles(o.Path)
	if err != nil {
		return Meta{}, nil, err
	}
	return l.finishCore(ctx, o, map[string]any{"op": "import", "files": files, "format": o.Format}, nil)
}

func (l *Library) place(ctx context.Context, m Meta, verses []Verse, maps []Mapping, replace bool) error {
	if err := os.MkdirAll(l.dir, 0o755); err != nil {
		return err
	}
	l.mu.Lock()
	defer l.mu.Unlock()
	if _, err := os.Stat(l.path(m.ID)); err == nil && !replace {
		return fmt.Errorf("bible: module %q is already installed", m.ID)
	}
	if old, ok := l.open[m.ID]; ok {
		old.Close()
		delete(l.open, m.ID)
	}
	if err := release(l.path(m.ID)); err != nil {
		return err
	}
	return write(ctx, l.path(m.ID), m, verses, maps)
}

func (o InstallOptions) meta(d *Doc) (Meta, error) {
	m := Meta{Kind: firstNonEmpty(o.Kind, KindBible), Name: o.Name, Abbreviation: o.Abbreviation, Language: o.Language,
		Versification: strings.ToLower(o.Versification), Licence: o.Licence, Source: o.Source,
		Version: o.Version, VerseCount: len(d.Verses), CreatedAt: now()}
	if m.Name == "" {
		m.Name = d.Name
	}
	if m.Name == "" {
		return m, errors.New("bible: the source has no title; give the module a name")
	}
	if m.Language == "" {
		m.Language = d.Language
	}
	if m.Language == "" {
		m.Language = "und"
	}
	if !validLang.MatchString(m.Language) {
		return m, fmt.Errorf("bible: %q is not a BCP 47 language tag", m.Language)
	}
	if m.Versification == "" {
		m.Versification = string(verse.English)
	}
	m.ID = o.ID
	if m.ID == "" {
		m.ID = slug(firstNonEmpty(m.Abbreviation, m.Name))
	}
	if !validID.MatchString(m.ID) {
		return m, fmt.Errorf("bible: module ID %q must be lowercase letters, digits, - or _", m.ID)
	}
	if m.Abbreviation == "" {
		m.Abbreviation = strings.ToUpper(m.ID)
	}
	m.Books = booksOf(d.Verses)
	return m, nil
}

var validLang = regexp.MustCompile(`^[A-Za-z]{2,8}(-[A-Za-z0-9]{1,8})*$`)

func firstNonEmpty(s ...string) string {
	for _, v := range s {
		if v != "" {
			return v
		}
	}
	return ""
}

func slug(s string) string {
	var out strings.Builder
	for _, r := range strings.ToLower(s) {
		switch {
		case r >= 'a' && r <= 'z' || r >= '0' && r <= '9':
			out.WriteRune(r)
		case r == ' ' || r == '-' || r == '_':
			if out.Len() > 0 {
				out.WriteByte('-')
			}
		}
	}
	return strings.Trim(out.String(), "-")
}

func booksOf(verses []Verse) []string {
	var out []string
	last := 0
	for _, v := range verses {
		if n := v.ID.Book(); n != last {
			b, _ := verse.BookByNumber(n)
			out = append(out, b.OSIS)
			last = n
		}
	}
	return out
}

// sourceFiles is a file, or every source file in a folder.
func sourceFiles(path string) ([]string, error) {
	info, err := os.Stat(path)
	if err != nil {
		return nil, err
	}
	files := []string{path}
	if info.IsDir() {
		files = nil
		entries, err := os.ReadDir(path)
		if err != nil {
			return nil, err
		}
		for _, e := range entries {
			if !e.IsDir() && detect(e.Name(), nil) != "" {
				files = append(files, filepath.Join(path, e.Name()))
			}
		}
		if len(files) == 0 {
			return nil, fmt.Errorf("bible: no OSIS, USFM or USX files in %s", path)
		}
	}
	return files, nil
}

// detect guesses a file's format from its extension and, for XML, its root element, as coreDoc does.
func detect(name string, data []byte) string {
	switch strings.ToLower(filepath.Ext(name)) {
	case ".usfm", ".sfm", ".ptx":
		return "usfm"
	case ".usx":
		return "usx"
	case ".osis":
		return "osis"
	case ".xml":
		if data == nil {
			return "xml"
		}
		head := string(data[:min(len(data), 2048)])
		if strings.Contains(head, "<usx") {
			return "usx"
		}
		return "osis"
	}
	return ""
}

// Release closes an open module without deleting its file, so the file can be replaced.
func (l *Library) Release(id string) {
	l.mu.Lock()
	defer l.mu.Unlock()
	if m, ok := l.open[id]; ok {
		m.Close()
		delete(l.open, id)
	}
	release(l.path(id))
}
