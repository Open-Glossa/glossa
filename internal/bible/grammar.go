package bible

import (
	"context"
	"maps"
	"slices"
	"sort"
	"strings"
	"unicode"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// bible.grammar finds words by their dictionary form and their parsing, in the Bibles whose words carry grammar codes.
// It reads the words of each verse's markup, so it works on the modules already installed.

func registerGrammar(r *command.Registry, c cmds) {
	r.Add(command.Define("bible.grammar", "Find Hebrew, Aramaic or Greek words by dictionary form and grammar (for example every aorist "+
		"passive participle of a word), or a phrase of several such words, with how often they occur in each book.", false, c.grammar))
}

// WordQuery is what one word must be: its dictionary form, its grammar, or both.
type WordQuery struct {
	Word   string `json:"word,omitempty" desc:"The word to find: its Greek or Hebrew dictionary form (accents and vowel points are ignored), a Strong's number, or, with a lexicon installed, its transliteration. Any word when omitted"`
	POS    string `json:"pos,omitempty" enum:"noun,verb,adjective,article,pronoun,preposition,conjunction,adverb,particle,interjection,suffix" desc:"Part of speech"`
	Tense  string `json:"tense,omitempty" enum:"present,imperfect,future,aorist,perfect,pluperfect" desc:"Greek tense"`
	Voice  string `json:"voice,omitempty" enum:"active,middle,passive,middle or passive" desc:"Greek voice; middle and passive include the deponents of that form"`
	Mood   string `json:"mood,omitempty" enum:"indicative,subjunctive,optative,imperative,infinitive,participle" desc:"Greek mood"`
	Stem   string `json:"stem,omitempty" enum:"qal,niphal,piel,pual,hiphil,hophal,hithpael,nithpael,hothpaal,polel,polal,hithpolel,hishtaphel,tiphil,peal,peil,hithpeel,ithpeel,pael,ithpaal,hithpaal,aphel,haphel,shaphel" desc:"Hebrew or Aramaic verb stem"`
	Form   string `json:"form,omitempty" enum:"perfect,sequential perfect,imperfect,sequential imperfect,conjunctive imperfect,cohortative,jussive,imperative,participle,passive participle,infinitive absolute,infinitive construct" desc:"Hebrew or Aramaic verb form"`
	Person string `json:"person,omitempty" enum:"first,second,third" desc:"Grammatical person"`
	Gender string `json:"gender,omitempty" enum:"masculine,feminine,neuter,common" desc:"Grammatical gender"`
	Number string `json:"number,omitempty" enum:"singular,plural,dual" desc:"Grammatical number"`
	Case   string `json:"case,omitempty" enum:"nominative,genitive,dative,accusative,vocative" desc:"Greek case"`
	State  string `json:"state,omitempty" enum:"absolute,construct,determined" desc:"Hebrew or Aramaic state"`
}

// GrammarTerm is a further word of a phrase, placed against the word before it.
type GrammarTerm struct {
	WordQuery
	Where string `json:"where,omitempty" enum:"next,near,after,verse" desc:"Where this word is, counted from the one before: next (the very next word, the default), near (later, at most five words on), after (anywhere later in the verse) or verse (anywhere in the verse, before or after). A Hebrew prefix and the word it is joined to count as next"`
}

type GrammarParams struct {
	WordQuery
	Then []GrammarTerm `json:"then,omitempty" desc:"More words that must go with the first, for a phrase such as an article followed by a participle; at most four. A phrase is found only within one verse"`

	Modules       []string `json:"modules,omitempty" desc:"Bibles to search; the installed Hebrew and Greek texts when omitted"`
	Ref           string   `json:"ref,omitempty" desc:"Only verses in this reference, e.g. \"Rom\" or \"John 3-5\""`
	Versification string   `json:"versification,omitempty" desc:"Numbering of ref: english (default) or hebrew"`
	Limit         int      `json:"limit,omitempty" desc:"Most verses listed (default 200); the counts are always of all of them"`
}

// GrammarWord is one word that matched.
type GrammarWord struct {
	Word    string `json:"word"`
	Lemma   string `json:"lemma,omitempty"`
	Strong  string `json:"strong,omitempty"`
	Morph   string `json:"morph,omitempty" desc:"Grammar code, as the source gives it"`
	Parsing string `json:"parsing,omitempty" desc:"The grammar code in words"`
	Gloss   string `json:"gloss,omitempty"`
}

// GrammarHit is a verse with at least one matching word.
type GrammarHit struct {
	Module  string        `json:"module"`
	ID      verse.ID      `json:"id"`
	Ref     string        `json:"ref"`
	Text    string        `json:"text"`
	Snippet string        `json:"snippet,omitempty" desc:"Text with the matching words wrapped in <mark></mark>"`
	Words   []GrammarWord `json:"words"`
}

type BookCount struct {
	Book  string `json:"book" desc:"OSIS ID"`
	Name  string `json:"name"`
	Words int    `json:"words"`
}

type GrammarResult struct {
	Modules []string     `json:"modules" desc:"The Bibles searched"`
	Words   int          `json:"words" desc:"Matching words in all of them; for a phrase, how many times its first word occurs with the others"`
	Verses  int          `json:"verses" desc:"Verses with a match"`
	Books   []BookCount  `json:"books" desc:"Matching words by book, in Bible order"`
	Hits    []GrammarHit `json:"hits" desc:"The first verses, in Bible order"`
}

// parsing is the grammar asked of a word, in the names the core reads out of a word's code
// (core/src/bible/morph.rs).
type parsing struct {
	POS    string `json:"pos,omitempty"`
	Stem   string `json:"stem,omitempty"`
	Tense  string `json:"tense,omitempty"`
	Voice  string `json:"voice,omitempty"`
	Mood   string `json:"mood,omitempty"`
	Form   string `json:"form,omitempty"`
	Person string `json:"person,omitempty"`
	Gender string `json:"gender,omitempty"`
	Number string `json:"number,omitempty"`
	Case   string `json:"wcase,omitempty"`
	State  string `json:"state,omitempty"`
}

// grammarQuery is what a word must be to match.
type grammarQuery struct {
	want    parsing
	lemma   string          // folded; "" when the word was given by number
	strongs map[string]bool // base Strong's numbers that are the word
	testamt int             // -1 both, 0 Old, 1 New: where a match can be
}

func (q grammarQuery) word() bool { return q.lemma != "" || len(q.strongs) > 0 }

// grammarPhrase is the words asked for, and where each is from the one before.
type grammarPhrase struct {
	words   []grammarQuery
	where   []string // where[0] is unused
	testamt int      // -1 both, 0 Old, 1 New
	parsed  bool     // some word is asked for by its grammar, which needs a text with grammar codes
}

const maxThen = 4

func (c cmds) grammarPhrase(ctx context.Context, p GrammarParams) (grammarPhrase, error) {
	out := grammarPhrase{testamt: -1}
	if len(p.Then) > maxThen {
		return out, command.Errorf("bad_params", "bible.grammar: a phrase has at most %d words", maxThen+1)
	}
	terms := append([]GrammarTerm{{WordQuery: p.WordQuery}}, p.Then...)
	for i, t := range terms {
		where := strings.ToLower(strings.TrimSpace(t.Where))
		switch where {
		case "":
			where = "next"
		case "next", "near", "after", "verse":
		default:
			return out, command.Errorf("bad_params", "bible.grammar: where is next, near, after or verse, not %q", t.Where)
		}
		q, err := c.grammarQuery(ctx, t.WordQuery)
		if err != nil {
			return out, err
		}
		if i > 0 && q.testamt >= 0 && out.testamt >= 0 && q.testamt != out.testamt {
			return out, command.Errorf("bad_params", "bible.grammar: the words of a phrase must be in one language, Greek or Hebrew")
		}
		if q.testamt >= 0 {
			out.testamt = q.testamt
		}
		out.words, out.where = append(out.words, q), append(out.where, where)
		out.parsed = out.parsed || t.WordQuery != (WordQuery{Word: t.Word})
	}
	return out, nil
}

func (c cmds) grammarQuery(ctx context.Context, p WordQuery) (grammarQuery, error) {
	low := func(s string) string { return strings.ToLower(strings.TrimSpace(s)) }
	q := grammarQuery{testamt: -1, strongs: map[string]bool{}, want: parsing{POS: low(p.POS), Stem: low(p.Stem), Tense: low(p.Tense),
		Voice: low(p.Voice), Mood: low(p.Mood), Form: low(p.Form), Person: low(p.Person), Gender: low(p.Gender),
		Number: low(p.Number), Case: low(p.Case), State: low(p.State)}}
	grammar := q.want != parsing{}
	// Tense, voice, mood and case are only Greek's; stem, verb form and state only Hebrew's and Aramaic's.
	if w := q.want; w.Tense+w.Voice+w.Mood+w.Case != "" {
		q.testamt = 1
	} else if w.Stem+w.Form+w.State != "" {
		q.testamt = 0
	}
	word := strings.TrimSpace(p.Word)
	if word == "" {
		if !grammar {
			return q, command.Errorf("bad_params", "bible.grammar: give a word or some grammar to find")
		}
		return q, nil
	}
	if n := normStrong(word); n != "" {
		q.strongs[baseStrong(n)] = true
		q.testamt = testamentOfStrong(n)
		return q, nil
	}
	script := scriptTestament(word)
	if script >= 0 {
		q.lemma, q.testamt = fold(word), script
	}
	// The lexicons give the word's number, for Bibles whose words have no dictionary form, and read a transliteration.
	mods, err := c.modulesOf(nil, KindLexicon)
	if err != nil {
		return q, err
	}
	for _, m := range mods {
		var found []string
		if script >= 0 {
			hs, err := m.Lookup(ctx, "", word, 20)
			if err != nil {
				return q, command.Errorf("failed", "%s: %v", m.ID, err)
			}
			for _, h := range hs {
				found = append(found, h.Strong)
			}
		} else if found, err = m.byTranslit(ctx, word); err != nil {
			return q, command.Errorf("failed", "%s: %v", m.ID, err)
		}
		for _, n := range found {
			if n = normStrong(n); n != "" {
				q.strongs[baseStrong(n)] = true
			}
		}
	}
	if !q.word() {
		return q, command.Errorf("not_found", "%q is not in an installed lexicon: type the word in Greek or Hebrew, or give its Strong's number", word)
	}
	return q, nil
}

// byTranslit lists the Strong's numbers of the entries transliterated as word, ignoring accents and marks.
func (m *Module) byTranslit(ctx context.Context, word string) ([]string, error) {
	rows, err := m.db.QueryContext(ctx, `SELECT strong, translit FROM entries WHERE strong != '' AND translit != ''`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	want := plainLatin(word)
	var out []string
	for rows.Next() {
		var strong, translit string
		if err := rows.Scan(&strong, &translit); err != nil {
			return nil, err
		}
		if plainLatin(translit) == want {
			out = append(out, strong)
		}
	}
	return out, rows.Err()
}

// plainLatin drops the accents, length marks and syllable dots of a transliteration.
func plainLatin(s string) string {
	return strings.Map(func(r rune) rune {
		if unicode.IsLetter(r) && unicode.Is(unicode.Latin, r) {
			return r
		}
		return -1
	}, fold(s))
}

func testamentOfStrong(n string) int {
	if strings.HasPrefix(n, "G") {
		return 1
	}
	return 0
}

// scriptTestament says which testament a word's letters belong to, or -1 for other letters.
func scriptTestament(s string) int {
	for _, r := range s {
		if unicode.Is(unicode.Hebrew, r) {
			return 0
		}
		if unicode.Is(unicode.Greek, r) {
			return 1
		}
	}
	return -1
}

// hasMorph says whether the words carry grammar codes. A translation may have only Strong's numbers (the King James),
// or codes in the Berean tables' own form (BSBAttrMorph), and neither can say what part of speech a word is.
func (m *Module) hasMorph() bool {
	var one int
	return m.db.QueryRow(`SELECT 1 FROM verses WHERE markup LIKE '% m="%' LIMIT 1`).Scan(&one) == nil
}

// grammarModules are the Bibles searched when none are named: one Hebrew and one Greek text, the STEPBible one
// first (as bible.reverse chooses), and failing any, the Bibles with Strong's numbers (some carry grammar codes).
func (c cmds) grammarModules(testament int, parsed bool) ([]string, error) {
	all, err := c.l.List()
	if err != nil {
		return nil, err
	}
	var best [2]string
	var rank [2]int
	var tagged []string
	for _, m := range all {
		if t, ok := OriginalTestament(m); ok {
			r := 1
			if strings.HasSuffix(m.Source, "#TAHOT") || strings.HasSuffix(m.Source, "#TAGNT") {
				r = 2
				if m.Version == StepVersion {
					r = 3
				}
			}
			if r > rank[t] {
				best[t], rank[t] = m.ID, r
			}
			continue
		}
		if m.Kind != KindBible {
			continue
		}
		if mod, err := c.l.Get(m.ID); err == nil && mod.Tagged && (!parsed || mod.hasMorph()) {
			tagged = append(tagged, m.ID)
		}
	}
	var out []string
	for t, id := range best {
		if id != "" && (testament < 0 || testament == t) {
			out = append(out, id)
		}
	}
	if best[0] == "" && best[1] == "" {
		out = tagged
	}
	if len(out) == 0 {
		return nil, command.Errorf("not_found", "this needs a Hebrew or Greek text: get one under Bibles")
	}
	return out, nil
}

func (c cmds) grammar(ctx context.Context, _ *command.Env, p GrammarParams) (GrammarResult, error) {
	out := GrammarResult{Modules: []string{}, Books: []BookCount{}, Hits: []GrammarHit{}}
	ph, err := c.grammarPhrase(ctx, p)
	if err != nil {
		return out, err
	}
	if p.Limit <= 0 {
		p.Limit = 200
	}
	r := verse.Range{Start: 0, End: 999_999_999}
	if p.Ref != "" {
		if r, err = parseRef(p.Ref); err != nil {
			return out, err
		}
	}
	ids := p.Modules
	if len(ids) == 0 {
		if ids, err = c.grammarModules(ph.testamt, ph.parsed); err != nil {
			return out, err
		}
	}
	books := map[int]int{}
	for _, id := range ids {
		m, err := c.module(id)
		if err != nil {
			return out, err
		}
		scope := r
		if p.Ref != "" {
			scope = m.ToModuleRange(ctx, r, system(p.Versification))
		}
		if err := m.grammarSearch(ctx, ph, scope, p.Limit, &out, books); err != nil {
			return out, command.Errorf("failed", "%s: %v", id, err)
		}
		out.Modules = append(out.Modules, id)
	}
	sort.SliceStable(out.Hits, func(i, j int) bool { return out.Hits[i].ID < out.Hits[j].ID })
	if len(out.Hits) > p.Limit {
		out.Hits = out.Hits[:p.Limit]
	}
	for _, n := range slices.Sorted(maps.Keys(books)) {
		if b, ok := verse.BookByNumber(n); ok {
			out.Books = append(out.Books, BookCount{Book: b.OSIS, Name: b.Name, Words: books[n]})
		}
	}
	return out, nil
}

// grammarSearch adds one module's matches to out. It keeps up to limit verses of this module; every match is counted.
// The Rust core reads the verses (core/src/bible/study.rs).
func (m *Module) grammarSearch(ctx context.Context, ph grammarPhrase, r verse.Range, limit int, out *GrammarResult, books map[int]int) error {
	words := make([]map[string]any, len(ph.words))
	for i, q := range ph.words {
		strongs := slices.AppendSeq([]string{}, maps.Keys(q.strongs))
		words[i] = map[string]any{"lemma": q.lemma, "strongs": strongs, "want": q.want, "where": ph.where[i]}
	}
	var found struct {
		Words  int          `json:"words"`
		Verses int          `json:"verses"`
		Books  map[int]int  `json:"books"`
		Hits   []GrammarHit `json:"hits"`
	}
	err := m.query(ctx, map[string]any{"op": "grammar", "words": words, "start": r.Start, "end": r.End, "limit": limit}, &found)
	if err != nil {
		return err
	}
	out.Words += found.Words
	out.Verses += found.Verses
	for b, n := range found.Books {
		books[b] += n
	}
	for _, h := range found.Hits {
		h.Module = m.ID
		out.Hits = append(out.Hits, h)
	}
	return nil
}
