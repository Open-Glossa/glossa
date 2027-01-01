// Package bible reads and writes Bible modules: one read-only SQLite file per Bible,
// modules/<id>.db, described in docs/modules.md. Modules are made by importing OSIS, USFM or USX.
package bible

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/licence"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// FormatVersion is the module schema version, stored in PRAGMA user_version.
const FormatVersion = 1

const schema = `
CREATE TABLE module (
    id            TEXT NOT NULL,
    kind          TEXT NOT NULL,
    name          TEXT NOT NULL,
    abbreviation  TEXT NOT NULL,
    language      TEXT NOT NULL,
    versification TEXT NOT NULL,
    licence       TEXT NOT NULL,
    source        TEXT NOT NULL,
    version       TEXT NOT NULL,
    books         TEXT NOT NULL,
    verse_count   INTEGER NOT NULL,
    created_at    INTEGER NOT NULL
);
CREATE TABLE verses (
    id     INTEGER PRIMARY KEY,
    end_id INTEGER NOT NULL,
    text   TEXT NOT NULL,
    markup TEXT NOT NULL
);
CREATE INDEX verses_end ON verses(end_id);
CREATE TABLE strongs (
    number   TEXT NOT NULL,
    verse_id INTEGER NOT NULL,
    PRIMARY KEY (number, verse_id)
) WITHOUT ROWID;
CREATE TABLE versification_map (
    system    TEXT NOT NULL,
    module_id INTEGER NOT NULL,
    system_id INTEGER NOT NULL,
    PRIMARY KEY (system, module_id)
) WITHOUT ROWID;
CREATE INDEX versification_map_system ON versification_map(system, system_id);
CREATE TABLE entries (
    key        TEXT NOT NULL,
    fold       TEXT NOT NULL,
    strong     TEXT NOT NULL,
    lemma      TEXT NOT NULL,
    lemma_fold TEXT NOT NULL,
    translit   TEXT NOT NULL,
    morph      TEXT NOT NULL,
    gloss      TEXT NOT NULL,
    text       TEXT NOT NULL,
    markup     TEXT NOT NULL
);
CREATE INDEX entries_fold ON entries(fold);
CREATE INDEX entries_strong ON entries(strong);
CREATE INDEX entries_lemma ON entries(lemma_fold);
CREATE VIRTUAL TABLE verses_fts USING fts5(text, content='verses', content_rowid='id',
    tokenize='unicode61 remove_diacritics 2');
`

// Meta describes a module.
type Meta struct {
	ID            string          `json:"id"`
	Kind          string          `json:"kind" desc:"bible, commentary, crossref, dictionary or lexicon"`
	Name          string          `json:"name"`
	Abbreviation  string          `json:"abbreviation"`
	Language      string          `json:"language" desc:"BCP 47 language tag"`
	Versification string          `json:"versification" desc:"Verse numbering, e.g. english or hebrew"`
	Licence       licence.Licence `json:"licence"`
	// LicenceKind is worked out when a module is opened, never stored: the licence as one of four kinds.
	LicenceKind licence.KindInfo `json:"licence_kind" desc:"The licence as one of four kinds (free, open, read, personal), with its sentence and tags"`
	Source      string           `json:"source,omitempty" desc:"Where the text came from"`
	Version     string           `json:"version,omitempty"`
	Books       []string         `json:"books" desc:"OSIS IDs of the books present"`
	VerseCount  int              `json:"verse_count" desc:"Verses, or for a dictionary or lexicon its entries"`
	CreatedAt   int64            `json:"created_at"`
	// Interlinear is worked out when a module is opened, never stored: "ready" for a STEPBible TAHOT or TAGNT
	// module with transliteration and lemma on its words, "old" for one installed before that (reinstall it to
	// get them), and empty for any other module.
	Interlinear string `json:"interlinear,omitempty" desc:"ready, or old for a STEPBible text installed before interlinear lines; empty otherwise"`
	// Editions says whether a STEPBible Greek text records which words the SBL edition has: "ready" for one installed
	// as step-3, "old" for one installed before (reinstall it to choose the SBL reading), empty for any other module.
	Editions string `json:"editions,omitempty" desc:"ready for a STEPBible Greek text that has the SBL edition reading, old for one installed before it; empty otherwise"`
	// Tagged is worked out when a module is opened, never stored: true for a Bible (other than the original-language texts: STEPBible's and MACULA's) whose words carry Strong's numbers, which can be shown as a reverse interlinear (bible.reverse).
	Tagged bool `json:"tagged,omitempty" desc:"true for a Bible whose words carry Strong's numbers (not the STEPBible Hebrew and Greek texts themselves)"`
}

// editionsState says whether a module can show the SBL edition reading (see StepVersion).
func editionsState(m Meta) string {
	if m.Kind != KindBible || !strings.Contains(strings.ToLower(m.Source), "stepbible") || !strings.HasSuffix(m.Source, "#TAGNT") {
		return ""
	}
	if m.Version == StepVersion {
		return "ready"
	}
	return "old"
}

// interlinearState says whether a module can show interlinear lines (see StepVersion).
func interlinearState(m Meta) string {
	switch {
	case m.Kind != KindBible:
		return ""
	case m.Version == StepVersion || m.Version == stepVersionLines || m.Version == MaculaVersion:
		return "ready"
	case strings.Contains(strings.ToLower(m.Source), "stepbible"):
		return "old"
	}
	return ""
}

// Mapping is one row of a full versification table: this module's verse is the system's verse.
type Mapping struct {
	System   verse.System
	Module   verse.ID
	SystemID verse.ID
}

// write creates a module file at path from imported verses. It writes to a temporary file first.
func write(ctx context.Context, path string, m Meta, verses []Verse, maps []Mapping, heads ...Headword) error {
	tmp := path + ".tmp"
	os.Remove(tmp)
	db, err := sql.Open("sqlite", tmp)
	if err != nil {
		return err
	}
	db.SetMaxOpenConns(1)
	err = fill(ctx, db, m, verses, maps, heads)
	if cerr := db.Close(); err == nil {
		err = cerr
	}
	if err != nil {
		os.Remove(tmp)
		return err
	}
	return os.Rename(tmp, path)
}

func fill(ctx context.Context, db *sql.DB, m Meta, verses []Verse, maps []Mapping, heads []Headword) error {
	if _, err := db.ExecContext(ctx, schema); err != nil {
		return err
	}
	tx, err := db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	if err := insertMeta(ctx, tx, m); err != nil {
		return err
	}
	if err := insertVerses(ctx, tx, verses); err != nil {
		return err
	}
	if err := insertMaps(ctx, tx, maps); err != nil {
		return err
	}
	if err := insertHeadwords(ctx, tx, heads); err != nil {
		return err
	}
	stmts := []string{
		`INSERT INTO verses_fts(rowid, text) SELECT id, text FROM verses`,
		`INSERT INTO verses_fts(verses_fts) VALUES('optimize')`,
		fmt.Sprintf(`PRAGMA user_version = %d`, FormatVersion),
	}
	for _, q := range stmts {
		if _, err := tx.ExecContext(ctx, q); err != nil {
			return err
		}
	}
	return tx.Commit()
}

func insertMeta(ctx context.Context, tx *sql.Tx, m Meta) error {
	lic, err := json.Marshal(m.Licence)
	if err != nil {
		return err
	}
	_, err = tx.ExecContext(ctx, `INSERT INTO module VALUES (?,?,?,?,?,?,?,?,?,?,?,?)`, m.ID, m.Kind, m.Name,
		m.Abbreviation, m.Language, m.Versification, string(lic), m.Source, m.Version,
		strings.Join(m.Books, " "), m.VerseCount, m.CreatedAt)
	return err
}

func insertVerses(ctx context.Context, tx *sql.Tx, verses []Verse) error {
	vs, err := tx.PrepareContext(ctx, `INSERT INTO verses VALUES (?,?,?,?)`)
	if err != nil {
		return err
	}
	defer vs.Close()
	ss, err := tx.PrepareContext(ctx, `INSERT OR IGNORE INTO strongs VALUES (?,?)`)
	if err != nil {
		return err
	}
	defer ss.Close()
	for _, v := range verses {
		if _, err := vs.ExecContext(ctx, int64(v.ID), int64(v.End), v.Text, v.Markup); err != nil {
			return err
		}
		for _, n := range v.Strongs {
			if _, err := ss.ExecContext(ctx, n, int64(v.ID)); err != nil {
				return err
			}
		}
	}
	return nil
}

func insertMaps(ctx context.Context, tx *sql.Tx, maps []Mapping) error {
	for _, m := range maps {
		_, err := tx.ExecContext(ctx, `INSERT OR REPLACE INTO versification_map VALUES (?,?,?)`,
			string(m.System), int64(m.Module), int64(m.SystemID))
		if err != nil {
			return err
		}
	}
	return nil
}

// Module is an open module file. The Rust core reads and searches it (core/src/bible/module.rs);
// db is for the dictionary, grammar and word-study queries still written in Go.
type Module struct {
	Meta
	db      *sql.DB
	handle  uint64
	systems map[verse.System]bool // systems with rows in versification_map

	charsOnce sync.Once
	chars     int
	charsErr  error
}

func openModule(path string) (*Module, error) {
	dsn := "file:" + filepath.ToSlash(path) + "?mode=ro&_pragma=query_only(1)"
	db, err := sql.Open("sqlite", dsn)
	if err != nil {
		return nil, err
	}
	m := &Module{db: db, systems: map[verse.System]bool{}}
	if err := m.load(path); err != nil {
		m.Close()
		return nil, fmt.Errorf("bible: %s: %w", filepath.Base(path), err)
	}
	return m, nil
}

func (m *Module) load(path string) error {
	var r struct {
		Meta
		Handle  uint64         `json:"handle"`
		Licence string         `json:"licence"`
		Books   string         `json:"books"`
		Systems []verse.System `json:"systems"`
		Strongs bool           `json:"strongs"`
	}
	if err := biblecore.Call(map[string]any{"op": "module_open", "path": path}, &r); err != nil {
		return err
	}
	m.Meta, m.handle = r.Meta, r.Handle
	m.Books = strings.Fields(r.Books)
	m.Interlinear = interlinearState(m.Meta)
	m.Editions = editionsState(m.Meta)
	if _, original := OriginalTestament(m.Meta); m.Kind == KindBible && !original {
		m.Tagged = r.Strongs
	}
	if err := json.Unmarshal([]byte(r.Licence), &m.Licence); err != nil {
		return err
	}
	m.LicenceKind = m.Licence.WorkInfo()
	for _, s := range r.Systems {
		m.systems[s] = true
	}
	return nil
}

// Close closes the module's connections, so that its file can be replaced or deleted.
func (m *Module) Close() error {
	var err error
	if m.handle != 0 {
		err = biblecore.Call(map[string]any{"op": "module_close", "handle": m.handle}, new(any))
		m.handle = 0
	}
	return errors.Join(err, m.db.Close())
}

// query runs one read of the module in the core.
func (m *Module) query(ctx context.Context, request map[string]any, out any) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	request["handle"] = m.handle
	return biblecore.Call(request, out)
}

// Read returns the verses overlapping r, in this module's numbering.
func (m *Module) Read(ctx context.Context, r verse.Range) ([]Verse, error) {
	out := []Verse{}
	if err := m.query(ctx, map[string]any{"op": "module_read", "start": r.Start, "end": r.End}, &out); err != nil {
		return nil, err
	}
	return out, nil
}

// convert maps verses into (fromOther) or out of this module's numbering: by the module's own
// table where it has one, else by the built-in one. A verse that cannot be converted is unchanged.
func (m *Module) convert(ctx context.Context, other verse.System, fromOther bool, ids ...verse.ID) []verse.ID {
	if m.systems[other] {
		var out []verse.ID
		err := m.query(ctx, map[string]any{"op": "module_map", "ids": ids, "other": other,
			"versification": m.Versification, "from_other": fromOther}, &out)
		if err == nil && len(out) == len(ids) {
			return out
		}
	}
	from, to := verse.System(m.Versification), other
	if fromOther {
		from, to = to, from
	}
	out := make([]verse.ID, len(ids))
	for i, id := range ids {
		if c, err := verse.Convert(id, from, to); err == nil {
			out[i] = c
		} else {
			out[i] = id
		}
	}
	return out
}

// ToModule converts a verse from another numbering into this module's numbering.
func (m *Module) ToModule(ctx context.Context, id verse.ID, from verse.System) verse.ID {
	return m.convert(ctx, from, true, id)[0]
}

// FromModule converts one of this module's verses into another numbering.
func (m *Module) FromModule(ctx context.Context, id verse.ID, to verse.System) verse.ID {
	return m.convert(ctx, to, false, id)[0]
}

// ToModuleRange converts both ends of a range.
func (m *Module) ToModuleRange(ctx context.Context, r verse.Range, from verse.System) verse.Range {
	ids := m.convert(ctx, from, true, r.Start, r.End)
	return verse.Range{Start: ids[0], End: ids[1]}
}

// Hit is one search result.
type Hit struct {
	Module  string   `json:"module"`
	ID      verse.ID `json:"id"`
	End     verse.ID `json:"end,omitempty"`
	Ref     string   `json:"ref"`
	Text    string   `json:"text"`
	Snippet string   `json:"snippet,omitempty" desc:"Text with matches wrapped in <mark></mark>"`
	Score   float64  `json:"score" desc:"Higher is better; scores from different modules are roughly comparable"`
	Maybe   bool     `json:"maybe,omitempty" desc:"With speaker: translations differ on whether these are that person's words"`
}

// Match is the forgiving FTS5 query for words typed in mode (package fuzzy).
func (m *Module) Match(ctx context.Context, q, mode string) (string, error) {
	var out string
	err := m.query(ctx, map[string]any{"op": "module_match", "q": q, "mode": mode}, &out)
	return out, err
}

// Search runs an FTS5 query within r, best matches first.
func (m *Module) Search(ctx context.Context, match string, r verse.Range, limit int) ([]Hit, error) {
	return m.hits(ctx, map[string]any{"op": "module_search", "query": match, "start": r.Start, "end": r.End, "limit": limit})
}

// SearchStrong finds verses tagged with a Strong's number within r.
func (m *Module) SearchStrong(ctx context.Context, number string, r verse.Range, limit int) ([]Hit, error) {
	return m.hits(ctx, map[string]any{"op": "module_search_strong", "number": number, "start": r.Start, "end": r.End, "limit": limit})
}

func (m *Module) hits(ctx context.Context, request map[string]any) ([]Hit, error) {
	out := []Hit{}
	if err := m.query(ctx, request, &out); err != nil {
		return nil, err
	}
	for i := range out {
		out[i].Module = m.ID
	}
	return out, nil
}

func refString(id, end verse.ID) string {
	if end == 0 || end == id {
		return id.String()
	}
	return verse.Range{Start: id, End: end}.String()
}

func now() int64 { return time.Now().UnixMilli() }

// TextChars is the length of the module's text in characters, for licence limits measured against
// the whole work. It is counted once per open module.
func (m *Module) TextChars(ctx context.Context) (int, error) {
	m.charsOnce.Do(func() {
		m.charsErr = m.query(ctx, map[string]any{"op": "module_text_chars"}, &m.chars)
	})
	return m.chars, m.charsErr
}
