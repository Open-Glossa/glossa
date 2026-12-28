package repos

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"sync"
)

// The Free Use Bible API serves its cross-references one chapter at a time (there is no complete.json for a dataset),
// so they are fetched a few at once and written one after another into one file.
const chapterDownloads = 8

func fetchCrossRefs(ctx context.Context, s *Service, key string, it Item, dir string) ([]string, error) {
	s.apiMu.Lock()
	defer s.apiMu.Unlock()
	data, err := s.get(ctx, joinURL(it.base, "books.json"), maxCatalogue)
	if err != nil {
		return nil, err
	}
	var list struct {
		Books []struct {
			ID               string
			NumberOfChapters int
		}
	}
	if err := json.Unmarshal(data, &list); err != nil {
		return nil, fmt.Errorf("the list of books could not be read: %w", err)
	}
	var urls []string
	for _, b := range list.Books {
		for c := 1; c <= b.NumberOfChapters; c++ {
			urls = append(urls, joinURL(it.base, b.ID, fmt.Sprintf("%d.json", c)))
		}
	}
	if len(urls) == 0 {
		return nil, fmt.Errorf("the download lists no books")
	}
	chapters, err := s.getAll(ctx, key, it.Size, urls)
	if err != nil {
		return nil, err
	}
	path := filepath.Join(dir, "cross-references.json")
	f, err := os.Create(path)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	for _, c := range chapters {
		if _, err := f.Write(c); err != nil {
			return nil, err
		}
	}
	return []string{path}, f.Close()
}

// getAll fetches every URL, several at once, and stops at the first failure. Progress is the share of URLs fetched,
// of size bytes.
func (s *Service) getAll(ctx context.Context, key string, size int64, urls []string) ([][]byte, error) {
	ctx, cancel := context.WithCancelCause(ctx)
	defer cancel(nil)
	out := make([][]byte, len(urls))
	next := make(chan int)
	var done int64
	var wg sync.WaitGroup
	for range chapterDownloads {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for i := range next {
				data, err := s.get(ctx, urls[i], maxCatalogue)
				if err != nil {
					cancel(err)
					continue
				}
				out[i] = data
				s.setProgress(key, func(p *Progress) {
					done++
					p.Done = size * done / int64(len(urls))
				})
			}
		}()
	}
	for i := 0; i < len(urls) && ctx.Err() == nil; i++ {
		select {
		case next <- i:
		case <-ctx.Done():
		}
	}
	close(next)
	wg.Wait()
	return out, context.Cause(ctx)
}
