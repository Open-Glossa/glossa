package repos

import (
	"context"
	"encoding/json"
	"fmt"
	"strings"
	"sync"

	"github.com/Perlsowisdom/glossa/internal/bible"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

// The two Bibles offered at first start that the Free Use Bible API serves without word data can be given it
// afterwards (bible.words):
//   - the Berean Standard Bible, from the API's "bsb-interlinear" dataset: one file for each chapter, about
//     14 MB compressed, where the Berean tables themselves are 85 MB;
//   - the King James Version, from eBible.org's copy with Strong's numbers, whose text is the same verse for verse.

const (
	bsbWordsSet = "d/bsb-interlinear"
	taggedKJV   = "eng-kjv2006" // eBible.org's King James with Strong's numbers
)

type WordsParams struct {
	Module string `json:"module" required:"true" desc:"An installed Berean Standard Bible or King James Version from the Free Use Bible API"`
}

// plainFrom says whether an installed module is the given translation from the Free Use Bible API.
func (s *Service) plainFrom(m bible.Meta, id string) bool {
	return m.Source == strings.TrimRight(s.helloao, "/")+"/"+id+"/"
}

func (s *Service) wordsCmd(ctx context.Context, _ *command.Env, p WordsParams) (bible.Meta, error) {
	m, err := s.lib.Get(p.Module)
	if err != nil {
		return bible.Meta{}, command.Errorf("not_found", "%v", err)
	}
	if m.Tagged {
		return m.Meta, nil
	}
	item := "BSB"
	switch {
	case s.plainFrom(m.Meta, "BSB"):
	case s.plainFrom(m.Meta, "eng_kjv"):
		item = "eng_kjv"
	default:
		return bible.Meta{}, command.Errorf("bad_params", "there is no word data for %s; it is for the Berean "+
			"Standard Bible and the King James Version from the Free Use Bible API", m.Name)
	}
	if err := s.online(); err != nil {
		return bible.Meta{}, err
	}
	key := "helloao/" + item
	s.mu.Lock()
	if _, busy := s.progress[key]; busy {
		s.mu.Unlock()
		return bible.Meta{}, command.Errorf("unavailable", "%s is already being installed", m.Name)
	}
	s.progress[key] = &Progress{Source: "helloao", Item: item, Phase: "words"}
	s.mu.Unlock()
	defer func() {
		s.mu.Lock()
		delete(s.progress, key)
		s.mu.Unlock()
	}()
	var out bible.Meta
	if item == "BSB" {
		out, err = s.addWords(ctx, key, m.ID)
	} else {
		out, err = s.replaceKJV(ctx, key, m.Meta)
	}
	if err != nil {
		return bible.Meta{}, command.Errorf("failed", "%s: %v", m.Name, err)
	}
	return out, nil
}

// replaceKJV installs eBible.org's tagged King James in the plain one's place, keeping its ID and name.
func (s *Service) replaceKJV(ctx context.Context, key string, m bible.Meta) (bible.Meta, error) {
	it := Item{ID: taggedKJV, base: s.ebible}
	out, _, err := s.installEBible(ctx, key, it, 0, bible.InstallOptions{ID: m.ID, Name: m.Name,
		Abbreviation: m.Abbreviation, Language: m.Language, Source: s.ebible + "/" + taggedKJV + "/",
		Licence: m.Licence, Replace: true})
	if err != nil {
		return bible.Meta{}, err
	}
	now, err := s.lib.Get(out.ID) // Tagged is worked out on opening
	if err != nil {
		return bible.Meta{}, err
	}
	return now.Meta, nil
}

// wordsAtOnce is how many chapter files are fetched together.
const wordsAtOnce = 8

// addWords fetches every chapter's word data and writes it into the module, or changes nothing.
func (s *Service) addWords(ctx context.Context, key, id string) (bible.Meta, error) {
	var books struct {
		Books []struct {
			ID       string `json:"id"`
			Order    int    `json:"order"`
			Chapters int    `json:"numberOfChapters"`
		} `json:"books"`
	}
	if err := s.getJSON(ctx, joinURL(s.helloao, bsbWordsSet, "books.json"), &books); err != nil {
		return bible.Meta{}, err
	}
	type chapter struct {
		book          string
		order, number int
	}
	var chapters []chapter
	for _, b := range books.Books {
		if !validItemID(b.ID) {
			return bible.Meta{}, fmt.Errorf("unexpected book %q in the word data", b.ID)
		}
		for c := 1; c <= b.Chapters && c <= 200; c++ {
			chapters = append(chapters, chapter{book: b.ID, order: b.Order, number: c})
		}
	}
	s.setProgress(key, func(p *Progress) { p.Total = int64(len(chapters)) })

	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	var (
		mu    sync.Mutex
		wg    sync.WaitGroup
		first error
		words = map[verse.ID][]bible.AlignedWord{}
		next  = make(chan chapter)
	)
	for range wordsAtOnce {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for c := range next {
				got, err := s.chapterWords(ctx, c.book, c.number)
				mu.Lock()
				if err != nil && first == nil {
					first = err
					cancel()
				}
				for v, ws := range got {
					if ref, err := verse.Make(c.order, c.number, v); err == nil {
						words[ref] = ws
					}
				}
				mu.Unlock()
				s.setProgress(key, func(p *Progress) { p.Done++ })
			}
		}()
	}
	for _, c := range chapters {
		if ctx.Err() != nil {
			break
		}
		next <- c
	}
	close(next)
	wg.Wait()
	if first == nil {
		first = ctx.Err()
	}
	if first != nil {
		return bible.Meta{}, first
	}
	return s.lib.AddWords(ctx, id, words)
}

func (s *Service) getJSON(ctx context.Context, url string, v any) error {
	data, err := s.get(ctx, url, 4<<20)
	if err != nil {
		return err
	}
	return json.Unmarshal(data, v)
}

// chapterWords reads one chapter's file as words by verse number.
func (s *Service) chapterWords(ctx context.Context, book string, chapter int) (map[int][]bible.AlignedWord, error) {
	var file struct {
		Chapter struct {
			Content []struct {
				Verse int `json:"verse"`
				Words []struct {
					Pos      int    `json:"pos"`
					Place    int    `json:"bsbPos"`
					Text     string `json:"text"`
					Translit string `json:"transliteration"`
					Parsing  string `json:"parsing"`
					Strongs  string `json:"strongs"`
					Gloss    string `json:"gloss"`
				} `json:"words"`
			} `json:"content"`
		} `json:"chapter"`
	}
	if err := s.getJSON(ctx, joinURL(s.helloao, bsbWordsSet, book, fmt.Sprintf("%d.json", chapter)), &file); err != nil {
		return nil, err
	}
	out := map[int][]bible.AlignedWord{}
	for _, v := range file.Chapter.Content {
		for _, w := range v.Words {
			out[v.Verse] = append(out[v.Verse], bible.AlignedWord{Phrase: w.Gloss, Place: w.Place, Order: w.Pos,
				Text: w.Text, Translit: w.Translit, Morph: w.Parsing, Strong: w.Strongs})
		}
	}
	return out, nil
}
