package bible

import (
	"io"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
)

// The Open Scriptures Hebrew Lexicon (github.com/openscriptures/HebrewLexicon, CC BY 4.0; Brown, Driver and Briggs'
// own text is public domain) keeps the lexicon in BrownDriverBriggs.xml, entries with ids, and ties those ids to
// words and Strong's numbers in LexicalIndex.xml. The Rust core reads them (core/src/bible/lexicon.rs).

// ReadBDB reads the two files into lexicon entries: one for each word of the index that has an entry in BDB.
func ReadBDB(index, lexicon io.Reader) ([]Headword, error) {
	data, sizes, err := readFiles([]io.Reader{index, lexicon})
	if err != nil {
		return nil, err
	}
	var out []Headword
	err = biblecore.CallData(map[string]any{"op": "bdb", "sizes": sizes}, data, &out)
	return out, err
}
