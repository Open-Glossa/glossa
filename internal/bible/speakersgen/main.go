// Command speakersgen writes core/src/bible/speakers.tsv, who speaks in each verse, from Glyssen's
// CharacterVerse.txt (MIT). Run it from internal/bible:
//
//	go run ./speakersgen path/to/CharacterVerse.txt > ../../core/src/bible/speakers.tsv
package main

import (
	"bufio"
	"fmt"
	"log"
	"os"
	"sort"
	"strconv"
	"strings"
)

// books are the USFM codes in canonical order, so a book's number is its place here plus one.
var books = strings.Fields("GEN EXO LEV NUM DEU JOS JDG RUT 1SA 2SA 1KI 2KI 1CH 2CH EZR NEH EST JOB PSA PRO ECC SNG ISA JER LAM " +
	"EZK DAN HOS JOL AMO OBA JON MIC NAM HAB ZEP HAG ZEC MAL MAT MRK LUK JHN ACT ROM 1CO 2CO GAL EPH PHP COL 1TH 2TH " +
	"1TI 2TI TIT PHM HEB JAS 1PE 2PE 1JN 2JN 3JN JUD REV")

// kinds are the quote types kept: true is the speaker's words, false is words that may be theirs (the
// translations differ). The rest, such as scripture quoted in passing or a hypothetical speaker, are left out.
var kinds = map[string]bool{"Normal": true, "Implicit": true, "Dialogue": true, "ImplicitWithPotentialSelfQuote": true, "Potential": false}

func main() {
	f, err := os.Open(os.Args[1])
	if err != nil {
		log.Fatal(err)
	}
	defer f.Close()
	number := map[string]int{}
	for i, b := range books {
		number[b] = i + 1
	}
	said := map[string]map[int]bool{} // speaker → verse → certain
	in := bufio.NewScanner(f)
	for in.Scan() {
		r := strings.Split(strings.TrimPrefix(in.Text(), "\ufeff"), "\t")
		if len(r) < 7 || number[r[0]] == 0 {
			continue
		}
		certain, kept := kinds[r[6]]
		if !kept {
			continue
		}
		chapter, err := strconv.Atoi(r[1])
		if err != nil {
			log.Fatalf("bad chapter in %q", in.Text())
		}
		first, last, isRange := strings.Cut(r[2], "-")
		if !isRange {
			last = first
		}
		a, errA := strconv.Atoi(first)
		b, errB := strconv.Atoi(last)
		if errA != nil || errB != nil {
			log.Fatalf("bad verse in %q", in.Text())
		}
		// "James/John" is each of them.
		for _, who := range strings.Split(r[3], "/") {
			// Glyssen gives the old and the young their own voices: here they are one person.
			for _, age := range []string{" (old)", " (young)", " (child)", " (boy)", " (dead)"} {
				who = strings.TrimSuffix(who, age)
			}
			if who == "" || who == "Needs Review" || strings.HasPrefix(who, "narrator-") {
				continue
			}
			if said[who] == nil {
				said[who] = map[int]bool{}
			}
			for v := a; v <= b; v++ {
				id := number[r[0]]*1_000_000 + chapter*1_000 + v
				said[who][id] = said[who][id] || certain
			}
		}
	}
	if err := in.Err(); err != nil {
		log.Fatal(err)
	}
	names := make([]string, 0, len(said))
	for n := range said {
		names = append(names, n)
	}
	sort.Strings(names)
	out := bufio.NewWriter(os.Stdout)
	defer out.Flush()
	fmt.Fprintln(out, "# Who speaks in each verse (English numbering, BBCCCVVV), from Glyssen's CharacterVerse.txt:")
	fmt.Fprintln(out, "# Copyright (c) 2014-2020 SIL LSDev and Faith Comes By Hearing, MIT licence. Made by ./speakersgen.")
	fmt.Fprintln(out, "# speaker <TAB> verses (runs as first-last; a trailing ? marks words that may be theirs)")
	for _, n := range names {
		ids := make([]int, 0, len(said[n]))
		for id := range said[n] {
			ids = append(ids, id)
		}
		sort.Ints(ids)
		var runs []string
		for i := 0; i < len(ids); {
			j := i
			for j+1 < len(ids) && ids[j+1] == ids[j]+1 && said[n][ids[j+1]] == said[n][ids[i]] {
				j++
			}
			run := strconv.Itoa(ids[i])
			if j > i {
				run += "-" + strconv.Itoa(ids[j])
			}
			if !said[n][ids[i]] {
				run += "?"
			}
			runs = append(runs, run)
			i = j + 1
		}
		fmt.Fprintf(out, "%s\t%s\n", n, strings.Join(runs, " "))
	}
}
