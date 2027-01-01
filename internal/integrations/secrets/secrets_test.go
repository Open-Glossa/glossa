package secrets

import (
	"errors"
	"fmt"
	"os"
	"runtime"
	"testing"
	"time"

	"github.com/zalando/go-keyring"
)

func exercise(t *testing.T, s Store) {
	t.Helper()
	if _, err := s.Get("k"); !errors.Is(err, ErrNotFound) {
		t.Fatalf("want ErrNotFound, got %v", err)
	}
	if err := s.Set("k", "v"); err != nil {
		t.Fatal(err)
	}
	if v, err := s.Get("k"); err != nil || v != "v" {
		t.Fatalf("got %q, %v", v, err)
	}
	if err := s.Delete("k"); err != nil {
		t.Fatal(err)
	}
	if err := s.Delete("k"); err != nil {
		t.Fatalf("deleting a missing secret should succeed: %v", err)
	}
	if _, err := s.Get("k"); !errors.Is(err, ErrNotFound) {
		t.Fatalf("want ErrNotFound after delete, got %v", err)
	}
}

func TestMemory(t *testing.T) { exercise(t, NewMemory()) }

// The keys and sign-ins people already saved were written by go-keyring. The Rust core must read
// them, and go-keyring (an older version of the app) must read what it writes. This uses the real
// keychain, under a name of its own, so it runs only in CI on Windows and macOS, or when asked
// for with GLOSSA_TEST_KEYCHAIN=1.
func TestOSStoreReadsWhatGoKeyringWrote(t *testing.T) {
	ciHasOne := os.Getenv("CI") != "" && (runtime.GOOS == "windows" || runtime.GOOS == "darwin")
	if !ciHasOne && os.Getenv("GLOSSA_TEST_KEYCHAIN") == "" {
		t.Skip("set GLOSSA_TEST_KEYCHAIN=1 to use this computer's keychain")
	}
	service := fmt.Sprintf("glossa-test-%d", time.Now().UnixNano())
	legacy := service + "-old"
	t.Setenv(ServiceEnv, service)
	s := OS()
	exercise(t, s)
	t.Cleanup(func() {
		for _, sv := range []string{service, legacy} {
			for _, n := range []string{"apibible.key", "odd name", "new"} {
				_ = keyring.Delete(sv, n)
			}
		}
	})

	// Spaces, quotes, letters outside ASCII and a newline, which macOS stores encoded.
	for name, value := range map[string]string{"apibible.key": "plain-key-123", "odd name": "a 'b' \"c\" é\nd"} {
		if err := keyring.Set(service, name, value); err != nil {
			t.Fatal(err)
		}
		if got, err := s.Get(name); err != nil || got != value {
			t.Fatalf("%s written by go-keyring: got %q, %v", name, got, err)
		}
		if err := s.Set(name, value+" again"); err != nil {
			t.Fatal(err)
		}
		if got, err := keyring.Get(service, name); err != nil || got != value+" again" {
			t.Fatalf("%s written by the core: go-keyring got %q, %v", name, got, err)
		}
		if err := s.Delete(name); err != nil {
			t.Fatal(err)
		}
		if _, err := keyring.Get(service, name); !errors.Is(err, keyring.ErrNotFound) {
			t.Fatalf("%s not deleted: %v", name, err)
		}
	}

	// The name used before the rename: read from it, saved under the new one, deleted from both.
	m := osStore{core: s.(osStore).core, service: service, legacy: legacy}
	if err := keyring.Set(legacy, "new", "from-before"); err != nil {
		t.Fatal(err)
	}
	if got, err := m.Get("new"); err != nil || got != "from-before" {
		t.Fatalf("legacy: got %q, %v", got, err)
	}
	if got, err := keyring.Get(service, "new"); err != nil || got != "from-before" {
		t.Fatalf("not saved under the new name: %q, %v", got, err)
	}
	if err := m.Set("new", "changed"); err != nil {
		t.Fatal(err)
	}
	if got, _ := keyring.Get(legacy, "new"); got != "from-before" {
		t.Fatalf("the old entry must not be rewritten: %q", got)
	}
	if err := m.Delete("new"); err != nil {
		t.Fatal(err)
	}
	if _, err := m.Get("new"); !errors.Is(err, ErrNotFound) {
		t.Fatalf("a deleted secret came back: %v", err)
	}
}
