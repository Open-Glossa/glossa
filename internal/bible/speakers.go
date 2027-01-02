package bible

// Who speaks in each verse. The Rust core holds the list and answers (core/src/bible/speakers.rs).

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// Speaker is one person or group who speaks.
type Speaker struct {
	Name    string `json:"name"`
	Verses  int    `json:"verses" desc:"Verses where they are quoted"`
	Letters bool   `json:"letters,omitempty" desc:"Their own letters or book count as their words too"`
}

type SpeakersParams struct {
	Q   string `json:"q,omitempty" desc:"Part of a name"`
	Ref string `json:"ref,omitempty" desc:"Only those who speak in this passage, e.g. \"John 4\""`
}

func speakers(_ context.Context, _ *command.Env, p SpeakersParams) ([]Speaker, error) {
	r := verse.Range{Start: 0, End: 999_999_999}
	if p.Ref != "" {
		var err error
		if r, err = parseRef(p.Ref); err != nil {
			return nil, err
		}
	}
	out := []Speaker{}
	err := biblecore.Call(map[string]any{"op": "speakers", "q": p.Q, "start": r.Start, "end": r.End}, &out)
	return out, err
}
