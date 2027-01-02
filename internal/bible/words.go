package bible

import (
	"context"
	"fmt"
	"regexp"
	"slices"
	"sort"
	"strconv"
	"strings"
	"unicode"
	"unicode/utf8"

	"github.com/Perlsowisdom/glossa/internal/verse"
)

// AlignedWord is one original-language word of a verse, with the English phrase that translates it. The Free Use
// Bible API's BSB interlinear gives these (docs/sources/bsb-tables.md, "Word data for the plain BSB").
type AlignedWord struct {
	Phrase   string // the English words, supplied ones in [ ]; empty when the translation has none
	Place    int    // the word's position in the English verse
	Order    int    // its position in the original verse
	Text     string
	Translit string
	Morph    string
	Strong   string
}

// AddWords ties the words of an installed English Bible to the original words behind them, without changing its
// text: each phrase found in a verse becomes a <w> element with the attributes a reverse interlinear reads
// (s, o, ow, ot, om). Highlights keep their places. It fails when hardly any phrase fits, as that means the
// words belong to another translation.
func (l *Library) AddWords(ctx context.Context, id string, words map[verse.ID][]AlignedWord) (Meta, error) {
	m, err := l.Get(id)
	if err != nil {
		return Meta{}, err
	}
	meta := m.Meta
	vs, err := m.Read(ctx, verse.Range{Start: 0, End: 99999999})
	if err != nil {
		return Meta{}, err
	}
	maps, err := m.mappings(ctx)
	if err != nil {
		return Meta{}, err
	}
	found, wanted := 0, 0
	marked := make([]versePair, len(vs))
	for i := range vs {
		v := &vs[i]
		if ws := words[v.ID]; len(ws) > 0 && !strings.Contains(v.Markup, "<w ") {
			markup, n, of := alignWords(v.Markup, v.Text, ws)
			v.Markup = markup
			found, wanted = found+n, wanted+of
		}
		marked[i].Markup = v.Markup
	}
	// Only the numbers are wanted here, so each part's words are let go before the next are read.
	at := 0
	for part := range slices.Chunk(marked, partRows) {
		tagged, err := taggedWords(ctx, part)
		if err != nil {
			return Meta{}, err
		}
		for _, words := range tagged {
			var strongs []string
			for _, w := range words {
				strongs = append(strongs, strongsIn(w.Attrs["s"])...)
			}
			slices.Sort(strongs)
			vs[at].Strongs = slices.Compact(strongs)
			at++
		}
	}
	if found == 0 || found*10 < wanted*7 {
		return Meta{}, fmt.Errorf("bible: the word data does not fit %s (%d of %d phrases)", meta.Name, found, wanted)
	}
	if err := l.place(ctx, meta, vs, maps, true); err != nil {
		return Meta{}, err
	}
	after, err := l.Get(id)
	if err != nil {
		return Meta{}, err
	}
	return after.Meta, nil
}

func (m *Module) mappings(ctx context.Context) ([]Mapping, error) {
	rows, err := m.db.QueryContext(ctx, `SELECT system, module_id, system_id FROM versification_map`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []Mapping
	for rows.Next() {
		var x Mapping
		if err := rows.Scan(&x.System, &x.Module, &x.SystemID); err != nil {
			return nil, err
		}
		out = append(out, x)
	}
	return out, rows.Err()
}

var (
	// hidden are the parts of a verse's markup that are not its text: notes, cross-references and headings.
	hidden = regexp.MustCompile(`(?s)<f(?: [^>]*)?>.*?</f>|<x(?: [^>]*)?>.*?</x>|<h(?: [^>]*)?>.*?</h>|<[^>]*>`)
	entity = regexp.MustCompile(`^&[#a-z0-9]+;`)
)

// shown is one letter of a verse as read, and the bytes of the markup that write it.
type shown struct {
	r          rune
	start, end int
}

// foldRune makes a letter comparable: lower case, with curly quotes and dashes as plain ones.
func foldRune(r rune) rune {
	switch r {
	case '’', '‘':
		return '\''
	case '“', '”':
		return '"'
	}
	return unicode.ToLower(r)
}

func shownRunes(markup string) []shown {
	var out []shown
	add := func(from, to int) {
		for i := from; i < to; {
			if markup[i] == '&' {
				if e := entity.FindString(markup[i:to]); e != "" {
					r, _ := utf8.DecodeRuneInString(unescape(e))
					out = append(out, shown{foldRune(r), i, i + len(e)})
					i += len(e)
					continue
				}
			}
			r, n := utf8.DecodeRuneInString(markup[i:to])
			out = append(out, shown{foldRune(r), i, i + n})
			i += n
		}
	}
	last := 0
	for _, h := range hidden.FindAllStringIndex(markup, -1) {
		add(last, h[0])
		last = h[1]
	}
	add(last, len(markup))
	return out
}

func isWordRune(r rune) bool { return unicode.IsLetter(r) || unicode.IsDigit(r) }

// findPhrase gives the first place at or after from, starting no later than until, where the phrase stands as
// whole words with no markup inside it.
func findPhrase(letters []shown, phrase []rune, from, until int) int {
	for i := from; i <= until && i+len(phrase) <= len(letters); i++ {
		if i > 0 && isWordRune(letters[i-1].r) && isWordRune(phrase[0]) {
			continue
		}
		end := i + len(phrase)
		if end < len(letters) && isWordRune(letters[end].r) && isWordRune(phrase[len(phrase)-1]) {
			continue
		}
		ok := true
		for j, r := range phrase {
			if letters[i+j].r != r || j > 0 && letters[i+j].start != letters[i+j-1].end {
				ok = false
				break
			}
		}
		if ok {
			return i
		}
	}
	return -1
}

// alignReach is how far past the last phrase the next one may start: punctuation and a few words the data lacks.
const alignReach = 40

// alignWords wraps each phrase it finds, in English order, and reports how many of how many it found.
func alignWords(markup, text string, words []AlignedWord) (string, int, int) {
	sorted := slices.Clone(words)
	sort.SliceStable(sorted, func(a, b int) bool { return sorted[a].Place < sorted[b].Place })
	letters := shownRunes(markup)
	var b strings.Builder
	done, from, reach, found, wanted := 0, 0, alignReach, 0, 0
	for _, w := range sorted {
		p := strings.TrimSpace(strings.NewReplacer("[", "", "]", "", "{", "", "}", "").Replace(w.Phrase))
		phrase := []rune(strings.TrimFunc(p, func(r rune) bool { return !isWordRune(r) }))
		if len(phrase) == 0 {
			continue
		}
		for i := range phrase {
			phrase[i] = foldRune(phrase[i])
		}
		wanted++
		at := findPhrase(letters, phrase, from, from+reach)
		if at < 0 {
			reach += len(phrase) + 1
			continue
		}
		start, end := letters[at].start, letters[at+len(phrase)-1].end
		b.WriteString(markup[done:start])
		b.WriteString("<w" + attr("s", normStrong(w.Strong)) + attr(BSBAttrOrder, strconv.Itoa(w.Order)) +
			attr(BSBAttrWord, w.Text) + attr(BSBAttrTranslit, w.Translit) + attr(BSBAttrMorph, w.Morph) + ">")
		b.WriteString(markup[start:end])
		b.WriteString("</w>")
		done, from, reach, found = end, at+len(phrase), alignReach, found+1
	}
	b.WriteString(markup[done:])
	return b.String(), found, wanted
}
