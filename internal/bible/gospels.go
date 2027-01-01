package bible

// The accounts the Gospels share. The Rust core holds the list (core/src/bible/gospels.rs).

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/command"
)

// Account is an event one passage tells and where else the Gospels tell it.
type Account struct {
	Title  string   `json:"title"`
	Here   string   `json:"here" desc:"The part of the passage that tells it"`
	Others []string `json:"others" desc:"The same account elsewhere"`
}

type GospelParallelsParams struct {
	Ref string `json:"ref" required:"true" desc:"A Gospel passage, e.g. \"Mark 6\", in English numbering"`
}

func gospelParallels(_ context.Context, _ *command.Env, p GospelParallelsParams) ([]Account, error) {
	r, err := parseRef(p.Ref)
	if err != nil {
		return nil, err
	}
	out := []Account{}
	err = biblecore.Call(map[string]any{"op": "gospel_parallels", "start": r.Start, "end": r.End}, &out)
	return out, err
}
