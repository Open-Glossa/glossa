package bible

import (
	"context"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"regexp"
	"runtime"
	"slices"
	"sort"
	"strings"
	"sync"
	"sync/atomic"
	"unicode"

	"github.com/Perlsowisdom/glossa/internal/leafengine"
	"github.com/Perlsowisdom/glossa/internal/licence"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// Interleaf ".leaf" files are plain text holding notes and cross-references tied to verses in the English numbering.
// They are read by the format's own engine (see package leafengine), so OpenGlossa accepts and
// refuses the same things Interleaf does. Notes are installed as a commentary and cross-references as a
// cross-reference set; highlights, reading logs, chains, rules and drafts are counted and left out.

const leafExt = ".leaf"

type leafNote struct {
	at    verse.Range
	paras []string // source text, "[[REF]]" links still in it
}

type leafXref struct {
	from verse.Range
	to   []verse.Range
	both bool // "<->"
}

type leafFile struct {
	title, by, source, upstream, licence string
	notes                                []leafNote
	xrefs                                []leafXref
	left                                 map[string]int // what was not imported, by plain description
}

var leafLink = regexp.MustCompile(`\[\[([^\[\]]+)\]\]`)

const (
	leftMarks  = "highlights"
	leftReads  = "reading log entries"
	leftChains = "chains of passages"
	leftRules  = "rules"
	leftDrafts = "unfinished drafts"
	leftAIRefs = "cross-references made by AI or a tool and not checked by a person"
	leftRefs   = "references OpenGlossa cannot place"
	leftOther  = "lines OpenGlossa does not understand"
)

// parseLeafRef reads "ROM", "ROM.8", "ROM.5-8", "ROM.8.1", "ROM.8.1-4" or "ISA.52.13-53.12", and the looser forms
// verse.Parse knows, such as "Rom 8:1-4".
func parseLeafRef(s string) (verse.Range, bool) {
	s = strings.TrimSpace(strings.ReplaceAll(s, "–", "-"))
	code, nums, _ := strings.Cut(s, ".")
	n := usfmBooks[strings.ToUpper(code)]
	if n == 0 {
		r, err := verse.Parse(s)
		return r, err == nil
	}
	b, _ := verse.BookByNumber(n)
	if nums == "" {
		start, err1 := verse.Make(n, 1, 1)
		end, err2 := verse.Make(n, b.Chapters, verse.EndOfChapter)
		return verse.Range{Start: start, End: end}, err1 == nil && err2 == nil
	}
	from, to, ranged := strings.Cut(nums, "-")
	c1, v1, ok := leafPoint(from)
	if !ok {
		return verse.Range{}, false
	}
	hasVerse := strings.Contains(from, ".")
	c2, v2 := c1, v1
	if !hasVerse {
		v1, v2 = 1, verse.EndOfChapter
	}
	if ranged {
		x, y, ok := leafPoint(to)
		switch {
		case !ok:
			return verse.Range{}, false
		case strings.Contains(to, "."):
			c2, v2 = x, y
		case hasVerse:
			v2 = x
		default:
			c2 = x
		}
	}
	start, err1 := verse.Make(n, c1, v1)
	end, err2 := verse.Make(n, c2, v2)
	return verse.Range{Start: start, End: end}, err1 == nil && err2 == nil && end >= start
}

func leafPoint(s string) (chapter, v int, ok bool) {
	c, rest, hasVerse := strings.Cut(s, ".")
	chapter, err := atoiStrict(c)
	if err != nil {
		return 0, 0, false
	}
	if hasVerse {
		if v, err = atoiStrict(rest); err != nil {
			return 0, 0, false
		}
	}
	return chapter, v, true
}

func atoiStrict(s string) (int, error) {
	n := 0
	for _, r := range s {
		if r < '0' || r > '9' || n > 9999 {
			return 0, errors.New("not a number")
		}
		n = n*10 + int(r-'0')
	}
	if s == "" {
		return 0, errors.New("not a number")
	}
	return n, nil
}

// actorName turns "source:john-chrysostom" into "John Chrysostom" and human:"Ann Lee" into "Ann Lee".
func actorName(actor string) string {
	kind, id, ok := strings.Cut(actor, ":")
	if !ok {
		return actor
	}
	if strings.HasPrefix(id, `"`) {
		return strings.Trim(id, `"`)
	}
	if kind == "ai" || kind == "tool" {
		return id
	}
	if len(id) <= 3 {
		return strings.ToUpper(id)
	}
	words := strings.FieldsFunc(id, func(r rune) bool { return r == '-' || r == '_' })
	for i, w := range words {
		r := []rune(w)
		r[0] = unicode.ToUpper(r[0])
		words[i] = string(r)
	}
	return strings.Join(words, " ")
}

func machine(actor string) bool {
	return strings.HasPrefix(actor, "ai:") || strings.HasPrefix(actor, "tool:")
}

// parseLeaf reads one file. Statements it cannot use are counted, not refused, so that one bad line does not lose a
// whole book; a file without the "by" header the format requires, or in another numbering, is refused.
func parseLeaf(engine *leafengine.Engine, data string) (*leafFile, error) {
	data = strings.ReplaceAll(strings.TrimPrefix(data, "\ufeff"), "\r\n", "\n")
	doc, err := engine.Parse(data)
	if err != nil {
		return nil, fmt.Errorf("could not be read: %w", err)
	}
	f := &leafFile{left: map[string]int{}}

	badRef := false
	for _, d := range doc.Diagnostics {
		switch {
		case d.Code == "E007":
			return nil, errors.New(`uses another verse numbering; only "v11n eng" is part of the format`)
		case d.Code == "W007":
			f.left[leftDrafts]++
		case d.Severity != "error" || d.Code == "E001":
		case d.Code == "E004":
			f.left[leftRefs]++
			badRef = true
		case d.Code == "E010" && badRef: // the lines under a reference already counted
		default:
			f.left[leftOther]++
			badRef = false
		}
	}
	h := doc.Header
	if h.By == nil || *h.By == "" {
		return nil, errors.New(`has no "by" line saying who wrote it`)
	}
	f.by = *h.By
	if h.Title != nil {
		f.title = *h.Title
	}
	// The engine drops comments, so the ones saying where a file came from are read here.
	for _, line := range strings.Split(data, "\n") {
		for key, dst := range map[string]*string{"# Source:": &f.source, "# Upstream:": &f.upstream, "# License:": &f.licence} {
			if v, ok := strings.CutPrefix(strings.TrimSpace(line), key); ok && *dst == "" {
				*dst = strings.TrimSpace(v)
			}
		}
	}
	f.left[leftChains] += len(doc.Chains)
	f.left[leftRules] += len(doc.Rules)

	// Each target of one "xref" line is an artifact of its own; put them back together.
	lastLine := -1
	for _, a := range doc.Artifacts {
		if a.FromChain() {
			continue // chains are counted above and left out
		}
		switch a.Kind {
		case "mark":
			f.left[leftMarks]++
		case "read":
			f.left[leftReads]++
		case "note":
			at, ok := parseLeafRef(a.Ref)
			if !ok {
				f.left[leftRefs]++
				continue
			}
			var body []string
			for _, l := range strings.Split(a.Text, "\n") {
				body = append(body, strings.TrimSpace(l))
			}
			paras := paragraphs(body)
			if len(paras) == 0 {
				continue
			}
			var said []string
			if a.Blame.By != f.by {
				said = append(said, actorName(a.Blame.By))
			}
			if a.Proposed() {
				who := a.Blame.By
				if !machine(who) && a.Blame.Via != nil {
					who = *a.Blame.Via
				}
				said = append(said, "Not checked by a person (added by "+actorName(who)+")")
			}
			if len(said) > 0 {
				paras = append([]string{strings.Join(said, ". ") + ":"}, paras...)
			}
			f.notes = append(f.notes, leafNote{at: at, paras: paras})
		case "xref":
			if a.Proposed() {
				if a.Line != lastLine {
					f.left[leftAIRefs]++
				}
				lastLine = a.Line
				continue
			}
			from, ok1 := parseLeafRef(a.From)
			to, ok2 := parseLeafRef(a.To)
			if !ok1 || !ok2 {
				f.left[leftRefs]++
				continue
			}
			f.xrefs = append(f.xrefs, leafXref{from: from, to: []verse.Range{to}, both: a.Bidirectional})
		default:
			f.left[leftOther]++
		}
	}
	return f, nil
}

// paragraphs joins the lines of a note: a blank line ends a paragraph, and each "-" outline line is its own.
func paragraphs(lines []string) []string {
	var out []string
	open := false
	for _, l := range lines {
		switch {
		case l == "":
			open = false
		case !open || strings.HasPrefix(l, "- "):
			out = append(out, l)
			open = true
		default:
			out[len(out)-1] += " " + l
		}
	}
	return out
}

// leafMarkup turns note paragraphs into module markup and plain text, linking "[[REF]]".
func leafMarkup(paras []string) (markup, text string) {
	var m, t []string
	for _, p := range paras {
		var mb, tb strings.Builder
		last := 0
		for _, loc := range leafLink.FindAllStringSubmatchIndex(p, -1) {
			r, ok := parseLeafRef(p[loc[2]:loc[3]])
			if !ok {
				continue
			}
			mb.WriteString(esc(p[last:loc[0]]))
			tb.WriteString(p[last:loc[0]])
			mb.WriteString(`<r o="` + r.Start.OSIS() + `">` + esc(r.String()) + `</r>`)
			tb.WriteString(r.String())
			last = loc[1]
		}
		mb.WriteString(esc(p[last:]))
		tb.WriteString(p[last:])
		m, t = append(m, squeeze(mb.String())), append(t, squeeze(tb.String()))
	}
	return strings.Join(m, "<p/>"), strings.Join(t, " ")
}

// leafCommentary stores one row per first verse. Notes that start on the same verse share it, and when they cover
// different passages each says which.
func leafCommentary(notes []leafNote) []Verse {
	sort.SliceStable(notes, func(i, j int) bool {
		if notes[i].at.Start != notes[j].at.Start {
			return notes[i].at.Start < notes[j].at.Start
		}
		return notes[i].at.End > notes[j].at.End
	})
	var out []Verse
	for i := 0; i < len(notes); {
		j := i
		mixed := false
		for ; j < len(notes) && notes[j].at.Start == notes[i].at.Start; j++ {
			mixed = mixed || notes[j].at.End != notes[i].at.End
		}
		v := Verse{ID: notes[i].at.Start, End: notes[i].at.End}
		var markups, texts []string
		for _, n := range notes[i:j] {
			paras := n.paras
			if mixed {
				paras = append([]string{"On " + n.at.String() + ":"}, paras...)
			}
			m, t := leafMarkup(paras)
			if slices.Contains(markups, m) {
				continue
			}
			markups, texts = append(markups, m), append(texts, t)
		}
		v.Markup, v.Text = strings.Join(markups, "<p/>"), strings.Join(texts, " ")
		out = append(out, v)
		i = j
	}
	return out
}

// leafCrossRefs stores one row per verse. A passage within one chapter gives its references to each of its verses; a
// longer one only to its first.
func leafCrossRefs(xrefs []leafXref) []Verse {
	targets := map[verse.ID][]verse.Range{}
	seen := map[string]bool{}
	add := func(from, to verse.Range) {
		last := from.Start
		if from.End.Chapter() == from.Start.Chapter() && from.End.Book() == from.Start.Book() && from.End.Verse() != verse.EndOfChapter {
			last = from.End
		}
		for id := from.Start; id <= last; id++ {
			key := fmt.Sprint(id, to.Start, to.End)
			if !seen[key] {
				seen[key] = true
				targets[id] = append(targets[id], to)
			}
		}
	}
	for _, x := range xrefs {
		for _, to := range x.to {
			add(x.from, to)
			if x.both {
				add(to, x.from)
			}
		}
	}
	var out []Verse
	for id, ts := range targets {
		var m, t []string
		for _, r := range ts {
			m = append(m, `<r o="`+r.Start.OSIS()+`">`+esc(r.String())+`</r>`)
			t = append(t, r.String())
		}
		out = append(out, Verse{ID: id, End: id, Markup: strings.Join(m, "; "), Text: strings.Join(t, "; ")})
	}
	sort.Slice(out, func(i, j int) bool { return out[i].ID < out[j].ID })
	return out
}

// leafFiles lists the .leaf files at path: the file itself, or every one under a folder.
func leafFiles(path string) []string {
	var out []string
	filepath.WalkDir(path, func(p string, d fs.DirEntry, err error) error {
		if err == nil && !d.IsDir() && strings.EqualFold(filepath.Ext(p), leafExt) && !strings.HasPrefix(d.Name(), ".") {
			out = append(out, p)
		}
		return nil
	})
	return out
}

// leafWork is the files of one work, such as a commentary published one book to a file.
type leafWork struct {
	title, fullTitle, by string
	files                []*leafFile
}

// parseLeafFiles reads the files on several processor cores at once, one engine to each, because a phone takes a
// quarter of a minute to read a large commentary on one. A browser gives the program one core.
func parseLeafFiles(ctx context.Context, paths []string) ([]*leafFile, error) {
	workers := min(len(paths), runtime.NumCPU(), 4) // each engine costs memory
	if runtime.GOOS == "js" {
		workers = 1
	}
	files, errs := make([]*leafFile, len(paths)), make([]error, len(paths))
	var next atomic.Int64
	var failed atomic.Bool
	var wg sync.WaitGroup
	for range workers {
		wg.Go(func() {
			engine, err := leafengine.Open(ctx)
			if err != nil {
				if i := int(next.Add(1)) - 1; i < len(paths) {
					errs[i] = fmt.Errorf("bible: the .leaf reader could not start: %w", err)
				}
				failed.Store(true)
				return
			}
			defer engine.Close()
			for i := int(next.Add(1)) - 1; i < len(paths) && !failed.Load() && ctx.Err() == nil; i = int(next.Add(1)) - 1 {
				data, err := os.ReadFile(paths[i])
				if err == nil {
					if files[i], err = parseLeaf(engine, string(data)); err != nil {
						err = fmt.Errorf("bible: %s %w", filepath.Base(paths[i]), err)
					}
				}
				if errs[i] = err; err != nil {
					failed.Store(true)
				}
			}
		})
	}
	wg.Wait()
	for _, err := range append(errs, ctx.Err()) {
		if err != nil {
			return nil, err
		}
	}
	return files, nil
}

// leafWorks groups files that have the same author and, apart from a book name at the end, the same title.
func leafWorks(ctx context.Context, paths []string) ([]*leafWork, error) {
	files, err := parseLeafFiles(ctx, paths)
	if err != nil {
		return nil, err
	}
	var out []*leafWork
	byKey := map[string]*leafWork{}
	for n, p := range paths {
		f := files[n]
		full := firstNonEmpty(f.title, strings.TrimSuffix(filepath.Base(p), filepath.Ext(p)))
		title := full
		if i := strings.LastIndex(full, " — "); i > 0 {
			_, named := verse.LookupBook(full[i+len(" — "):])
			if named || usfmBooks[strings.ToUpper(strings.TrimSuffix(filepath.Base(p), filepath.Ext(p)))] != 0 {
				title = full[:i]
			}
		}
		key := f.by + "\x00" + title
		w := byKey[key]
		if w == nil {
			w = &leafWork{title: title, fullTitle: full, by: f.by}
			byKey[key] = w
			out = append(out, w)
		}
		w.files = append(w.files, f)
	}
	return out, nil
}

func (w *leafWork) name() string {
	if len(w.files) == 1 {
		return w.fullTitle
	}
	return w.title
}

// licence is what the files' "# License:" comments state, when they agree; otherwise a personal copy. A statement
// naming several licences gives the one that asks the most.
func (w *leafWork) licence() licence.Licence {
	var got *licence.Licence
	for _, f := range w.files {
		s := strings.ToUpper(f.licence)
		t, spdx := licence.CreativeCommons, ""
		switch {
		case strings.Contains(s, "CC BY-NC-SA 4.0"):
			spdx = "CC-BY-NC-SA-4.0"
		case strings.Contains(s, "CC BY-NC-ND 4.0"):
			spdx = "CC-BY-NC-ND-4.0"
		case strings.Contains(s, "CC BY-NC 4.0"):
			spdx = "CC-BY-NC-4.0"
		case strings.Contains(s, "CC BY-ND 4.0"):
			spdx = "CC-BY-ND-4.0"
		case strings.Contains(s, "CC BY-SA 4.0"):
			spdx = "CC-BY-SA-4.0"
		case strings.Contains(s, "CC BY 4.0"):
			spdx = "CC-BY-4.0"
		case strings.HasPrefix(s, "PUBLIC DOMAIN"), strings.HasPrefix(s, "CC0"):
			t = licence.PublicDomain
		default:
			return licence.Default()
		}
		l, err := licence.Defaults(t, spdx)
		if err != nil || (got != nil && (got.Type != l.Type || got.SPDX != l.SPDX)) {
			return licence.Default()
		}
		got = &l
	}
	if got == nil {
		return licence.Default()
	}
	got.Origin = licence.FromFile
	f := w.files[0]
	if got.Type != licence.PublicDomain {
		terms, _, _ := strings.Cut(f.licence, " (")
		got.Attribution = strings.Join(slices.DeleteFunc([]string{w.name(), f.upstream, terms}, func(s string) bool { return s == "" }), ", ")
	}
	return got.WithAIWords(f.licence)
}

// initials abbreviates a name: "Matthew Henry's Complete Commentary" is "MHCC".
func initials(name string) string {
	words := strings.FieldsFunc(name, func(r rune) bool { return !unicode.IsLetter(r) && !unicode.IsDigit(r) && r != '\'' && r != '’' })
	if len(words) == 1 {
		r := []rune(words[0])
		return string(r[:min(len(r), 6)])
	}
	var out []rune
	for _, w := range words {
		if r := []rune(w); unicode.IsUpper(r[0]) || unicode.IsDigit(r[0]) {
			out = append(out, r[0])
		}
	}
	return string(out[:min(len(out), 6)])
}

// installLeaf installs .leaf files: for each work, its notes as a commentary and its cross-references as a
// cross-reference set. user is the licence the person gave, if any.
func (c cmds) installLeaf(ctx context.Context, paths []string, p InstallParams, user *licence.Licence) (InstallResult, error) {
	works, err := leafWorks(ctx, paths)
	if err != nil {
		return InstallResult{}, err
	}
	if len(works) > 1 && (p.ID != "" || p.Name != "" || p.Abbreviation != "") {
		return InstallResult{}, fmt.Errorf("bible: these files hold %d different works; leave out the module ID, name and abbreviation", len(works))
	}
	type module struct {
		meta   Meta
		verses []Verse
	}
	var mods []module
	taken := map[string]bool{}
	left := map[string]int{}
	for _, w := range works {
		var notes []leafNote
		var xrefs []leafXref
		for _, f := range w.files {
			notes, xrefs = append(notes, f.notes...), append(xrefs, f.xrefs...)
			for k, n := range f.left {
				left[k] += n
			}
		}
		lic := w.licence()
		if user != nil {
			lic = *user
		}
		sets := []struct {
			kind, suffix, label string
			verses              []Verse
		}{{KindCommentary, "", "", leafCommentary(notes)}, {KindCrossRef, "-xrefs", " (cross-references)", leafCrossRefs(xrefs)}}
		both := len(sets[0].verses) > 0 && len(sets[1].verses) > 0
		base := p.ID
		if base == "" {
			base = firstNonEmpty(slug(w.name()), slug(actorName(w.by)), "leaf")
			base = strings.Trim(base[:min(len(base), 55)], "-")
		}
		for _, s := range sets {
			if len(s.verses) == 0 {
				continue
			}
			o := InstallOptions{Kind: s.kind, ID: base, Name: firstNonEmpty(p.Name, w.name()), Language: p.Language,
				Abbreviation: firstNonEmpty(p.Abbreviation, initials(w.name())), Versification: string(verse.English),
				Source: firstNonEmpty(p.Source, w.files[0].upstream), Version: p.Version, Licence: lic}
			if both {
				o.ID, o.Name = base+s.suffix, o.Name+s.label
			}
			for n := 2; taken[o.ID]; n++ {
				o.ID = fmt.Sprintf("%s-%d", base, n)
			}
			taken[o.ID] = true
			m, err := o.meta(Doc{}, &Doc{Verses: s.verses})
			if err != nil {
				return InstallResult{}, err
			}
			if _, err := c.l.Get(m.ID); err == nil && !p.Replace {
				return InstallResult{}, fmt.Errorf("bible: module %q is already installed", m.ID)
			}
			mods = append(mods, module{m, s.verses})
		}
	}
	res := InstallResult{Warnings: []string{}}
	for _, k := range []string{leftMarks, leftReads, leftChains, leftRules, leftDrafts, leftAIRefs, leftRefs, leftOther} {
		if left[k] > 0 {
			res.Warnings = append(res.Warnings, fmt.Sprintf("Left out %d %s", left[k], k))
		}
	}
	if len(mods) == 0 {
		return res, fmt.Errorf("bible: no notes or cross-references found; only those are imported from .leaf files")
	}
	for _, m := range mods {
		if err := c.l.place(ctx, m.meta, m.verses, nil, p.Replace); err != nil {
			return res, err
		}
		res.Modules = append(res.Modules, m.meta)
	}
	res.Module = res.Modules[0]
	if len(res.Modules) == 1 {
		res.Modules = nil
	}
	return res, nil
}
