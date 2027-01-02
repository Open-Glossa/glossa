package core

import (
	"context"
	"encoding/json"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

type Note struct {
	ID        string         `json:"id"`
	Title     string         `json:"title,omitempty"`
	Body      string         `json:"body" desc:"Markdown text"`
	Ref       *RefResult     `json:"ref,omitempty" desc:"The verses the note is attached to"`
	ItemID    string         `json:"item_id,omitempty" desc:"The book the note is attached to"`
	ItemTitle string         `json:"item_title,omitempty" desc:"That book's title"`
	Locator   map[string]any `json:"locator,omitempty" desc:"Where in the book, as highlight.create's locator"`
	Tags      []string       `json:"tags" desc:"The note's tags, in lower case"`
	FolderID  string         `json:"folder_id,omitempty" desc:"The folder the note is filed in (folder.list)"`
	CreatedAt int64          `json:"created_at"`
	UpdatedAt int64          `json:"updated_at"`
	DeletedAt int64          `json:"deleted_at,omitempty" desc:"When the note was deleted; only in note.deleted"`
}

type NoteCreateParams struct {
	Title string `json:"title,omitempty" desc:"The note's title"`
	Body  string `json:"body" desc:"Markdown text"`
	Ref   string `json:"ref,omitempty" desc:"Bible reference to attach the note to, e.g. \"John 3:16\""`
	// A book anchor: the same locator highlight.create takes.
	ItemID   string         `json:"item_id,omitempty" desc:"Library book to attach the note to; give locator too"`
	Locator  map[string]any `json:"locator,omitempty" desc:"Where in the book: {section, para, offset, end_para, end_offset, text} or {section, page, rects, text}"`
	Tags     []string       `json:"tags,omitempty" desc:"Free-text tags; note.tags lists the ones already in use"`
	FolderID string         `json:"folder_id,omitempty" desc:"File the note in this folder (folder.list)"`
}

func noteCreate(ctx context.Context, env *command.Env, p NoteCreateParams) (Note, error) {
	params := struct {
		NoteCreateParams
		Link *link `json:"link,omitempty"`
	}{p, linkAt(ctx, env, p.ItemID, p.Locator)}
	return write[Note](ctx, env, "note.create", params)
}

type IDParams struct {
	ID string `json:"id" required:"true" desc:"The note's id"`
}

func noteGet(ctx context.Context, env *command.Env, p IDParams) (Note, error) {
	return read[Note](ctx, env, "note.get", p)
}

type NoteListParams struct {
	Ref     string `json:"ref,omitempty" desc:"Only notes on verses overlapping this reference"`
	ItemID  string `json:"item_id,omitempty" desc:"Only notes on this book"`
	Section int    `json:"section,omitempty" desc:"With item_id, only notes on this section or PDF page"`
	Limit   int    `json:"limit,omitempty" desc:"Most notes to return (default 100)"`
}

func noteList(ctx context.Context, env *command.Env, p NoteListParams) ([]Note, error) {
	return read[[]Note](ctx, env, "note.list", p)
}

type NoteUpdateParams struct {
	ID    string    `json:"id" required:"true" desc:"The note's id"`
	Title *string   `json:"title,omitempty" desc:"New title; omit to keep"`
	Body  *string   `json:"body,omitempty" desc:"New Markdown text; omit to keep"`
	Tags  *[]string `json:"tags,omitempty" desc:"The note's complete set of tags; omit to keep"`
}

func noteUpdate(ctx context.Context, env *command.Env, p NoteUpdateParams) (Note, error) {
	return write[Note](ctx, env, "note.update", p)
}

func noteDelete(ctx context.Context, env *command.Env, p IDParams) (struct{}, error) {
	return write[struct{}](ctx, env, "note.delete", p)
}

// read and write run a note command in the Rust core (core/src/commands/notes.rs).
func read[T any](ctx context.Context, env *command.Env, name string, params any) (T, error) {
	var none T
	if err := needStore(env); err != nil {
		return none, err
	}
	return store.Read[T](ctx, env.Store, name, params)
}

func write[T any](ctx context.Context, env *command.Env, name string, params any) (T, error) {
	var none T
	if err := needStore(env); err != nil {
		return none, err
	}
	return store.Write[T](ctx, env.Store, name, params)
}

// link is the verses a place in a book typed Bible falls in, for the note to record too.
type link struct {
	Start verse.ID `json:"start"`
	End   verse.ID `json:"end"`
}

func linkAt(ctx context.Context, env *command.Env, itemID string, locator map[string]any) *link {
	if env.Store == nil || itemID == "" || locator == nil {
		return nil
	}
	raw, err := json.Marshal(locator)
	if err != nil {
		return nil
	}
	if r := linkBook(ctx, env, itemID, string(raw)); r != nil {
		return &link{r.Start, r.End}
	}
	return nil
}
