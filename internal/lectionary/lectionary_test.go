package lectionary

import (
	"slices"
	"testing"
)

func TestPassages(t *testing.T) {
	for text, want := range map[string][]string{
		"Psalm 122":                   {"Psalms 122"},
		"Psalm 80 or 80:1-7":          {"Psalms 80"},
		"Isaiah 1:1-9, 16-20":         {"Isaiah 1:1-9", "Isaiah 1:16-20"},
		"1 Corinthians 1:1-9":         {"1 Corinthians 1:1-9"},
		"Romans 8:1-11(12-17)":        {"Romans 8:1-11"},
		"Matthew 2:13-18; 3:1-2":      {"Matthew 2:13-18", "Matthew 3:1-2"},
		"Ecclesiasticus 3:2-7, 12-14": {"Sirach 3:2-7", "Sirach 3:12-14"},
		"The Canticle of Moses":       nil,
		"Psalm 33:(1-9)10-21":         {"Psalms 33:10-21"},
		"Isaiah 61:10—62:5":           {"Isaiah 61:10-62:5"},
	} {
		var got []string
		for _, r := range passages(text) {
			got = append(got, r.Display)
		}
		if !slices.Equal(got, want) {
			t.Errorf("%q: %v, want %v", text, got, want)
		}
	}
}
