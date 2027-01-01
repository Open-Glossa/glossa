package bible

import (
	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// coreDoc reads source files in the Rust core (core/src/bible), which gathers them into one Doc.
func coreDoc(files []string, format string) (*Doc, error) {
	var r struct {
		Name     string
		Language string
		Warnings []string
		Verses   []struct {
			ID, End      verse.ID
			Text, Markup string
			Strongs      []string
		}
	}
	if err := biblecore.Call(map[string]any{"op": "import", "files": files, "format": format}, &r); err != nil {
		return nil, err
	}
	d := &Doc{Name: r.Name, Language: r.Language, Warnings: r.Warnings}
	for _, v := range r.Verses {
		d.Verses = append(d.Verses, Verse{ID: v.ID, End: v.End, Text: v.Text, Markup: v.Markup, Strongs: v.Strongs})
	}
	return d, nil
}
