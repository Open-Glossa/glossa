package logosimport

import (
	"database/sql"
	"net/url"
	"path/filepath"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/corecmd"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// SermonFolder is the folder sermons go in when they belong to no series (core/src/logos/sermons.rs).
const SermonFolder = "Sermons from Logos"

// The steps of reading Logos data, as the core takes them, for the tests of each.

func step[T any](id string, params any) (got T, err error) {
	err = corecmd.Pure("core.logos."+id, params, &got)
	return got, err
}

type converted struct {
	Markdown string `json:"markdown"`
	Plain    string `json:"plain"`
}

func convert(src string) converted {
	got, err := step[converted]("text", map[string]string{"text": src})
	if err != nil {
		panic(err)
	}
	return got
}

func ToMarkdown(src string) string { return convert(src).Markdown }
func PlainText(src string) string  { return convert(src).Plain }

func ParseRef(ref string) (verse.Range, error) {
	return step[verse.Range]("ref", map[string]string{"text": ref})
}

func mapStyle(style, colour string) (string, bool) {
	got, err := step[struct {
		Style string
		Exact bool
	}]("style", map[string]string{"style": style, "colour": colour})
	if err != nil {
		panic(err)
	}
	return got.Style, got.Exact
}

func classifyRights(rights, published string) (bool, string) {
	got, err := step[struct {
		PublicDomain bool `json:"public_domain"`
		Basis        string
	}]("rights", map[string]string{"rights": rights, "published": published})
	if err != nil {
		panic(err)
	}
	return got.PublicDomain, got.Basis
}

func bookLink(id string) string {
	got, err := step[string]("link", map[string]string{"text": id})
	if err != nil {
		panic(err)
	}
	return got
}

// Where the data files are, relative to the user's folder (core/src/logos/source.rs).
const (
	fileNotes     = "NotesToolManager/notestool.db"
	fileClippings = "Documents/Clippings/Clippings.db"
	filePassages  = "Documents/PassageList/PassageList.db"
	fileWords     = "Documents/WordList/wordlist.db"
	filePrayers   = "Documents/PrayerList/PrayerList.db"
	filePlans     = "Documents/ReadingPlan/ReadingPlan.db"
	fileSermons   = "Documents/Sermon/Sermon.db"
	fileCatalog   = "LibraryCatalog/catalog.db"
)

// readOnlyURI is the SQLite URI that opens path for reading only: file:///C:/a/b.db on Windows,
// file:///Users/a/b.db elsewhere, with spaces and the like escaped ("Application Support").
// "file:/var/…" is read as having an authority "var" on macOS and Linux, so the three slashes
// matter.
func readOnlyURI(path string) string {
	return fileURI(path) + "?_pragma=query_only(1)&_pragma=busy_timeout(3000)"
}

// fileURI is the plain file:/// URI for path, for SQLite (tests open their fixtures with it).
func fileURI(path string) string {
	p := filepath.ToSlash(path)
	if !strings.HasPrefix(p, "/") {
		p = "/" + p
	}
	return (&url.URL{Scheme: "file", Path: p}).String()
}

// open opens a copied file for reading only. The copy is never written to.
func (s *Snapshot) open(name string) (*sql.DB, error) {
	path, ok := s.have[name]
	if !ok {
		return nil, ErrNotFound
	}
	db, err := sql.Open("sqlite", readOnlyURI(path))
	if err != nil {
		return nil, err
	}
	db.SetMaxOpenConns(1)
	if err := db.Ping(); err != nil {
		db.Close()
		return nil, err
	}
	return db, nil
}
