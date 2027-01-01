//go:build !js && !goindex

package booksource

import (
	"context"
	"errors"
	"net/http"
	"net/http/httptest"
	"sync/atomic"
	"testing"
	"time"

	"go.uber.org/goleak"
)

// A request waiting out the pause between requests stops as soon as the command is cancelled, and
// nothing is sent for it.
func TestCancelStopsTheWait(t *testing.T) {
	defer goleak.VerifyNone(t)
	var hits atomic.Int32
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		hits.Add(1)
		http.NotFound(w, nil)
	}))
	defer srv.Close()
	s := Open("ccel", t.TempDir())
	on := true
	req := func(op string) map[string]any {
		return map[string]any{"op": op, "enable": &on, "base": srv.URL, "gap_ms": 60000, "now_ms": 0}
	}
	if err := s.Call(context.Background(), req("settings"), nil); err != nil {
		t.Fatal(err)
	}
	if err := s.Call(context.Background(), req("refresh"), nil); err == nil {
		t.Fatal("a missing page was accepted")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 200*time.Millisecond)
	defer cancel()
	start := time.Now()
	if err := s.Call(ctx, req("refresh"), nil); !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("got %v", err)
	}
	if d := time.Since(start); d > 5*time.Second || hits.Load() != 1 {
		t.Fatalf("waited %v, %d requests", d, hits.Load())
	}
}
