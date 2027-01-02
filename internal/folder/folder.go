// Package folder holds the folders that organise the user's own writing. A folder holds notes and
// documents (sermons, lessons and studies) together, and can sit inside one other folder. Deleting a
// folder puts it in the bin with everything in it; restoring it brings them back together. The bin
// (bin.go) lists deleted notes, documents, lists and folders, and deletes them for good. The work is done by the Rust core
// (core/src/commands/folder.rs and bin.rs); this package describes the commands to the app.
//
// Source: Phase 1 survey, rows "Notes organised in notebooks or folders" and "Sermon builder";
// docs/ui-requirements.md, "Library and Documents".
package folder

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// Register adds the folder and bin commands to r.
func Register(r *command.Registry) {
	r.Add(
		command.Define("folder.create", "Make a folder for notes and sermons, at the top or inside another folder.", true, create),
		command.Define("folder.rename", "Rename a folder.", true, rename),
		command.Define("folder.move", "Move a folder to the top or inside another top-level folder, optionally to a position among its neighbours.", true, move),
		command.Define("folder.delete", "Delete a folder with its subfolders, notes and sermons. They wait in the bin together until restored.", true, del),
		command.Define("folder.list", "List the folders, top-level ones first in their order, each with how many notes and documents it holds.", false, list),
		command.Define("bin.list", "List what is in the bin: deleted folders, notes, sermons, lists, reading plans and books removed from the library, most recently deleted first. Pages of 500; use offset for the next, and bin.count for the total.", false, binList),
		command.Define("bin.count", "Count everything in the bin. bin.list stops at its limit (500 by default); this is the true number.", false, binCount),
		command.Define("bin.restore", "Bring something back from the bin. A folder comes back with what was deleted with it.", true, binRestore),
		command.Define("bin.purge", "Delete something in the bin for good. Its text is also removed from the change history. This cannot be undone.", true, binPurge),
	)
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

// Folder is one folder as callers see it.
type Folder struct {
	ID        string `json:"id"`
	Name      string `json:"name"`
	ParentID  string `json:"parent_id,omitempty" desc:"The folder it sits in; empty at the top"`
	Sort      int    `json:"sort" desc:"Order among the folders beside it"`
	Notes     int    `json:"notes" desc:"Notes directly in this folder"`
	Documents int    `json:"documents" desc:"Sermons, lessons and studies directly in this folder"`
	CreatedAt int64  `json:"created_at"`
	UpdatedAt int64  `json:"updated_at"`
}

type CreateParams struct {
	Name     string `json:"name" required:"true" desc:"The folder's name"`
	ParentID string `json:"parent_id,omitempty" desc:"Put the new folder inside this top-level folder"`
}

func create(ctx context.Context, env *command.Env, p CreateParams) (Folder, error) {
	return write[Folder](ctx, env, "folder.create", p)
}

type RenameParams struct {
	ID   string `json:"id" required:"true" desc:"The folder's id"`
	Name string `json:"name" required:"true" desc:"The new name"`
}

func rename(ctx context.Context, env *command.Env, p RenameParams) (Folder, error) {
	return write[Folder](ctx, env, "folder.rename", p)
}

type MoveParams struct {
	ID       string `json:"id" required:"true" desc:"The folder's id"`
	ParentID string `json:"parent_id,omitempty" desc:"The top-level folder to move it into; empty for the top"`
	Position *int   `json:"position,omitempty" desc:"Where among the folders beside it, from 0; omit to put it last"`
}

func move(ctx context.Context, env *command.Env, p MoveParams) (Folder, error) {
	return write[Folder](ctx, env, "folder.move", p)
}

type IDParams struct {
	ID string `json:"id" required:"true" desc:"The folder's id"`
}

// Deleted counts what a folder.delete put in the bin.
type Deleted struct {
	Folders   int `json:"folders" desc:"The folder and its subfolders"`
	Notes     int `json:"notes"`
	Documents int `json:"documents"`
}

func del(ctx context.Context, env *command.Env, p IDParams) (Deleted, error) {
	return write[Deleted](ctx, env, "folder.delete", p)
}

func list(ctx context.Context, env *command.Env, _ struct{}) ([]Folder, error) {
	return read[[]Folder](ctx, env, "folder.list", struct{}{})
}
