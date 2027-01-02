package sword

import (
	"errors"
	"fmt"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// The module files themselves are read in the Rust core (core/src/bible/sword).

type driver struct {
	compressed bool
	sizeBytes  int // 2 or 4
}

var drivers = map[string]driver{
	"rawtext": {false, 2}, "rawtext4": {false, 4},
	"ztext": {true, 2}, "ztext4": {true, 4},
	// commentaries use the same verse index as Bibles
	"rawcom": {false, 2}, "rawcom4": {false, 4},
	"zcom": {true, 2}, "zcom4": {true, 4},
}

var testaments = [2]string{"ot", "nt"}

// ErrLocked is returned for enciphered modules.
var ErrLocked = errors.New("sword: the module is locked; it needs the publisher's unlock key")

// Supported reports whether Glossa can read a module, and why not.
func Supported(c Conf) error {
	if c.Locked() {
		return ErrLocked
	}
	drv := strings.ToLower(c.Driver())
	d, verseKeyed := drivers[drv]
	ld, dict := ldDrivers[drv]
	if !verseKeyed && !dict {
		return fmt.Errorf("sword: %s modules (%s) cannot be read yet", c.Kind(), c.Driver())
	}
	if d.compressed || ld.compressed {
		switch strings.ToUpper(c.Get("CompressType")) {
		case "ZIP", "BZIP2":
		case "", "LZSS", "XZ":
			return fmt.Errorf("sword: %s compression cannot be read yet", firstNonEmpty(c.Get("CompressType"), "LZSS"))
		default:
			return fmt.Errorf("sword: unknown compression %q", c.Get("CompressType"))
		}
	}
	switch strings.ToUpper(c.Get("Encoding")) {
	case "", "UTF-8", "LATIN-1":
	default:
		return fmt.Errorf("sword: %s text encoding cannot be read", c.Get("Encoding"))
	}
	switch strings.ToLower(c.Get("SourceType")) {
	case "", "plaintext", "osis", "thml", "gbf":
	case "tei":
		if !dict {
			return fmt.Errorf("sword: TEI markup cannot be read in %s modules", c.Kind())
		}
	default:
		return fmt.Errorf("sword: %s markup cannot be read", c.Get("SourceType"))
	}
	if !verseKeyed {
		return nil
	}
	if _, ok := LookupVersification(c.Get("Versification")); !ok {
		return fmt.Errorf("sword: the %s verse numbering is not supported yet", c.Get("Versification"))
	}
	return nil
}

func firstNonEmpty(a, b string) string {
	if a != "" {
		return a
	}
	return b
}

// DataFiles lists the files a module's folder (Folder) may hold. A testament's files are absent
// when the module has no books in it.
func DataFiles(c Conf) []string {
	if ld, ok := ldDrivers[strings.ToLower(c.Driver())]; ok {
		p := ldPrefix(c)
		if ld.compressed {
			return []string{p + ".idx", p + ".dat", p + ".zdx", p + ".zdt"}
		}
		return []string{p + ".idx", p + ".dat"}
	}
	d := drivers[strings.ToLower(c.Driver())]
	var out []string
	b := blockLetter(c)
	for _, t := range testaments {
		if d.compressed {
			out = append(out, t+"."+b+"zs", t+"."+b+"zv", t+"."+b+"zz")
		} else {
			out = append(out, t, t+".vss")
		}
	}
	return out
}

// Text is a Bible module's files in a folder.
type Text struct {
	dir  string
	conf Conf
	v11n *Versification
}

// files tells the core where a module's files are and how to read them.
func (t *Text) files(op string) map[string]any {
	c := t.conf
	return map[string]any{"op": op, "dir": t.dir, "driver": c.Driver(), "versification": c.Get("Versification"),
		"latin": strings.EqualFold(c.Get("Encoding"), "Latin-1"), "bzip2": strings.EqualFold(c.Get("CompressType"), "BZIP2"),
		"block": blockLetter(c)}
}

// Open checks a module folder: the module must be supported, and each testament's index must
// have exactly the entries its numbering needs, which also confirms the numbering is right.
func Open(dir string, c Conf) (*Text, error) {
	if err := Supported(c); err != nil {
		return nil, err
	}
	v, _ := LookupVersification(c.Get("Versification"))
	t := &Text{dir: dir, conf: c, v11n: v}
	var system verse.System
	if err := biblecore.Call(t.files("sword_check"), &system); err != nil {
		return nil, err
	}
	return t, nil
}

// System is the Glossa numbering the module's verse IDs are in.
func (t *Text) System() verse.System { return t.v11n.System }

// Walk calls emit for every non-empty entry in canonical order.
func (t *Text) Walk(emit func(id verse.ID, intro bool, markup string) error) error {
	var entries []struct {
		ID     verse.ID
		Intro  bool
		Markup string
	}
	if err := biblecore.Call(t.files("sword_walk"), &entries); err != nil {
		return err
	}
	for _, e := range entries {
		if err := emit(e.ID, e.Intro, e.Markup); err != nil {
			return err
		}
	}
	return nil
}

// Versification is the module's verse numbering.
func (t *Text) Versification() *Versification { return t.v11n }

// blockLetter is the letter compressed modules use for their block size: b for BOOK (the default),
// c for CHAPTER and v for VERSE, as in nt.czv for a chapter-blocked New Testament index.
func blockLetter(c Conf) string {
	switch strings.ToUpper(c.Get("BlockType")) {
	case "CHAPTER":
		return "c"
	case "VERSE":
		return "v"
	}
	return "b"
}
