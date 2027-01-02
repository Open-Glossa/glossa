package core

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// The notes' work is in the Rust core (core/src/commands/notes.rs).

type NoteTagParams struct {
	IDs    []string `json:"ids" required:"true" desc:"The notes"`
	Add    []string `json:"add,omitempty" desc:"Tags to add to every one of them"`
	Remove []string `json:"remove,omitempty" desc:"Tags to take off every one of them"`
}

type NoteTagChange struct {
	ID      string   `json:"id"`
	Added   []string `json:"added" desc:"Tags the note did not have before"`
	Removed []string `json:"removed" desc:"Tags the note had and lost"`
}

type TagCount struct {
	Tag   string `json:"tag"`
	Count int    `json:"count" desc:"Notes with this tag"`
}

type NoteTagsParams struct {
	Prefix string `json:"prefix,omitempty" desc:"Only tags starting with this, to suggest completions"`
}

type NoteSearchParams struct {
	Query  string `json:"query,omitempty" desc:"Words to find in the note's title, text or tags; every word must match"`
	Exact  bool   `json:"exact,omitempty" desc:"Match only the words as typed; by default other forms of a word and near spellings match too"`
	Tag    string `json:"tag,omitempty" desc:"Only notes with this tag"`
	Book   string `json:"book,omitempty" desc:"Only notes on verses in this book of the Bible, e.g. \"Romans\""`
	ItemID string `json:"item_id,omitempty" desc:"Only notes on this library book"`
	On     string `json:"on,omitempty" enum:"verses,books,nothing" desc:"Only notes attached to verses, to library books, or to neither"`
	Folder string `json:"folder_id,omitempty" desc:"Only notes filed in this folder, or none for notes in no folder"`
	Limit  int    `json:"limit,omitempty" desc:"Most notes to return (default 100)"`
	Offset int    `json:"offset,omitempty" desc:"Notes to skip, for the next page"`
}

type NoteMoveParams struct {
	ID      string         `json:"id" required:"true" desc:"The note's id"`
	Ref     string         `json:"ref,omitempty" desc:"Attach the note to these Bible verses"`
	ItemID  string         `json:"item_id,omitempty" desc:"Attach the note to this library book; give locator too"`
	Locator map[string]any `json:"locator,omitempty" desc:"Where in the book, as note.create's locator"`
	Free    bool           `json:"free,omitempty" desc:"Detach the note so it belongs to no passage"`
	// Filing is separate from where a note is attached: it does not change the passage.
	FolderID *string `json:"folder_id,omitempty" desc:"File the note in this folder (folder.list); \"\" takes it out of its folder"`
}

type NoteDeletedParams struct {
	Limit int `json:"limit,omitempty" desc:"Most notes to return (default 100)"`
}

type NoteBook struct {
	Name   string `json:"name,omitempty" desc:"Book of the Bible"`
	ItemID string `json:"item_id,omitempty" desc:"Library book"`
	Title  string `json:"title,omitempty" desc:"Library book title"`
	Count  int    `json:"count" desc:"Notes on it"`
}

type NoteSources struct {
	BibleBooks   []NoteBook `json:"bible_books" desc:"Books of the Bible with notes, in Bible order"`
	LibraryBooks []NoteBook `json:"library_books" desc:"Library books with notes, by title"`
	Free         int        `json:"free" desc:"Notes attached to nothing"`
	Deleted      int        `json:"deleted" desc:"Deleted notes that can still be restored"`
}

func noteTag(ctx context.Context, env *command.Env, p NoteTagParams) ([]NoteTagChange, error) {
	return write[[]NoteTagChange](ctx, env, "note.tag", p)
}

func noteTags(ctx context.Context, env *command.Env, p NoteTagsParams) ([]TagCount, error) {
	return read[[]TagCount](ctx, env, "note.tags", p)
}

func noteSearch(ctx context.Context, env *command.Env, p NoteSearchParams) ([]Note, error) {
	return read[[]Note](ctx, env, "note.search", p)
}

func noteMove(ctx context.Context, env *command.Env, p NoteMoveParams) (Note, error) {
	params := struct {
		NoteMoveParams
		Link *link `json:"link,omitempty"`
	}{p, linkAt(ctx, env, p.ItemID, p.Locator)}
	return write[Note](ctx, env, "note.move", params)
}

func noteDeleted(ctx context.Context, env *command.Env, p NoteDeletedParams) ([]Note, error) {
	return read[[]Note](ctx, env, "note.deleted", p)
}

func noteRestore(ctx context.Context, env *command.Env, p IDParams) (Note, error) {
	return write[Note](ctx, env, "note.restore", p)
}

func noteSources(ctx context.Context, env *command.Env, p struct{}) (NoteSources, error) {
	return read[NoteSources](ctx, env, "note.sources", p)
}

// LiveFolder checks that a folder exists and is not in the bin, before filing something in it.
func LiveFolder(tx *store.Tx, id string) error {
	f, err := tx.Get("folders", store.ByID(id))
	if err != nil || f["deleted_at"] != nil {
		return command.Errorf("not_found", "no folder %s", id)
	}
	return nil
}

// UnfileIfGone is the fields that take a restored row out of a folder that is in the bin or gone,
// so it comes back at the top rather than out of sight.
func UnfileIfGone(tx *store.Tx, cur store.Row, fields store.Row) {
	if f, ok := cur["folder_id"].(string); ok && LiveFolder(tx, f) != nil {
		fields["folder_id"] = nil
	}
}
