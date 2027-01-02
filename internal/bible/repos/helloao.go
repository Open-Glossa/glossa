package repos

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/Perlsowisdom/glossa/internal/bible"
	"github.com/Perlsowisdom/glossa/internal/bible/biblecore"
)

// The Free Use Bible API (bible.helloao.org, run by AO Lab; the API's code is MIT) serves each
// translation as JSON. Glossa reads available_translations.json for the list and downloads one
// translation's complete.json to install it, converting it to USFM for the usual importer.
// Each translation keeps its own licence; only Public Domain and Creative Commons ones are offered.

const helloaoName = "Free Use Bible API"

func (s *Service) helloaoSource() Source {
	return Source{ID: "helloao", Name: helloaoName, Kind: KindHelloAO, URL: s.helloao}
}

func helloaoComplete(it Item) string { return joinURL(it.base, it.ID, "complete.json") }

// isHelloAO reports whether url is on the Free Use Bible API, the only source Glossa retries.
func (s *Service) isHelloAO(url string) bool {
	return s.helloao != "" && strings.HasPrefix(url, strings.TrimRight(s.helloao, "/")+"/")
}

// withRetry runs f, and for the Free Use Bible API runs it again after each of the service's
// delays when it failed for a reason a later try could cure (a network error, a short body, 429 or
// a 5xx status).
func (s *Service) withRetry(ctx context.Context, url string, f func() error) error {
	if !s.isHelloAO(url) {
		return f()
	}
	for i := 0; ; i++ {
		err := f()
		if err == nil || ctx.Err() != nil || !retryable(err) || i >= len(s.delays) {
			return err
		}
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(s.delays[i]):
		}
	}
}

func retryable(err error) bool {
	var st *statusError
	var big *tooLarge
	switch {
	case errors.Is(err, errNotFound), errors.As(err, &big), errors.Is(err, context.Canceled):
		return false
	case errors.As(err, &st):
		return st.code == 429 || st.code >= 500
	}
	return true
}

// installHelloAO downloads a translation's complete.json, one download at a time, converts it to
// USFM in a temporary folder and installs that. Nothing reaches the library unless the whole
// download and conversion succeed.
func (s *Service) installHelloAO(ctx context.Context, key string, it Item, o bible.InstallOptions) (bible.Meta, []string, error) {
	s.apiMu.Lock()
	defer s.apiMu.Unlock()
	dir, err := os.MkdirTemp("", "glossa-helloao-*")
	if err != nil {
		return bible.Meta{}, nil, err
	}
	defer os.RemoveAll(dir)
	path := filepath.Join(dir, "complete.json")
	if _, err := s.download(ctx, key, helloaoComplete(it), path, 0); err != nil {
		return bible.Meta{}, nil, err
	}
	s.setProgress(key, func(p *Progress) { p.Phase = "converting" })
	usfm := filepath.Join(dir, "usfm")
	warnings, err := helloaoToUSFM(path, usfm)
	if err != nil {
		return bible.Meta{}, nil, err
	}
	o.Path, o.Format = usfm, "usfm"
	m, more, err := s.lib.Install(ctx, o)
	return m, append(warnings, more...), err
}

// helloaoToUSFM writes one USFM file per book of the downloaded complete.json into dir. The Rust
// core converts it (core/src/bible/helloao.rs).
func helloaoToUSFM(path, dir string) ([]string, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	var out struct {
		Files []struct {
			Name string `json:"name"`
			Text string `json:"text"`
		} `json:"files"`
		Warnings []string `json:"warnings"`
	}
	if err := biblecore.CallData(map[string]any{"op": "helloao_usfm"}, data, &out); err != nil {
		return nil, err
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return nil, err
	}
	for _, f := range out.Files {
		if err := os.WriteFile(filepath.Join(dir, filepath.Base(f.Name)), []byte(f.Text), 0o644); err != nil {
			return out.Warnings, err
		}
	}
	return out.Warnings, nil
}
