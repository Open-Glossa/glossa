package lectionary

import (
	"slices"
	"testing"

	"github.com/Perlsowisdom/glossa/internal/command/core"
	"github.com/Perlsowisdom/glossa/internal/corecmd"
	"github.com/Perlsowisdom/glossa/internal/verse"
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
		for _, r := range passages(t, text) {
			got = append(got, r.Display)
		}
		if !slices.Equal(got, want) {
			t.Errorf("%q: %v, want %v", text, got, want)
		}
	}
}

// passages is the verses lectionary.days would give for one reading.
func passages(t *testing.T, text string) []core.RefResult {
	var days []struct {
		Readings []struct {
			Passages []verse.Range `json:"passages"`
		} `json:"readings"`
	}
	sent := map[string]any{"days": []any{map[string]any{"date": "2026-01-01", "name": "x", "readings": []string{text}}}}
	if err := corecmd.Pure("core.lectionary.days", map[string]any{"reply": sent, "from": "2026-01-01", "to": "2026-01-01"}, &days); err != nil {
		t.Fatal(err)
	}
	var out []core.RefResult
	for _, r := range days[0].Readings[0].Passages {
		out = append(out, core.Ref(r))
	}
	return out
}
