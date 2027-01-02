package backup

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

type ImportParams struct {
	Path  string   `json:"path" required:"true" desc:"An export folder or .zip file"`
	Types []string `json:"types,omitempty" desc:"What to import: note, highlight, list, collection, reading_plan, document. Default: all that the export holds"`
}

type ImportResult struct {
	Created   map[string]int `json:"created"`
	Updated   map[string]int `json:"updated"`
	Unchanged map[string]int `json:"unchanged"`
}

func importData(ctx context.Context, env *command.Env, p ImportParams) (ImportResult, error) {
	if err := needStore(env); err != nil {
		return ImportResult{}, err
	}
	return store.Write[ImportResult](ctx, env.Store, "import.data", p)
}
