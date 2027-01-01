package library

// Duplicate copies are found by the Rust core (core/src/commands/library/duplicates.rs).

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
)

type DuplicatesParams struct {
	FolderID string `json:"folder_id,omitempty" desc:"Only groups with a book that has a file in this library folder"`
	Limit    int    `json:"limit,omitempty" desc:"Most groups to return (default 50, at most 200)"`
	Offset   int    `json:"offset,omitempty" desc:"How many groups to skip, for paging"`
}

// DuplicateBook is one copy in a group, with what helps to choose which to keep.
type DuplicateBook struct {
	ID         string   `json:"id"`
	Title      string   `json:"title"`
	Authors    []string `json:"authors"`
	Year       int      `json:"year,omitempty"`
	Formats    []string `json:"formats" desc:"File formats of the copy, such as epub or pdf"`
	Folders    []string `json:"folders" desc:"Names of the library folders holding its files"`
	SizeBytes  int64    `json:"size_bytes" desc:"Total size of its files"`
	AddedAt    int64    `json:"added_at" desc:"When it was added (Unix milliseconds)"`
	Highlights int      `json:"highlights"`
	Notes      int      `json:"notes"`
	Sessions   int      `json:"sessions" desc:"Reading sessions"`
	Collection int      `json:"collections" desc:"Collections it is in"`
}

type DuplicateGroup struct {
	Reason string          `json:"reason" enum:"same_file,same_book" desc:"same_file: exact copies of one file; same_book: same title and first author, but different files"`
	Books  []DuplicateBook `json:"books" desc:"The copies, the one most worth keeping first"`
}

type DuplicatesResult struct {
	Groups []DuplicateGroup `json:"groups"`
	Total  int              `json:"total" desc:"Groups found before paging"`
}

func duplicates(ctx context.Context, env *command.Env, p DuplicatesParams) (DuplicatesResult, error) {
	return coreRead[DuplicatesResult](ctx, env, "library.duplicates", p)
}
