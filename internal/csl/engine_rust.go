//go:build !js && !goindex

package csl

/*
#cgo linux,!android,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/linux_amd64
#cgo linux,!android,arm64 LDFLAGS: -L${SRCDIR}/../../core/lib/linux_arm64
#cgo android,arm64 LDFLAGS: -L${SRCDIR}/../../core/lib/android_arm64
#cgo android,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/android_amd64
#cgo darwin,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/darwin_amd64
#cgo darwin,arm64 LDFLAGS: -L${SRCDIR}/../../core/lib/darwin_arm64
#cgo windows,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/windows_amd64
#cgo LDFLAGS: -lglossacore
#cgo linux,!android LDFLAGS: -lm -ldl -lpthread
#cgo android LDFLAGS: -lm -ldl
#cgo windows LDFLAGS: -lkernel32 -lntdll -luserenv -lws2_32 -ldbghelp -lsynchronization
#include <stdlib.h>
#include "glossacsl.h"
#include "../search/glossacore_stamp.h" // written by scripts/build-core.sh
*/
import "C"

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"sort"
	"strings"
	"unsafe"
)

// coreStamp puts the linked library's hash in this package, so a new library is a new build.
var coreStamp = C.GC_STAMP

// ask sends one request to the Rust formatter and reads its answer into out.
func ask(request, out any) error {
	raw, err := json.Marshal(request)
	if err != nil {
		return fmt.Errorf("csl: %w", err)
	}
	creq := C.CString(string(raw))
	defer C.free(unsafe.Pointer(creq))
	r := C.gc_csl(creq)
	defer C.gc_free(r)
	var v struct {
		OK  json.RawMessage `json:"ok"`
		Err string          `json:"err"`
	}
	if err := json.Unmarshal([]byte(C.GoString(r)), &v); err != nil {
		return fmt.Errorf("csl: %w", err)
	}
	if v.Err != "" {
		return errors.New(v.Err)
	}
	return json.Unmarshal(v.OK, out)
}

// Style is a CSL style. Rust reads it; Go keeps what it says about itself and its source.
type Style struct {
	ID, Title string
	Class     string // "in-text" or "note"
	Version   string

	// Dependent styles hold only metadata and a link to the independent parent style.
	Dependent  bool
	ParentLink string

	Locale       string `json:"DefaultLocale"` // its own default-locale, if it names one
	Bibliography bool   `json:"HasBibliography"`

	xml string
	// parent is the style a dependent one follows, once WithParent has joined them.
	parent string
}

// LoadStyle reads a CSL style (independent or dependent).
func LoadStyle(r io.Reader) (*Style, error) {
	b, err := io.ReadAll(r)
	if err != nil {
		return nil, fmt.Errorf("csl: %w", err)
	}
	s := &Style{xml: string(b)}
	if err := ask(map[string]any{"op": "style", "xml": s.xml}, s); err != nil {
		return nil, err
	}
	return s, nil
}

// WithParent makes a dependent style render with its parent's rules, keeping the dependent's
// own title and default locale.
func (s *Style) WithParent(parent *Style) *Style {
	if !s.Dependent || parent == nil {
		return s
	}
	c := *s
	c.Class, c.Version, c.Bibliography = parent.Class, parent.Version, parent.Bibliography
	c.Dependent, c.ParentLink, c.parent = false, "", parent.xml
	// A dependent style that names no locale takes its parent's.
	if c.Locale == "" {
		c.Locale = parent.Locale
	}
	return &c
}

// DefaultLocale is the style's default-locale (en-US when unset).
func (s *Style) DefaultLocale() string {
	if s.Locale == "" {
		return "en-US"
	}
	return s.Locale
}

// HasBibliography reports whether the style defines a bibliography.
func (s *Style) HasBibliography() bool { return s.Bibliography }

// Locale is a CSL locale file.
type Locale struct {
	Lang string
	xml  string
}

// LoadLocale reads a CSL locale file.
func LoadLocale(r io.Reader) (*Locale, error) {
	b, err := io.ReadAll(r)
	if err != nil {
		return nil, fmt.Errorf("csl: %w", err)
	}
	l := &Locale{xml: string(b)}
	if err := ask(map[string]any{"op": "locale", "xml": l.xml}, l); err != nil {
		return nil, err
	}
	return l, nil
}

// Locales is a set of locale files by language tag.
type Locales struct{ byLang map[string]*Locale }

// NewLocales builds a set from locale files.
func NewLocales(ls ...*Locale) *Locales {
	s := &Locales{byLang: map[string]*Locale{}}
	for _, l := range ls {
		s.Add(l)
	}
	return s
}

// Add puts a locale in the set, replacing one for the same language.
func (s *Locales) Add(l *Locale) { s.byLang[strings.ToLower(l.Lang)] = l }

// wanted is the files a run can use: en-US, the language's own and its primary dialect's.
func (s *Locales) wanted(lang string) []string {
	out := []string{}
	if s == nil {
		return out
	}
	short, _, _ := strings.Cut(strings.ToLower(lang), "-")
	var keys []string
	for k := range s.byLang {
		if base, _, _ := strings.Cut(k, "-"); k == "en-us" || base == short {
			keys = append(keys, k)
		}
	}
	sort.Strings(keys)
	for _, k := range keys {
		out = append(out, s.byLang[k].xml)
	}
	return out
}

// ParseItem reads one CSL-JSON item.
func ParseItem(b []byte) (*Item, error) {
	if !json.Valid(b) {
		return nil, errors.New("csl: item: not valid JSON")
	}
	it := NewItem("", "")
	if err := ask(map[string]any{"op": "item", "item": json.RawMessage(bytes.TrimSpace(b))}, it); err != nil {
		return nil, err
	}
	return it, nil
}

// Processor renders citations and a bibliography for a style, locales and a set of items. It
// holds the document; each rendering sends all of it to Rust.
type Processor struct {
	style       *Style
	locales     *Locales
	lang        string
	noPositions bool

	items    map[string]*Item
	extra    []string // registered without citing
	clusters []Cluster
}

// New makes a Processor. Items may be added later with AddItems.
func New(style *Style, locales *Locales, items []*Item, opts ...Option) (*Processor, error) {
	if style == nil || style.Dependent {
		return nil, fmt.Errorf("csl: need an independent style (resolve the parent with WithParent)")
	}
	p := &Processor{style: style, locales: locales, items: map[string]*Item{}}
	for _, o := range opts {
		o(p)
	}
	if p.lang == "" {
		p.lang = style.DefaultLocale()
	}
	p.AddItems(items...)
	return p, nil
}

// AddItems makes items available for citing.
func (p *Processor) AddItems(items ...*Item) {
	for _, it := range items {
		p.items[it.ID] = it
	}
}

// Register puts items in the bibliography (and in disambiguation) without citing them.
func (p *Processor) Register(ids ...string) { p.extra = append(p.extra, ids...) }

// Cite adds a cluster at the end of the document and returns its rendering. Earlier clusters
// can change when a later one is added (year suffixes, citation numbers), so call Citations
// for the whole document.
func (p *Processor) Cite(c Cluster) (Citation, error) {
	if err := p.AddCluster(c); err != nil {
		return Citation{}, err
	}
	cs, err := p.citations()
	if err != nil {
		return Citation{}, err
	}
	return cs[len(cs)-1], nil
}

// AddCluster appends a cluster in document order.
func (p *Processor) AddCluster(c Cluster) error {
	for _, ci := range c.Items {
		if p.items[ci.ID] == nil {
			return fmt.Errorf("csl: cite of unknown item %q", ci.ID)
		}
	}
	p.clusters = append(p.clusters, c)
	return nil
}

// document is the request that renders p.
func (p *Processor) document(op string) map[string]any {
	ids := make([]string, 0, len(p.items))
	for id := range p.items {
		ids = append(ids, id)
	}
	sort.Strings(ids)
	items := make([]*Item, len(ids))
	for i, id := range ids {
		items[i] = p.items[id]
	}
	d := map[string]any{"op": op, "style": p.style.xml, "locales": p.locales.wanted(p.lang), "lang": p.lang,
		"no_positions": p.noPositions, "items": items, "register": p.extra, "clusters": p.clusters}
	if p.style.parent != "" {
		d["parent"] = p.style.parent
	}
	return d
}

func (p *Processor) citations() ([]Citation, error) {
	var out []Citation
	err := ask(p.document("citations"), &out)
	return out, err
}

// Citations renders every cluster in document order.
func (p *Processor) Citations() []Citation {
	out, err := p.citations()
	if err != nil {
		panic(err) // the style, locales and items were all accepted already
	}
	return out
}

// Bibliography renders the bibliography for every cited and registered item.
func (p *Processor) Bibliography() []Entry { return p.BibliographyFiltered(nil) }

// BibliographyFiltered is Bibliography limited to the items keep accepts.
func (p *Processor) BibliographyFiltered(keep func(*Item) bool) []Entry {
	d := p.document("bibliography")
	if keep != nil {
		only := []string{}
		for id, it := range p.items {
			if keep(it) {
				only = append(only, id)
			}
		}
		d["only"] = only
	}
	var out []Entry
	if err := ask(d, &out); err != nil {
		panic(err) // as in Citations
	}
	return out
}

// BibliographyHTML wraps the entries as the CSL HTML bibliography block.
func (p *Processor) BibliographyHTML() string {
	var b strings.Builder
	b.WriteString("<div class=\"csl-bib-body\">\n")
	for _, e := range p.Bibliography() {
		b.WriteString("  <div class=\"csl-entry\">" + e.Output.HTML + "</div>\n")
	}
	b.WriteString("</div>")
	return b.String()
}
