package bible

import (
	"strings"
)

// The USFM and USX importers are in the Rust core (core/src/bible); these tables serve the
// other code that works with USFM book codes and styles.

// usfmBooks maps USFM book codes to verse book numbers.
var usfmBooks = map[string]int{}

func init() {
	codes := "GEN EXO LEV NUM DEU JOS JDG RUT 1SA 2SA 1KI 2KI 1CH 2CH EZR NEH EST JOB PSA PRO ECC SNG " +
		"ISA JER LAM EZK DAN HOS JOL AMO OBA JON MIC NAM HAB ZEP HAG ZEC MAL MAT MRK LUK JHN ACT ROM " +
		"1CO 2CO GAL EPH PHP COL 1TH 2TH 1TI 2TI TIT PHM HEB JAS 1PE 2PE 1JN 2JN 3JN JUD REV " +
		"TOB JDT ESG WIS SIR BAR LJE S3Y SUS BEL 1MA 2MA 3MA 4MA MAN 1ES 2ES PS2"
	for i, c := range strings.Fields(codes) {
		usfmBooks[c] = i + 1
	}
}

// USFMCode is the three-letter USFM code of a book number, such as JHN for 43, or "" for none.
func USFMCode(book int) string {
	for code, n := range usfmBooks {
		if n == book {
			return code
		}
	}
	return ""
}
