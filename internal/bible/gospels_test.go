package bible

import (
	"slices"
	"testing"
)

func TestGospelParallels(t *testing.T) {
	e := setup(t)
	var got []Account
	e.must("bible.gospel_parallels", map[string]any{"ref": "Luke 9:12"}, &got)
	if len(got) != 1 || !slices.Contains(got[0].Others, "John 6:1-15") {
		t.Errorf("the feeding of the five thousand = %+v", got)
	}
	// Notes that only point to a passage about the same thing are not accounts of it.
	e.must("bible.gospel_parallels", map[string]any{"ref": "John 5:39-47"}, &got)
	if len(got) != 0 {
		t.Errorf("John 5 = %+v", got)
	}
}
