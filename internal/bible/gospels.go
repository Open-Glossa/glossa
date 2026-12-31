package bible

// The accounts the Gospels share (gospels.tsv, made by ./gospelsgen).

import (
	"context"
	_ "embed"
	"sort"
	"strconv"
	"strings"
	"sync"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

//go:embed gospels.tsv
var gospelsTSV string

type gospelEvent struct {
	title    string
	accounts []verse.Range
}

var gospelEvents = sync.OnceValue(func() []gospelEvent {
	var out []gospelEvent
	for _, line := range strings.Split(gospelsTSV, "\n") {
		title, list, ok := strings.Cut(line, "\t")
		if !ok || strings.HasPrefix(line, "#") {
			continue
		}
		e := gospelEvent{title: title}
		for _, f := range strings.Fields(list) {
			a, b, _ := strings.Cut(f, "-")
			first, err1 := strconv.Atoi(a)
			last, err2 := strconv.Atoi(b)
			if err1 == nil && err2 == nil { // the file is made by gospelsgen and checked by the tests
				e.accounts = append(e.accounts, verse.Range{Start: verse.ID(first), End: verse.ID(last)})
			}
		}
		out = append(out, e)
	}
	return out
})

// Account is an event one passage tells and where else the Gospels tell it.
type Account struct {
	Title  string   `json:"title"`
	Here   string   `json:"here" desc:"The part of the passage that tells it"`
	Others []string `json:"others" desc:"The same account elsewhere"`
}

type GospelParallelsParams struct {
	Ref string `json:"ref" required:"true" desc:"A Gospel passage, e.g. \"Mark 6\", in English numbering"`
}

func gospelParallels(_ context.Context, _ *command.Env, p GospelParallelsParams) ([]Account, error) {
	r, err := parseRef(p.Ref)
	if err != nil {
		return nil, err
	}
	type found struct {
		at verse.ID
		a  Account
	}
	var all []found
	for _, e := range gospelEvents() {
		for i, here := range e.accounts {
			if here.End < r.Start || here.Start > r.End {
				continue
			}
			a := Account{Title: e.title, Here: here.String()}
			for j, other := range e.accounts {
				if j != i {
					a.Others = append(a.Others, other.String())
				}
			}
			all = append(all, found{here.Start, a})
		}
	}
	sort.SliceStable(all, func(i, j int) bool { return all[i].at < all[j].at })
	out := make([]Account, len(all))
	for i, f := range all {
		out[i] = f.a
	}
	return out, nil
}
