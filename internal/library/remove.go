package library

// Books are removed by the Rust core (core/src/commands/library/edit.rs).

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

type RemoveItemsParams struct {
	ItemIDs []string `json:"item_ids" required:"true" desc:"The books to remove from the library"`
}

type RemoveItemsResult struct {
	Removed int      `json:"removed" desc:"Books removed; ones not in the library are skipped"`
	IDs     []string `json:"ids" desc:"The books that were removed, for bin.restore"`
}

func removeItems(ctx context.Context, env *command.Env, p RemoveItemsParams) (RemoveItemsResult, error) {
	return coreWrite[RemoveItemsResult](ctx, env, "library.remove_items", p)
}

// ignoredIn lists the files of a folder the person removed, by path inside the folder.
func ignoredIn(ctx context.Context, s *store.Store, folderID string) (map[string]bool, error) {
	paths, err := queryStrings(ctx, s, `SELECT rel_path FROM ignored_files WHERE folder_id = ?`, folderID)
	out := make(map[string]bool, len(paths))
	for _, p := range paths {
		out[p] = true
	}
	return out, err
}
