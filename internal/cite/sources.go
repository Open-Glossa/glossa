package cite

import (
	"context"
	"encoding/json"
	"errors"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/connect/csljson"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// Source kinds. A source's key is "<prefix>:<id>".
const (
	KindLibrary = "library"
	KindBible   = "bible"
	KindZotero  = "zotero"
	KindManual  = "manual"
)

// SourcePrefixes are the prefixes a plugin's sources may have: the ids of the plugins that offer sources. A citation is
// written [@prefix:key], and Glossa's writing format (markdown.go here, citeformat.ts in the editor) reads only the
// prefixes it knows, so that ordinary text such as [@note:3] stays text. Another reference manager's id is added here and
// in those two places.
var SourcePrefixes = []string{"zotero"}

// Source is a thing that can be cited, as the picker lists it.
type Source struct {
	Key    string `json:"key" desc:"Pass this as the key of a citation"`
	Kind   string `json:"kind" enum:"library,bible,zotero,manual"`
	Title  string `json:"title"`
	Detail string `json:"detail,omitempty" desc:"Authors and year, or what the version is"`
	Kept   bool   `json:"kept,omitempty" desc:"A source from a plugin (Zotero) whose copy is already kept in this library"`
}

// KindOf says what kind of source a key names.
func KindOf(key string) string {
	switch {
	case strings.HasPrefix(key, "lib:"):
		return KindLibrary
	case strings.HasPrefix(key, "bible:"):
		return KindBible
	case strings.HasPrefix(key, "zotero:"):
		return KindZotero
	case strings.HasPrefix(key, "manual:"):
		return KindManual
	}
	return ""
}

func idOf(key string) string { return key[strings.Index(key, ":")+1:] }

func prefixOf(key string) string { return key[:strings.Index(key, ":")] }

// Resolver finds sources and renders citations. The search and the library's and kept sources are the
// Rust core's (core/src/commands/cite); Go hands it what Go still holds, the installed Bibles, reached
// through the command registry, and what the plugins answer.
type Resolver struct {
	reg        *command.Registry
	userStyles string
}

// NewResolver makes a resolver over a registry; userStyles is the folder of downloaded styles.
func NewResolver(reg *command.Registry, userStyles string) *Resolver {
	return &Resolver{reg: reg, userStyles: userStyles}
}

func (r *Resolver) run(ctx context.Context, env *command.Env, id string, params, out any) error {
	raw, err := json.Marshal(params)
	if err != nil {
		return err
	}
	res, err := r.reg.Run(ctx, env, id, raw)
	if err != nil {
		return err
	}
	b, err := json.Marshal(res)
	if err != nil {
		return err
	}
	return json.Unmarshal(b, out)
}

// SearchResult is what a search finds.
type SearchResult struct {
	Sources []Source `json:"sources"`
	Notes   []string `json:"notes,omitempty" desc:"Plain words about a place that could not be searched, e.g. Zotero is not running"`
}

// Search looks for sources by words in their title or author, across the library, the installed
// Bibles, manual entries, and the kept and live sources of the plugins that offer them (Zotero).
func (r *Resolver) Search(ctx context.Context, env *command.Env, query string, limit int) SearchResult {
	if limit <= 0 || limit > 100 {
		limit = 30
	}
	query = strings.TrimSpace(query)
	res := SearchResult{Sources: []Source{}}
	plugins, notes := r.askPlugins(ctx, env, query, limit)
	params := map[string]any{"query": query, "limit": limit, "bibles": r.bibles(ctx, env), "plugins": plugins, "no_library": !hasLibrary(env)}
	found, err := core[[]Source](ctx, env, "cite.find", params)
	if err != nil {
		notes = append(notes, messageOf(err))
	}
	res.Sources = append(res.Sources, found...)
	res.Notes = notes
	return res
}

func hasLibrary(env *command.Env) bool { return env != nil && env.Store != nil }

// core reads from the Rust core, which is told when no library is open (no_library).
func core[T any](ctx context.Context, env *command.Env, name string, params any) (T, error) {
	if !hasLibrary(env) {
		return store.Pure[T](name, params)
	}
	return store.Read[T](ctx, env.Store, name, params)
}

type bibleModule struct {
	ID           string `json:"id"`
	Kind         string `json:"kind"`
	Name         string `json:"name"`
	Abbreviation string `json:"abbreviation"`
}

// bibles lists the installed modules; none when they cannot be listed.
func (r *Resolver) bibles(ctx context.Context, env *command.Env) []bibleModule {
	mods := []bibleModule{}
	if err := r.run(ctx, env, "bible.modules", map[string]any{}, &mods); err != nil || mods == nil {
		return []bibleModule{}
	}
	return mods
}

type liveEntry struct {
	Key  string       `json:"key"`
	Item csljson.Item `json:"item"`
}

type livePlugin struct {
	Prefix  string      `json:"prefix"`
	Entries []liveEntry `json:"entries"`
}

// askPlugins asks each plugin that is on for its sources. The note says, in plain words, what could not be reached.
func (r *Resolver) askPlugins(ctx context.Context, env *command.Env, query string, limit int) ([]livePlugin, []string) {
	out := []livePlugin{}
	var notes []string
	for _, p := range r.providers(ctx, env) {
		l := livePlugin{Prefix: p.ID(), Entries: []liveEntry{}}
		page, err := r.listItems(ctx, env, p, query, "", 0, limit)
		if err != nil {
			notes = append(notes, messageOf(failure(p, err)))
		}
		for _, e := range page.Entries {
			l.Entries = append(l.Entries, liveEntry{e.Key, e.Item})
		}
		out = append(out, l)
	}
	return out, notes
}

// Keep makes sure a cited source can be rendered later without the program it came from: a source from a plugin is kept
// in cite_items (a copy already kept is left as it is when the plugin cannot be reached). Other kinds need nothing.
func (r *Resolver) Keep(ctx context.Context, env *command.Env, key string) error {
	if KindOf(key) != KindZotero {
		return nil
	}
	prefix, id := prefixOf(key), idOf(key)
	if !sourceKeyRe.MatchString(id) {
		return command.Errorf("bad_params", "%q is not a source key", key)
	}
	var liveErr error
	if p := r.provider(ctx, env, prefix); p != nil {
		e, version, err := r.fetchItem(ctx, env, p, id)
		if err == nil {
			_, err = keepCopy(ctx, env, prefix, e, version)
			return err
		}
		if errors.Is(err, ErrNotFound) || ctx.Err() != nil {
			return failure(p, err)
		}
		liveErr = failure(p, err)
	}
	if hasKept(ctx, env, key) {
		return nil
	}
	if liveErr != nil {
		return liveErr
	}
	name := prefix
	if prefix == "zotero" {
		name = "Zotero"
	}
	return command.Errorf("off", "%s is turned off and this source has not been kept. Turn it on in Settings → Plugins first.", name)
}

// Item is a source for the engine: its CSL-JSON, or for a Bible the version's names.
type Item struct {
	Key   string
	CSL   map[string]any // nil for a Bible
	Bible *BibleVersion
	Gone  string // why the source could not be found, when it could not
}

// BibleVersion is an installed Bible, as cited.
type BibleVersion struct {
	Abbreviation, Name string
}

// Resolve finds each key's source. A source that cannot be found has Gone set, so a document with a
// removed book or an unreachable Zotero item still renders the rest.
func (r *Resolver) Resolve(ctx context.Context, env *command.Env, keys []string) map[string]Item {
	mods := []bibleModule{}
	for _, key := range keys {
		if KindOf(key) == KindBible {
			mods = r.bibles(ctx, env)
			break
		}
	}
	if len(keys) == 0 {
		return map[string]Item{}
	}
	got, err := core[map[string]struct {
		CSL   map[string]any
		Bible *BibleVersion
		Gone  string
		Ask   bool // not kept here: ask the plugin it came from
	}](ctx, env, "cite.resolve", map[string]any{"keys": keys, "bibles": mods, "no_library": !hasLibrary(env)})
	out := map[string]Item{}
	for _, key := range keys {
		if err != nil {
			out[key] = Item{Key: key, Gone: err.Error()}
		} else if g := got[key]; g.Ask {
			if _, done := out[key]; !done {
				out[key] = r.askItem(ctx, env, key)
			}
		} else {
			out[key] = Item{Key: key, CSL: g.CSL, Bible: g.Bible, Gone: g.Gone}
		}
	}
	return out
}

// askItem asks a plugin for a source that has no kept copy.
func (r *Resolver) askItem(ctx context.Context, env *command.Env, key string) Item {
	if p := r.provider(ctx, env, prefixOf(key)); p != nil {
		if e, _, err := r.fetchItem(ctx, env, p, idOf(key)); err == nil {
			return Item{Key: key, CSL: toMap(e.Item, key)}
		}
	}
	return Item{Key: key, Gone: "this source was not kept and the program it came from is not available"}
}

// Manual entries -----------------------------------------------------------------------------

// Manual is a source typed in by hand.
type Manual struct {
	ID        string   `json:"id,omitempty" desc:"Leave out to make a new entry; give a key (manual:...) to change one"`
	Type      string   `json:"type,omitempty" enum:"book,chapter,article-journal,webpage,thesis,report" desc:"What it is (default book)"`
	Title     string   `json:"title" required:"true" desc:"The title"`
	Authors   []string `json:"authors,omitempty" desc:"Each as \"Family, Given\" or \"Given Family\""`
	Editors   []string `json:"editors,omitempty" desc:"Each as \"Family, Given\" or \"Given Family\""`
	Year      int      `json:"year,omitempty" desc:"The year published"`
	Publisher string   `json:"publisher,omitempty" desc:"The publisher"`
	Place     string   `json:"place,omitempty" desc:"Where it was published"`
	Container string   `json:"container,omitempty" desc:"The journal or the book a chapter or article is in"`
	Volume    string   `json:"volume,omitempty" desc:"The volume"`
	Issue     string   `json:"issue,omitempty" desc:"The issue"`
	Pages     string   `json:"pages,omitempty" desc:"The page range"`
	Edition   string   `json:"edition,omitempty" desc:"The edition"`
	URL       string   `json:"url,omitempty" desc:"The web address"`
	DOI       string   `json:"doi,omitempty" desc:"The DOI"`
}

// SaveManual makes or changes a manual entry and returns its source.
func SaveManual(ctx context.Context, env *command.Env, m Manual) (Source, error) {
	if !hasLibrary(env) {
		return Source{}, command.Errorf("unavailable", "keeping a source needs an open library")
	}
	return store.Write[Source](ctx, env.Store, "cite.manual.save", m)
}

// ManualEntries lists the manual entries, by title.
func ManualEntries(ctx context.Context, env *command.Env) []Source {
	out := []Source{}
	if !hasLibrary(env) {
		return out
	}
	if got, err := store.Read[[]Source](ctx, env.Store, "cite.manual.list", struct{}{}); err == nil {
		out = append(out, got...)
	}
	return out
}

// Describe says what a source key names, for showing a citation being edited. A source that cannot be
// found has Gone set.
func (r *Resolver) Describe(ctx context.Context, env *command.Env, key string) (Source, string) {
	it, ok := r.Resolve(ctx, env, []string{key})[key]
	if !ok {
		return Source{Key: key, Kind: KindOf(key)}, "unknown source"
	}
	s := Source{Key: key, Kind: KindOf(key)}
	switch {
	case it.Gone != "":
		s.Title = "Missing source"
		return s, it.Gone
	case it.Bible != nil:
		s.Title, s.Detail = it.Bible.Name, it.Bible.Abbreviation+" · Bible version"
		if s.Title == "" {
			s.Title = it.Bible.Abbreviation
		}
	default:
		d, err := store.Pure[struct{ Title, Detail string }]("cite.describe", it.CSL)
		if err != nil {
			s.Title = "Missing source"
			return s, err.Error()
		}
		s.Title, s.Detail = d.Title, d.Detail
	}
	return s, ""
}

// toMap is an item as the engine takes it: a map with the source's key as its id.
func toMap(it csljson.Item, key string) map[string]any {
	raw, _ := json.Marshal(it)
	var m map[string]any
	_ = json.Unmarshal(raw, &m)
	m["id"] = key
	return m
}

// messageOf is the sentence in an error: a command error's message, else its text.
func messageOf(err error) string {
	var ce *command.Error
	if errors.As(err, &ce) {
		return ce.Message
	}
	return err.Error()
}
