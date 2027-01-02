package meaning

import (
	"strings"

	"github.com/Perlsowisdom/glossa/internal/bible"
)

// baseBible is the Bible whose fingerprints stand for every translation: the one named, or the first English one.
func (s *Service) baseBible(id string) (string, error) {
	if id != "" || s.Bibles == nil {
		return id, nil
	}
	metas, err := s.Bibles.List()
	if err != nil {
		return "", err
	}
	for _, m := range metas {
		if _, orig := bible.OriginalTestament(m); m.Kind == bible.KindBible && !orig && strings.HasPrefix(m.Language, "en") {
			return m.ID, nil
		}
	}
	return "", nil
}

// noteLabel is a note's title, or the start of its text when it has none.
func noteLabel(title, body string) string {
	if strings.TrimSpace(title) != "" {
		return title
	}
	body = strings.Join(strings.Fields(body), " ")
	if r := []rune(body); len(r) > 80 {
		return string(r[:80]) + "…"
	}
	return body
}
