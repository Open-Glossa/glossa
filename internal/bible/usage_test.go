package bible

import (
	"context"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

const tagntUsage = "TAGNT test\n" +
	"Word & Type\tGreek\tEnglish translation\tdStrongs = Grammar\tDictionary form =  Gloss\tEditions\n" +
	"Jhn.1.1#01=NKO\tὁ (ho)\tthe\tG3588=T-NSM\tὁ=the\tNA28+NA27+SBL\n" +
	"Jhn.1.1#02=NKO\tλόγος (logos)\tWord\tG3056=N-NSM\tλόγος=word\tNA28+NA27+SBL\n" +
	"Jhn.1.1#03=NKO\tθεός (theos)\tGod\tG2316=N-NSM\tθεός=God\tNA28+NA27+SBL\n" +
	"Jhn.1.2#01=NKO\tὁ (ho)\tthe\tG3588=T-NSM\tὁ=the\tNA28+NA27+SBL\n" +
	"Jhn.1.2#02=NKO\tλόγος (logos)\tWord\tG3056=N-NSM\tλόγος=word\tNA28+NA27+SBL\n" +
	"Jhn.1.2#03=NKO\tθεός (theos)\tGod\tG2316=N-NSM\tθεός=God\tNA28+NA27+SBL\n" +
	"Jhn.1.3#01=NKO\tφῶς (phōs)\tlight\tG5457=N-NSN\tφῶς=light\tNA28+NA27+SBL\n" +
	"Rom.1.1#01=NKO\tθεός (theos)\tGod\tG2316=N-NSM\tθεός=God\tNA28+NA27+SBL\n"

func TestRepeatsAndSpread(t *testing.T) {
	lib := NewLibrary(t.TempDir())
	t.Cleanup(lib.Close)
	ctx := context.Background()
	o := InstallOptions{ID: "tagnt", Name: "tagnt", Source: "https://x/STEPBible-Data#TAGNT"}
	if _, _, err := lib.InstallSTEP(ctx, o, []io.Reader{strings.NewReader(tagntUsage)}); err != nil {
		t.Fatal(err)
	}
	c := cmds{lib}

	r, err := c.repeats(ctx, nil, RepeatsParams{Ref: "John 1"})
	if err != nil {
		t.Fatal(err)
	}
	// The article comes twice too, but says nothing; the rarer of two equally repeated words leads.
	var got []string
	for _, w := range r.Words {
		got = append(got, w.Lemma)
		if w.Count != 2 || len(w.Refs) != 2 {
			t.Errorf("%s: %d in %v", w.Lemma, w.Count, w.Refs)
		}
	}
	if strings.Join(got, " ") != "λόγος θεός" || len(r.Verses) != 3 || r.Verses[0].Words[0].Strong != "" || r.Verses[0].Words[1].Strong != "G3056" {
		t.Errorf("repeats = %v in %+v", got, r.Verses)
	}

	s, err := c.spread(ctx, nil, SpreadParams{Strong: "G2316"})
	if err != nil {
		t.Fatal(err)
	}
	if s.Count != 3 || s.Verses != 3 || len(s.Books) != 2 || s.Books[0].Count != 2 || s.Books[1].Count != 1 {
		t.Errorf("spread = %+v", s)
	}
	// λόγος shares two of its three verses, more than its two verses in four would by chance.
	if len(s.Companions) != 1 || s.Companions[0].Lemma != "λόγος" || s.Companions[0].Together != 2 {
		t.Errorf("companions = %+v", s.Companions)
	}
}

// The Berean and King James offered at first start carry Strong's numbers but no grammar codes that can be read,
// so counting them found nothing and said so as if the passage repeated no word.
func TestCountingAsksForATextWithGrammar(t *testing.T) {
	lib := NewLibrary(t.TempDir())
	t.Cleanup(lib.Close)
	ctx := context.Background()
	const kjv = `\id JHN Tagged` + "\n" + `\c 1` + "\n" + `\p` + "\n" + `\v 1 \w God|strong="G2316"\w* and \w God|strong="G2316"\w*` + "\n"
	path := filepath.Join(t.TempDir(), "jhn.usfm")
	if err := os.WriteFile(path, []byte(kjv), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, _, err := lib.Install(ctx, InstallOptions{ID: "kjv", Name: "kjv", Path: path}); err != nil {
		t.Fatal(err)
	}
	c := cmds{lib}
	if _, err := c.repeats(ctx, nil, RepeatsParams{Ref: "John 1"}); err == nil || !strings.Contains(err.Error(), "Hebrew or Greek text") {
		t.Errorf("repeats: %v", err)
	}
	if _, err := c.grammar(ctx, nil, GrammarParams{WordQuery: WordQuery{POS: "noun"}}); err == nil {
		t.Error("a search by part of speech needs grammar codes")
	}
	if r, err := c.grammar(ctx, nil, GrammarParams{WordQuery: WordQuery{Word: "G2316"}}); err != nil || len(r.Hits) != 1 {
		t.Errorf("a search by number still reads the tagged Bible: %+v, %v", r, err)
	}
}

// A Bible tagged with numbers only (the King James) names its repeated words from the lexicon.
func TestLexiconNamesAWord(t *testing.T) {
	lib := NewLibrary(t.TempDir())
	t.Cleanup(lib.Close)
	ctx := context.Background()
	heads, err := ReadSTEPLexicon(strings.NewReader(tbesgSample), true)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := lib.InstallHeadwords(ctx, InstallOptions{ID: "tbesg", Name: "Greek lexicon", Kind: KindLexicon}, heads); err != nil {
		t.Fatal(err)
	}
	c := cmds{lib}
	var known string
	for _, h := range []string{"G0026", "G26", "G2316", "G3056"} {
		if w := c.lexiconWord(ctx, h); w.Lemma != "" && w.Gloss != "" {
			known = w.Lemma
			break
		}
	}
	if known == "" || c.lexiconWord(ctx, "G9999").Lemma != "" {
		t.Errorf("lemma = %q", known)
	}
}
