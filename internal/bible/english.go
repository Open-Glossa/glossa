package bible

import "context"

// LookupEnglish finds a lexicon's words by what they mean in English, or by how they are spelled in Latin letters,
// nearest first: "love" finds the words glossed "love" or "to love" before those that only mention it.
func (m *Module) LookupEnglish(ctx context.Context, english string, limit int) ([]Headword, error) {
	if VerseKeyed(m.Kind) {
		return nil, nil
	}
	out := []Headword{}
	err := m.query(ctx, map[string]any{"op": "lookup_english", "english": english, "limit": max(limit, 0)}, &out)
	return out, err
}
