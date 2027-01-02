package bookmatch

import "github.com/Perlsowisdom/glossa/internal/corecmd"

// The steps of matching, as the core takes them, for the tests of each.

func read(b Book) (got struct {
	Words    []string `json:"words"`
	Surnames []string `json:"surnames"`
	Year     int      `json:"year"`
}) {
	if err := corecmd.Pure("core.bookmatch.read", b, &got); err != nil {
		panic(err)
	}
	return got
}

func words(title string) []string      { return read(Book{Title: title}).Words }
func surnames(authors string) []string { return read(Book{Authors: authors}).Surnames }
func bookYear(b Book) int              { return read(b).Year }
