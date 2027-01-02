package bible

import (
	"context"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// registerReference adds the commands for commentaries, cross-references, lexicons and word studies.
func registerReference(r *command.Registry, c cmds) {
	r.Add(
		command.Define("reference.for_passage", "List every installed commentary entry and cross-reference for a passage. "+
			"Cross-references come from cross-reference sets and from the notes of installed Bibles.", false, c.forPassage),
		command.Define("lexicon.lookup", "Look up a Strong's number or an original-language word in the installed lexicons and dictionaries.", false, c.lookup),
		command.Define("word.study", "Find where a Strong's number occurs in the tagged Bibles, grouped by how each translation renders it.", false, c.wordStudy),
	)
}

// modulesOf lists installed modules of the given kinds, or the named ones.
func (c cmds) modulesOf(ids []string, kinds ...string) ([]*Module, error) {
	if len(ids) == 0 {
		all, err := c.l.List()
		if err != nil {
			return nil, err
		}
		for _, m := range all {
			for _, k := range kinds {
				if m.Kind == k {
					ids = append(ids, m.ID)
				}
			}
		}
	}
	var out []*Module
	for _, id := range ids {
		m, err := c.module(id)
		if err != nil {
			return nil, err
		}
		out = append(out, m)
	}
	return out, nil
}

type ForPassageParams struct {
	Ref           string   `json:"ref" required:"true" desc:"A passage, e.g. \"John 3:16\" or \"Rom 8\""`
	Versification string   `json:"versification,omitempty" desc:"Numbering of ref: english (default) or hebrew"`
	Modules       []string `json:"modules,omitempty" desc:"Commentaries and cross-reference sets to use; all installed ones when omitted"`
	Notes         *bool    `json:"bible_notes,omitempty" desc:"Include cross-references from the notes of installed Bibles (default true)"`
}

// RefEntry is one commentary entry.
type RefEntry struct {
	ID     verse.ID `json:"id"`
	End    verse.ID `json:"end,omitempty"`
	Ref    string   `json:"ref"`
	Text   string   `json:"text"`
	Markup string   `json:"markup,omitempty"`
}

// Commentary is one installed work's entries for the passage.
type Commentary struct {
	Module      string     `json:"module"`
	Name        string     `json:"name"`
	Attribution string     `json:"attribution,omitempty"`
	Entries     []RefEntry `json:"entries"`
}

// CrossRef is one cross-reference: from a verse of the passage to another passage.
type CrossRef struct {
	From    verse.ID `json:"from" desc:"The verse of the passage, in the requested numbering"`
	FromRef string   `json:"from_ref"`
	To      string   `json:"to" desc:"OSIS reference of the target"`
	ToRef   string   `json:"to_ref"`
	Sources []string `json:"sources" desc:"Modules that give it"`
}

type ForPassageResult struct {
	Ref          string       `json:"ref"`
	Commentaries []Commentary `json:"commentaries"`
	CrossRefs    []CrossRef   `json:"cross_references"`
}

// call runs one of these commands in the Rust core (core/src/bible/reference.rs).
func call[T any](ctx context.Context, c cmds, op string, params any) (T, error) {
	var out struct {
		Result  *T `json:"result"`
		Failure struct {
			Code    string `json:"code"`
			Message string `json:"message"`
		} `json:"failure"`
	}
	var zero T
	if err := ctx.Err(); err != nil {
		return zero, err
	}
	err := biblecore.Call(map[string]any{"op": op, "dir": c.l.dir, "query": params}, &out)
	switch {
	case err != nil:
		return zero, err
	case out.Result != nil:
		return *out.Result, nil
	}
	return zero, command.Errorf(out.Failure.Code, "%s", out.Failure.Message)
}

func (c cmds) forPassage(ctx context.Context, _ *command.Env, p ForPassageParams) (ForPassageResult, error) {
	return call[ForPassageResult](ctx, c, "for_passage", p)
}

type LookupParams struct {
	Strong  string   `json:"strong,omitempty" desc:"Strong's number, e.g. G26 or H7225"`
	Word    string   `json:"word,omitempty" desc:"An original-language word or a headword; accents and vowel points are ignored"`
	English string   `json:"english,omitempty" desc:"An English meaning, e.g. love, or a transliteration, e.g. agapao: finds the lexicons' original-language words, nearest first"`
	Modules []string `json:"modules,omitempty" desc:"Lexicons and dictionaries to use; all installed ones when omitted"`
	Limit   int      `json:"limit,omitempty" desc:"Most entries per module (default 20)"`
	Prefix  bool     `json:"prefix,omitempty" desc:"With word, also find headwords that begin with it, e.g. GRACE OF GOD for grace"`
}

type LookupEntry struct {
	Module      string `json:"module"`
	Kind        string `json:"kind" desc:"lexicon or dictionary"`
	Name        string `json:"name"`
	Attribution string `json:"attribution,omitempty"`
	Headword
}

func (c cmds) lookup(ctx context.Context, _ *command.Env, p LookupParams) ([]LookupEntry, error) {
	return call[[]LookupEntry](ctx, c, "lexicon_lookup", p)
}

type WordStudyParams struct {
	Strong        string   `json:"strong" required:"true" desc:"Strong's number, e.g. G26"`
	Modules       []string `json:"modules,omitempty" desc:"Bibles to search; all installed Bibles with Strong's numbers when omitted"`
	Ref           string   `json:"ref,omitempty" desc:"Only verses in this passage, e.g. \"John\""`
	Versification string   `json:"versification,omitempty" desc:"Numbering of ref: english (default) or hebrew"`
	Limit         int      `json:"limit,omitempty" desc:"Most verses listed per rendering (default 50)"`
}

// Rendering is one way a translation renders the word, with where it does.
type Rendering struct {
	Text  string   `json:"text" desc:"The words tagged with the number, lower-cased"`
	Count int      `json:"count"`
	Refs  []string `json:"refs" desc:"References of the first verses, in the requested numbering"`
	IDs   []int    `json:"ids"`
}

type WordStudyModule struct {
	Module      string      `json:"module"`
	Name        string      `json:"name"`
	Occurrences int         `json:"occurrences" desc:"Tagged words with the number"`
	Verses      int         `json:"verses"`
	Renderings  []Rendering `json:"renderings" desc:"Most frequent first"`
}

type WordStudyResult struct {
	Strong      string            `json:"strong"`
	Occurrences int               `json:"occurrences"`
	Bibles      []WordStudyModule `json:"bibles"`
}

func (c cmds) wordStudy(ctx context.Context, _ *command.Env, p WordStudyParams) (WordStudyResult, error) {
	return call[WordStudyResult](ctx, c, "word_study", p)
}

var unescape = strings.NewReplacer("&amp;", "&", "&lt;", "<", "&gt;", ">", "&quot;", `"`).Replace
