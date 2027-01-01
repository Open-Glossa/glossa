package reader

import (
	"context"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/bookmatch"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/library"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// BookMatch is a library book a file's "about" record may be.
type BookMatch struct {
	ItemID  string   `json:"item_id"`
	Title   string   `json:"title"`
	Authors []string `json:"authors"`
	How     string   `json:"how" enum:"given,remembered,isbn,title" desc:"given: chosen by the person; remembered: confirmed before; isbn: the same ISBN; title: the same title and author"`
}

func (s *service) bookMatch(ctx context.Context, env *command.Env, id, how string) (BookMatch, bool) {
	res, err := s.reg.Run(ctx, env, "library.item", []byte(`{"id":"`+id+`"}`))
	if err != nil {
		return BookMatch{}, false
	}
	it, ok := res.(library.Item)
	if !ok {
		return BookMatch{}, false
	}
	m := BookMatch{ItemID: it.ID, Title: it.Title, Authors: []string{}, How: how}
	for _, p := range it.People {
		if p.Role == "author" {
			m.Authors = append(m.Authors, p.Name)
		}
	}
	return m, true
}

// findBook looks for the library book a file is about: one the person confirmed before, then the same ISBN, then the
// same title and author by From Logos's rules (bookmatch.MatchAll). It never guesses past that.
func (s *service) findBook(ctx context.Context, env *command.Env, a ImportAbout) (BookMatch, bool) {
	known, err := store.Read[[]struct {
		ItemID string `json:"item_id"`
		How    string `json:"how"`
	}](ctx, env.Store, "exchange.remembered", a)
	if err != nil {
		return BookMatch{}, false
	}
	for _, k := range known {
		if m, ok := s.bookMatch(ctx, env, k.ItemID, k.How); ok {
			return m, true
		}
	}
	if strings.TrimSpace(a.Title) == "" {
		return BookMatch{}, false
	}
	var free []bookmatch.FreeItem
	for offset := 0; ; offset += 1000 {
		res, err := s.reg.Run(ctx, env, "library.items", []byte(`{"limit":1000,"offset":`+itoa(offset)+`}`))
		if err != nil {
			break
		}
		list, ok := res.(library.ItemsResult)
		if !ok {
			break
		}
		for _, it := range list.Items {
			name := it.Title
			if it.Subtitle != "" {
				name += ": " + it.Subtitle
			}
			free = append(free, bookmatch.FreeItem{Source: "library", ID: it.ID, Name: name, About: strings.Join(it.Authors, "; "), Language: it.Language, Kind: "any", Installed: true})
		}
		if len(list.Items) < 1000 {
			break
		}
	}
	got := bookmatch.MatchAll([]bookmatch.Book{{Title: a.Title, Authors: strings.Join(a.Authors, "; "), Type: "text.monograph"}}, free)
	if m, ok := got[0]; ok {
		return s.bookMatch(ctx, env, m.Item.ID, "title")
	}
	return BookMatch{}, false
}

func itoa(n int) string {
	if n == 0 {
		return "0"
	}
	var b []byte
	for ; n > 0; n /= 10 {
		b = append([]byte{byte('0' + n%10)}, b...)
	}
	return string(b)
}
