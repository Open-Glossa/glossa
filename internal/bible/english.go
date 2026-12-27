package bible

import (
	"context"
	"slices"
	"strings"
	"unicode"
)

// LookupEnglish finds a lexicon's words by what they mean in English, or by how they are spelled in Latin letters,
// nearest first: "love" finds the words glossed "love" or "to love" before those that only mention it.
func (m *Module) LookupEnglish(ctx context.Context, english string, limit int) ([]Headword, error) {
	q := latin(english)
	if q == "" || VerseKeyed(m.Kind) {
		return nil, nil
	}
	rows, err := m.db.QueryContext(ctx, `SELECT key, strong, lemma, translit, morph, gloss, text, markup FROM entries
		WHERE strong != '' ORDER BY rowid`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	found := [3][]Headword{}
	for rows.Next() {
		var h Headword
		if err := rows.Scan(&h.Key, &h.Strong, &h.Lemma, &h.Translit, &h.Morph, &h.Gloss, &h.Text, &h.Markup); err != nil {
			return nil, err
		}
		if r := nearness(q, latin(h.Gloss), latin(h.Translit)); r >= 0 {
			found[r] = append(found[r], h)
		}
	}
	if err := rows.Err(); err != nil {
		return nil, err
	}
	rows.Close()
	out := slices.Concat(found[0], found[1], found[2])
	out = out[:min(len(out), limit)]
	for i := range out {
		if err := m.followLink(ctx, &out[i]); err != nil {
			return nil, err
		}
	}
	return out, nil
}

// nearness is 0 when the gloss is the word ("love", "to love") or the word spells the transliteration, 1 when the
// gloss starts with it, 2 when the gloss has it as a whole word, and -1 otherwise.
func nearness(q, gloss, translit string) int {
	bare := strings.TrimPrefix(gloss, "to ")
	switch {
	case bare == q || translit == q:
		return 0
	case strings.HasPrefix(bare, q+" "):
		return 1
	case strings.Contains(" "+gloss+" ", " "+q+" "):
		return 2
	}
	return -1
}

// latin keeps a text's letters and digits, without accents, breathing marks or punctuation.
func latin(s string) string {
	words := strings.FieldsFunc(fold(s), func(r rune) bool { return !unicode.IsDigit(r) && !unicode.Is(unicode.Latin, r) })
	return strings.Join(words, " ")
}
