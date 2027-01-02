package cite

import (
	"context"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/csl"
)

// Run is a stretch of rendered text with one set of styling (what Word and PDF exports map from).
type Run struct {
	Text      string `json:"text"`
	Italic    bool   `json:"italic,omitempty"`
	Bold      bool   `json:"bold,omitempty"`
	SmallCaps bool   `json:"small_caps,omitempty"`
	Underline bool   `json:"underline,omitempty"`
	Super     bool   `json:"super,omitempty"`
	Sub       bool   `json:"sub,omitempty"`
}

// Out is a rendered citation or bibliography entry in the forms a document needs.
type Out struct {
	Text string `json:"text"`
	HTML string `json:"html"`
	Runs []Run  `json:"runs"`
}

// Rendered is one citation, rendered.
type Rendered struct {
	Key        string `json:"key"`
	NoteNumber int    `json:"note_number,omitempty" desc:"The footnote number, for a note style"`
	Out
	Position string `json:"position,omitempty" desc:"first, subsequent, ibid or ibid-with-locator"`
	Missing  string `json:"missing,omitempty" desc:"Set when the source could not be found, and why"`
}

// BibEntry is one entry of the bibliography.
type BibEntry struct {
	Key string `json:"key"`
	Out
}

// StyleInfo describes the style used.
type StyleInfo struct {
	ID              string `json:"id"`
	Title           string `json:"title"`
	Class           string `json:"class" desc:"note (footnotes) or in-text (author-date or numeric)"`
	HasBibliography bool   `json:"has_bibliography"`
}

// Result is a rendered document: its citations in order, and its bibliography.
type Result struct {
	Style        StyleInfo  `json:"style"`
	Citations    []Rendered `json:"citations"`
	Bibliography []BibEntry `json:"bibliography"`
}

// DefaultStyle is the style used when neither the document nor Settings names one.
const DefaultStyle = "society-of-biblical-literature-fullnote-bibliography"

// Render renders citations (in document order) and their bibliography in a style. The Rust core
// does the rendering (core/src/csl/cite/render.rs); the sources are found here.
func (r *Resolver) Render(ctx context.Context, env *command.Env, styleID string, cites []Cite) (Result, error) {
	st, err := r.loadStyle(styleID)
	if err != nil {
		return Result{}, err
	}
	res := Result{Citations: []Rendered{}, Bibliography: []BibEntry{}}
	if err := csl.AskCite("render", st, r.request(ctx, env, st, cites), &res); err != nil {
		return Result{}, command.Errorf("failed", "%v", err)
	}
	res.Style = StyleInfo{ID: styleID, Title: st.Title, Class: st.Class, HasBibliography: st.HasBibliography()}
	return res, nil
}

// request is the cites and their sources, as the core renders them.
func (r *Resolver) request(ctx context.Context, env *command.Env, st *csl.Style, cites []Cite) map[string]any {
	keys := make([]string, len(cites))
	for i, c := range cites {
		keys[i] = c.Key
	}
	sources := map[string]any{}
	for key, it := range r.Resolve(ctx, env, keys) {
		switch {
		case it.Gone != "":
			sources[key] = map[string]any{"gone": it.Gone}
		case it.Bible != nil:
			sources[key] = map[string]any{"bible": map[string]any{"abbreviation": it.Bible.Abbreviation, "name": it.Bible.Name}}
		default:
			sources[key] = map[string]any{"csl": it.CSL}
		}
	}
	return map[string]any{"note": st.IsNote(), "sources": sources, "cites": cites}
}

// Class says how a style cites: "note" (footnotes) or "in-text". An empty id is the default style.
func (r *Resolver) Class(styleID string) (string, error) {
	st, err := r.loadStyle(styleID)
	if err != nil {
		return "", err
	}
	return st.Class, nil
}

// Short gives each citation as a short label for a chip in the editor: a note style's short form (as
// in a later note), an author-date style's citation, a Bible's passage and version. It never numbers.
func (r *Resolver) Short(ctx context.Context, env *command.Env, styleID string, cites []Cite) ([]string, error) {
	st, err := r.loadStyle(styleID)
	if err != nil {
		return nil, err
	}
	out := []string{}
	if err := csl.AskCite("short", st, r.request(ctx, env, st, cites), &out); err != nil {
		return nil, command.Errorf("failed", "%v", err)
	}
	return out, nil
}

func (r *Resolver) loadStyle(id string) (*csl.Style, error) {
	if id == "" {
		id = DefaultStyle
	}
	return csl.StyleByID(r.userStyles, id)
}
