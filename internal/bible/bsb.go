package bible

import (
	"context"
	"io"
)

// The Berean Standard Bible translation tables (bereanbible.com/bsb_tables.tsv, public domain since 30 April 2023;
// docs/sources/bsb-tables.md) give one row for each phrase of the BSB, in English order, with the original word it
// translates: the word, its transliteration, its parsing, its Strong's number and its place in the original text. That is
// a true alignment, so the installed module's words say which original word each one translates, not just which number.
//
// The columns used (the first row names them): 0 Heb Sort, 1 Greek Sort (the word's place in the whole Hebrew or Greek
// text; the other column is 0 or 999999), 4 Language (Hebrew, Aramaic or Greek), 5 the original word, 7 transliteration,
// 8 parsing, 10 Strong's number in Hebrew, 11 in Greek, 12 the verse ("Genesis 1:1", on a verse's first row only),
// 13 heading, 15 paragraph, 17 text before, 18 the BSB phrase, 19 punctuation after, 20 closing quote, 21 footnote,
// 22 text at the end. A row whose phrase is "-", ". . ." or "vvv" is an original word the BSB does not translate there.

// BSBVersion is the Version a module made by InstallBSB has.
const BSBVersion = "bsb-1"

// The attributes of a <w> element of such a module, besides s (the Strong's number of the original word, H7225 or G1722):
//
//	o   the original word's place in its verse, counting from 1 (the words the tables list for the verse, in original order)
//	ow  the original word as written
//	ot  its transliteration
//	om  its parsing, as the tables give it
const (
	BSBAttrOrder    = "o"
	BSBAttrWord     = "ow"
	BSBAttrTranslit = "ot"
	BSBAttrMorph    = "om"
)

// InstallBSB makes one English Bible module from the translation tables file, which the Rust core
// reads (core/src/bible/tables.rs).
func (l *Library) InstallBSB(ctx context.Context, o InstallOptions, r io.Reader) (Meta, []string, error) {
	o.Version = BSBVersion
	data, err := io.ReadAll(r)
	if err != nil {
		return Meta{}, nil, err
	}
	return l.finishCore(ctx, o, map[string]any{"op": "bsb"}, data)
}
