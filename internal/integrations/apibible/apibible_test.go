package apibible

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
	"github.com/Perlsowisdom/glossa/internal/licence"
)

const testKey = "test-key-123"

type fake struct {
	mu       sync.Mutex
	srv      *httptest.Server
	requests []*http.Request
	fums     []string // raw queries received by the usage-reporting endpoint
}

func (f *fake) hits(prefix string) int {
	f.mu.Lock()
	defer f.mu.Unlock()
	n := 0
	for _, r := range f.requests {
		if strings.HasPrefix(r.URL.Path, prefix) {
			n++
		}
	}
	return n
}

func (f *fake) last() *http.Request {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.requests[len(f.requests)-1]
}

func newFake(t *testing.T) *fake {
	t.Helper()
	f := &fake{}
	mux := http.NewServeMux()
	mux.HandleFunc("/f3", func(w http.ResponseWriter, r *http.Request) {
		f.mu.Lock()
		f.fums = append(f.fums, r.URL.RawQuery)
		f.mu.Unlock()
	})
	mux.HandleFunc("/v1/", func(w http.ResponseWriter, r *http.Request) {
		f.mu.Lock()
		f.requests = append(f.requests, r)
		f.mu.Unlock()
		if r.Header.Get("api-key") != testKey {
			w.WriteHeader(401)
			w.Write([]byte(`{"statusCode":401,"error":"Unauthorized","message":"bad key"}`))
			return
		}
		p := strings.TrimPrefix(r.URL.Path, "/v1")
		switch {
		case p == "/bibles":
			w.Write([]byte(`{"data":[{"id":"b1-01","abbreviation":"KJV","name":"King James","language":{"id":"eng","name":"English"},"copyright":"Public domain"}]}`))
		case p == "/bibles/b1-01":
			w.Write([]byte(`{"data":{"id":"b1-01","abbreviation":"KJV","name":"King James","language":{"id":"eng"},"copyright":"Copyright Example Society."}}`))
		case p == "/bibles/b1-01/books":
			w.Write([]byte(`{"data":[{"id":"GEN","abbreviation":"Gen","name":"Genesis","nameLong":"Book of Genesis"}]}`))
		case strings.HasPrefix(p, "/bibles/b1-01/passages/"):
			id := strings.TrimPrefix(p, "/bibles/b1-01/passages/")
			w.Write([]byte(`{"data":{"id":"` + id + `","bibleId":"b1-01","content":"[28] And we know...","reference":"Romans 8:28-30","verseCount":3,"copyright":"Copyright Example Society."},"meta":{"fumsToken":"tok-passage","fumsId":"old-id"}}`))
		case strings.HasPrefix(p, "/bibles/b1-01/chapters/"):
			id := strings.TrimPrefix(p, "/bibles/b1-01/chapters/")
			w.Write([]byte(`{"data":{"id":"` + id + `","content":"chapter ` + id + `","verseCount":2,"copyright":"Copyright Example Society."},"meta":{"fumsToken":"tok-` + id + `"}}`))
		case p == "/bibles/b1-01/search":
			w.Write([]byte(`{"data":{"query":"love","limit":2,"offset":0,"total":2,"verseCount":2,"verses":[{"id":"JHN.3.16","bookId":"JHN","chapterId":"JHN.3","text":"For God so loved","reference":"John 3:16"}]},"meta":{"fumsToken":"tok-search"}}`))
		case p == "/bibles/denied-01/passages/ROM.8.28-ROM.8.30":
			w.WriteHeader(403)
		case p == "/bibles/limited/books":
			w.Header().Set("Retry-After", "42")
			w.WriteHeader(429)
		default:
			w.WriteHeader(404)
			w.Write([]byte(`{"message":"nothing here"}`))
		}
	})
	f.srv = httptest.NewServer(mux)
	t.Cleanup(f.srv.Close)
	return f
}

// Requests, as the commands make them -------------------------------------------------------------

// rigWithKey is a rig with the test key saved.
func rigWithKey(t *testing.T) (*command.Registry, *secrets.Memory, *fake) {
	t.Helper()
	r, s, f := newRig(t)
	s.Set("apibible.key", testKey)
	return r, s, f
}

func TestBiblesSendsKeyAndFilters(t *testing.T) {
	r, _, f := rigWithKey(t)
	var got []BibleInfo
	if err := run(t, r, "apibible.bibles", `{"language":"eng","abbreviation":"KJV"}`, &got); err != nil || len(got) != 1 || got[0].Abbreviation != "KJV" {
		t.Fatalf("%v %v", got, err)
	}
	q := f.last().URL.Query()
	if q.Get("language") != "eng" || q.Get("abbreviation") != "KJV" || q.Get("include-full-details") != "true" || q.Has("name") {
		t.Errorf("query = %v", q)
	}
	if f.last().Header.Get("api-key") != testKey {
		t.Error("api-key header missing")
	}
}

func TestChaptersJoined(t *testing.T) {
	r, _, f := rigWithKey(t)
	var p PassageResult
	if err := run(t, r, "apibible.passage", `{"bible":"b1-01","ref":"Ps 23-24","content_type":"html"}`, &p); err != nil {
		t.Fatal(err)
	}
	if f.hits("/v1/bibles/b1-01/chapters/") != 2 || f.last().URL.Query().Get("content-type") != "html" {
		t.Errorf("hits %d, query %v", f.hits("/v1/bibles/b1-01/chapters/"), f.last().URL.Query())
	}
	if p.VerseCount != 4 || len(p.Usage.Tokens) != 2 || !strings.Contains(p.Content, "PSA.23") || !strings.Contains(p.Content, "PSA.24") {
		t.Errorf("%+v", p)
	}
}

func TestCacheServesRepeatsAndSearchIsNotCached(t *testing.T) {
	r, _, f := rigWithKey(t)
	run(t, r, "apibible.books", `{"bible":"b1-01"}`, nil)
	run(t, r, "apibible.books", `{"bible":"b1-01"}`, nil)
	if n := f.hits("/v1/bibles/b1-01/books"); n != 1 {
		t.Fatalf("second call should be cached, hits=%d", n)
	}
	var st StatusResult
	if run(t, r, "apibible.status", `{}`, &st); st.CacheItems != 1 {
		t.Fatalf("cached_items = %d", st.CacheItems)
	}
	run(t, r, "apibible.search", `{"bible":"b1-01","query":"love"}`, nil)
	run(t, r, "apibible.search", `{"bible":"b1-01","query":"love"}`, nil)
	if n := f.hits("/v1/bibles/b1-01/search"); n != 2 {
		t.Fatalf("searches should not be cached, hits=%d", n)
	}
}

func TestSearchAndUsageReport(t *testing.T) {
	r, _, f := rigWithKey(t)
	var res SearchResponse
	if err := run(t, r, "apibible.search", `{"bible":"b1-01","query":"love","limit":2,"offset":4,"sort":"canonical"}`, &res); err != nil {
		t.Fatal(err)
	}
	var q url.Values
	for _, req := range f.requests {
		if strings.HasSuffix(req.URL.Path, "/search") {
			q = req.URL.Query()
		}
	}
	if q.Get("query") != "love" || q.Get("limit") != "2" || q.Get("offset") != "4" || q.Get("sort") != "canonical" {
		t.Errorf("query %v", q)
	}
	if res.Query != "love" || res.Total != 2 || len(res.Verses) != 1 || res.Verses[0].Reference != "John 3:16" {
		t.Errorf("%+v", res)
	}
	sent := f.fums[0]
	for _, want := range []string{"t=tok-search", "dId=", "sId="} {
		if !strings.Contains(sent, want) {
			t.Errorf("%q missing %q", sent, want)
		}
	}
	if strings.Contains(sent, "uId") || strings.Contains(sent, testKey) {
		t.Errorf("report must carry no user ID or key: %q", sent)
	}
}

func TestMissingBibleAndRateLimit(t *testing.T) {
	r, _, _ := rigWithKey(t)
	if err := run(t, r, "apibible.books", `{"bible":"nope"}`, nil); code(err) != "not_found" || !strings.Contains(err.Error(), "nothing here") {
		t.Errorf("404: %v", err)
	}
	if err := run(t, r, "apibible.books", `{"bible":"limited"}`, nil); code(err) != "unavailable" || !strings.Contains(err.Error(), "rate limit") {
		t.Errorf("429: %v", err)
	}
	if err := run(t, r, "apibible.passage", `{"bible":"b1-01","ref":"Gen 1-9"}`, nil); err == nil || !strings.Contains(err.Error(), "at most 5") {
		t.Errorf("chapter limit: %v", err)
	}
}

func TestContextCancellation(t *testing.T) {
	release := make(chan struct{})
	slow := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		select {
		case <-r.Context().Done():
		case <-release:
		}
	}))
	defer slow.Close()
	defer close(release)
	s := secrets.NewMemory()
	s.Set("apibible.key", testKey)
	r := command.NewRegistry()
	Register(r, s, WithBaseURL(slow.URL))
	ctx, cancel := context.WithTimeout(context.Background(), 50*time.Millisecond)
	defer cancel()
	start := time.Now()
	_, err := r.Run(ctx, &command.Env{}, "apibible.bibles", json.RawMessage(`{}`))
	if err == nil || !strings.Contains(err.Error(), context.DeadlineExceeded.Error()) || time.Since(start) > 2*time.Second {
		t.Errorf("want the deadline at once, got %v after %v", err, time.Since(start))
	}
}

// Commands -------------------------------------------------------------------------------------

func newRig(t *testing.T) (*command.Registry, *secrets.Memory, *fake) {
	t.Helper()
	f := newFake(t)
	s := secrets.NewMemory()
	r := command.NewRegistry()
	Register(r, s, WithBaseURL(f.srv.URL+"/v1"), WithFUMSURL(f.srv.URL+"/f3"))
	return r, s, f
}

func run(t *testing.T, r *command.Registry, id, params string, out any) error {
	t.Helper()
	res, err := r.Run(context.Background(), &command.Env{}, id, json.RawMessage(params))
	if err != nil {
		return err
	}
	b, _ := json.Marshal(res)
	if out != nil {
		if err := json.Unmarshal(b, out); err != nil {
			t.Fatal(err)
		}
	}
	if strings.Contains(string(b), testKey) {
		t.Fatalf("%s result leaks the API key: %s", id, b)
	}
	return nil
}

func code(err error) string {
	var ce *command.Error
	if errors.As(err, &ce) {
		return ce.Code
	}
	return ""
}

func TestCommandsEndToEnd(t *testing.T) {
	r, s, f := newRig(t)

	var st StatusResult
	if err := run(t, r, "apibible.status", `{}`, &st); err != nil || st.KeySet || st.Commercial {
		t.Fatalf("%+v %v", st, err)
	}
	if err := run(t, r, "apibible.bibles", `{}`, nil); code(err) != "unavailable" {
		t.Fatalf("no key should be unavailable: %v", err)
	}

	var kr KeyResult
	if err := run(t, r, "apibible.set_key", `{"key":" `+testKey+` "}`, &kr); err != nil || !kr.Stored {
		t.Fatalf("%+v %v", kr, err)
	}
	if v, _ := s.Get("apibible.key"); v != testKey {
		t.Fatalf("keychain holds %q", v)
	}

	if err := run(t, r, "apibible.status", `{"verify":true}`, &st); err != nil || !st.KeySet || st.Valid == nil || !*st.Valid {
		t.Fatalf("%+v %v", st, err)
	}

	var bibles []BibleInfo
	if err := run(t, r, "apibible.bibles", `{"language":"eng"}`, &bibles); err != nil || len(bibles) != 1 || bibles[0].ID != "b1-01" {
		t.Fatalf("%+v %v", bibles, err)
	}

	var books []Book
	if err := run(t, r, "apibible.books", `{"bible":"b1-01"}`, &books); err != nil || len(books) != 1 {
		t.Fatalf("%+v %v", books, err)
	}

	var ps PassageResult
	if err := run(t, r, "apibible.passage", `{"bible":"b1-01","ref":"Rom 8:28-30"}`, &ps); err != nil {
		t.Fatal(err)
	}
	if ps.Content == "" || ps.Reference != "Romans 8:28-30" || ps.VerseCount != 3 {
		t.Errorf("%+v", ps)
	}
	if ps.Licence.Commercial || ps.Licence.Share || ps.Licence.Store || ps.Licence.AttributionLine() == "" {
		t.Errorf("licence %+v", ps.Licence)
	}
	if !strings.Contains(ps.Notice, "Copyright Example Society.") || !strings.Contains(ps.Notice, "api.bible") {
		t.Errorf("notice %q", ps.Notice)
	}
	if !ps.Usage.Reported || len(ps.Usage.Tokens) != 1 || ps.Usage.Tokens[0] != "tok-passage" || len(f.fums) != 1 {
		t.Errorf("usage %+v fums %v", ps.Usage, f.fums)
	}
	if d := licenceDenies(ps); !d {
		t.Error("licence should refuse commercial use")
	}

	// A repeat is served from the cache but still reported.
	if err := run(t, r, "apibible.passage", `{"bible":"b1-01","ref":"Rom 8:28-30"}`, &ps); err != nil || !ps.Cached || len(f.fums) != 2 {
		t.Errorf("cached=%v fums=%d err=%v", ps.Cached, len(f.fums), err)
	}
	if strings.Contains(strings.Join(f.fums, " "), "uId") {
		t.Error("user ID must not be reported")
	}

	var sr SearchResponse
	if err := run(t, r, "apibible.search", `{"bible":"b1-01","query":"love","limit":2}`, &sr); err != nil || sr.Total != 2 || !sr.Usage.Reported || sr.Notice == "" {
		t.Fatalf("%+v %v", sr, err)
	}

	if err := run(t, r, "apibible.passage", `{"bible":"b1-01","ref":"Rom 8:28-end"}`, nil); code(err) != "bad_params" {
		t.Errorf("bad ref: %v", err)
	}
	if err := run(t, r, "apibible.passage", `{"bible":"denied-01","ref":"Rom 8:28-30"}`, nil); code(err) != "unavailable" || !strings.Contains(err.Error(), "plan") {
		t.Errorf("403: %v", err)
	}
	if err := run(t, r, "apibible.passage", `{"bible":"b1-01"}`, nil); code(err) != "bad_params" {
		t.Errorf("missing ref: %v", err)
	}
	if err := run(t, r, "apibible.passage", `{"bible":"b1-01","ref":"Rom 8","content_type":"pdf"}`, nil); code(err) != "bad_params" {
		t.Errorf("enum: %v", err)
	}

	if err := run(t, r, "apibible.clear_key", `{}`, nil); err != nil {
		t.Fatal(err)
	}
	if _, err := s.Get("apibible.key"); !errors.Is(err, secrets.ErrNotFound) {
		t.Error("key should be gone")
	}
}

func licenceDenies(ps PassageResult) bool {
	d := ps.Licence.Check(licence.Request{Action: licence.Export, Commercial: true})
	return !d.Allowed
}

func TestBadKeyReported(t *testing.T) {
	r, s, _ := newRig(t)
	s.Set("apibible.key", "wrong")
	err := run(t, r, "apibible.bibles", `{}`, nil)
	if code(err) != "unavailable" || !strings.Contains(err.Error(), "rejected the API key") {
		t.Fatalf("%v", err)
	}
	var st StatusResult
	if err := run(t, r, "apibible.status", `{"verify":true}`, &st); err != nil || st.Valid == nil || *st.Valid {
		t.Fatalf("%+v %v", st, err)
	}
}

func TestSetKeyRejectsBlank(t *testing.T) {
	r, _, _ := newRig(t)
	if err := run(t, r, "apibible.set_key", `{"key":"   "}`, nil); code(err) != "bad_params" {
		t.Fatalf("%v", err)
	}
	if err := run(t, r, "apibible.set_key", `{}`, nil); code(err) != "bad_params" {
		t.Fatalf("%v", err)
	}
}

func TestCommandsDescribeThemselves(t *testing.T) {
	r, _, _ := newRig(t)
	for _, d := range r.List() {
		if !strings.HasPrefix(d.ID, "apibible.") || d.Summary == "" || d.Params == nil || d.Result == nil {
			t.Errorf("%+v", d)
		}
	}
	d, _ := r.Describe("apibible.passage")
	if d.Params.Properties["content_type"].Enum[0] != "text" || len(d.Params.Required) != 2 {
		t.Errorf("%+v", d.Params)
	}
	if d.Result.Properties["licence"] == nil || d.Result.Properties["usage"] == nil {
		t.Errorf("result schema lacks licence/usage: %+v", d.Result.Properties)
	}
}
