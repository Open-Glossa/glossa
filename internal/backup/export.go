package backup

import (
	"context"
	"os"
	"time"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/command/core"
	"github.com/Perlsowisdom/glossa/internal/store"
)

type ExportParams struct {
	Path    string   `json:"path,omitempty" desc:"Where to write: a folder (an glossa-export-<date> folder is made inside it) or a file ending in .zip. Default: the exports folder in the data folder"`
	Types   []string `json:"types,omitempty" desc:"What to export: note, highlight, list, collection, reading_plan, document. Default: all"`
	History bool     `json:"history,omitempty" desc:"Also write the change history (history.jsonl)"`
}

type ExportResult struct {
	Path   string         `json:"path" desc:"The export folder or .zip file"`
	Counts map[string]int `json:"counts" desc:"Objects written, by type"`
	Bytes  int64          `json:"bytes,omitempty" desc:"Size of the .zip file"`
}

func exportData(ctx context.Context, env *command.Env, dataDir string, p ExportParams) (ExportResult, error) {
	if err := needStore(env); err != nil {
		return ExportResult{}, err
	}
	// The export reads a snapshot of the library, kept where only this user can read it.
	temp, err := os.MkdirTemp("", "glossa-export-")
	if err != nil {
		return ExportResult{}, err
	}
	defer os.RemoveAll(temp)
	return store.Read[ExportResult](ctx, env.Store, "export.data", map[string]any{
		"path": p.Path, "types": p.Types, "history": p.History, "data_dir": dataDir, "temp": temp,
		"at": now().UnixMilli(), "app_version": core.Version, "device": env.Store.Device(),
	})
}

var now = time.Now
