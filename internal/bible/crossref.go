package bible

import (
	"bufio"
	"context"
	_ "embed"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/verse"
)

// InstallCrossRefs makes a cross-reference set from tab-separated lines "from<TAB>to<TAB>votes"
// with OSIS references, as OpenBible.info publishes them ("Gen.1.1<TAB>John.1.1-John.1.3<TAB>384").
// Lines with no votes or fewer than one are left out; each verse keeps its best perVerse targets.
// The Rust core reads the lines (core/src/bible/tables.rs).
func (l *Library) InstallCrossRefs(ctx context.Context, o InstallOptions, r io.Reader, perVerse int) (Meta, []string, error) {
	data, err := io.ReadAll(r)
	if err != nil {
		return Meta{}, nil, err
	}
	o.Kind = KindCrossRef
	return l.finishCore(ctx, o, map[string]any{"op": "cross_references", "per_verse": max(perVerse, 0)}, data)
}

// apiCrossRefs is one chapter of the Free Use Bible API's open-cross-ref dataset (OpenBible.info's cross-references).
type apiCrossRefs struct {
	Book    struct{ ID string }
	Chapter struct {
		Number  int
		Content []struct {
			Verse      int
			References []struct {
				Book                            string
				Chapter, Verse, EndVerse, Score int
			}
		}
	}
}

// crossRefEnds holds the true last verse of the ranges whose chapter the open-cross-ref dataset does not let us work out:
// lines "from<TAB>first<TAB>last", taken from OpenBible.info's cross_references.txt of 2026-12-21 (CC BY 4.0).
//
//go:embed crossref_ends.tsv
var crossRefEnds string

// CrossRefLines rewrites chapters of the open-cross-ref dataset, one JSON document after another, as the lines
// InstallCrossRefs reads. The dataset gives a range's last verse but not its chapter: it is taken from crossRefEnds,
// else a last verse before the first one is in the next chapter and any other in the same chapter.
func CrossRefLines(r io.Reader, w io.Writer) error {
	osis := func(book string, chapter, v int) string {
		b, ok := verse.BookByNumber(usfmBooks[book])
		if !ok {
			return book // reported as a warning by InstallCrossRefs
		}
		return fmt.Sprintf("%s.%d.%d", b.OSIS, chapter, v)
	}
	ends := map[string]string{}
	for _, line := range strings.Split(crossRefEnds, "\n") {
		if f := strings.Fields(line); len(f) == 3 {
			ends[f[0]+" "+f[1]] = f[2]
		}
	}
	out := bufio.NewWriter(w)
	for dec := json.NewDecoder(r); ; {
		var c apiCrossRefs
		if err := dec.Decode(&c); errors.Is(err, io.EOF) {
			return out.Flush()
		} else if err != nil {
			return fmt.Errorf("the cross-references could not be read: %w", err)
		}
		for _, v := range c.Chapter.Content {
			from := osis(c.Book.ID, c.Chapter.Number, v.Verse)
			for _, t := range v.References {
				to := osis(t.Book, t.Chapter, t.Verse)
				end := ends[from+" "+to]
				switch {
				case t.EndVerse > 0 && strings.HasSuffix(end, fmt.Sprintf(".%d", t.EndVerse)):
					to += "-" + end
				case t.EndVerse > t.Verse:
					to += "-" + osis(t.Book, t.Chapter, t.EndVerse)
				case t.EndVerse > 0 && t.EndVerse < t.Verse:
					to += "-" + osis(t.Book, t.Chapter+1, t.EndVerse)
				}
				fmt.Fprintf(out, "%s\t%s\t%d\n", from, to, t.Score)
			}
		}
	}
}
