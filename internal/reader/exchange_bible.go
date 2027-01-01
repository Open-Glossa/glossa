package reader

import (
	"context"
	"encoding/json"
	"strconv"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/bible"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// Bible highlights in a file: the core says which verses it needs, and they are read here from the installed Bible.

func (s *service) moduleMeta(ctx context.Context, env *command.Env, id string) (bible.Meta, bool) {
	for _, m := range s.moduleList(ctx, env) {
		if strings.EqualFold(m.ID, id) || strings.EqualFold(m.Abbreviation, id) {
			return m, true
		}
	}
	return bible.Meta{}, false
}

// moduleList is every installed Bible.
func (s *service) moduleList(ctx context.Context, env *command.Env) []bible.Meta {
	res, err := s.reg.Run(ctx, env, "bible.modules", []byte(`{}`))
	if err != nil {
		return nil
	}
	raw, _ := json.Marshal(res)
	var list []bible.Meta
	_ = json.Unmarshal(raw, &list)
	return list
}

// verseTexts adds the verses from..to of a Bible in English numbering to out, by verse ID; it adds nothing when the
// Bible does not have them or is not installed.
func (s *service) verseTexts(ctx context.Context, env *command.Env, module string, from, to verse.ID, out map[string]string) {
	if from > to {
		return
	}
	raw, _ := json.Marshal(map[string]any{"modules": []string{module}, "ref": verse.Range{Start: from, End: to}.String(), "versification": "english"})
	res, err := s.reg.Run(ctx, env, "bible.parallel", raw)
	if err != nil {
		return
	}
	b, _ := json.Marshal(res)
	var pr bible.ParallelResult
	if json.Unmarshal(b, &pr) != nil || len(pr.Columns) == 0 {
		return
	}
	for _, v := range pr.Columns[0].Verses {
		id := v.BaseID
		if id == 0 {
			id = v.ID
		}
		if v.Text = strings.Join(strings.Fields(v.Text), " "); v.Text != "" {
			out[strconv.Itoa(int(id))] = v.Text
		}
	}
}

func (s *service) exportBible(ctx context.Context, env *command.Env, module string) (ExportResult, error) {
	meta, ok := s.moduleMeta(ctx, env, module)
	if !ok {
		return ExportResult{}, command.Errorf("not_found", "no Bible module %q", module)
	}
	needs, err := store.Read[struct {
		Ranges [][2]verse.ID `json:"ranges"`
	}](ctx, env.Store, "exchange.bible_needs", map[string]any{})
	if err != nil {
		return ExportResult{}, err
	}
	texts := map[string]string{}
	for _, r := range needs.Ranges {
		s.verseTexts(ctx, env, meta.ID, r[0], r[1], texts)
	}
	return store.Read[ExportResult](ctx, env.Store, "exchange.export_bible",
		map[string]any{"module": meta, "texts": texts, "version": versionString()})
}
