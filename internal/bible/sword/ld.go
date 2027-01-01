package sword

import (
	"fmt"
	"path"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
)

// Dictionary modules (lexicons, Bible dictionaries) are keyed by headword. Their files are read in
// the Rust core (core/src/bible/sword/dict.rs).
var ldDrivers = map[string]struct{ compressed, size4 bool }{
	"rawld": {false, false}, "rawld4": {false, true}, "zld": {true, false},
}

// ldPrefix is the file name prefix of a dictionary's files: the last part of its DataPath.
func ldPrefix(c Conf) string {
	return path.Base(strings.TrimSuffix(strings.TrimPrefix(strings.TrimSpace(c.Get("DataPath")), "./"), "/"))
}

// Dict is a dictionary module's files in a folder.
type Dict struct {
	dir  string
	conf Conf
}

// OpenDict checks that a module is a dictionary Glossa can read.
func OpenDict(dir string, c Conf) (*Dict, error) {
	if err := Supported(c); err != nil {
		return nil, err
	}
	if _, ok := ldDrivers[strings.ToLower(c.Driver())]; !ok {
		return nil, fmt.Errorf("sword: %s is not a dictionary driver", c.Driver())
	}
	return &Dict{dir: dir, conf: c}, nil
}

// Walk calls emit for every entry with its key and text, in key order.
func (d *Dict) Walk(emit func(key, text string) error) error {
	var entries []struct{ Key, Text string }
	c := d.conf
	err := biblecore.Call(map[string]any{"op": "sword_dict", "dir": d.dir, "prefix": ldPrefix(c), "driver": c.Driver(),
		"latin": strings.EqualFold(c.Get("Encoding"), "Latin-1"), "bzip2": strings.EqualFold(c.Get("CompressType"), "BZIP2")}, &entries)
	if err != nil {
		return err
	}
	for _, e := range entries {
		if err := emit(e.Key, e.Text); err != nil {
			return err
		}
	}
	return nil
}
