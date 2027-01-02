package repos

import "github.com/Perlsowisdom/glossa/internal/bible/biblecore"

// defaultOrder is the order the user has not changed: the Free Use Bible API, CrossWire,
// STEPBible, then eBible.org. Every other source follows, in the order it was added.
var defaultOrder = []string{"helloao", "crosswire", "stepbible", "ebible"}

// ItemRef names an item in a catalogue.
type ItemRef struct {
	Source     string `json:"source"`
	SourceName string `json:"source_name,omitempty"`
	ID         string `json:"id"`
}

// normaliseOrder returns a complete source order: the IDs of order that name a source, once each,
// then the sources it misses (the default order first, then the rest as listed).
func normaliseOrder(order []string, srcs []Source) []string {
	known := map[string]bool{}
	for _, s := range srcs {
		known[s.ID] = true
	}
	out := make([]string, 0, len(srcs))
	seen := map[string]bool{}
	add := func(id string) {
		if known[id] && !seen[id] {
			seen[id] = true
			out = append(out, id)
		}
	}
	for _, id := range order {
		add(id)
	}
	for _, id := range defaultOrder {
		add(id)
	}
	for _, s := range srcs {
		add(s.ID)
	}
	return out
}

// sortSources returns srcs in the given order.
func sortSources(srcs []Source, order []string) []Source {
	by := map[string]Source{}
	for _, s := range srcs {
		by[s.ID] = s
	}
	out := make([]Source, 0, len(srcs))
	for _, id := range normaliseOrder(order, srcs) {
		out = append(out, by[id])
	}
	return out
}

// markDuplicates finds the items that a more preferred source also offers. order lists the source
// IDs, most preferred first. It returns, for each such item's index in items, the item that
// replaces it. Items of one source are never duplicates of each other, items with different
// abbreviations are never merged, and an installed item is never hidden
// (core/src/bible/catalogue.rs).
func markDuplicates(items []Item, order []string) map[int]ItemRef {
	type listed struct {
		Source       string `json:"source"`
		SourceName   string `json:"source_name"`
		ID           string `json:"id"`
		Kind         string `json:"kind"`
		Language     string `json:"language"`
		Abbreviation string `json:"abbreviation"`
		Name         string `json:"name"`
		Installed    bool   `json:"installed"`
	}
	in := make([]listed, len(items))
	for i, it := range items {
		in[i] = listed{it.Source, it.SourceName, it.ID, it.Kind, it.Language, it.Abbreviation, it.Name, it.Installed}
	}
	var found []struct {
		Index int `json:"index"`
		ItemRef
	}
	out := map[int]ItemRef{}
	if err := biblecore.Call(map[string]any{"op": "duplicates", "items": in, "order": order}, &found); err != nil {
		return out
	}
	for _, f := range found {
		out[f.Index] = f.ItemRef
	}
	return out
}
