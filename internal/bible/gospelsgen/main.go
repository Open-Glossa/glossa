// Command gospelsgen writes core/src/bible/gospels.tsv, the accounts the Gospels share, from Bible
// Ontology's out/gospel-events.jsonl.gz (CC BY 4.0). Run it from internal/bible:
//
//	go run ./gospelsgen path/to/gospel-events.jsonl.gz > ../../core/src/bible/gospels.tsv
package main

import (
	"bufio"
	"compress/gzip"
	"encoding/json"
	"fmt"
	"log"
	"os"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/verse"
)

type event struct {
	Title    string `json:"title"`
	Tellings []struct {
		Start string `json:"start"`
		End   string `json:"end"`
	} `json:"tellings"`
	Joined []struct {
		A, B    string
		Aligned int `json:"verses_aligned"`
	} `json:"joined_by"`
}

func main() {
	f, err := os.Open(os.Args[1])
	if err != nil {
		log.Fatal(err)
	}
	defer f.Close()
	z, err := gzip.NewReader(f)
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println("# The accounts the Gospels share, from Bible Ontology by Doug Egge (bibleontology.org), CC BY 4.0, which")
	fmt.Println("# takes them from the Berean Standard Bible's headings and notes. Made by ./gospelsgen.")
	fmt.Println("# title <TAB> one account per Gospel passage, first-last as BBCCCVVV")
	in := bufio.NewScanner(z)
	in.Buffer(nil, 1<<20)
	for in.Scan() {
		var e event
		if err := json.Unmarshal(in.Bytes(), &e); err != nil {
			log.Fatal(err)
		}
		// A telling is kept only when some of its wording matches another's: the headings' notes alone also point
		// to passages that are merely about the same thing (the rich man and Lazarus, John 5).
		shares := map[string]bool{}
		for _, j := range e.Joined {
			if j.Aligned > 0 {
				shares[j.A], shares[j.B] = true, true
			}
		}
		var kept []string
		for _, t := range e.Tellings {
			if !shares[t.Start] {
				continue
			}
			a, errA := verse.Parse(t.Start)
			b, errB := verse.Parse(t.End)
			if errA != nil || errB != nil {
				log.Fatalf("bad reference in %q", e.Title)
			}
			kept = append(kept, fmt.Sprintf("%d-%d", a.Start, b.End))
		}
		if len(kept) > 1 {
			fmt.Printf("%s\t%s\n", e.Title, strings.Join(kept, " "))
		}
	}
	if err := in.Err(); err != nil {
		log.Fatal(err)
	}
}
