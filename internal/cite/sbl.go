package cite

import (
	"strings"

	"github.com/Perlsowisdom/glossa/internal/csl"
)

// Passage reads a typed reference (Rom 8:28-30, John 3) and writes it with the SBL book
// abbreviation: "Rom 8:28-30". The second result is false when it is not a reference.
func Passage(ref string) (string, bool) {
	var got *string
	if err := csl.AskCite("passage", nil, map[string]any{"text": ref}, &got); err != nil || got == nil {
		return "", false
	}
	return *got, true
}

func normalSpace(s string) string { return strings.Join(strings.Fields(s), " ") }
