package repos

import (
	"path"
	"strconv"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/bible/sword"
	"github.com/Perlsowisdom/glossa/internal/licence"
)

// Source kinds.
const (
	KindSWORD   = "sword"   // a SWORD repository: mods.d.tar.gz and module folders
	KindEBible  = "ebible"  // eBible.org's translations.csv and USFM zips
	KindHelloAO = "helloao" // the Free Use Bible API: available_translations.json and complete.json
)

// Source is one catalogue.
type Source struct {
	ID        string `json:"id"`
	Name      string `json:"name"`
	Kind      string `json:"kind" desc:"sword, ebible, helloao or data"`
	URL       string `json:"url" desc:"Repository folder (sword) or site (ebible)"`
	Refreshed int64  `json:"refreshed_at,omitempty" desc:"Unix time in milliseconds of the last successful refresh"`
	Items     int    `json:"items" desc:"Entries in the cached catalogue"`
	Error     string `json:"error,omitempty" desc:"Why the last refresh failed"`
}

// Item is one text a catalogue offers.
type Item struct {
	Source       string           `json:"source"`
	SourceName   string           `json:"source_name"`
	ID           string           `json:"id" desc:"The item's ID in its source (SWORD module name or eBible.org translation ID)"`
	Name         string           `json:"name"`
	Abbreviation string           `json:"abbreviation,omitempty"`
	Language     string           `json:"language" desc:"BCP 47 language tag"`
	LanguageName string           `json:"language_name"`
	Kind         string           `json:"kind" desc:"bible, commentary, dictionary or book"`
	Version      string           `json:"version,omitempty"`
	Size         int64            `json:"size,omitempty" desc:"Bytes to download, when the catalogue says"`
	Licence      licence.Licence  `json:"licence" desc:"The licence mapped from the catalogue's own fields"`
	LicenceClear bool             `json:"licence_clear" desc:"False when the catalogue's words are unclear; bible.get then needs licence_type"`
	LicenceKind  licence.KindInfo `json:"licence_kind" desc:"The mapped licence as one of four kinds (free, open, read, personal), with its sentence and tags"`
	Rights       string           `json:"rights" desc:"What the source says about copyright and distribution, word for word"`
	About        string           `json:"about,omitempty"`
	Locked       bool             `json:"locked" desc:"Enciphered; needs the publisher's unlock key and is never installed"`
	Supported    bool             `json:"supported" desc:"OpenGlossa can install it"`
	Reason       string           `json:"reason,omitempty" desc:"Why it cannot be installed"`
	Origin       string           `json:"origin" desc:"Recorded as the installed module's source"`
	Installed    bool             `json:"installed"`
	Module       string           `json:"module,omitempty" desc:"Installed module ID"`
	Update       bool             `json:"update_available,omitempty"`
	DuplicateOf  *ItemRef         `json:"duplicate_of,omitempty" desc:"Set with include_duplicates: a more preferred source offers the same Bible, and this copy is normally hidden"`

	conf     *sword.Conf
	base     string // SWORD repository URL, eBible.org site or Free Use Bible API folder
	formerly string // an earlier Origin of the same item (a dataset that moved)
	kind     string // the source's kind, set where the item is installed in its own way (KindHelloAO)
}

// parsed is an item as the core reads it from a catalogue, with what installing it needs.
type parsed struct {
	Item
	Conf       *sword.Conf `json:"conf"`
	Base       string      `json:"base"`
	SourceKind string      `json:"source_kind"`
}

// parse reads a source's catalogue in the Rust core (core/src/bible/catalogue.rs), its items in ID
// order.
func parse(src Source, data []byte) ([]Item, error) {
	var read []parsed
	req := map[string]any{"op": "catalogue", "source": map[string]string{"id": src.ID, "name": src.Name, "url": src.URL, "kind": src.Kind}}
	if err := biblecore.CallData(req, data, &read); err != nil {
		return nil, err
	}
	var out []Item
	for _, p := range read {
		it := p.Item
		it.conf, it.base, it.kind = p.Conf, p.Base, p.SourceKind
		out = append(out, it)
	}
	return out, nil
}

// parseMasterList reads CrossWire's masterRepoList.conf. Only HTTPS repositories are used.
func parseMasterList(data []byte) []Source {
	var out []Source
	if err := biblecore.CallData(map[string]any{"op": "master_list"}, data, &out); err != nil {
		return nil
	}
	return out
}

// lang normalises a language code ("eng" becomes "en") and names it in English.
func lang(code, name string) (string, string) {
	var out [2]string
	if err := biblecore.Call(map[string]any{"op": "language", "code": code, "name": name}, &out); err != nil {
		return "und", name
	}
	return out[0], out[1]
}

func validItemID(id string) bool {
	if id == "" || len(id) > 64 {
		return false
	}
	for _, r := range id {
		if !(r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' || r >= '0' && r <= '9' || r == '-' || r == '_') {
			return false
		}
	}
	return true
}

func atoi(s string) int { n, _ := strconv.Atoi(s); return n }

// newer reports whether version a is later than b: dotted numbers compare numerically, other
// strings (eBible.org dates) as text.
func newer(a, b string) bool {
	if a == "" || a == b {
		return false
	}
	if b == "" {
		return true
	}
	pa, pb := strings.Split(a, "."), strings.Split(b, ".")
	numeric := true
	for _, p := range append(append([]string{}, pa...), pb...) {
		if _, err := strconv.Atoi(p); err != nil {
			numeric = false
		}
	}
	if !numeric {
		return a > b
	}
	for i := 0; i < max(len(pa), len(pb)); i++ {
		x, y := 0, 0
		if i < len(pa) {
			x = atoi(pa[i])
		}
		if i < len(pb) {
			y = atoi(pb[i])
		}
		if x != y {
			return x > y
		}
	}
	return false
}

// joinURL appends slash-separated parts to a base URL.
func joinURL(base string, parts ...string) string {
	return strings.TrimRight(base, "/") + "/" + strings.TrimLeft(path.Join(parts...), "/")
}
