package coretask

import (
	"bytes"
	"context"
	"encoding/binary"
	"errors"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"
)

func TestDownload(t *testing.T) {
	release := make(chan struct{})
	s := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/slow":
			<-release
		case "/gone":
			http.NotFound(w, r)
		default:
			w.Write([]byte("a book"))
		}
	}))
	defer s.Close()
	defer close(release)
	get := func(ctx context.Context, path string) ([]byte, error) {
		return Run(ctx, map[string]string{"work": "fetch", "url": s.URL + path}, nil, nil, nil)
	}
	if got, err := get(context.Background(), "/book"); err != nil || string(got) != "a book" {
		t.Fatal(string(got), err)
	}
	var f *Fault
	if _, err := get(context.Background(), "/gone"); !errors.As(err, &f) || f.Code != "net" {
		t.Fatal(err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 100*time.Millisecond)
	defer cancel()
	if _, err := get(ctx, "/slow"); !errors.Is(err, context.DeadlineExceeded) {
		t.Fatal(err)
	}
}

// The web version's requests are made here, and read by the core as it reads its own.
func TestFetchReply(t *testing.T) {
	s := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusTeapot)
		w.Write([]byte(r.Header.Get("X-Key")))
	}))
	defer s.Close()
	status, body := fetch(context.Background(), s.URL, []byte(`{"headers":[["X-Key","abc"]],"max":null}`))
	if status != OK || binary.LittleEndian.Uint32(body) != 418 || binary.LittleEndian.Uint64(body[4:]) != 3 || !bytes.Equal(body[12:], []byte("abc")) {
		t.Fatal(status, body)
	}
	if status, body = fetch(context.Background(), s.URL, []byte(`{"headers":[["X-Key","abc"]],"max":1}`)); status != OK || string(body[12:]) != "ab" {
		t.Fatal(status, body)
	}
}
