package library

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// AttachFile records a book file that sync put on this device, in the library folder dir, as a file
// of an item that already exists (the item came from another device). It adds dir to the library
// as a folder if it is not one yet. It returns the new file's ID. A deleted file record at the same
// place is reused.
func AttachFile(ctx context.Context, st *store.Store, itemID, dir, rel, format, sha string, size int64) (string, error) {
	folderID, err := addOrFind(ctx, &command.Env{Store: st}, dir)
	if err != nil {
		return "", err
	}
	var id string
	err = st.WriteCommandAs(ctx, "sync.book", "library.attach_file", map[string]any{"item_id": itemID,
		"folder_id": folderID, "rel": rel, "format": format, "sha": sha, "size": size}, &id)
	return id, err
}

// DefaultBooksDir is the folder added books are copied into when none is named.
func DefaultBooksDir() string { return booksDir() }
