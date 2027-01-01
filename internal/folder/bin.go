package folder

import (
	"context"
	"log/slog"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/picture"
)

// BinEntry is one thing in the bin.
type BinEntry struct {
	Kind      string `json:"kind" enum:"folder,note,document,list,plan,collection,book"`
	ID        string `json:"id"`
	Title     string `json:"title" desc:"Its name or title; empty for an untitled note"`
	Sort      string `json:"sort,omitempty" desc:"A document's kind (sermon, lesson or study) or a list's kind (verses, words or excerpts)"`
	DeletedAt int64  `json:"deleted_at"`
	Folders   int    `json:"folders,omitempty" desc:"A folder: subfolders deleted with it"`
	Notes     int    `json:"notes,omitempty" desc:"A folder: notes deleted with it"`
	Documents int    `json:"documents,omitempty" desc:"A folder: documents deleted with it"`
	// Collections counts the collections inside a deleted collection that went with it.
	Collections int `json:"collections,omitempty" desc:"A collection: collections inside it deleted with it"`
}

type BinListParams struct {
	Limit  int `json:"limit,omitempty" desc:"Most entries to return (default 500)"`
	Offset int `json:"offset,omitempty" desc:"Entries to skip first (prefer after_deleted_at and after_id: they stay right when the bin changes)"`
	// AfterDeletedAt and AfterID name the last entry already read; the list continues with the entries after it.
	AfterDeletedAt int64  `json:"after_deleted_at,omitempty" desc:"The deleted_at of the last entry already read, to read the next page"`
	AfterID        string `json:"after_id,omitempty" desc:"The id of the last entry already read (with after_deleted_at)"`
}

func binList(ctx context.Context, env *command.Env, p BinListParams) ([]BinEntry, error) {
	return read[[]BinEntry](ctx, env, "bin.list", p)
}

// BinCount is how many things the bin holds in all, however many bin.list returns at once.
type BinCount struct {
	Count int `json:"count"`
}

func binCount(ctx context.Context, env *command.Env, _ struct{}) (BinCount, error) {
	return read[BinCount](ctx, env, "bin.count", struct{}{})
}

type BinParams struct {
	Kind string `json:"kind" required:"true" enum:"folder,note,document,list,plan,collection,book" desc:"What kind of thing it is: folder, note, document, list, plan, collection or book"`
	ID   string `json:"id" required:"true" desc:"The id of the thing in the bin"`
}

// Restored counts what a bin.restore brought back.
type Restored struct {
	Folders   int `json:"folders"`
	Notes     int `json:"notes"`
	Documents int `json:"documents"`
	Lists     int `json:"lists"`
	Plans     int `json:"plans"`
	// Collections counts every collection brought back or removed, the one asked for included.
	Collections int `json:"collections"`
	Books       int `json:"books" desc:"Books brought back or deleted for good"`
}

func binRestore(ctx context.Context, env *command.Env, p BinParams) (Restored, error) {
	return write[Restored](ctx, env, "bin.restore", p)
}

// Purged counts what a bin.purge removed for good.
type Purged = Restored

// binPurge deletes for good, then removes the pictures nothing uses any more (ADR 0021): one that another note or a note in the bin
// still uses stays.
func binPurge(ctx context.Context, env *command.Env, p BinParams) (Purged, error) {
	out, err := write[Purged](ctx, env, "bin.purge", p)
	if err != nil {
		return out, err
	}
	if _, err := picture.Collect(ctx, env.Store); err != nil {
		slog.Warn("removing unused pictures failed", "error", err)
	}
	return out, nil
}
