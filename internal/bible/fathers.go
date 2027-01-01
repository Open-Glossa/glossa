package bible

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
)

// The Church Fathers commentary (github.com/narski00/bible-commentaries) is a SWORD commentary whose entries hold
// several excerpts. The Rust core writes each one's heading and leaves out the translations that may not be kept
// (core/src/bible/fathers.rs).

const excerptMark = "\x1e"

// translators reads the package's table of translators and says which rows to keep.
func translators(dir string) ([]bool, error) {
	raw, err := os.ReadFile(filepath.Join(dir, "works.json"))
	if err != nil {
		return nil, fmt.Errorf("bible: the commentary lists no translators: %w", err)
	}
	var keep []bool
	err = biblecore.CallData(map[string]any{"op": "translators"}, raw, &keep)
	return keep, err
}

// labelExcerpts rewrites an entry's excerpt records as ThML; an entry without records is returned as it is. keep nil
// allows every translation by a person.
func labelExcerpts(entry string, keep []bool) (string, error) {
	if !strings.Contains(entry, excerptMark) {
		return entry, nil
	}
	var out string
	err := biblecore.Call(map[string]any{"op": "excerpts", "entry": entry, "keep": keep}, &out)
	return out, err
}
