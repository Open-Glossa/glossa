// Package document holds the user's sermons, lessons and Bible studies: a title, a main passage, an
// outline of points (each optionally tied to verses) and the full text in Markdown. Bible text quoted
// into a document goes through document.quote, which keeps the Bible's licence: text the licence
// does not let the app store is not copied, and every quotation carries its credit line.
//
// Source: Phase 1 survey, row "Sermon or lesson builder with verses and outlines".
package document

import (
	"context"
	"strings"
	"time"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/command/core"
	"github.com/Perlsowisdom/glossa/internal/store"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// The limits a template shares with a document; the documents' own are in core/src/commands/documents.rs.
const (
	maxTitle = 300
	maxBody  = 4 << 20
)

// Register adds the document commands to r. Quoting calls bible.modules and bible.read through r.
func Register(r *command.Registry) {
	r.Add(templateCommands()...)
	s := &service{reg: r}
	r.Add(
		command.Define("document.create", "Start a new sermon, lesson or Bible study.", true, s.create),
		command.Define("document.get", "Show one sermon, lesson or study with its outline and text.", false, s.get),
		command.Define("document.list", "List sermons, lessons and studies, most recently changed first.", false, s.list),
		command.Define("document.update", "Change a document's title, kind, main passage, outline, text, date preached or theme.", true, s.update),
		command.Define("note.turn_into", "Make a sermon, Bible study or lesson from a note in one step. The text, verses, tags, folder and links are "+
			"copied into it; the note stays as it is.", true, s.turnInto),
		command.Define("document.delete", "Delete a document. It stays in document.deleted until restored.", true, s.delete),
		command.Define("document.restore", "Bring back a deleted document.", true, s.restore),
		command.Define("document.deleted", "List deleted documents, most recently deleted first.", false, s.deleted),
		command.Define("document.move", "File a sermon, lesson or study in a folder, or take it out of its folder.", true, s.move),
		command.Define("document.quote", "Quote a Bible passage into a document's text, with its reference and credit line, "+
			"as far as the Bible's licence allows.", true, s.quote),
	)
}

type service struct {
	reg *command.Registry
}

func now() int64 { return time.Now().UnixMilli() }

// Point is one point of an outline.
type Point struct {
	Heading string `json:"h" desc:"The point, in a few words"`
	Ref     string `json:"ref,omitempty" desc:"Verses the point rests on, e.g. \"Rom 8:31\""`
	Level   int    `json:"level,omitempty" desc:"1 for a main point (default), 2 for a sub-point"`
}

// Document is a sermon, lesson or study as callers see it.
type Document struct {
	ID         string           `json:"id"`
	Kind       string           `json:"kind" enum:"sermon,lesson,study"`
	Title      string           `json:"title"`
	Passage    *core.RefResult  `json:"passage,omitempty" desc:"The main passage (the first of passages)"`
	Passages   []core.RefResult `json:"passages,omitempty" desc:"All the sermon's passages, in order"`
	Tags       []string         `json:"tags,omitempty" desc:"Tags kept from the note this was turned from"`
	FromNote   string           `json:"from_note,omitempty" desc:"The note this was turned from; it waits in the bin"`
	Points     []Point          `json:"points" desc:"The outline, in order"`
	Body       string           `json:"body" desc:"The full text, in Markdown"`
	Words      int              `json:"words" desc:"Words in the text"`
	PreachedOn string           `json:"preached_on,omitempty" desc:"When it was preached or taught, as YYYY-MM-DD"`
	Theme      string           `json:"theme,omitempty" desc:"Its theme or topic, in a few words"`
	FolderID   string           `json:"folder_id,omitempty" desc:"The folder it is filed in (folder.list)"`
	CreatedAt  int64            `json:"created_at"`
	UpdatedAt  int64            `json:"updated_at"`
	DeletedAt  int64            `json:"deleted_at,omitempty"`
}

func needStore(env *command.Env) error {
	if env.Store == nil {
		return command.Errorf("unavailable", "no library is open")
	}
	return nil
}

// Commands -----------------------------------------------------------------------------------------

type CreateParams struct {
	Kind     string   `json:"kind,omitempty" enum:"sermon,lesson,study" desc:"Default sermon"`
	Title    string   `json:"title,omitempty" desc:"Default \"Untitled\" with the kind"`
	Passage  string   `json:"passage,omitempty" desc:"The main passage, e.g. \"Rom 8:28-39\""`
	Passages []string `json:"passages,omitempty" desc:"Several passages, in order (instead of passage)"`
	Points   []Point  `json:"points,omitempty" desc:"The outline"`
	Body     string   `json:"body,omitempty" desc:"The full text, in Markdown"`
	// Details a sermon list shows.
	PreachedOn string `json:"preached_on,omitempty" desc:"When it was preached or taught, as YYYY-MM-DD"`
	Theme      string `json:"theme,omitempty" desc:"Its theme or topic, in a few words"`
	FolderID   string `json:"folder_id,omitempty" desc:"File it in this folder (folder.list)"`
}

func (s *service) create(ctx context.Context, env *command.Env, p CreateParams) (Document, error) {
	return write[Document](ctx, env, "document.create", p)
}

type IDParams struct {
	ID string `json:"id" required:"true" desc:"The document's id"`
}

func (s *service) get(ctx context.Context, env *command.Env, p IDParams) (Document, error) {
	return read[Document](ctx, env, "document.get", p)
}

type ListParams struct {
	Kind   string `json:"kind,omitempty" enum:"sermon,lesson,study" desc:"Only this kind"`
	Query  string `json:"query,omitempty" desc:"Only documents whose title, passage, outline or text contains these words"`
	Ref    string `json:"ref,omitempty" desc:"Only documents whose main passage or outline points overlap this reference"`
	Folder string `json:"folder_id,omitempty" desc:"Only documents filed in this folder, or none for those in no folder"`
	Limit  int    `json:"limit,omitempty" desc:"Most documents to return (default 200)"`
}

func (s *service) list(ctx context.Context, env *command.Env, p ListParams) ([]Document, error) {
	return read[[]Document](ctx, env, "document.list", p)
}

type UpdateParams struct {
	ID       string    `json:"id" required:"true" desc:"The document's id"`
	Kind     *string   `json:"kind,omitempty" enum:"sermon,lesson,study" desc:"Omit to keep"`
	Title    *string   `json:"title,omitempty" desc:"Omit to keep"`
	Passage  *string   `json:"passage,omitempty" desc:"The main passage; \"\" to clear; omit to keep"`
	Passages *[]string `json:"passages,omitempty" desc:"All the passages, in order (instead of passage); [] to clear; omit to keep"`
	Points   *[]Point  `json:"points,omitempty" desc:"The whole outline; omit to keep"`
	Body     *string   `json:"body,omitempty" desc:"The full text in Markdown; omit to keep"`
	// A sermon's details.
	PreachedOn *string `json:"preached_on,omitempty" desc:"When it was preached, as YYYY-MM-DD; \"\" to clear; omit to keep"`
	Theme      *string `json:"theme,omitempty" desc:"Its theme or topic; \"\" to clear; omit to keep"`
}

func (s *service) update(ctx context.Context, env *command.Env, p UpdateParams) (Document, error) {
	return write[Document](ctx, env, "document.update", p)
}

func (s *service) delete(ctx context.Context, env *command.Env, p IDParams) (struct{}, error) {
	return write[struct{}](ctx, env, "document.delete", p)
}

func (s *service) restore(ctx context.Context, env *command.Env, p IDParams) (Document, error) {
	return write[Document](ctx, env, "document.restore", p)
}

type DeletedParams struct {
	Limit int `json:"limit,omitempty" desc:"Most documents to return (default 100)"`
}

func (s *service) deleted(ctx context.Context, env *command.Env, p DeletedParams) ([]Document, error) {
	return read[[]Document](ctx, env, "document.deleted", p)
}

type MoveParams struct {
	ID       string `json:"id" required:"true" desc:"The document's id"`
	FolderID string `json:"folder_id,omitempty" desc:"The folder to file it in (folder.list); empty takes it out of its folder"`
}

// move files a document in a folder. It is not an edit, so updated_at stays.
func (s *service) move(ctx context.Context, env *command.Env, p MoveParams) (Document, error) {
	return write[Document](ctx, env, "document.move", p)
}

// read and write run a document command in the Rust core (core/src/commands/documents.rs).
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

func get(ctx context.Context, env *command.Env, id string) (Document, error) {
	return read[Document](ctx, env, "document.get", IDParams{ID: id})
}

func refOf(s string) (*core.RefResult, error) {
	if strings.TrimSpace(s) == "" {
		return nil, nil
	}
	r, err := verse.Parse(s)
	if err != nil {
		return nil, command.Errorf("bad_params", "%v", err)
	}
	ref := core.Ref(r)
	return &ref, nil
}

// cleanTitle makes a template's name tidy.
func cleanTitle(s string) (string, error) {
	s = strings.Join(strings.Fields(s), " ")
	if len(s) > maxTitle {
		return "", command.Errorf("bad_params", "the title can be up to %d characters", maxTitle)
	}
	return s, nil
}
