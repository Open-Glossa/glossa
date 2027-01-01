// Package apibible is the apibible.* commands, for API.Bible (https://docs.api.bible). Each user
// supplies their own API key; Glossa ships none. The client is in the Rust core
// (core/src/integrations/apibible.rs).
package apibible

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"errors"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/integrations/rustcore"
	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
	"github.com/Perlsowisdom/glossa/internal/licence"
	"github.com/Perlsowisdom/glossa/internal/verse"
)

const (
	keyName    = "apibible.key"
	deviceName = "apibible.device"
	siteURL    = "https://api.bible"
)

// DefaultBaseURL and DefaultFUMSURL are API.Bible's API and usage reporting.
const (
	DefaultBaseURL = "https://rest.api.bible/v1"
	DefaultFUMSURL = "https://fums.api.bible/f3"
)

const noKey = "no API.Bible key is set: add your key in Settings, or with the apibible.set_key command"

// Option customises Register, mainly for tests.
type Option func(*service)

func WithBaseURL(u string) Option { return func(s *service) { s.baseURL = u } }
func WithFUMSURL(u string) Option { return func(s *service) { s.fumsURL = u } }

type service struct {
	secrets   secrets.Store
	baseURL   string
	fumsURL   string
	core      *rustcore.Core // makes the requests and keeps the cache
	sessionID string
}

// Register adds the apibible.* commands. The API key is read from the keychain on each call.
func Register(r *command.Registry, s secrets.Store, opts ...Option) {
	svc := &service{secrets: s, baseURL: DefaultBaseURL, fumsURL: DefaultFUMSURL, core: rustcore.New(), sessionID: randomID()}
	for _, o := range opts {
		o(svc)
	}
	r.Add(
		command.Define("apibible.set_key", "Store your own API.Bible key in the system keychain.", false, svc.setKey),
		command.Define("apibible.clear_key", "Remove the API.Bible key from the system keychain and clear cached content.", false, svc.clearKey),
		command.Define("apibible.status", "Show whether an API.Bible key is set and, optionally, whether it works.", false, svc.status),
		command.Define("apibible.bibles", "List Bibles available to your API.Bible key.", false, svc.bibles),
		command.Define("apibible.books", "List the books of an API.Bible Bible.", false, svc.books),
		command.Define("apibible.passage", "Fetch a passage from API.Bible, with its copyright and usage reporting.", false, svc.passage),
		command.Define("apibible.search", "Search an API.Bible Bible for words or a reference.", false, svc.search),
	)
}

func randomID() string {
	b := make([]byte, 16)
	rand.Read(b)
	return hex.EncodeToString(b)
}

// client is the person's key and where to use it.
type client map[string]any

func (s *service) client() (client, error) {
	key, err := s.secrets.Get(keyName)
	if errors.Is(err, secrets.ErrNotFound) || (err == nil && key == "") {
		return nil, command.Errorf("unavailable", "%s", noKey)
	}
	if err != nil {
		return nil, err
	}
	return client{"key": key, "base": s.baseURL, "fums": s.fumsURL}, nil
}

// call runs one request in the Rust core (core/src/integrations/apibible.rs).
func (s *service) call(ctx context.Context, c client, request map[string]any, out any) error {
	return s.core.Call(ctx, map[string]any{"service": "apibible", "client": c, "request": request}, out)
}

// cache returns the number of cached replies, after dropping them all if clear is set.
func (s *service) cache(clear bool) int {
	var n int
	// The web version has no cache, and says so with an error: there is nothing to count or drop.
	_ = s.core.Call(context.Background(), map[string]any{"service": "apibible_cache", "clear": clear}, &n)
	return n
}

// Licence ----------------------------------------------------------------------------------------

// Terms describes the licence of Scripture fetched from API.Bible, in the shape internal/licence
// uses, plus the notice the terms ask to be shown with it.
type Terms struct {
	Licence licence.Licence `json:"licence"`
	Notice  string          `json:"notice" desc:"Show this copyright notice wherever the text is displayed"`
}

// termsFor builds licence info for text from one Bible. The free plan is non-commercial and cached
// text may not be kept, shared or exported without limit, so those stay at their strictest.
func termsFor(copyright string) Terms {
	l, _ := licence.Defaults(licence.Unknown, "")
	l.Commercial, l.Share, l.Store = false, false, false
	l.URL = siteURL
	notice := strings.TrimSpace(copyright)
	l.Attribution = notice
	if notice == "" {
		l.Attribution = "Scripture provided by API.Bible (" + siteURL + ")"
		notice = l.Attribution
	} else {
		notice += " Scripture provided by API.Bible (" + siteURL + ")."
	}
	return Terms{Licence: l, Notice: notice}
}

// Usage reporting ----------------------------------------------------------------------------------

// Usage is the usage-reporting (FUMS) information for displayed Scripture.
type Usage struct {
	Tokens   []string `json:"tokens,omitempty" desc:"FUMS tokens returned with the text"`
	Reported bool     `json:"reported" desc:"true when the tokens were sent to API.Bible's usage reporting"`
	Error    string   `json:"error,omitempty"`
}

// report sends tokens to API.Bible. Failure is returned in the Usage, not as an error, so the text
// still reaches the user; the caller sees reported=false.
func (s *service) report(ctx context.Context, c client, tokens []string) Usage {
	if len(tokens) == 0 {
		return Usage{}
	}
	u := Usage{Tokens: tokens}
	err := s.call(ctx, c, map[string]any{"op": "report", "device": s.deviceID(), "session": s.sessionID, "tokens": tokens}, nil)
	if err != nil {
		u.Error = err.Error()
		return u
	}
	u.Reported = true
	return u
}

// deviceID is a random, anonymous ID made once per installation. It is not a secret, but the
// keychain is the one place the integrations keep state, so it lives there.
func (s *service) deviceID() string {
	if id, err := s.secrets.Get(deviceName); err == nil && id != "" {
		return id
	}
	id := randomID()
	s.secrets.Set(deviceName, id)
	return id
}

// Key commands ---------------------------------------------------------------------------------

type SetKeyParams struct {
	Key string `json:"key" required:"true" desc:"Your own API.Bible key from your account dashboard; it is never shown again"`
}

type KeyResult struct {
	Stored bool `json:"stored"`
}

func (s *service) setKey(_ context.Context, _ *command.Env, p SetKeyParams) (KeyResult, error) {
	key := strings.TrimSpace(p.Key)
	if key == "" {
		return KeyResult{}, command.Errorf("bad_params", "key is empty")
	}
	if err := s.secrets.Set(keyName, key); err != nil {
		return KeyResult{}, command.Errorf("failed", "could not save to the system keychain: %v", err)
	}
	s.cache(true)
	return KeyResult{Stored: true}, nil
}

func (s *service) clearKey(_ context.Context, _ *command.Env, _ struct{}) (KeyResult, error) {
	if err := s.secrets.Delete(keyName); err != nil {
		return KeyResult{}, command.Errorf("failed", "could not update the system keychain: %v", err)
	}
	s.cache(true)
	return KeyResult{}, nil
}

type StatusParams struct {
	Verify bool `json:"verify,omitempty" desc:"Make one request to API.Bible to check the key works (uses one of your monthly calls)"`
}

type StatusResult struct {
	KeySet     bool   `json:"key_set"`
	Valid      *bool  `json:"valid,omitempty" desc:"Set only when verify was requested"`
	Message    string `json:"message,omitempty"`
	Commercial bool   `json:"commercial_allowed" desc:"Always false: the free plan is for non-commercial use"`
	CacheItems int    `json:"cached_items"`
}

func (s *service) status(ctx context.Context, _ *command.Env, p StatusParams) (StatusResult, error) {
	res := StatusResult{CacheItems: s.cache(false)}
	c, err := s.client()
	if err != nil {
		res.Message = noKey
		return res, nil
	}
	res.KeySet = true
	if !p.Verify {
		return res, nil
	}
	ok := true
	if err := s.call(ctx, c, map[string]any{"op": "verify"}, nil); err != nil {
		ok = false
		res.Message = err.Error()
	}
	res.Valid = &ok
	return res, nil
}

// Content commands ---------------------------------------------------------------------------------

type BiblesParams struct {
	Language     string `json:"language,omitempty" desc:"ISO 639-3 language code, e.g. \"eng\""`
	Abbreviation string `json:"abbreviation,omitempty" desc:"e.g. \"KJV\""`
	Name         string `json:"name,omitempty" desc:"Only Bibles whose name has these words"`
}

type BibleInfo struct {
	ID           string `json:"id"`
	Abbreviation string `json:"abbreviation"`
	Name         string `json:"name"`
	Language     string `json:"language"`
	Description  string `json:"description,omitempty"`
	Copyright    string `json:"copyright,omitempty"`
}

func (s *service) bibles(ctx context.Context, _ *command.Env, p BiblesParams) ([]BibleInfo, error) {
	c, err := s.client()
	if err != nil {
		return nil, err
	}
	out := []BibleInfo{}
	err = s.call(ctx, c, map[string]any{"op": "bibles", "language": p.Language, "abbreviation": p.Abbreviation, "name": p.Name}, &out)
	if err != nil {
		return nil, err
	}
	return out, nil
}

// Book is one of a Bible's books.
type Book struct {
	ID           string `json:"id"`
	Abbreviation string `json:"abbreviation"`
	Name         string `json:"name"`
	NameLong     string `json:"nameLong,omitempty"`
}

// Verse is one verse a search found.
type Verse struct {
	ID        string `json:"id"`
	BookID    string `json:"bookId"`
	ChapterID string `json:"chapterId"`
	Text      string `json:"text"`
	Reference string `json:"reference"`
}

type BibleParam struct {
	Bible string `json:"bible" required:"true" desc:"API.Bible Bible ID, from apibible.bibles"`
}

func (s *service) books(ctx context.Context, _ *command.Env, p BibleParam) ([]Book, error) {
	c, err := s.client()
	if err != nil {
		return nil, err
	}
	var out []Book
	err = s.call(ctx, c, map[string]any{"op": "books", "bible": p.Bible}, &out)
	return out, err
}

type PassageParams struct {
	Bible        string `json:"bible" required:"true" desc:"API.Bible Bible ID, from apibible.bibles"`
	Ref          string `json:"ref" required:"true" desc:"A Bible reference, e.g. \"Rom 8:28-30\" or \"Ps 23\""`
	ContentType  string `json:"content_type,omitempty" enum:"text,html" desc:"Text format; default text"`
	IncludeNotes bool   `json:"include_notes,omitempty" desc:"Include footnotes"`
}

type PassageResult struct {
	Bible      string `json:"bible"`
	Reference  string `json:"reference"`
	Content    string `json:"content"`
	VerseCount int    `json:"verse_count"`
	Copyright  string `json:"copyright,omitempty"`
	Terms
	Usage  Usage `json:"usage" desc:"Usage reporting the terms require; reported=false means sending failed"`
	Cached bool  `json:"cached" desc:"Served from the in-memory cache (refreshed at least every 30 days)"`
}

func (s *service) passage(ctx context.Context, _ *command.Env, p PassageParams) (PassageResult, error) {
	r, err := verse.Parse(p.Ref)
	if err != nil {
		return PassageResult{}, command.Errorf("bad_params", "%v", err)
	}
	c, err := s.client()
	if err != nil {
		return PassageResult{}, err
	}
	var got struct {
		Content    string   `json:"content"`
		VerseCount int      `json:"verse_count"`
		Copyright  string   `json:"copyright"`
		Tokens     []string `json:"tokens"`
		Cached     bool     `json:"cached"`
	}
	err = s.call(ctx, c, map[string]any{"op": "passage", "bible": p.Bible, "range": map[string]any{"start": r.Start, "end": r.End},
		"content_type": p.ContentType, "include_notes": p.IncludeNotes}, &got)
	if err != nil {
		return PassageResult{}, err
	}
	return PassageResult{Bible: p.Bible, Reference: r.String(), Content: got.Content, VerseCount: got.VerseCount,
		Copyright: got.Copyright, Terms: termsFor(got.Copyright), Usage: s.report(ctx, c, got.Tokens), Cached: got.Cached}, nil
}

type SearchParams struct {
	Bible  string `json:"bible" required:"true" desc:"API.Bible Bible ID, from apibible.bibles"`
	Query  string `json:"query" required:"true" desc:"Words to find, or a reference"`
	Limit  int    `json:"limit,omitempty" desc:"Most results to return (API.Bible default 10)"`
	Offset int    `json:"offset,omitempty" desc:"How many results to skip, for paging"`
	Sort   string `json:"sort,omitempty" enum:"relevance,canonical,reverse-canonical" desc:"How to order results: relevance, canonical or reverse-canonical"`
}

type SearchResponse struct {
	Query      string  `json:"query"`
	Total      int     `json:"total"`
	VerseCount int     `json:"verse_count"`
	Verses     []Verse `json:"verses,omitempty"`
	Passages   []struct {
		Reference string `json:"reference"`
		Content   string `json:"content"`
	} `json:"passages,omitempty"`
	Terms
	Usage Usage `json:"usage"`
}

func (s *service) search(ctx context.Context, _ *command.Env, p SearchParams) (SearchResponse, error) {
	c, err := s.client()
	if err != nil {
		return SearchResponse{}, err
	}
	var got struct {
		SearchResponse
		Copyright string   `json:"copyright"`
		Tokens    []string `json:"tokens"`
	}
	err = s.call(ctx, c, map[string]any{"op": "search", "bible": p.Bible, "query": p.Query, "limit": p.Limit,
		"offset": p.Offset, "sort": p.Sort}, &got)
	if err != nil {
		return SearchResponse{}, err
	}
	out := got.SearchResponse
	out.Query, out.Terms, out.Usage = p.Query, termsFor(got.Copyright), s.report(ctx, c, got.Tokens)
	return out, nil
}
