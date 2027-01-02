// Package gutenberg offers public-domain books from Project Gutenberg (gutenberg.org) as free copies.
// It uses the network only after the user has turned it on (ADR 0009) and only for the requests
// docs/privacy.md lists: Gutenberg's own catalogue file at most once a week, and, for a book the user
// chose, its EPUB. Requests are made one at a time with a pause between them and the User-Agent
// "Glossa". Terms and formats are in docs/sources/gutenberg.md.
package gutenberg

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/Perlsowisdom/glossa/internal/booksource"
	"github.com/Perlsowisdom/glossa/internal/command"
)

const (
	DefaultBase = "https://www.gutenberg.org"
	// Credit is shown with every book and recorded as its attribution.
	Credit = "Project Gutenberg (gutenberg.org)"
	// LicenceName is what the book's licence is called in the interface.
	LicenceName = "Public domain (US)"
	requestGap  = 5 * time.Second
)

// Work is one text in the catalogue.
type Work struct {
	ID       string `json:"id" desc:"Project Gutenberg's book number"`
	Title    string `json:"title"`
	Author   string `json:"author,omitempty" desc:"Authors as First Last, separated by semicolons"`
	Language string `json:"language,omitempty" desc:"The first language the catalogue gives, e.g. en"`
}

// Service is the Project Gutenberg source. Its cache, requests and downloads are the Rust core's
// (core/src/sources); the commands and the library are here.
type Service struct {
	src  *booksource.Source
	base string
	gap  time.Duration
	now  func() time.Time
	r    *command.Registry
}

// Option customises a Service, mainly for tests.
type Option func(*Service)

func WithBase(u string) Option            { return func(s *Service) { s.base = strings.TrimRight(u, "/") } }
func WithGap(d time.Duration) Option      { return func(s *Service) { s.gap = d } }
func WithClock(f func() time.Time) Option { return func(s *Service) { s.now = f } }

// Register adds the Gutenberg commands; the cache lives in dir.
func Register(r *command.Registry, dir string, opts ...Option) *Service {
	s := &Service{src: booksource.Open("gutenberg", dir), base: DefaultBase, now: time.Now, gap: requestGap, r: r}
	for _, o := range opts {
		o(s)
	}
	r.Add(
		command.Define("gutenberg.settings", "Show, or turn on or off, Project Gutenberg (gutenberg.org) as a source of free public-domain books. Off until turned on; nothing is sent to gutenberg.org while it is off.", true, s.settings),
		command.Define("gutenberg.refresh", "Fetch Project Gutenberg's catalogue file (at most once a week). Needs Project Gutenberg turned on.", true, s.refresh),
		command.Define("gutenberg.items", "List Project Gutenberg's texts from the cache. Never uses the network.", false, s.items),
		command.Define("gutenberg.get", "Get a book from Project Gutenberg into your library as an EPUB. With preview, shows the size and licence without downloading the book.", true, s.get),
	)
	return s
}

// call runs one operation in the Rust core.
func (s *Service) call(ctx context.Context, op string, req map[string]any, out any) error {
	if req == nil {
		req = map[string]any{}
	}
	req["op"], req["base"], req["gap_ms"], req["now_ms"] = op, s.base, s.gap.Milliseconds(), s.now().UnixMilli()
	return s.src.Call(ctx, req, out)
}

// SettingsParams turns Project Gutenberg on or off.
type SettingsParams struct {
	Enable *bool `json:"enable,omitempty" desc:"true turns Project Gutenberg on, false turns it off (the cached list stays); leave out to only look"`
}

// SettingsResult is the state of the source.
type SettingsResult struct {
	Enabled     bool   `json:"enabled"`
	Works       int    `json:"works" desc:"Texts in the cached list"`
	RefreshedAt int64  `json:"refreshed_at,omitempty" desc:"When the list was fetched, Unix milliseconds"`
	Credit      string `json:"credit"`
}

func (s *Service) settings(ctx context.Context, _ *command.Env, p SettingsParams) (SettingsResult, error) {
	res := SettingsResult{Credit: Credit}
	return res, s.call(ctx, "settings", map[string]any{"enable": p.Enable}, &res)
}

// RefreshParams asks for the list.
type RefreshParams struct{}

// RefreshResult says what the cache holds.
type RefreshResult struct {
	Works       int   `json:"works"`
	RefreshedAt int64 `json:"refreshed_at"`
	Fetched     bool  `json:"fetched" desc:"False when the list fetched less than a week ago was kept"`
}

func (s *Service) refresh(ctx context.Context, _ *command.Env, _ RefreshParams) (RefreshResult, error) {
	var res RefreshResult
	return res, s.call(ctx, "refresh", nil, &res)
}

// ItemsParams filters the cached list.
type ItemsParams struct {
	Text  string `json:"text,omitempty" desc:"Words in the title or author"`
	Limit int    `json:"limit,omitempty" desc:"Most texts to return (default 100)"`
}

// Item is a text in the cached list.
type Item struct {
	Work
	Installed bool `json:"installed" desc:"Already in your library"`
}

// ItemsResult is a page of the cache.
type ItemsResult struct {
	Items   []Item `json:"items"`
	Total   int    `json:"total"`
	Enabled bool   `json:"enabled"`
}

func (s *Service) items(ctx context.Context, _ *command.Env, p ItemsParams) (ItemsResult, error) {
	res := ItemsResult{Items: []Item{}}
	return res, s.call(ctx, "items", map[string]any{"text": p.Text, "limit": p.Limit}, &res)
}

// GetParams gets one book.
type GetParams struct {
	ID      string `json:"id" required:"true" desc:"The book number from gutenberg.items"`
	Preview bool   `json:"preview,omitempty" desc:"Check the size only; do not download the book"`
	Into    string `json:"into,omitempty" desc:"Folder to put the book in; Documents/Glossa Library when omitted"`
}

// GetResult describes the book.
type GetResult struct {
	ID      string `json:"id"`
	Title   string `json:"title"`
	Author  string `json:"author,omitempty"`
	Format  string `json:"format"`
	Size    int64  `json:"size" desc:"Bytes to download; 0 when Project Gutenberg does not say"`
	Licence string `json:"licence" desc:"Licence it gets in your library"`
	Credit  string `json:"credit"`
	Added   bool   `json:"added,omitempty" desc:"The book is now in your library"`
	ItemID  string `json:"item_id,omitempty" desc:"The library item"`
	Summary string `json:"summary,omitempty"`
}

func (s *Service) get(ctx context.Context, env *command.Env, p GetParams) (GetResult, error) {
	req := map[string]any{"id": p.ID, "preview": p.Preview}
	var tmp string
	if !p.Preview {
		dir, err := os.MkdirTemp("", "glossa-gutenberg-")
		if err != nil {
			return GetResult{}, err
		}
		defer os.RemoveAll(dir)
		tmp, req["dir"] = dir, dir
	}
	var b booksource.Book
	if err := s.call(ctx, "get", req, &b); err != nil {
		return GetResult{}, err
	}
	res := GetResult{ID: b.Work.ID, Title: b.Work.Title, Author: b.Work.Author, Format: "EPUB", Size: b.Size, Licence: LicenceName, Credit: Credit}
	if p.Preview {
		return res, nil
	}
	if filepath.Dir(b.Path) != filepath.Clean(tmp) {
		return res, errors.New("gutenberg: the downloaded book is not where it was asked for")
	}
	if p.Into == "" {
		p.Into = b.Into
	}
	itemID, added, err := booksource.Add(ctx, env, s.r, b.Path, p.Into,
		booksource.Licence{RightsHolder: "Project Gutenberg (public domain in the US)", URL: b.Page, Attribution: Credit})
	res.ItemID = itemID
	if err != nil {
		return res, err
	}
	// The book is in the library either way; failing to note it only leaves it offered again.
	_ = s.call(ctx, "installed", map[string]any{"id": b.Work.ID}, nil)
	res.Added = added
	if added {
		res.Summary = fmt.Sprintf("Added %s to your library (public domain in the US, from %s).", b.Work.Title, Credit)
	} else {
		res.Summary = fmt.Sprintf("%s was already in your library.", b.Work.Title)
	}
	return res, nil
}
