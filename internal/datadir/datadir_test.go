package datadir

import (
	"errors"
	"os"
	"path/filepath"
	"testing"
)

func write(t *testing.T, path, text string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(text), 0o644); err != nil {
		t.Fatal(err)
	}
}

func plainCopy(src, dst string) error {
	b, err := os.ReadFile(src)
	if err != nil {
		return err
	}
	return os.WriteFile(dst, b, 0o644)
}

func TestMoveAndDeleteOld(t *testing.T) {
	def, dst := t.TempDir(), filepath.Join(t.TempDir(), "new")
	write(t, filepath.Join(def, "library.db"), "db")
	write(t, filepath.Join(def, "modules", "a.db"), "bible")
	write(t, filepath.Join(def, "window", "beat"), "x")
	items, err := Move(def, dst, plainCopy)
	if err != nil {
		t.Fatal(err)
	}
	if b, _ := os.ReadFile(filepath.Join(dst, "modules", "a.db")); string(b) != "bible" {
		t.Fatalf("module not copied: %q", b)
	}
	if _, err := os.Stat(filepath.Join(dst, "window")); err == nil {
		t.Fatal("the window link's folder must not move")
	}
	if err := Write(def, State{Dir: dst, Old: def, OldItems: items}); err != nil {
		t.Fatal(err)
	}
	if cur, err := Current(def); err != nil || cur != dst {
		t.Fatalf("current = %q, %v", cur, err)
	}
	write(t, filepath.Join(def, "mine.txt"), "not ours")
	if err := RemoveOld(def); err != nil {
		t.Fatal(err)
	}
	for name, kept := range map[string]bool{"library.db": false, "modules": false, "mine.txt": true, PointerName: true} {
		if _, err := os.Stat(filepath.Join(def, name)); (err == nil) != kept {
			t.Errorf("%s kept = %v, want %v", name, err == nil, kept)
		}
	}
}

func TestFailedMoveLeavesNothing(t *testing.T) {
	src, dst := t.TempDir(), filepath.Join(t.TempDir(), "new")
	write(t, filepath.Join(src, "library.db"), "db")
	_, err := Move(src, dst, func(string, string) error { return errors.New("disk full") })
	if err == nil {
		t.Fatal("want an error")
	}
	if _, err := os.Stat(dst); err == nil {
		t.Fatal("a failed move left the new folder behind")
	}
}

func TestMissingFolderIsNotReplacedByTheDefault(t *testing.T) {
	def := t.TempDir()
	write(t, filepath.Join(def, "library.db"), "old")
	if err := Write(def, State{Dir: filepath.Join(t.TempDir(), "unplugged")}); err != nil {
		t.Fatal(err)
	}
	var missing *MissingError
	if _, err := Current(def); !errors.As(err, &missing) {
		t.Fatalf("got %v", err)
	}
}

func TestTarget(t *testing.T) {
	cur, other := t.TempDir(), t.TempDir()
	if got, err := Target(cur, other); err != nil || got != other {
		t.Fatalf("empty folder: %q, %v", got, err)
	}
	write(t, filepath.Join(other, "photo.jpg"), "x")
	if got, err := Target(cur, other); err != nil || got != filepath.Join(other, "OpenGlossa") {
		t.Fatalf("folder with files: %q, %v", got, err)
	}
	for _, bad := range []string{cur, filepath.Join(cur, "inner"), "relative"} {
		if _, err := Target(cur, bad); err == nil {
			t.Errorf("%s: want an error", bad)
		}
	}
}
