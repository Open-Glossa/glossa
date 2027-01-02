package bible

import (
	"context"
	"fmt"
	"slices"
	"strconv"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// Reverse interlinear (docs/adr/0022, addendum for T108): for each Strong's-tagged word of an English Bible, the original
// word or words behind it. The match is by Strong's number against the installed STEPBible TAHOT or TAGNT verse at the
// same reference: the nth use of a number in the English verse goes with the nth use in the original. A Bible whose words
// carry the original word they translate (the Berean Standard Bible, T115a) is not guessed at: its alignment is used. Where no original
// text is installed, or nothing in it matches, an installed Strong's dictionary gives the lemma, transliteration and gloss,
// and failing that only the number is returned.

func registerReverse(r *command.Registry, c cmds) {
	r.Add(command.Define("bible.reverse", "For a Strong's-tagged Bible and a passage, give each tagged word's original-language "+
		"words (surface form, transliteration, lemma, grammar, gloss and word order), from the installed STEPBible Hebrew or Greek text, "+
		"or from a Strong's dictionary where that has nothing.", false, c.reverse))
	r.Add(command.Define("bible.strongcounts", "For a Bible with Strong's numbers (an English one, or the STEPBible Hebrew or Greek text) and one book, "+
		"how many times each Strong's number is used in the book. The interlinear's Reader's Edition uses it to hide helps for frequent words.", false, c.strongCounts))
}

type ReverseParams struct {
	Module string `json:"module" required:"true" desc:"A Bible with Strong's numbers (tagged in bible.modules)"`
	Ref    string `json:"ref" required:"true" desc:"A reference, e.g. \"Gen 1\" or \"John 1:1-3\", in the numbering given by versification"`

	Versification string `json:"versification,omitempty" desc:"Numbering of ref: english (default) or hebrew"`

	OriginalOld string `json:"original_old,omitempty" desc:"The installed Hebrew text (a module ID: STEPBible TAHOT or MACULA Hebrew) to take the Old Testament's original words from; empty for the default (TAHOT)"`
	OriginalNew string `json:"original_new,omitempty" desc:"The installed Greek text (a module ID: STEPBible TAGNT or a MACULA Greek text) to take the New Testament's original words from; empty for the default (TAGNT)"`
}

// preferred is the original text chosen for a testament (0 Old, 1 New).
func (p ReverseParams) preferred(testament int) string {
	if testament == 0 {
		return p.OriginalOld
	}
	return p.OriginalNew
}

// Original is one original-language word behind an English word.
type Original struct {
	Strong   string `json:"strong" desc:"The Strong's number the English word is tagged with that this word answers"`
	Text     string `json:"text,omitempty" desc:"The original word as written; empty when only a dictionary entry or the number is known"`
	Translit string `json:"translit,omitempty"`
	Lemma    string `json:"lemma,omitempty"`
	Morph    string `json:"morph,omitempty" desc:"Grammar code, as the source gives it"`
	Gloss    string `json:"gloss,omitempty" desc:"The original word's English gloss"`
	Order    int    `json:"order,omitempty" desc:"1-based position of the word in the original verse; 0 when there is no original text"`
}

// ReverseWord is one tagged English word of a verse.
type ReverseWord struct {
	Index     int        `json:"index" desc:"Which <w> element of the verse's markup this is, counting from 0 (every <w>, tagged or not)"`
	Originals []Original `json:"originals"`
}

type ReverseVerse struct {
	ID       verse.ID      `json:"id"`
	Original string        `json:"original,omitempty" desc:"The module the original words come from; empty when none has this verse"`
	Words    []ReverseWord `json:"words"`
}

type ReverseResult struct {
	Module string         `json:"module"`
	Ref    string         `json:"ref"`
	Verses []ReverseVerse `json:"verses"`
}

// taggedWord is a <w> element of a verse's markup, read by the Rust core, with the original words its
// Strong's numbers match (core/src/bible/study.rs).
type taggedWord struct {
	Attrs     map[string]string `json:"attrs"`
	Originals []Original        `json:"originals"`
}

// versePair is a verse's markup, and the original verse to match its words with, if any.
type versePair struct {
	Markup   string  `json:"markup"`
	Original *string `json:"original"`
}

// taggedWords lists the words of each verse, leaving out those in notes and headings (the display
// counts the same way).
func taggedWords(ctx context.Context, verses []versePair) ([][]taggedWord, error) {
	out := make([][]taggedWord, 0, len(verses))
	// A part at a time: a whole Bible's words in one answer is more memory than a phone has to spare.
	for part := range slices.Chunk(verses, partRows) {
		if err := ctx.Err(); err != nil {
			return nil, err
		}
		var got [][]taggedWord
		if err := biblecore.Call(map[string]any{"op": "words", "verses": part}, &got); err != nil {
			return nil, err
		}
		if len(got) != len(part) {
			return nil, fmt.Errorf("bible: the core answered for %d of %d verses", len(got), len(part))
		}
		out = append(out, got...)
	}
	return out, nil
}

// OriginalSuffixes are the endings of a module's Source (the dataset's item name after the "#") that mark an installed
// original-language text with the interlinear's word attributes, and the testament each is for.
var originalSuffixes = map[string]int{ // 0 Old Testament, 1 New Testament
	"#TAHOT": 0, "#MACULA-WLC": 0, "#TAGNT": 1, "#MACULA-SBLGNT": 1, "#MACULA-N1904": 1,
}

// OriginalTestament says whether a module is one of the installed original texts (STEPBible TAHOT or TAGNT, MACULA Hebrew
// or Greek) and for which testament: 0 the Old, 1 the New.
func OriginalTestament(m Meta) (int, bool) {
	if m.Kind != KindBible {
		return 0, false
	}
	for suf, t := range originalSuffixes {
		if strings.HasSuffix(m.Source, suf) {
			return t, true
		}
	}
	return 0, false
}

// originalModule picks the installed original text that holds a book: the Hebrew for the Old Testament, the Greek for the
// New. prefer is the module the person chose for that testament; it is used when it is installed and holds the book,
// and otherwise the STEPBible text is (as before), and failing that any other original text.
func (c cmds) originalModule(book int, prefer string) *Module {
	all, err := c.l.List()
	if err != nil {
		return nil
	}
	want := 1
	if book <= 39 {
		want = 0
	}
	osis := ""
	if b, ok := verse.BookByNumber(book); ok {
		osis = b.OSIS
	}
	var best *Module
	rank := func(m *Module) int { // higher is better
		switch {
		case prefer != "" && m.ID == prefer:
			return 4
		case strings.HasSuffix(m.Source, "#TAHOT") || strings.HasSuffix(m.Source, "#TAGNT"):
			if m.Version == StepVersion {
				return 3
			}
			return 2
		}
		return 1
	}
	for _, m := range all {
		if t, ok := OriginalTestament(m); !ok || t != want {
			continue
		}
		if osis != "" && len(m.Books) > 0 && !slices.Contains(m.Books, osis) {
			continue
		}
		mod, err := c.l.Get(m.ID)
		if err != nil {
			continue
		}
		if best == nil || rank(mod) > rank(best) {
			best = mod
		}
	}
	return best
}

func (c cmds) reverse(ctx context.Context, _ *command.Env, p ReverseParams) (ReverseResult, error) {
	m, err := c.module(p.Module)
	if err != nil {
		return ReverseResult{}, err
	}
	if !m.Tagged {
		return ReverseResult{}, command.Errorf("bad_params", "%s has no Strong's numbers, so it has no reverse interlinear", m.ID)
	}
	r, err := parseRef(p.Ref)
	if err != nil {
		return ReverseResult{}, err
	}
	vs, err := m.Read(ctx, m.ToModuleRange(ctx, r, system(p.Versification)))
	if err != nil {
		return ReverseResult{}, err
	}
	out := ReverseResult{Module: m.ID, Ref: r.String(), Verses: []ReverseVerse{}}
	plain := make([]versePair, len(vs))
	for i, v := range vs {
		plain[i] = versePair{Markup: v.Markup}
	}
	words, err := taggedWords(ctx, plain)
	if err != nil {
		return ReverseResult{}, err
	}
	// The original verses, one query for each text the passage needs, found by the verse's English-numbered ID.
	type src struct {
		mod   *Module
		verse map[verse.ID]string // markup
	}
	srcs := map[int]*src{} // by testament: 0 Old, 1 New
	// A verse whose words carry an alignment (the BSB's, docs/modules.md) needs no original text to be matched against.
	aligned := map[verse.ID]bool{}
	for i, v := range vs {
		for _, w := range words[i] {
			if w.Attrs[BSBAttrOrder] != "" {
				aligned[v.ID] = true
				break
			}
		}
	}
	for _, v := range vs {
		if aligned[v.ID] {
			continue
		}
		eng := m.FromModule(ctx, v.ID, verse.English)
		t := 0
		if eng.Book() >= 40 {
			t = 1
		}
		if srcs[t] == nil {
			srcs[t] = &src{mod: c.originalModule(eng.Book(), p.preferred(t))}
			srcs[t].verse = map[verse.ID]string{}
			if sm := srcs[t].mod; sm != nil {
				lo, hi := verse.ID(-1), verse.ID(0)
				for _, w := range vs {
					if aligned[w.ID] {
						continue
					}
					if e := m.FromModule(ctx, w.ID, verse.English); e.Book() < 40 == (t == 0) {
						id := sm.ToModule(ctx, e, verse.English)
						if lo < 0 || id < lo {
							lo = id
						}
						if id > hi {
							hi = id
						}
					}
				}
				ov, err := sm.Read(ctx, verse.Range{Start: lo, End: hi})
				if err != nil {
					return out, err
				}
				for _, o := range ov {
					srcs[t].verse[o.ID] = o.Markup
				}
			}
		}
	}
	// The original module of each verse that has one, whose words are then matched.
	sources := make([]string, len(vs))
	for i, v := range vs {
		eng := m.FromModule(ctx, v.ID, verse.English)
		t := 0
		if eng.Book() >= 40 {
			t = 1
		}
		if aligned[v.ID] {
			sources[i] = m.ID
		} else if s := srcs[t]; s != nil && s.mod != nil {
			if markup, ok := s.verse[s.mod.ToModule(ctx, eng, verse.English)]; ok && strings.Contains(markup, "<w") {
				plain[i].Original, sources[i] = &markup, s.mod.ID
			}
		}
	}
	if words, err = taggedWords(ctx, plain); err != nil {
		return ReverseResult{}, err
	}
	dict := &dictCache{c: c, ctx: ctx, seen: map[string]*Original{}}
	for i, v := range vs {
		rv := ReverseVerse{ID: v.ID, Original: sources[i], Words: []ReverseWord{}}
		for j, e := range words[i] {
			if o, ok := alignedOriginal(e, dict); ok {
				rv.Words = append(rv.Words, ReverseWord{Index: j, Originals: []Original{o}})
				continue
			}
			nums := strongsIn(e.Attrs["s"])
			if len(nums) == 0 {
				continue // a supplied word, or "and" folded into a Hebrew prefix: nothing to show
			}
			os := []Original{}
			if len(e.Originals) > 0 {
				os = e.Originals
			} else {
				for _, n := range nums {
					os = append(os, dict.get(n))
				}
			}
			rv.Words = append(rv.Words, ReverseWord{Index: j, Originals: os})
		}
		out.Verses = append(out.Verses, rv)
	}
	return out, nil
}

// alignedOriginal reads the original word an English word is aligned with (attributes o, ow, ot, om and s), for a module
// like the Berean Standard Bible whose words carry one. The lemma and gloss come from an installed Strong's dictionary.
func alignedOriginal(e taggedWord, dict *dictCache) (Original, bool) {
	n, err := strconv.Atoi(e.Attrs[BSBAttrOrder])
	if err != nil || n < 1 {
		return Original{}, false
	}
	o := Original{Strong: normStrong(e.Attrs["s"]), Text: e.Attrs[BSBAttrWord], Translit: e.Attrs[BSBAttrTranslit],
		Morph: e.Attrs[BSBAttrMorph], Order: n}
	if o.Strong != "" {
		d := dict.get(o.Strong)
		o.Lemma, o.Gloss = d.Lemma, d.Gloss
		if o.Translit == "" {
			o.Translit = d.Translit
		}
	}
	return o, true
}

// strongsIn lists the valid numbers in a word's s attribute.
func strongsIn(s string) []string {
	var out []string
	for _, n := range strings.Fields(s) {
		if k := normStrong(n); k != "" {
			out = append(out, k)
		}
	}
	return out
}

// dictCache looks numbers up in the installed Strong's dictionaries and lexicons, once for each number.
type dictCache struct {
	c    cmds
	ctx  context.Context
	mods []*Module
	done bool
	seen map[string]*Original
}

func (d *dictCache) get(n string) Original {
	if o, ok := d.seen[n]; ok {
		return *o
	}
	o := &Original{Strong: n}
	d.seen[n] = o
	if !d.done {
		d.done = true
		d.mods, _ = d.c.modulesOf(nil, KindDictionary, KindLexicon)
	}
	base := baseStrong(n)
	for _, m := range d.mods {
		var lemma, translit, gloss string
		err := m.db.QueryRowContext(d.ctx, `SELECT lemma, translit, gloss FROM entries
			WHERE strong = ? OR strong >= ? AND strong < ? ORDER BY strong LIMIT 1`, base, base+"A", base+"[").Scan(&lemma, &translit, &gloss)
		if err == nil && (lemma != "" || translit != "" || gloss != "") {
			o.Lemma, o.Translit, o.Gloss = lemma, translit, gloss
			break
		}
	}
	return *o
}

type StrongCountsParams struct {
	Module string `json:"module" required:"true" desc:"A Bible with Strong's numbers, or the STEPBible Hebrew or Greek text"`
	Book   string `json:"book" required:"true" desc:"A book, e.g. \"Gen\" or \"John\""`

	Versification string `json:"versification,omitempty" desc:"Numbering of book: english (default) or hebrew"`
}

type StrongCountsResult struct {
	Module string         `json:"module"`
	Book   string         `json:"book"`
	Counts map[string]int `json:"counts" desc:"Strong's number (without a letter suffix) to the number of words of the book tagged with it"`
}

// strongCounts counts the uses of each Strong's number in one book: every word counts once for each different number it
// carries (a Hebrew word counts for its own number and for each of its prefix and suffix parts).
func (c cmds) strongCounts(ctx context.Context, _ *command.Env, p StrongCountsParams) (StrongCountsResult, error) {
	m, err := c.module(p.Module)
	if err != nil {
		return StrongCountsResult{}, err
	}
	r, err := parseRef(p.Book)
	if err != nil {
		return StrongCountsResult{}, err
	}
	scope := m.ToModuleRange(ctx, r, system(p.Versification))
	out := StrongCountsResult{Module: m.ID, Book: r.String(), Counts: map[string]int{}}
	err = m.query(ctx, map[string]any{"op": "strong_counts", "start": scope.Start, "end": scope.End}, &out.Counts)
	return out, err
}
