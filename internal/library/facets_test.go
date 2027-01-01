package library

import (
	"path/filepath"
	"slices"
	"strings"
	"testing"
)

func TestScanSuggestsAndUserChoicesSurvive(t *testing.T) {
	r, env := setup(t)
	dir := t.TempDir()
	writeFile(t, filepath.Join(dir, "Commentaries", "romans.txt"), "Title: Commentary on Romans\nAuthor: John Calvin\n\nx")
	writeFile(t, filepath.Join(dir, "genesis.txt"), "Title: Commentary on Genesis\nAuthor: Gordon Wenham\n\nx")
	writeFile(t, filepath.Join(dir, "hope.txt"), "Title: Hope in Hard Times\nAuthor: Someone\n\nx")
	f, res := addAndScan(t, r, env, dir)
	if res.Typed != 2 {
		t.Fatalf("typed = %d, want 2", res.Typed)
	}
	var list ItemsResult
	must(t, r, env, "library.items", obj{}, &list)
	by := map[string]ItemSummary{}
	for _, it := range list.Items {
		by[it.Title] = it
	}
	rom := by["Commentary on Romans"]
	if rom.Type != TypeCommentaryN || rom.TypeBy != "auto" || !strings.Contains(rom.TypeReason, "Romans") {
		t.Fatalf("romans: %+v", rom)
	}
	if by["Commentary on Genesis"].Type != TypeCommentaryO || by["Hope in Hard Times"].Type != "" {
		t.Fatalf("others: %+v", by)
	}

	// Filters: by type, by "not set", by who set it.
	var some ItemsResult
	must(t, r, env, "library.items", obj{"type": TypeCommentaryN}, &some)
	if some.Total != 1 {
		t.Errorf("type filter total = %d", some.Total)
	}
	must(t, r, env, "library.items", obj{"type": "none"}, &some)
	if some.Total != 1 || some.Items[0].Title != "Hope in Hard Times" {
		t.Errorf("none filter: %+v", some)
	}
	must(t, r, env, "library.items", obj{"set_by": "auto"}, &some)
	if some.Total != 2 {
		t.Errorf("auto filter total = %d", some.Total)
	}

	// A bulk correction by the user wins, now and after a rescan and a redo.
	var set SetResult
	must(t, r, env, "facet.set", obj{"item_ids": []string{rom.ID, by["Hope in Hard Times"].ID}, "type": TypeSermons, "tradition": "Moravian"}, &set)
	if set.Updated != 2 {
		t.Fatalf("updated = %d", set.Updated)
	}
	writeFile(t, filepath.Join(dir, "another.txt"), "Title: Commentary on Mark\n\nx")
	must(t, r, env, "library.scan", obj{"folder_id": f.ID}, nil)
	must(t, r, env, "facet.suggest", obj{"redo": true}, nil)
	must(t, r, env, "library.items", obj{"type": TypeSermons, "set_by": "user"}, &some)
	if some.Total != 2 || some.Items[0].Tradition != "Moravian" || some.Items[0].TraditionBy != "user" {
		t.Fatalf("user choice lost: %+v", some)
	}
	var voc VocabularyResult
	must(t, r, env, "facet.vocabulary", nil, &voc)
	if !slices.Contains(voc.Traditions, "Moravian") || !slices.Contains(voc.Traditions, "Reformed") || len(voc.Types) != 14 {
		t.Errorf("vocabulary: %+v", voc)
	}

	// Back to automatic: the guess returns.
	must(t, r, env, "facet.set", obj{"item_ids": []string{rom.ID}, "type": ""}, nil)
	var it Item
	must(t, r, env, "library.item", obj{"id": rom.ID}, &it)
	var got Facet
	for _, fc := range it.Facets {
		if fc.Facet == "type" {
			got = fc
		}
	}
	if got.Value != TypeCommentaryN || got.Origin != "metadata" || got.Reason == "" || got.Confidence == 0 {
		t.Errorf("after reset: %+v", got)
	}
	if code(run(t, r, env, "facet.set", obj{"item_ids": []string{rom.ID}, "type": "Nonsense"}, nil)) != "bad_params" {
		t.Error("bad type accepted")
	}
}

func TestTraditionRules(t *testing.T) {
	r, env := setup(t)
	dir := t.TempDir()
	writeFile(t, filepath.Join(dir, "calvin.txt"), "Title: Institutes\nAuthor: John Calvin\n\nx")
	writeFile(t, filepath.Join(dir, "Anglican Texts", "prayer.txt"), "Title: Prayer Book\nAuthor: Cranmer\n\nx")
	writeFile(t, filepath.Join(dir, "other.txt"), "Title: Other\nAuthor: Nobody\n\nx")
	f, _ := addAndScan(t, r, env, dir)

	var rr RulesResult
	must(t, r, env, "facet.rules", obj{"action": "add", "field": "author", "text": "calvin", "value": "Reformed"}, &rr)
	must(t, r, env, "facet.rules", obj{"action": "add", "field": "folder", "text": "anglican", "value": "Anglican"}, &rr)
	if rr.Applied != 2 || len(rr.Rules) != 2 {
		t.Fatalf("rules: %+v", rr)
	}
	var list ItemsResult
	must(t, r, env, "library.items", obj{"tradition": "Reformed"}, &list)
	if list.Total != 1 || list.Items[0].TraditionBy != "auto" || !strings.Contains(list.Items[0].TraditionReason, "calvin") {
		t.Fatalf("reformed: %+v", list)
	}
	must(t, r, env, "library.items", obj{"tradition": "none"}, &list)
	if list.Total != 1 {
		t.Fatalf("untagged: %+v", list)
	}

	// Rules apply on scan to new books.
	writeFile(t, filepath.Join(dir, "calvin2.txt"), "Title: Commentaries\nAuthor: Jean Calvin\n\nx")
	must(t, r, env, "library.scan", obj{"folder_id": f.ID}, nil)
	must(t, r, env, "library.items", obj{"tradition": "Reformed"}, &list)
	if list.Total != 2 {
		t.Fatalf("after scan: %+v", list)
	}

	// A user's own tradition beats a rule; removing a rule takes its tags back.
	must(t, r, env, "facet.set", obj{"item_ids": []string{list.Items[0].ID}, "tradition": "Baptist"}, nil)
	must(t, r, env, "facet.rules", obj{"action": "apply"}, nil)
	must(t, r, env, "library.items", obj{"tradition": "Baptist"}, &list)
	if list.Total != 1 || list.Items[0].TraditionBy != "user" {
		t.Fatalf("user tradition: %+v", list)
	}
	calvin := "" // the two rules can share a millisecond, so their order is not fixed: find this one by its words
	for _, x := range rr.Rules {
		if x.Text == "calvin" {
			calvin = x.ID
		}
	}
	must(t, r, env, "facet.rules", obj{"action": "remove", "id": calvin}, &rr)
	must(t, r, env, "library.items", obj{"tradition": "Reformed"}, &list)
	if list.Total != 0 {
		t.Fatalf("removed rule kept tags: %+v", list)
	}
	if code(run(t, r, env, "facet.rules", obj{"action": "remove", "id": "nope"}, nil)) != "not_found" {
		t.Error("removing a missing rule")
	}
	if code(run(t, r, env, "facet.rules", obj{"action": "add", "field": "colour", "text": "x", "value": "y"}, nil)) != "bad_params" {
		t.Error("bad rule accepted")
	}

	var tr TraditionsResult
	must(t, r, env, "facet.traditions", obj{"action": "remove", "name": "Methodist"}, &tr)
	if slices.Contains(tr.Traditions, "Methodist") || !slices.Contains(tr.Traditions, "Anglican") {
		t.Errorf("traditions: %v", tr.Traditions)
	}
}
