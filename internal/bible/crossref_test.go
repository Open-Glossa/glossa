package bible

import (
	"strings"
	"testing"
)

// The open-cross-ref dataset leaves out a range's last chapter.
func TestCrossRefLines(t *testing.T) {
	in := `{"book":{"id":"GEN"},"chapter":{"number":19,"content":[{"verse":38,"references":[` +
		`{"book":"JDG","chapter":10,"verse":6,"endVerse":40,"score":1},` +
		`{"book":"HEB","chapter":6,"verse":20,"endVerse":3,"score":2},` +
		`{"book":"JHN","chapter":1,"verse":1,"endVerse":3,"score":3}]}]}}`
	var out strings.Builder
	if err := CrossRefLines(strings.NewReader(in), &out); err != nil {
		t.Fatal(err)
	}
	want := "Gen.19.38\tJudg.10.6-Judg.11.40\t1\n" + // listed: a chapter further on
		"Gen.19.38\tHeb.6.20-Heb.7.3\t2\n" + // ends before it starts: the next chapter
		"Gen.19.38\tJohn.1.1-John.1.3\t3\n"
	if out.String() != want {
		t.Errorf("lines:\n%s", out.String())
	}
}
