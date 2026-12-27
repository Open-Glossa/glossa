package mobile

import (
	"encoding/json"
	"os"
	"strings"
	"testing"

	"go.uber.org/goleak"
)

func TestStartRunClose(t *testing.T) {
	defer goleak.VerifyNone(t, goleak.IgnoreCurrent())
	// Start sets both; this puts them back after the test.
	t.Setenv("HOME", os.Getenv("HOME"))
	t.Setenv("TMPDIR", os.Getenv("TMPDIR"))
	c, err := Start(t.TempDir(), t.TempDir(), "UTC", nil, nil)
	if err != nil {
		t.Fatal(err)
	}
	defer c.Close()
	list, err := c.Commands()
	if err != nil || !strings.Contains(list, `"bible.read"`) {
		t.Fatalf("Commands: %v", err)
	}
	out, err := c.Run("bible.modules", "{}")
	if err != nil || !json.Valid([]byte(out)) {
		t.Fatalf("bible.modules: %q, %v", out, err)
	}
	if _, err := c.Run("no.such", "{}"); err == nil {
		t.Fatal("an unknown command must fail")
	}
}

// On a phone nothing but the core can point Go at a folder the app may write to.
func TestStartPointsTemporaryFilesAtTheCache(t *testing.T) {
	t.Setenv("HOME", t.TempDir())
	t.Setenv("TMPDIR", t.TempDir())
	data, cache := t.TempDir(), t.TempDir()
	c, err := Start(data, cache, "UTC", nil, nil)
	if err != nil {
		t.Fatal(err)
	}
	defer c.Close()
	if got := os.Getenv("TMPDIR"); got != cache {
		t.Errorf("temporary folder = %q, want %q", got, cache)
	}
}
