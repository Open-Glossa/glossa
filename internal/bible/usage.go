package bible

import (
	"context"
	"math"
	"slices"
	"sort"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// bible.repeats and bible.spread count the words of the original texts: which ones come back in a passage, and
// where in the Bible one word is used and in what company. They read the installed modules, so need no index.

func registerUsage(r *command.Registry, c cmds) {
	r.Add(command.Define("bible.repeats", "For a passage, list the Greek or Hebrew words that come more than once in it, "+
		"with each verse's words marked. Small words such as articles, prepositions and pronouns are left out.", false, c.repeats))
	r.Add(command.Define("bible.spread", "For a Greek or Hebrew word, count it in each book of its testament and by group of "+
		"books or writer, and list the words that share its verses unusually often.", false, c.spread))
}

const (
	maxRepeatVerses = 400
	maxRepeats      = 200
	maxCompanions   = 12
)

// lexeme is the word itself within a tagged original word: a Hebrew word's prefixes and suffixes are set aside.
type lexeme struct {
	strong, lemma, translit, gloss string
	content                        bool // a noun, verb, adjective or adverb: a word that says something
}

// The verb "to be" comes back in nearly every passage and says nothing about its shape.
var toBe = map[string]bool{"G1510": true, "H1961": true}

func lexemeOf(w markupWord) lexeme {
	strong := baseStrong(normStrong(firstField(w.attrs["s"])))
	at := 0
	for i, p := range strings.Split(w.attrs["p"], "/") {
		if baseStrong(normStrong(p)) == strong {
			at = i
			break
		}
	}
	part := func(s string) string {
		ps := strings.Split(s, "/")
		if at < len(ps) {
			return strings.TrimSpace(ps[at])
		}
		return strings.TrimSpace(s)
	}
	l := lexeme{strong: strong, lemma: w.attrs["l"], translit: strings.ReplaceAll(part(w.attrs["t"]), ".", ""),
		gloss: strings.Trim(part(w.attrs["g"]), " ,.;:!?·")}
	if parts := parseMorph(w.attrs["m"]); len(parts) > 0 && strong != "" && !toBe[strong] {
		switch parts[min(at, len(parts)-1)].pos {
		case "noun", "verb", "adjective", "adverb":
			l.content = true
		}
	}
	return l
}

func firstField(s string) string {
	if f := strings.Fields(s); len(f) > 0 {
		return f[0]
	}
	return ""
}

// glosses keeps the English given to each word where it stands, to name it by the commonest.
type glosses map[string]map[string]int

func (g glosses) add(l lexeme) {
	if l.gloss == "" || strings.ContainsAny(l.gloss, "<[") {
		return
	}
	if g[l.strong] == nil {
		g[l.strong] = map[string]int{}
	}
	g[l.strong][strings.ToLower(l.gloss)]++
}

func (g glosses) best(strong string) string {
	best, n := "", 0
	for s, c := range g[strong] {
		if c > n || c == n && s < best {
			best, n = s, c
		}
	}
	return best
}

// lexiconGloss is the installed lexicon's short meaning of a word, or "".
func (c cmds) lexiconGloss(ctx context.Context, strong string) string {
	return c.lexiconWord(ctx, strong).Gloss
}

// lexiconWord is the installed lexicons' headword for a Strong's number, each part from the first that has it.
func (c cmds) lexiconWord(ctx context.Context, strong string) (out Headword) {
	mods, err := c.modulesOf(nil, KindLexicon)
	if err != nil {
		return out
	}
	for _, m := range mods {
		es, err := m.Lookup(ctx, strong, "", 1)
		if err != nil || len(es) == 0 {
			continue
		}
		if out.Lemma == "" {
			out.Lemma, out.Translit = es[0].Lemma, es[0].Translit
		}
		if out.Gloss == "" {
			out.Gloss = es[0].Gloss
		}
	}
	return out
}

type RepeatsParams struct {
	Ref           string `json:"ref" required:"true" desc:"The passage, e.g. \"Rom 8\" or \"Ps 1:1-6\""`
	Versification string `json:"versification,omitempty" desc:"Numbering of ref: english (default) or hebrew"`
}

type RepeatedWord struct {
	Strong   string   `json:"strong"`
	Lemma    string   `json:"lemma,omitempty"`
	Translit string   `json:"translit,omitempty"`
	Gloss    string   `json:"gloss,omitempty"`
	Count    int      `json:"count" desc:"Times in the passage"`
	Refs     []string `json:"refs" desc:"The verses it is in"`
	InBooks  int      `json:"in_books" desc:"Times in the whole of the books the passage is from"`
}

type PassageWord struct {
	Text   string `json:"text"`
	Gloss  string `json:"gloss,omitempty"`
	Strong string `json:"strong,omitempty" desc:"Set when the word is one of the repeated ones"`
}

type PassageVerse struct {
	Module string        `json:"module"`
	ID     verse.ID      `json:"id"`
	Ref    string        `json:"ref"`
	Text   string        `json:"text"`
	Words  []PassageWord `json:"words"`
}

type RepeatsResult struct {
	Words  []RepeatedWord `json:"words" desc:"Most repeated first; of two as frequent, the one rarer in the book first"`
	Verses []PassageVerse `json:"verses"`
}

func (c cmds) repeats(ctx context.Context, _ *command.Env, p RepeatsParams) (RepeatsResult, error) {
	out := RepeatsResult{Words: []RepeatedWord{}, Verses: []PassageVerse{}}
	r, err := parseRef(p.Ref)
	if err != nil {
		return out, err
	}
	testament := -1
	if old := r.Start.Book() < firstNewBook; old == (r.End.Book() < firstNewBook) {
		testament = 1
		if old {
			testament = 0
		}
	}
	ids, err := c.grammarModules(testament, true)
	if err != nil {
		return out, err
	}
	seen := map[string]*RepeatedWord{}
	books := map[int]bool{}
	english := glosses{}
	var order []string
	var modules []*Module
	for _, id := range ids {
		m, err := c.module(id)
		if err != nil {
			return out, err
		}
		modules = append(modules, m)
		vs, err := m.Read(ctx, m.ToModuleRange(ctx, r, system(p.Versification)))
		if err != nil {
			return out, command.Errorf("failed", "%s: %v", id, err)
		}
		if len(out.Verses)+len(vs) > maxRepeatVerses {
			return out, command.Errorf("bad_params", "bible.repeats: choose a passage of at most %d verses", maxRepeatVerses)
		}
		for _, v := range vs {
			ref := m.FromModule(ctx, v.ID, system(p.Versification)).String()
			pv := PassageVerse{Module: m.ID, ID: v.ID, Ref: ref, Text: v.Text, Words: []PassageWord{}}
			books[v.ID.Book()] = true
			for _, w := range wordsOf(v.Markup) {
				l := lexemeOf(w)
				pw := PassageWord{Text: w.text, Gloss: w.attrs["g"]}
				if l.content {
					pw.Strong, pw.Gloss = l.strong, l.gloss
					english.add(l)
					rw := seen[l.strong]
					if rw == nil {
						rw = &RepeatedWord{Strong: l.strong, Lemma: l.lemma, Translit: l.translit}
						seen[l.strong] = rw
						order = append(order, l.strong)
					}
					rw.Count++
					if len(rw.Refs) == 0 || rw.Refs[len(rw.Refs)-1] != ref {
						rw.Refs = append(rw.Refs, ref)
					}
				}
				pv.Words = append(pv.Words, pw)
			}
			out.Verses = append(out.Verses, pv)
		}
	}
	for _, m := range modules {
		for b := range books {
			start := verse.ID(b * 1_000_000)
			err := m.eachVerse(ctx, verse.Range{Start: start, End: start + 999_999}, func(_ verse.ID, words []markupWord) {
				for _, w := range words {
					if rw := seen[lexemeOf(w).strong]; rw != nil {
						rw.InBooks++
					}
				}
			})
			if err != nil {
				return out, command.Errorf("failed", "%s: %v", m.ID, err)
			}
		}
	}
	for _, s := range order {
		if w := seen[s]; w.Count > 1 {
			head := c.lexiconWord(ctx, s)
			if w.Lemma == "" { // a Bible with numbers only, such as the King James
				w.Lemma, w.Translit = head.Lemma, head.Translit
			}
			if w.Gloss = head.Gloss; w.Gloss == "" {
				w.Gloss = english.best(s)
			}
			out.Words = append(out.Words, *w)
		}
	}
	sort.SliceStable(out.Words, func(i, j int) bool {
		a, b := out.Words[i], out.Words[j]
		if a.Count != b.Count {
			return a.Count > b.Count
		}
		return a.InBooks < b.InBooks
	})
	if len(out.Words) > maxRepeats {
		out.Words = out.Words[:maxRepeats]
	}
	listed := map[string]bool{}
	for _, w := range out.Words {
		listed[w.Strong] = true
	}
	for _, v := range out.Verses {
		for i := range v.Words {
			if !listed[v.Words[i].Strong] {
				v.Words[i].Strong = ""
			}
		}
	}
	return out, nil
}

const firstNewBook = 40

// eachVerse calls f with the words of each verse in r.
func (m *Module) eachVerse(ctx context.Context, r verse.Range, f func(verse.ID, []markupWord)) error {
	rows, err := m.db.QueryContext(ctx, `SELECT id, markup FROM verses WHERE id <= ? AND end_id >= ? ORDER BY id`,
		int64(r.End), int64(r.Start))
	if err != nil {
		return err
	}
	defer rows.Close()
	for rows.Next() {
		var id verse.ID
		var markup string
		if err := rows.Scan(&id, &markup); err != nil {
			return err
		}
		f(id, wordsOf(markup))
	}
	return rows.Err()
}

type SpreadParams struct {
	Strong string `json:"strong" required:"true" desc:"The word's Strong's number, e.g. G26 or H2617"`
}

type SpreadCount struct {
	Book  string `json:"book,omitempty" desc:"OSIS ID; empty for a group"`
	Name  string `json:"name"`
	Count int    `json:"count" desc:"Times the word is used"`
	Total int    `json:"total" desc:"All the words there, to compare books of different lengths"`
}

type Companion struct {
	Strong   string  `json:"strong"`
	Lemma    string  `json:"lemma,omitempty"`
	Translit string  `json:"translit,omitempty"`
	Gloss    string  `json:"gloss,omitempty"`
	Together int     `json:"together" desc:"Verses that have both words"`
	Verses   int     `json:"verses" desc:"Verses that have this word at all"`
	score    float64 // how far Together is above chance
}

type SpreadResult struct {
	Module     string        `json:"module"`
	Strong     string        `json:"strong"`
	Lemma      string        `json:"lemma,omitempty"`
	Count      int           `json:"count"`
	Verses     int           `json:"verses" desc:"Verses that have it"`
	Books      []SpreadCount `json:"books" desc:"Every book of the testament, in Bible order"`
	Groups     []SpreadCount `json:"groups" desc:"The Old Testament by kind of book, the New by writer (as traditionally named)"`
	Companions []Companion   `json:"companions" desc:"Words that share its verses more often than chance would have it, strongest first"`
}

// bookGroups are the groups of each testament, by book number.
var bookGroups = [2][]struct {
	name  string
	books []int
}{
	{{"Law", bookRun(1, 5)}, {"History", bookRun(6, 17)}, {"Poetry and wisdom", bookRun(18, 22)}, {"Major prophets", bookRun(23, 27)},
		{"Minor prophets", bookRun(28, 39)}},
	{{"Matthew", []int{40}}, {"Mark", []int{41}}, {"Luke and Acts", []int{42, 44}}, {"John", []int{43, 62, 63, 64, 66}},
		{"Paul", bookRun(45, 57)}, {"Hebrews", []int{58}}, {"James", []int{59}}, {"Peter", []int{60, 61}}, {"Jude", []int{65}}},
}

func bookRun(from, to int) []int {
	var out []int
	for n := from; n <= to; n++ {
		out = append(out, n)
	}
	return out
}

func (c cmds) spread(ctx context.Context, _ *command.Env, p SpreadParams) (SpreadResult, error) {
	strong := baseStrong(normStrong(p.Strong))
	out := SpreadResult{Strong: strong, Books: []SpreadCount{}, Groups: []SpreadCount{}, Companions: []Companion{}}
	if strong == "" {
		return out, command.Errorf("bad_params", "bible.spread: %q is not a Strong's number", p.Strong)
	}
	testament := testamentOfStrong(strong)
	ids, err := c.grammarModules(testament, true)
	if err != nil {
		return out, err
	}
	m, err := c.module(ids[0])
	if err != nil {
		return out, err
	}
	out.Module = m.ID
	var counts, totals [67]int
	first := 1
	last := firstNewBook - 1
	if testament == 1 {
		first, last = firstNewBook, 66
	}
	verses := 0
	in := map[string]int{}       // verses each content word is in
	together := map[string]int{} // of those, the ones with the word asked for
	info := map[string]lexeme{}
	english := glosses{}
	var here []lexeme
	all := verse.Range{Start: verse.ID(first * 1_000_000), End: verse.ID(last*1_000_000 + 999_999)}
	err = m.eachVerse(ctx, all, func(id verse.ID, words []markupWord) {
		verses++
		found := 0
		here = here[:0]
		for _, w := range words {
			l := lexemeOf(w)
			// A number can be a prefix's or an article's, so every part of the word is looked at.
			if slices.Contains(originalKeys(w), strong) {
				found++
				if l.strong == strong {
					out.Lemma = l.lemma
				}
			}
			if l.content && l.strong != strong && !slices.ContainsFunc(here, func(x lexeme) bool { return x.strong == l.strong }) {
				here = append(here, l)
				english.add(l)
			}
		}
		totals[id.Book()] += len(words)
		counts[id.Book()] += found
		out.Count += found
		if found > 0 {
			out.Verses++
		}
		for _, l := range here {
			in[l.strong]++
			info[l.strong] = l
			if found > 0 {
				together[l.strong]++
			}
		}
	})
	if err != nil {
		return out, command.Errorf("failed", "%s: %v", m.ID, err)
	}
	for n := first; n <= last; n++ {
		if b, ok := verse.BookByNumber(n); ok && totals[n] > 0 {
			out.Books = append(out.Books, SpreadCount{Book: b.OSIS, Name: b.Name, Count: counts[n], Total: totals[n]})
		}
	}
	for _, g := range bookGroups[testament] {
		sum := SpreadCount{Name: g.name}
		for _, n := range g.books {
			sum.Count += counts[n]
			sum.Total += totals[n]
		}
		if sum.Total > 0 {
			out.Groups = append(out.Groups, sum)
		}
	}
	for s, both := range together {
		expected := float64(out.Verses) * float64(in[s]) / float64(verses)
		if both < 2 || float64(both) <= expected {
			continue
		}
		l := info[s]
		out.Companions = append(out.Companions, Companion{Strong: s, Lemma: l.lemma, Translit: l.translit,
			Together: both, Verses: in[s], score: float64(both)*math.Log(float64(both)/expected) - (float64(both) - expected)})
	}
	sort.Slice(out.Companions, func(i, j int) bool {
		a, b := out.Companions[i], out.Companions[j]
		if a.score != b.score {
			return a.score > b.score
		}
		return a.Strong < b.Strong
	})
	if len(out.Companions) > maxCompanions {
		out.Companions = out.Companions[:maxCompanions]
	}
	for i := range out.Companions {
		x := &out.Companions[i]
		if x.Gloss = c.lexiconGloss(ctx, x.Strong); x.Gloss == "" {
			x.Gloss = english.best(x.Strong)
		}
	}
	return out, nil
}
