// Package bible reads and writes Bible modules: one read-only SQLite file per Bible,
// modules/<id>.db, described in docs/modules.md. Modules are made by importing OSIS, USFM or USX.
package bible

import (
	"bytes"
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
	System   verse.System `json:"system"`
	Module   verse.ID     `json:"module"`
	SystemID verse.ID     `json:"system_id"`
}

// write creates a module file at path from imported verses and headwords. The Rust core fills a
// temporary file first (core/src/bible/write.rs).
func write(ctx context.Context, path string, m Meta, verses []Verse, maps []Mapping, heads ...Headword) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	lic, err := json.Marshal(m.Licence)
	if err != nil {
		return err
	}
	tmp := path + ".tmp"
	os.Remove(tmp)
	err = writeParts(tmp, map[string]any{
		"id": m.ID, "kind": m.Kind, "name": m.Name, "abbreviation": m.Abbreviation, "language": m.Language,
		"versification": m.Versification, "licence": string(lic), "source": m.Source, "version": m.Version,
		"books": strings.Join(m.Books, " "), "verse_count": m.VerseCount, "created_at": m.CreatedAt,
	}, verses, maps, heads)
	if err == nil {
		err = ctx.Err()
	}
	if err != nil {
		os.Remove(tmp)
		return err
	}
	return os.Rename(tmp, path)
}

// partRows is how many verses or headwords go to the core at a time: a whole Bible at once is more memory than a phone
// has to spare.
const partRows = 500

// writeParts sends a module to the core, which writes the file, a part at a time.
func writeParts(path string, meta map[string]any, verses []Verse, maps []Mapping, heads []Headword) error {
	type row struct {
		Verse
		Strongs []string `json:"strongs"`
	}
	var data bytes.Buffer
	enc := json.NewEncoder(&data)
	enc.SetEscapeHTML(false) // markup would grow several times over
	part := map[string]any{"meta": meta, "maps": maps}
	rows := make([]row, 0, partRows)
	for {
		rows = rows[:0]
		n := min(len(verses), partRows)
		for _, v := range verses[:n] {
			rows = append(rows, row{v, v.Strongs})
		}
		h := min(len(heads), partRows)
		part["verses"], part["headwords"] = rows, heads[:h]
		verses, heads = verses[n:], heads[h:]
		last := len(verses) == 0 && len(heads) == 0
		part["last"] = last
		data.Reset()
		if err := enc.Encode(part); err != nil {
			return err
		}
		if err := biblecore.CallData(map[string]any{"op": "module_write", "path": path}, data.Bytes(), new(any)); err != nil {
			return err
		}
		if last {
			return nil
		}
		part = map[string]any{}
	}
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
