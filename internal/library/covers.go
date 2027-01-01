package library

import (
	"context"
	"path/filepath"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// coverDir is the local-only folder of cached thumbnails; empty until RegisterCovers is called.
var coverDir string

// RegisterCovers adds library.cover. Thumbnails are cached in dataDir/covers and never synced.
func RegisterCovers(r *command.Registry, dataDir string) {
	coverDir = filepath.Join(dataDir, "covers")
	r.Add(command.Define("library.cover", "Get a small picture of a book's cover, as an image data URL, "+
		"or none when the book has no cover.", false, cover))
}

// CoverParams selects a book and a thumbnail size.
type CoverParams struct {
	ItemID string `json:"item_id" required:"true" desc:"The id of the book"`
	Size   int    `json:"size,omitempty" desc:"Height in pixels (default 300)"`
}

// CoverResult is a thumbnail or a note that there is none.
type CoverResult struct {
	None    bool   `json:"none,omitempty"`
	DataURL string `json:"data_url,omitempty" desc:"data:image/jpeg;base64,..."`
}

func cover(ctx context.Context, env *command.Env, p CoverParams) (CoverResult, error) {
	if err := needStore(env); err != nil {
		return CoverResult{}, err
	}
	if coverDir == "" {
		return CoverResult{None: true}, nil
	}
	folders, err := online(ctx, env.Store)
	if err != nil {
		return CoverResult{}, err
	}
	return store.Read[CoverResult](ctx, env.Store, "library.cover_of", map[string]any{
		"item_id": p.ItemID, "size": p.Size, "dir": coverDir, "folders": folders})
}

// pruneCovers removes thumbnails whose book is gone.
func pruneCovers(ctx context.Context, s *store.Store) {
	if coverDir == "" {
		return
	}
	// What is left behind is only a cached picture, so a failure is not the scan's.
	_ = s.ReadCommand(ctx, "library.prune_covers", map[string]any{"dir": coverDir}, nil)
}
