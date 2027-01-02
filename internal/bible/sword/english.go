package sword

import (
	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// Pair says that a verse in a SWORD numbering is a verse in Glossa's english numbering.
type Pair struct{ Module, English verse.ID }

// englishTable is worked out in the Rust core (core/src/bible/sword/english.rs), which describes how.
func (v *Versification) englishTable() (pairs []Pair, approximate []verse.ID) {
	var r struct {
		Pairs       []Pair
		Approximate []verse.ID
	}
	// The numbering is one of the built-in ones, so this cannot fail.
	if err := biblecore.Call(map[string]any{"op": "sword_english_map", "versification": v.Name}, &r); err != nil {
		panic(err)
	}
	return r.Pairs, r.Approximate
}

// EnglishMap lists the verses of this numbering whose english number differs from the one
// Glossa would guess without a table (the same number, or for the hebrew numbering
// verse.Convert). Installed modules store it in their versification_map table.
func (v *Versification) EnglishMap() []Pair {
	pairs, _ := v.englishTable()
	return pairs
}

// Approximate lists the chapters EnglishMap could not line up with the English numbering, as
// verse IDs of their first verse.
func (v *Versification) Approximate() []verse.ID {
	_, approximate := v.englishTable()
	return approximate
}
