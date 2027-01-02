package bible

import (
	"context"
	"encoding/json"
	"fmt"
	"io/fs"
	"path/filepath"
	"slices"
	"strings"
	"unicode"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/licence"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// Interleaf ".leaf" files are plain text holding notes and cross-references tied to verses in the English numbering.
// The Rust core reads them with Interleaf's own reader and turns them into a commentary and a cross-reference set
// (core/src/bible/leaf.rs).

const leafExt = ".leaf"

// leafWork is the files of one work, such as a commentary published one book to a file.
type leafWork struct {
	Name            string   `json:"name"`
	Author          string   `json:"author"`
	Source          string   `json:"source"`
	Upstream        string   `json:"upstream"`
	Licences        []string `json:"licences"` // each file's "# License:" comment
	Commentary      []Verse  `json:"commentary"`
	CrossReferences []Verse  `json:"cross_references"`
}

// leftOut is something that was not imported, by plain description, and how many.
type leftOut struct {
	what string
	n    int
}

func (l *leftOut) UnmarshalJSON(b []byte) error { return json.Unmarshal(b, &[]any{&l.what, &l.n}) }

type leafContent struct {
	Works []*leafWork `json:"works"`
	Left  []leftOut   `json:"left"`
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

// leafWorks reads the files and groups those that have the same author and, apart from a book name at the end, the
// same title.
func leafWorks(ctx context.Context, paths []string) (leafContent, error) {
	var out leafContent
	if err := ctx.Err(); err != nil {
		return out, err
	}
	err := biblecore.Call(map[string]any{"op": "leaf_convert", "files": paths}, &out)
	return out, err
}

// licence is what the files' "# License:" comments state, when they agree; otherwise a personal copy. A statement
// naming several licences gives the one that asks the most.
func (w *leafWork) licence() licence.Licence {
	var got *licence.Licence
	for _, stated := range w.Licences {
		s := strings.ToUpper(stated)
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
	if got.Type != licence.PublicDomain {
		terms, _, _ := strings.Cut(w.Licences[0], " (")
		got.Attribution = strings.Join(slices.DeleteFunc([]string{w.Name, w.Upstream, terms}, func(s string) bool { return s == "" }), ", ")
	}
	return got.WithAIWords(w.Licences[0])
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
	content, err := leafWorks(ctx, paths)
	if err != nil {
		return InstallResult{}, err
	}
	works := content.Works
	if len(works) > 1 && (p.ID != "" || p.Name != "" || p.Abbreviation != "") {
		return InstallResult{}, fmt.Errorf("bible: these files hold %d different works; leave out the module ID, name and abbreviation", len(works))
	}
	type module struct {
		meta   Meta
		verses []Verse
	}
	var mods []module
	taken := map[string]bool{}
	for _, w := range works {
		lic := w.licence()
		if user != nil {
			lic = *user
		}
		sets := []struct {
			kind, suffix, label string
			verses              []Verse
		}{{KindCommentary, "", "", w.Commentary}, {KindCrossRef, "-xrefs", " (cross-references)", w.CrossReferences}}
		both := len(sets[0].verses) > 0 && len(sets[1].verses) > 0
		base := p.ID
		if base == "" {
			base = firstNonEmpty(slug(w.Name), slug(w.Author), "leaf")
			base = strings.Trim(base[:min(len(base), 55)], "-")
		}
		for _, s := range sets {
			if len(s.verses) == 0 {
				continue
			}
			o := InstallOptions{Kind: s.kind, ID: base, Name: firstNonEmpty(p.Name, w.Name), Language: p.Language,
				Abbreviation: firstNonEmpty(p.Abbreviation, initials(w.Name)), Versification: string(verse.English),
				Source: firstNonEmpty(p.Source, w.Upstream), Version: p.Version, Licence: lic}
			if both {
				o.ID, o.Name = base+s.suffix, o.Name+s.label
			}
			for n := 2; taken[o.ID]; n++ {
				o.ID = fmt.Sprintf("%s-%d", base, n)
			}
			taken[o.ID] = true
			m, err := o.meta(&Doc{Verses: s.verses})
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
	for _, l := range content.Left {
		res.Warnings = append(res.Warnings, fmt.Sprintf("Left out %d %s", l.n, l.what))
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
