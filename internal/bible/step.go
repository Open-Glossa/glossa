package bible

import (
	"context"
	"io"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
)

// STEPBible data (github.com/STEPBible/STEPBible-Data, CC BY 4.0, Tyndale House Cambridge) is
// tab-separated text with explanatory headers. Word lines of the tagged texts start with a
// reference such as "Gen.1.1#01=L" (TAHOT, the Hebrew Old Testament, in English verse numbering,
// with the Hebrew numbering in brackets: "Psa.3.1(3.2)#01=L") or "Mat.1.1#01=NKO" (TAGNT, the Greek
// New Testament; the letters say which editions have the word). Lexicon lines start with an
// extended Strong's number such as "G0026" or "H0001G".

// StepText says which tagged text a file holds.
type StepText string

const (
	StepHebrew StepText = "tahot"
	StepGreek  StepText = "tagnt"
)

// StepVersion is the Version a TAHOT or TAGNT module is installed with. Version 1 (the Version left empty)
// kept only s, m and g on each word; "step-2" also keeps the transliteration (t), the lemma (l) and, for a
// Hebrew word with prefixes or suffixes, the word split at its "/" (u) and the Strong's number of each part (p).
// A module installed before that is "old": it still reads, but has no such lines (Meta.Interlinear).
// "step-3" decides which Greek words to keep from the Editions column (NA27 or NA28), and records the SBL
// edition: a word the SBL edition lacks has e="N", and a word only the SBL edition has is written as a <y>
// element, in the markup only (never in the verse's text), so the Nestle-Aland reading is unchanged for
// everything that does not ask for the SBL one (Meta.Editions).
const StepVersion = "step-3"

// stepVersionLines is the last version before step-3: it has the interlinear lines but not the SBL edition.
const stepVersionLines = "step-2"

// InstallSTEP makes one Bible module from STEPBible tagged-text files (TAHOT and/or TAGNT), read
// in order. Each word becomes a <w> element with its Strong's number, morphology and gloss, and the
// transliteration, lemma and word parts the interlinear display (docs/adr/0022) draws. The Rust
// core reads the files (core/src/bible/tables.rs).
func (l *Library) InstallSTEP(ctx context.Context, o InstallOptions, files []io.Reader) (Meta, []string, error) {
	o.Version = StepVersion
	data, sizes, err := readFiles(files)
	if err != nil {
		return Meta{}, nil, err
	}
	return l.finishCore(ctx, o, map[string]any{"op": "step", "sizes": sizes}, data)
}

// ReadSTEPLexicon reads a STEPBible brief lexicon (TBESH or TBESG). Each line becomes an entry
// keyed by its Strong's number. With meanings false only the gloss is kept, not the definition.
// The Rust core reads it (core/src/bible/lexicon.rs).
func ReadSTEPLexicon(r io.Reader, meanings bool) ([]Headword, error) {
	data, err := io.ReadAll(r)
	if err != nil {
		return nil, err
	}
	var out []Headword
	err = biblecore.CallData(map[string]any{"op": "step_lexicon", "meanings": meanings}, data, &out)
	return out, err
}
