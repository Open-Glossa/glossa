package bible

import (
	"fmt"
	"strconv"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/verse"
)

// osisVerse reads "Gen.1.1", ignoring a work prefix such as "KJV:".
func osisVerse(ref string) (verse.ID, error) {
	if _, after, ok := strings.Cut(ref, ":"); ok {
		ref = after
	}
	p := strings.Split(ref, ".")
	if len(p) < 3 {
		return 0, fmt.Errorf("not a verse reference")
	}
	b, ok := verse.LookupBook(p[0])
	if !ok {
		return 0, fmt.Errorf("unknown book %q", p[0])
	}
	c, err1 := strconv.Atoi(p[1])
	v, err2 := strconv.Atoi(strings.TrimRight(p[2], "abcdefgh!"))
	if err1 != nil || err2 != nil {
		return 0, fmt.Errorf("bad numbers")
	}
	return verse.Make(b.Number, c, v)
}
