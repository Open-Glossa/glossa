package bible

// Who speaks in each verse. The Rust core holds the list and answers (core/src/bible/speakers.rs).

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// lookupSpeaker finds one person by the name as listed, or by its first part when only one fits, and returns the
// name as listed.
func lookupSpeaker(name string) (string, error) {
	var out string
	if err := biblecore.Call(map[string]any{"op": "speaker", "name": name}, &out); err != nil {
		return "", command.Errorf("bad_params", "%v", err)
	}
	return out, nil
}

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

// speakerSays says, for each span of verses (English numbering), whether the person speaks in it and whether that
// is certain.
func speakerSays(name string, spans [][2]verse.ID) (out [][2]bool, err error) {
	err = biblecore.Call(map[string]any{"op": "speaker_says", "name": name, "spans": spans}, &out)
	return out, err
}

// spokenHits keeps the hits where the person speaks. Words that may be theirs rank after those that are.
func spokenHits(ctx context.Context, m *Module, who string, hits []Hit) ([]Hit, error) {
	spans := make([][2]verse.ID, len(hits))
	for i, h := range hits {
		id := m.FromModule(ctx, h.ID, verse.English)
		end := id
		if h.End != 0 {
			end = m.FromModule(ctx, h.End, verse.English)
		}
		spans[i] = [2]verse.ID{id, end}
	}
	said, err := speakerSays(who, spans)
	if err != nil {
		return nil, err
	}
	kept, maybe := hits[:0:0], []Hit{}
	for i, h := range hits {
		ok, certain := said[i][0], said[i][1]
		if !ok {
			continue
		}
		if h.Maybe = !certain; certain {
			kept = append(kept, h)
		} else {
			maybe = append(maybe, h)
		}
	}
	return append(kept, maybe...), nil
}
