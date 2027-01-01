package search

import (
	"context"
	"errors"
	"io/fs"
	"os"

	"github.com/Perlsowisdom/glossa/internal/verse"
)

// One index per library folder (ADR 0006), at <data>/index/<folder-id>.db. It is a cache: it can
// always be rebuilt from the folder's files. Desktop and phone builds use the Rust library in core/
// (index_rust.go); the web build, and any build with the goindex tag, use the Go code (index_go.go).
// Both write the same format.

// folderIndex is one folder's open index.
type folderIndex interface {
	close() error
	indexed(ctx context.Context) (map[string]indexedFile, error)
	put(ctx context.Context, f libFile, b book, readErr error) error
	remove(ctx context.Context, fileID string) error
	passageCount(ctx context.Context) (int, error)
	getState(ctx context.Context, key string) string
	setState(ctx context.Context, kv map[string]string) error
	fillVocab(ctx context.Context) error
	checkpoint(ctx context.Context)
	query(ctx context.Context, query, mode string, exact bool, items []string, n int) ([]rawHit, error)
	refs(ctx context.Context, r verse.Range, items []string, n int) ([]rawHit, error)
}

// book is a file that has been read and waits to be written to an index. One that is not written
// must be discarded.
type book interface{ discard() }

func removeIndexFiles(path string) error {
	for _, f := range []string{path, path + "-wal", path + "-shm"} {
		if err := os.Remove(f); err != nil && !errors.Is(err, fs.ErrNotExist) {
			return err
		}
	}
	return nil
}

// indexedFile is a file as an index holds it.
type indexedFile struct {
	sha  string
	size int64
	err  string
}
