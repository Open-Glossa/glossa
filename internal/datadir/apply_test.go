package datadir_test

import (
	"context"
	"encoding/json"
	"os"
	"path/filepath"
	"testing"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/datadir"
	"github.com/Perlsowisdom/glossa/internal/library"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// A folder kept inside the data folder, like the one for books that arrived by sync, must follow the move:
// otherwise the app would keep reading the old copy.
func TestApplyMovesTheLibraryAndItsOwnFolders(t *testing.T) {
	ctx := context.Background()
	def, dst := t.TempDir(), filepath.Join(t.TempDir(), "moved")
	books := filepath.Join(def, "synced-books")
	if err := os.MkdirAll(books, 0o755); err != nil {
		t.Fatal(err)
	}
	st, err := store.Open(filepath.Join(def, "library.db"))
	if err != nil {
		t.Fatal(err)
	}
	r := command.NewRegistry()
	library.Register(r)
	params, _ := json.Marshal(map[string]string{"path": books})
	if _, err := r.Run(ctx, &command.Env{Store: st}, "library.add_folder", params); err != nil {
		t.Fatal(err)
	}
	st.Close()
	if err := datadir.Write(def, datadir.State{Pending: dst}); err != nil {
		t.Fatal(err)
	}

	dir, err := datadir.Apply(ctx, def)
	if err != nil || dir != dst {
		s, _ := datadir.Read(def)
		t.Fatalf("Apply = %q, %v (%s)", dir, err, s.Error)
	}
	moved, err := store.Open(filepath.Join(dst, "library.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer moved.Close()
	var path string
	if err := moved.QueryRow(ctx, `SELECT path_on_volume FROM library_folders`).Scan(&path); err != nil {
		t.Fatal(err)
	}
	if want := filepath.Join(dst, "synced-books"); path != want {
		t.Errorf("folder path = %q, want %q", path, want)
	}
	if _, err := os.Stat(filepath.Join(def, "library.db")); err != nil {
		t.Error("the old copy must stay")
	}
}
