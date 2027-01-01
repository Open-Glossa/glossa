package bible

import (
	"encoding/json"
	"errors"

	"github.com/Perlsowisdom/glossa/internal/verse"
)

// coreDoc reads source files in the Rust core (core/src/bible), which gathers them into one Doc.
func coreDoc(files []string, format string) (*Doc, error) {
	req, err := json.Marshal(map[string]any{"files": files, "format": format})
	if err != nil {
		return nil, err
	}
	var reply struct {
		OK *struct {
			Name     string
			Language string
			Warnings []string
			Verses   []struct {
				ID, End      verse.ID
				Text, Markup string
				Strongs      []string
			}
		}
		Err string
	}
	if err := json.Unmarshal([]byte(coreImport(string(req))), &reply); err != nil {
		return nil, err
	}
	if reply.OK == nil {
		return nil, errors.New(reply.Err)
	}
	d := &Doc{Name: reply.OK.Name, Language: reply.OK.Language, Warnings: reply.OK.Warnings}
	for _, v := range reply.OK.Verses {
		d.Verses = append(d.Verses, Verse{ID: v.ID, End: v.End, Text: v.Text, Markup: v.Markup, Strongs: v.Strongs})
	}
	return d, nil
}
