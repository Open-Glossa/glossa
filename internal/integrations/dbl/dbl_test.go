package dbl

import (
	"bytes"
	"context"
	"crypto/hmac"
	"crypto/sha1"
	"encoding/hex"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/integrations/rustcore"
	"github.com/Perlsowisdom/glossa/internal/integrations/secrets"
)

type server struct {
	*httptest.Server
	mu   sync.Mutex
	reqs []*http.Request
}

func (s *server) last() *http.Request {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.reqs[len(s.reqs)-1]
}

func newServer(t *testing.T) *server {
	t.Helper()
	s := &server{}
	s.Server = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		s.mu.Lock()
		s.reqs = append(s.reqs, r)
		s.mu.Unlock()
		auth := r.Header.Get("X-DBL-Authorization")
		switch {
		case strings.HasPrefix(r.URL.Path, "/api/public_entries_list"), strings.HasPrefix(r.URL.Path, "/api/open_access_entries_list"):
			w.Write([]byte(`{"entries":[{"id":"e1","name":"Example Bible","type":"text","language_name":"English","language_code":"eng","rights_holder":"Example Society","latest":true}]}`))
		case auth == "":
			w.WriteHeader(401)
		case strings.HasPrefix(r.URL.Path, "/api/owned_entries_list"):
			w.Write([]byte(`[{"id":"e2","name":"Owned","type":"text"}]`))
		case r.URL.Path == "/api/entries/e1":
			w.Write([]byte(`{"licenses":[{"id":"7"}],"revisions":[{"revision":1}]}`))
		case r.URL.Path == "/api/entries/e1/revision/latest/license/7.zip":
			w.Write([]byte("PK-fake-zip"))
		case r.URL.Path == "/api/entries/e1/revision/latest/license/big.zip":
			w.Write(bytes.Repeat([]byte("x"), 100))
		default:
			w.WriteHeader(404)
		}
	}))
	t.Cleanup(s.Close)
	return s
}

// Requests, as the commands make them -------------------------------------------------------------

// rigOn is a registry over s with these credentials saved ("" saves none).
func rigOn(s *server, token, secret string) *command.Registry {
	mem := secrets.NewMemory()
	if token != "" {
		mem.Set("dbl.token", token)
		mem.Set("dbl.secret", secret)
	}
	r := command.NewRegistry()
	Register(r, mem, WithBaseURL(s.URL+"/api"))
	return r
}

func TestAnonymousListsSendNoAuth(t *testing.T) {
	s := newServer(t)
	r := rigOn(s, "t", "s")
	for list, path := range map[string]string{"public": "public_entries_list", "open_access": "open_access_entries_list"} {
		var er EntriesResult
		err := run(t, r, "dbl.entries", `{"list":"`+list+`","type":"text","latest":true}`, &er)
		if err != nil || len(er.Entries) != 1 || er.Entries[0].ID != "e1" || er.Entries[0].LanguageCode != "eng" || !er.Entries[0].Latest {
			t.Fatalf("%v %+v %v", list, er, err)
		}
		if s.last().Header.Get("X-DBL-Authorization") != "" {
			t.Error("anonymous list must not send credentials")
		}
		if want := "/api/" + path + "/latest/type/text"; s.last().URL.Path != want {
			t.Errorf("path %s want %s", s.last().URL.Path, want)
		}
	}
}

// signature is what the server would work out, as the reference describes it: a second reading
// of the rules the Rust core follows.
func signature(path, date, token, secret string) string {
	mac := hmac.New(sha1.New, []byte(strings.ToLower(token)))
	mac.Write([]byte("GET " + path + "\n\n" + date + "\n" + strings.ToLower(secret)))
	return hex.EncodeToString(mac.Sum(nil))
}

func TestSignedRequests(t *testing.T) {
	s := newServer(t)
	var er EntriesResult
	err := run(t, rigOn(s, "TokenABC", "SecretXYZ"), "dbl.entries", `{"list":"owned"}`, &er)
	if err != nil || len(er.Entries) != 1 || er.Entries[0].ID != "e2" {
		t.Fatalf("%+v %v", er, err)
	}
	r := s.last()
	h := r.Header.Get("X-DBL-Authorization")
	if strings.Contains(h, "SecretXYZ") || strings.Contains(h, "secretxyz") {
		t.Error("secret must not be sent")
	}
	date := r.Header.Get("Date")
	if _, err := time.Parse(http.TimeFormat, date); err != nil {
		t.Errorf("date %q", date)
	}
	if want := "version=v1,token=TokenABC,signature=" + signature("/api/owned_entries_list", date, "TokenABC", "SecretXYZ"); h != want {
		t.Errorf("header %q, want %q", h, want)
	}
}

func TestDownloadCap(t *testing.T) {
	s := newServer(t)
	core := &service{core: rustcore.New(), secrets: secrets.NewMemory(), baseURL: s.URL + "/api"}
	core.secrets.Set("dbl.token", "t")
	core.secrets.Set("dbl.secret", "s")
	dest := filepath.Join(t.TempDir(), "big.zip")
	err := core.call(context.Background(), map[string]any{"op": "download", "entry": "e1", "licence": "big", "dest": dest, "max": 10}, nil)
	if err == nil || !strings.Contains(err.Error(), "larger than the allowed size") {
		t.Errorf("size cap: %v", err)
	}
	if _, err := os.Stat(dest); err == nil {
		t.Error("an oversized download must not leave a file")
	}
}

func TestStatusMapping(t *testing.T) {
	for status, want := range map[int]string{401: "unavailable", 403: "unavailable", 404: "not_found", 429: "unavailable"} {
		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) { w.WriteHeader(status) }))
		r := command.NewRegistry()
		Register(r, secrets.NewMemory(), WithBaseURL(srv.URL))
		if err := run(t, r, "dbl.entries", `{}`, nil); code(err) != want {
			t.Errorf("%d: %v", status, err)
		}
		srv.Close()
	}
}

func TestCancellation(t *testing.T) {
	release := make(chan struct{})
	slow := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		select {
		case <-r.Context().Done():
		case <-release:
		}
	}))
	defer slow.Close()
	defer close(release)
	r := command.NewRegistry()
	Register(r, secrets.NewMemory(), WithBaseURL(slow.URL))
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Millisecond)
	defer cancel()
	_, err := r.Run(ctx, &command.Env{}, "dbl.entries", json.RawMessage(`{}`))
	if err == nil || !strings.Contains(err.Error(), context.DeadlineExceeded.Error()) {
		t.Errorf("%v", err)
	}
}

// Commands -------------------------------------------------------------------------------------

func rigUp(t *testing.T) (*command.Registry, *secrets.Memory) {
	t.Helper()
	s := newServer(t)
	mem := secrets.NewMemory()
	r := command.NewRegistry()
	Register(r, mem, WithBaseURL(s.URL+"/api"))
	return r, mem
}

func run(t *testing.T, r *command.Registry, id, params string, out any) error {
	t.Helper()
	res, err := r.Run(context.Background(), &command.Env{}, id, json.RawMessage(params))
	if err != nil {
		return err
	}
	b, _ := json.Marshal(res)
	if strings.Contains(string(b), "SecretXYZ") {
		t.Fatalf("%s leaks the secret", id)
	}
	if out != nil {
		if err := json.Unmarshal(b, out); err != nil {
			t.Fatal(err)
		}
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
	r, mem := rigUp(t)

	var st StatusResult
	if err := run(t, r, "dbl.status", `{}`, &st); err != nil || st.HasCredentials || len(st.Unavailable) == 0 {
		t.Fatalf("%+v %v", st, err)
	}
	var er EntriesResult
	if err := run(t, r, "dbl.entries", `{"list":"open_access"}`, &er); err != nil || len(er.Entries) != 1 {
		t.Fatalf("%+v %v", er, err)
	}
	e := er.Entries[0]
	if e.Licence.Commercial || e.Licence.RightsHolder != "Example Society" || e.Licence.Confirmed || e.Licence.AttributionLine() == "" {
		t.Errorf("licence %+v", e.Licence)
	}
	if err := run(t, r, "dbl.entries", `{"list":"owned"}`, nil); code(err) != "unavailable" {
		t.Errorf("owned without creds: %v", err)
	}
	if err := run(t, r, "dbl.entry", `{"id":"e1"}`, nil); code(err) != "unavailable" {
		t.Errorf("entry without creds: %v", err)
	}
	dest := filepath.Join(t.TempDir(), "bundle.zip")
	if err := run(t, r, "dbl.download", `{"entry":"e1","licence":"7","dest":`+quote(dest)+`}`, nil); code(err) != "unavailable" {
		t.Errorf("download without creds: %v", err)
	}
	if _, err := os.Stat(dest); err == nil {
		t.Error("no file should be created without credentials")
	}

	if err := run(t, r, "dbl.set_credentials", `{"token":"TokenABC","secret":"SecretXYZ"}`, nil); err != nil {
		t.Fatal(err)
	}
	if v, _ := mem.Get("dbl.secret"); v != "SecretXYZ" {
		t.Fatal("secret not in keychain")
	}
	if err := run(t, r, "dbl.status", `{}`, &st); err != nil || !st.HasCredentials {
		t.Fatalf("%+v %v", st, err)
	}
	if err := run(t, r, "dbl.entries", `{"list":"owned","type":"text"}`, &er); err != nil || er.Entries[0].ID != "e2" {
		t.Fatalf("%+v %v", er, err)
	}
	var en EntryResult
	if err := run(t, r, "dbl.entry", `{"id":"e1"}`, &en); err != nil || !strings.Contains(string(en.Detail), "revisions") {
		t.Fatalf("%+v %v", en, err)
	}
	var dr DownloadResult
	if err := run(t, r, "dbl.download", `{"entry":"e1","licence":"7","dest":`+quote(dest)+`}`, &dr); err != nil || dr.Bytes != 11 {
		t.Fatalf("%+v %v", dr, err)
	}
	if b, _ := os.ReadFile(dest); string(b) != "PK-fake-zip" {
		t.Errorf("file %q", b)
	}
	if err := run(t, r, "dbl.download", `{"entry":"e1","licence":"7","dest":`+quote(dest)+`}`, nil); code(err) != "bad_params" {
		t.Errorf("must not overwrite: %v", err)
	}
	missing := filepath.Join(t.TempDir(), "x.zip")
	if err := run(t, r, "dbl.download", `{"entry":"e1","licence":"nope","dest":`+quote(missing)+`}`, nil); code(err) != "not_found" {
		t.Errorf("404: %v", err)
	}
	if _, err := os.Stat(missing); err == nil {
		t.Error("failed download must not leave a file")
	}
	if err := run(t, r, "dbl.entries", `{"list":"bogus"}`, nil); code(err) != "bad_params" {
		t.Errorf("enum: %v", err)
	}
	if err := run(t, r, "dbl.clear_credentials", `{}`, nil); err != nil {
		t.Fatal(err)
	}
	if _, err := mem.Get("dbl.token"); !errors.Is(err, secrets.ErrNotFound) {
		t.Error("token should be gone")
	}
}

func quote(s string) string { b, _ := json.Marshal(s); return string(b) }

func TestCommandsDescribeThemselves(t *testing.T) {
	r, _ := rigUp(t)
	for _, d := range r.List() {
		if !strings.HasPrefix(d.ID, "dbl.") || d.Summary == "" || d.Params == nil || d.Result == nil {
			t.Errorf("%+v", d)
		}
	}
}
