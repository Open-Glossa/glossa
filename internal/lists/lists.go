// Package lists holds the user's saved lists: verse lists, word lists (Strong's numbers and lemmas
// from the word panel) and excerpt lists (selected book text). Excerpts are copies, so they pass
// through book.copy and keep its licence limits and attribution. The lists are kept by the Rust
// core (core/src/commands/lists.rs); this package describes the commands to the app.
package lists

import (
	"context"
	"encoding/json"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/command/core"
	"github.com/Perlsowisdom/glossa/internal/passage"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// Register adds the list commands to r. Adding an excerpt calls book.copy through r, so the
// reader's commands must be registered too.
func Register(r *command.Registry) { register(r, &service{reg: r}) }

func register(r *command.Registry, s *service) {
	r.Add(
		command.Define("list.create", "Make a new empty list of verses, words or excerpts.", true, s.create),
		command.Define("list.rename", "Rename a list.", true, s.rename),
		command.Define("list.delete", "Delete a list. It waits in the bin (bin.list) until restored or deleted for good.", true, s.delete),
		command.Define("list.list", "List the saved lists with how many entries each has, most recently changed first.", false, s.list),
		command.Define("list.add", "Add to a list: verses to a verse list, a word (with its Strong's number and lemma) to a word list, or selected book text to an excerpt list.", true, s.add),
		command.Define("list.remove", "Take one entry out of its list.", true, s.remove),
		command.Define("list.reorder", "Put a list's entries in a new order.", true, s.reorder),
		command.Define("list.items", "Show a list's entries in order.", false, s.items),
	)
}

type service struct {
	reg *command.Registry
}

func needStore(env *command.Env) error {
	if env.Store == nil {
		return command.Errorf("unavailable", "no library is open")
	}
	return nil
}

// read and write run a command in the Rust core.
func read[T any](ctx context.Context, env *command.Env, name string, params any) (T, error) {
	if err := needStore(env); err != nil {
		var none T
		return none, err
	}
	return store.Read[T](ctx, env.Store, name, params)
}

func write[T any](ctx context.Context, env *command.Env, name string, params any) (T, error) {
	if err := needStore(env); err != nil {
		var none T
		return none, err
	}
	return store.Write[T](ctx, env.Store, name, params)
}

type List struct {
	ID        string `json:"id"`
	Kind      string `json:"kind" enum:"verses,words,excerpts"`
	Name      string `json:"name"`
	Count     int    `json:"count" desc:"Entries in the list"`
	CreatedAt int64  `json:"created_at"`
	UpdatedAt int64  `json:"updated_at"`
}

type CreateParams struct {
	Kind string `json:"kind" required:"true" enum:"verses,words,excerpts" desc:"What the list holds: verses, words or excerpts"`
	Name string `json:"name" required:"true" desc:"The list's name"`
}

type RenameParams struct {
	ID   string `json:"id" required:"true" desc:"The list's id"`
	Name string `json:"name" required:"true" desc:"The new name"`
}

type IDParams struct {
	ID string `json:"id" required:"true" desc:"The list's id"`
}

type ListParams struct {
	Kind string `json:"kind,omitempty" enum:"verses,words,excerpts" desc:"Only lists of this kind"`
}

type ReorderParams struct {
	List string   `json:"list" required:"true" desc:"The list's id"`
	IDs  []string `json:"ids" required:"true" desc:"Entry IDs in the new order; entries left out follow in their old order"`
}

// Entries -----------------------------------------------------------------------------------------

type Entry struct {
	ID          string          `json:"id"`
	Position    int             `json:"position"`
	Ref         *core.RefResult `json:"ref,omitempty" desc:"Verse lists: the verses, in English numbering"`
	Word        string          `json:"word,omitempty" desc:"Word lists: the word as shown"`
	Strong      string          `json:"strong,omitempty" desc:"Word lists: Strong's number, e.g. G26"`
	Lemma       string          `json:"lemma,omitempty" desc:"Word lists: the dictionary form"`
	Language    string          `json:"language,omitempty"`
	ItemID      string          `json:"item_id,omitempty" desc:"Excerpt lists: the book the text is from"`
	Title       string          `json:"title,omitempty" desc:"Excerpt lists: that book's title"`
	Locator     map[string]any  `json:"locator,omitempty" desc:"Excerpt lists: where in the book, as highlight.create's locator"`
	Text        string          `json:"text,omitempty" desc:"Excerpt lists: the copied text"`
	Attribution string          `json:"attribution,omitempty" desc:"Excerpt lists: the credit that goes with the text"`
	Note        string          `json:"note,omitempty"`
	Already     bool            `json:"already,omitempty" desc:"list.add: the list already had this, so nothing was added"`
}

type Items struct {
	List    List    `json:"list"`
	Entries []Entry `json:"entries"`
}

type AddParams struct {
	List string `json:"list" required:"true" desc:"The list's ID"`
	// Verse lists.
	Ref           string `json:"ref,omitempty" desc:"Verse lists: the passage, e.g. \"John 3:16-18\""`
	VerseStart    int    `json:"verse_start,omitempty" desc:"Verse lists: or the first verse ID (BBCCCVVV), with verse_end"`
	VerseEnd      int    `json:"verse_end,omitempty" desc:"Verse lists: the last verse ID (BBCCCVVV), with verse_start"`
	Versification string `json:"versification,omitempty" enum:"english,hebrew" desc:"Numbering of the verses given; default english"`
	// Word lists.
	Word     string `json:"word,omitempty" desc:"Word lists: the word as shown in the text"`
	Strong   string `json:"strong,omitempty" desc:"Word lists: Strong's number, e.g. G26"`
	Lemma    string `json:"lemma,omitempty" desc:"Word lists: the dictionary form"`
	Language string `json:"language,omitempty" desc:"Word lists: language code, e.g. grc or hbo"`
	// Excerpt lists.
	ItemID  string         `json:"item_id,omitempty" desc:"Excerpt lists: the book"`
	FileID  string         `json:"file_id,omitempty" desc:"Excerpt lists: which of the book's files"`
	Locator map[string]any `json:"locator,omitempty" desc:"Excerpt lists: where in the book, as highlight.create's locator"`
	Text    string         `json:"text,omitempty" desc:"Excerpt lists: the selected text; it counts as a copy under the book's licence"`

	Note string `json:"note,omitempty" desc:"Your own comment on this entry"`
}

type copyResult struct {
	Allowed     bool   `json:"allowed"`
	Attribution string `json:"attribution"`
	Reason      string `json:"reason"`
}

func (s *service) create(ctx context.Context, env *command.Env, p CreateParams) (List, error) {
	return write[List](ctx, env, "list.create", p)
}

func (s *service) rename(ctx context.Context, env *command.Env, p RenameParams) (List, error) {
	return write[List](ctx, env, "list.rename", p)
}

func (s *service) delete(ctx context.Context, env *command.Env, p IDParams) (struct{}, error) {
	return write[struct{}](ctx, env, "list.delete", p)
}

func (s *service) list(ctx context.Context, env *command.Env, p ListParams) ([]List, error) {
	return read[[]List](ctx, env, "list.list", p)
}

func (s *service) items(ctx context.Context, env *command.Env, p IDParams) (Items, error) {
	return read[Items](ctx, env, "list.items", p)
}

func (s *service) remove(ctx context.Context, env *command.Env, p IDParams) (struct{}, error) {
	return write[struct{}](ctx, env, "list.remove", p)
}

func (s *service) reorder(ctx context.Context, env *command.Env, p ReorderParams) (Items, error) {
	return write[Items](ctx, env, "list.reorder", p)
}

func (s *service) add(ctx context.Context, env *command.Env, p AddParams) (Entry, error) {
	kind, err := read[string](ctx, env, "list.kind", p)
	if err != nil {
		return Entry{}, err
	}
	params := struct {
		AddParams
		Attribution string `json:"attribution,omitempty"`
	}{AddParams: p}
	switch kind {
	case "verses":
		r, ok, err := passage.Resolve("list.add", p.Ref, p.VerseStart, p.VerseEnd, p.Versification)
		if err != nil {
			return Entry{}, err
		}
		if !ok {
			return Entry{}, command.Errorf("bad_params", "list.add: this is a list of verses; give ref")
		}
		params.VerseStart, params.VerseEnd = int(r.Start), int(r.End)
	case "excerpts":
		if params.Attribution, err = s.copyExcerpt(ctx, env, p); err != nil {
			return Entry{}, err
		}
	}
	return write[Entry](ctx, env, "list.add", params)
}

// copyExcerpt copies an excerpt's text under its book's licence and gives the credit that goes
// with it. The core checks the excerpt first.
func (s *service) copyExcerpt(ctx context.Context, env *command.Env, p AddParams) (string, error) {
	if _, err := read[string](ctx, env, "list.excerpt", p); err != nil {
		return "", err
	}
	params, err := json.Marshal(map[string]any{"item_id": p.ItemID, "file_id": p.FileID, "text": strings.TrimSpace(p.Text)})
	if err != nil {
		return "", err
	}
	res, err := s.reg.Run(ctx, env, "book.copy", params)
	if err != nil {
		return "", err
	}
	var cr copyResult
	b, err := json.Marshal(res)
	if err != nil {
		return "", err
	}
	if err := json.Unmarshal(b, &cr); err != nil {
		return "", err
	}
	if !cr.Allowed {
		return "", command.Errorf("not_allowed", "this text cannot be added to a list: %s", cr.Reason)
	}
	return cr.Attribution, nil
}
