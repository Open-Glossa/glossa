package repos

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/Perlsowisdom/glossa/internal/bible"
	"github.com/Perlsowisdom/glossa/internal/bible/sword/swordtest"
)

// addReferenceFiles serves a tiny SWORD commentary and Strong's dictionary, STEPBible files and
// the cross-references, in the published layouts.
func addReferenceFiles(t *testing.T, f *fake) {
	t.Helper()
	com := t.TempDir()
	if err := swordtest.ZText(com, map[swordtest.Key]string{swordtest.K(43, 3, 16): "God's love for the world."}); err != nil {
		t.Fatal(err)
	}
	for _, n := range []string{"nt.bzs", "nt.bzv", "nt.bzz"} {
		data, _ := os.ReadFile(filepath.Join(com, n))
		f.files["/sword/raw/modules/comments/zcom/tinycom/"+n] = data
	}
	dict := t.TempDir()
	if err := swordtest.ZLD(dict, "dict", [][2]string{{"00000", "<entryFree>Introduction</entryFree>"},
		{"00026", `<entryFree n="26"><orth>ἀγάπη</orth> <def>love</def></entryFree>`}}); err != nil {
		t.Fatal(err)
	}
	for _, ext := range []string{".idx", ".dat", ".zdx", ".zdt"} {
		data, _ := os.ReadFile(filepath.Join(dict, "dict"+ext))
		f.files["/sword/raw/modules/lexdict/zld/dict/dict"+ext] = data
	}
	lexicon := "header\nG0026\tG0026 =\tG0026\tἀγάπη\tagapē\tG:N-F\tlove\t<b>ἀγάπη</b>, love\n"
	text := "Jhn.3.16#01=NKO\tἠγάπησεν (ēgapēsen)\tloved\tG0025=V-AAI-3S\tἀγαπάω=to love\n"
	f.files["/ob/books.json"] = []byte(`{"books":[{"id":"JHN","numberOfChapters":1}]}`)
	f.files["/ob/JHN/1.json"] = []byte(`{"book":{"id":"JHN"},"chapter":{"number":3,"content":[{"verse":16,"references":[` +
		`{"book":"ROM","chapter":5,"verse":8,"score":10},{"book":"HEB","chapter":6,"verse":20,"endVerse":3,"score":5}]}]}}`)
	for _, d := range datasets {
		for i, name := range d.files {
			body := ""
			switch {
			case d.id == "TBESG" || d.id == "TBESH":
				body = lexicon
			case d.id == "TAGNT" && i == 0:
				body = text
			case d.id == "BSB":
				data, err := os.ReadFile("../testdata/bsb_tables_sample.tsv")
				if err != nil {
					t.Fatal(err)
				}
				f.files["/berean/"+name] = data
				continue
			}
			f.files["/step/"+name] = []byte(body)
		}
	}
}

func TestInstallBSB(t *testing.T) {
	e := setup(t)
	e.enable()
	it := e.item("berean", "BSB")
	if it.Licence.Type != "public_domain" || it.Licence.Origin != "file" || !strings.Contains(it.Rights, "dedicated to the public domain") ||
		!strings.Contains(it.Licence.Attribution, "Berean Standard Bible") {
		t.Fatalf("licence shown before the install: %+v / %s", it.Licence, it.Rights)
	}
	var res GetResult
	e.must("bible.get", map[string]any{"source": "berean", "item": "BSB", "accept_licence": true}, &res)
	if res.Module == nil || res.Module.Language != "en" || res.Module.Versification != "english" || res.Module.Licence.Type != "public_domain" {
		t.Fatalf("module: %+v", res.Module)
	}
	var rev bible.ReverseResult
	e.must("bible.reverse", map[string]any{"module": "bsb", "ref": "John 1:1"}, &rev)
	if len(rev.Verses) != 1 || len(rev.Verses[0].Words) != 16 || rev.Verses[0].Words[1].Originals[0].Strong != "G746" {
		t.Errorf("reverse interlinear: %+v", rev)
	}
}

func TestInstallReferenceWorks(t *testing.T) {
	e := setup(t)
	e.enable()
	for _, tc := range []struct{ source, item, kind string }{
		{"crosswire", "TinyCom", bible.KindCommentary},
		{"crosswire", "Dict", bible.KindLexicon},
		{"stepbible", "TAGNT", bible.KindBible},
		{"stepbible", "TBESG", bible.KindLexicon},
		{"openbible", "cross-references", bible.KindCrossRef},
	} {
		var res GetResult
		e.must("bible.get", map[string]any{"source": tc.source, "item": tc.item, "accept_licence": true}, &res)
		if res.Module == nil || res.Module.Kind != tc.kind {
			t.Fatalf("%s: %+v", tc.item, res.Module)
		}
		if it := e.item(tc.source, tc.item); !it.Installed {
			t.Errorf("%s not marked installed", tc.item)
		}
	}
	var refs bible.ForPassageResult
	e.must("reference.for_passage", map[string]any{"ref": "John 3:16"}, &refs)
	if len(refs.Commentaries) != 1 || len(refs.CrossRefs) != 2 || refs.CrossRefs[0].To != "Rom.5.8" {
		t.Errorf("for passage: %+v", refs)
	}
	var entries []bible.LookupEntry
	e.must("lexicon.lookup", map[string]any{"strong": "G26"}, &entries)
	if len(entries) != 2 || entries[0].Lemma != "ἀγάπη" {
		t.Errorf("lookup: %+v", entries)
	}
	var study bible.WordStudyResult
	e.must("word.study", map[string]any{"strong": "G25"}, &study)
	if study.Occurrences != 1 || study.Bibles[0].Module != "tagnt" {
		t.Errorf("study: %+v", study)
	}
	tags := e.item("stepbible", "TAGNT")
	if tags.Licence.SPDX != "CC-BY-4.0" || !strings.Contains(tags.Licence.Attribution, "STEPBible") {
		t.Errorf("licence: %+v", tags.Licence)
	}
	if left, _ := filepath.Glob(filepath.Join(os.Getenv("TMP"), "glossa-*")); len(left) != 0 {
		t.Errorf("temporary files left: %v", left)
	}
}

// Copies installed before a source moved or was removed: the cross-references stay the installed item, and the SBL
// source disappears from a saved list without touching the library.
func TestEarlierInstalls(t *testing.T) {
	e := setup(t)
	e.enable()
	if _, _, err := e.lib.InstallCrossRefs(context.Background(), bible.InstallOptions{ID: "cross-references", Name: "Cross-references",
		Source: "https://a.openbible.info/data#cross-references"}, strings.NewReader("John.3.16\tRom.5.8\t10\n"), 25); err != nil {
		t.Fatal(err)
	}
	if it := e.item("openbible", "cross-references"); !it.Installed || it.Module != "cross-references" {
		t.Errorf("earlier copy: %+v", it)
	}
	e.must("bible.get", map[string]any{"source": "openbible", "item": "cross-references", "accept_licence": true, "replace": true}, nil)
	if ms, err := e.lib.List(); err != nil || len(ms) != 1 || ms[0].ID != "cross-references" {
		t.Errorf("modules after replacing: %+v %v", ms, err)
	}
	s := New(t.TempDir(), e.lib)
	if err := os.WriteFile(s.statePath(), []byte(`{"sources":[{"id":"sblgnt","kind":"data"},{"id":"openbible","kind":"data","url":"old"}]}`), 0o644); err != nil {
		t.Fatal(err)
	}
	st, err := s.load()
	if err != nil {
		t.Fatal(err)
	}
	if hasSource(st.Sources, "sblgnt") || st.Sources[0].URL != DefaultOpenBible {
		t.Errorf("saved sources: %+v", st.Sources)
	}
}
