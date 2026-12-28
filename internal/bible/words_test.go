package bible

import (
	"testing"
)

// Word data is tied to a text it did not come from: supplied words are bracketed, the order differs from the
// original's, a phrase may be missing, and notes must not be matched or changed.
func TestAlignWords(t *testing.T) {
	markup := `<h>The Word</h><p/>The Word became flesh. <f>Or the flesh became</f>He dwelt among us.`
	got, found, wanted := alignWords(markup, "", []AlignedWord{
		{Phrase: "became", Place: 2, Order: 2, Text: "ἐγένετο", Strong: "G1096"},
		{Phrase: "[The] Word", Place: 1, Order: 1, Text: "Λόγος", Strong: "G3056"},
		{Phrase: "flesh", Place: 3, Order: 3, Text: "σὰρξ", Strong: "G4561"},
		{Phrase: "", Place: 4, Order: 4, Text: "τὴν"},
		{Phrase: "absent", Place: 5, Order: 5},
		{Phrase: "dwelt", Place: 6, Order: 6, Strong: "G4637"},
	})
	want := `<h>The Word</h><p/><w s="G3056" o="1" ow="Λόγος">The Word</w> <w s="G1096" o="2" ow="ἐγένετο">became</w> ` +
		`<w s="G4561" o="3" ow="σὰρξ">flesh</w>. <f>Or the flesh became</f>He <w s="G4637" o="6">dwelt</w> among us.`
	if got != want || found != 4 || wanted != 5 {
		t.Errorf("%d of %d:\n%s\nwant\n%s", found, wanted, got, want)
	}
}
