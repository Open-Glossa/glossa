package found

import (
	"encoding/json"
	"os"
	"path/filepath"
	"slices"
	"testing"
)

func TestFoundFolders(t *testing.T) {
	dir := t.TempDir()
	t.Setenv(configEnv, dir)
	if len(obsidian()) != 0 || len(calibre()) != 0 {
		t.Fatal("found something in an empty folder")
	}
	write := func(name string, v any) {
		file := filepath.Join(dir, name)
		if err := os.MkdirAll(filepath.Dir(file), 0o755); err != nil {
			t.Fatal(err)
		}
		b, _ := json.Marshal(v)
		if err := os.WriteFile(file, b, 0o600); err != nil {
			t.Fatal(err)
		}
	}
	old, recent := t.TempDir(), t.TempDir()
	write("obsidian/obsidian.json", map[string]any{"vaults": map[string]any{
		"a": map[string]any{"path": old, "ts": 1}, "b": map[string]any{"path": recent, "ts": 2},
		"gone": map[string]any{"path": filepath.Join(dir, "nowhere"), "ts": 3}}})
	write("calibre/global.py.json", map[string]any{"library_path": old})
	if got := obsidian(); !slices.Equal(got, []string{recent, old}) {
		t.Fatalf("%v", got)
	}
	if got := calibre(); !slices.Equal(got, []string{old}) {
		t.Fatalf("%v", got)
	}
}
