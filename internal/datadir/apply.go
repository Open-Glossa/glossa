package datadir

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"

	"github.com/Perlsowisdom/glossa/internal/appdir"
	"github.com/Perlsowisdom/glossa/internal/backup"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/library"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// Default is the data folder used until the person moves it: Glossa in the user's config folder.
func Default() (string, error) {
	dir, err := os.UserConfigDir()
	if err != nil {
		return "", err
	}
	return appdir.DataDir(dir, nil), nil
}

// Apply carries out a move asked for in an earlier run and returns the folder to use. Only the main window
// calls it, before it opens anything. A move that fails leaves the library where it was and records why.
func Apply(ctx context.Context, def string) (string, error) {
	cur, err := Current(def)
	if err != nil {
		return "", err
	}
	s, err := Read(def)
	if err != nil || s.Pending == "" {
		return cur, err
	}
	dst := s.Pending
	items, err := Move(cur, dst, func(src, to string) error {
		st, err := store.Open(src)
		if err != nil {
			return err
		}
		defer st.Close()
		return backup.Copy(ctx, st, to)
	})
	if err == nil {
		if err = repoint(ctx, cur, dst); err != nil {
			removeContents(dst)
		}
	}
	if err != nil {
		s.Pending, s.Error = "", err.Error()
		return cur, Write(def, s)
	}
	next := State{Dir: dst, Old: cur, OldItems: items}
	if filepath.Clean(dst) == filepath.Clean(def) {
		next.Dir = ""
	}
	if err := Write(def, next); err != nil {
		removeContents(dst)
		return cur, err
	}
	return dst, nil
}

// repoint changes the paths the moved library keeps into its old folder, such as the folder for books that
// arrived by sync. Without this the app would go on reading the old copy.
func repoint(ctx context.Context, from, to string) error {
	st, err := store.Open(filepath.Join(to, libraryName))
	if err != nil {
		return err
	}
	defer st.Close()
	env := &command.Env{Store: st}
	r := command.NewRegistry()
	library.Register(r)
	backup.Register(r, to)

	// under maps a path inside the old folder to the same place in the new one.
	under := func(path string) (string, bool) {
		rel, err := filepath.Rel(resolve(from), resolve(path))
		if path == "" || err != nil || !inside(resolve(path), resolve(from)) {
			return "", false
		}
		return filepath.Join(to, rel), true
	}

	rows, err := st.Query(ctx, `SELECT id, path_on_volume FROM library_folders WHERE deleted_at IS NULL`)
	if err != nil {
		return err
	}
	moved := map[string]string{}
	for rows.Next() {
		var id, path string
		if err := rows.Scan(&id, &path); err != nil {
			rows.Close()
			return err
		}
		if p, ok := under(path); ok {
			moved[id] = p
		}
	}
	rows.Close()
	if err := rows.Err(); err != nil {
		return err
	}
	for id, path := range moved {
		if _, err := os.Stat(path); err != nil {
			continue // the folder was already missing before the move
		}
		if _, err := r.Run(ctx, env, "library.relocate_folder", asJSON(library.RelocateParams{ID: id, Path: path})); err != nil {
			return fmt.Errorf("moving a library folder: %w", err)
		}
	}

	res, err := r.Run(ctx, env, "backup.settings.get", nil)
	if err != nil {
		return err
	}
	if sc, ok := res.(backup.Schedule); ok {
		if p, ok := under(sc.Dir); ok {
			sc.Dir = p
			if _, err := r.Run(ctx, env, "backup.settings.set", asJSON(sc)); err != nil {
				return err
			}
		}
	}
	return nil
}

func asJSON(v any) json.RawMessage {
	b, _ := json.Marshal(v) // plain structs of strings and numbers
	return b
}

func removeContents(dir string) {
	entries, _ := os.ReadDir(dir)
	for _, e := range entries {
		if e.Name() != PointerName && e.Name() != "window" {
			_ = os.RemoveAll(filepath.Join(dir, e.Name()))
		}
	}
}
