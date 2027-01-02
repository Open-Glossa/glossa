package repos

import (
	"strings"

	"github.com/Perlsowisdom/glossa/internal/bible"
	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/licence"
)

// ccFromPage finds a Creative Commons licence link on a copyright page
// (core/src/bible/catalogue.rs).
func ccFromPage(page string) (licence.Licence, string, bool) {
	var found *struct {
		Licence licence.Licence `json:"licence"`
		Link    string          `json:"link"`
	}
	if err := biblecore.CallData(map[string]any{"op": "cc_from_page"}, []byte(page), &found); err != nil || found == nil {
		return licence.Licence{}, "", false
	}
	return found.Licence, found.Link, true
}

func must(t licence.Type, spdx string) licence.Licence { return bible.MustLicence(t, spdx) }

func firstNonEmpty(s ...string) string {
	for _, v := range s {
		if strings.TrimSpace(v) != "" {
			return strings.TrimSpace(v)
		}
	}
	return ""
}
