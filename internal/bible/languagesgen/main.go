// Command languagesgen writes core/src/bible/languages.tsv: every two- and three-letter language
// code golang.org/x/text reads, with its canonical tag, base language, ISO 639-3 code and English
// name. Run it from internal/bible:
//
//	go run ./languagesgen > ../../core/src/bible/languages.tsv
package main

import (
	"bufio"
	"fmt"
	"os"

	"golang.org/x/text/language"
	"golang.org/x/text/language/display"
)

func main() {
	w := bufio.NewWriter(os.Stdout)
	defer w.Flush()
	var codes []string
	for a := 'a'; a <= 'z'; a++ {
		for b := 'a'; b <= 'z'; b++ {
			codes = append(codes, string([]rune{a, b}))
			for c := 'a'; c <= 'z'; c++ {
				codes = append(codes, string([]rune{a, b, c}))
			}
		}
	}
	names := display.English.Languages()
	for _, code := range codes {
		t, err := language.Parse(code)
		if err != nil {
			continue
		}
		b, _ := t.Base()
		base, iso3, name := b.String(), b.ISO3(), names.Name(b)
		// An undetermined language has no base; x/text would guess English.
		if t == language.Und {
			base, iso3, name = "", "", ""
		}
		fmt.Fprintf(w, "%s\t%s\t%s\t%s\t%s\n", code, t, base, iso3, name)
	}
}
