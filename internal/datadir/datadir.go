// Package datadir decides which folder holds the person's data (library.db and what lives beside it) and moves it.
//
// The default is the per-user folder appdir.DataDir names. Once moved, a small file there, location.json, says
// where the data went. A move is asked for while the app runs and carried out at its next start, before anything
// is open: every file is copied, the copy is checked, and only then does location.json point at it. The old copy
// stays until the person deletes it.
package datadir

import (
	"bytes"
	"crypto/sha256"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
)

// PointerName is the file in the default folder that says where the data is.
const PointerName = "location.json"

const libraryName = "library.db"

// State is what location.json holds.
type State struct {
	Dir     string `json:"dir,omitempty"`     // where the data is; empty means the default folder
	Pending string `json:"pending,omitempty"` // where to move it at the next start
	Old     string `json:"old,omitempty"`     // the folder the last move left behind
	// OldItems names what was copied out of Old, so that deleting the old copy removes nothing else.
	OldItems []string `json:"old_items,omitempty"`
	Error    string   `json:"error,omitempty"` // why the last move did not happen
}

// Read returns the state kept in the default folder; no file is an empty state.
func Read(def string) (State, error) {
	var s State
	b, err := os.ReadFile(filepath.Join(def, PointerName))
	if errors.Is(err, fs.ErrNotExist) {
		return s, nil
	}
	if err != nil {
		return s, err
	}
	if err := json.Unmarshal(b, &s); err != nil {
		return s, fmt.Errorf("%s is damaged: %w", filepath.Join(def, PointerName), err)
	}
	return s, nil
}

// Write replaces the state in one step, so a crash leaves the old file or the new one.
func Write(def string, s State) error {
	if err := os.MkdirAll(def, 0o755); err != nil {
		return err
	}
	b, err := json.MarshalIndent(s, "", "  ")
	if err != nil {
		return err
	}
	tmp := filepath.Join(def, PointerName+".tmp")
	if err := os.WriteFile(tmp, append(b, '\n'), 0o644); err != nil {
		return err
	}
	return os.Rename(tmp, filepath.Join(def, PointerName))
}

// MissingError says the data was moved to a folder that cannot be found, such as one on an unplugged drive.
type MissingError struct{ Dir string }

func (e *MissingError) Error() string {
	return "your OpenGlossa library is in " + e.Dir + ", which cannot be found. Connect that drive or folder and try again."
}

// Current is the folder to use. It never falls back to the default when the chosen folder is missing, because
// that would open an empty or out-of-date library and the person's next notes would land in it.
func Current(def string) (string, error) {
	s, err := Read(def)
	if err != nil {
		return "", err
	}
	if s.Dir == "" {
		return def, nil
	}
	if _, err := os.Stat(filepath.Join(s.Dir, libraryName)); err != nil {
		return "", &MissingError{s.Dir}
	}
	return s.Dir, nil
}

// inside reports whether path is dir or lies under it.
func inside(path, dir string) bool {
	rel, err := filepath.Rel(dir, path)
	return err == nil && rel != ".." && !strings.HasPrefix(rel, ".."+string(filepath.Separator))
}

// Target turns the folder the person picked into the folder the data will go in: the folder itself when it is
// empty, otherwise an OpenGlossa folder inside it. It refuses places that would mix or overwrite data.
func Target(current, picked string) (string, error) {
	if !filepath.IsAbs(picked) {
		return "", errors.New("choose a folder with its full path")
	}
	picked = filepath.Clean(picked)
	empty, err := isEmpty(picked)
	if err != nil {
		return "", err
	}
	if !empty {
		picked = filepath.Join(picked, "OpenGlossa")
		if empty, err = isEmpty(picked); err != nil {
			return "", err
		}
		if !empty {
			return "", fmt.Errorf("%s already has files in it; choose an empty folder", picked)
		}
	}
	real, cur := resolve(picked), resolve(current)
	if inside(real, cur) || inside(cur, real) {
		return "", errors.New("choose a folder outside the one your library is in now")
	}
	return picked, nil
}

// resolve follows links in the part of path that exists.
func resolve(path string) string {
	if p, err := filepath.EvalSymlinks(path); err == nil {
		return p
	}
	parent := filepath.Dir(path)
	if parent == path {
		return path
	}
	return filepath.Join(resolve(parent), filepath.Base(path))
}

// isEmpty is true for a folder with nothing in it, or one that does not exist yet. What a move leaves behind
// (the pointer and the window link's folder) does not count, so the data can go back to the default folder.
func isEmpty(dir string) (bool, error) {
	entries, err := os.ReadDir(dir)
	if errors.Is(err, fs.ErrNotExist) {
		return true, nil
	}
	for _, e := range entries {
		if e.Name() != PointerName && e.Name() != "window" {
			return false, err
		}
	}
	return true, err
}

// skip says what a move leaves where it is: the pointer, the window link's heartbeat, and the database, which is
// copied through SQLite instead.
func skip(name string) bool {
	switch name {
	case PointerName, PointerName + ".tmp", "window", libraryName, libraryName + "-wal", libraryName + "-shm":
		return true
	}
	return false
}

// CopyDatabase writes a consistent, checked copy of the database at src to dst.
type CopyDatabase func(src, dst string) error

// Move copies the data in src into dst and checks every file, and returns the names it copied. On failure it
// removes what it wrote, and src is untouched.
func Move(src, dst string, copyDB CopyDatabase) (items []string, err error) {
	if empty, err := isEmpty(dst); err != nil {
		return nil, err
	} else if !empty {
		return nil, fmt.Errorf("%s already has files in it", dst)
	}
	_, statErr := os.Stat(dst)
	existed := statErr == nil
	if err := os.MkdirAll(dst, 0o755); err != nil {
		return nil, err
	}
	defer func() {
		if err == nil {
			return
		}
		entries, _ := os.ReadDir(dst) // dst was empty, so everything else in it is ours
		for _, e := range entries {
			if e.Name() != PointerName && e.Name() != "window" {
				_ = os.RemoveAll(filepath.Join(dst, e.Name()))
			}
		}
		if !existed {
			_ = os.Remove(dst)
		}
	}()
	entries, err := os.ReadDir(src)
	if err != nil {
		return nil, err
	}
	if err := copyDB(filepath.Join(src, libraryName), filepath.Join(dst, libraryName)); err != nil {
		return nil, fmt.Errorf("copying your library: %w", err)
	}
	items = []string{libraryName, libraryName + "-wal", libraryName + "-shm"}
	for _, e := range entries {
		if skip(e.Name()) {
			continue
		}
		if err := copyTree(filepath.Join(src, e.Name()), filepath.Join(dst, e.Name())); err != nil {
			return nil, err
		}
		items = append(items, e.Name())
	}
	return items, nil
}

func copyTree(src, dst string) error {
	return filepath.WalkDir(src, func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		rel, err := filepath.Rel(src, path)
		if err != nil {
			return err
		}
		to := filepath.Join(dst, rel)
		switch {
		case d.IsDir():
			return os.MkdirAll(to, 0o755)
		case d.Type()&fs.ModeSymlink != 0:
			link, err := os.Readlink(path)
			if err != nil {
				return err
			}
			return os.Symlink(link, to)
		case !d.Type().IsRegular():
			return nil // a socket or pipe is remade by whoever needs it
		}
		return copyFile(path, to)
	})
}

// copyFile copies one file and reads the copy back to compare it.
func copyFile(src, dst string) error {
	in, err := os.Open(src)
	if err != nil {
		return err
	}
	defer in.Close()
	st, err := in.Stat()
	if err != nil {
		return err
	}
	out, err := os.OpenFile(dst, os.O_WRONLY|os.O_CREATE|os.O_EXCL, st.Mode().Perm())
	if err != nil {
		return err
	}
	want := sha256.New()
	_, err = io.Copy(out, io.TeeReader(in, want))
	if serr := out.Sync(); err == nil {
		err = serr
	}
	if cerr := out.Close(); err == nil {
		err = cerr
	}
	if err != nil {
		return fmt.Errorf("copying %s: %w", src, err)
	}
	back, err := os.Open(dst)
	if err != nil {
		return err
	}
	defer back.Close()
	got := sha256.New()
	if _, err := io.Copy(got, back); err != nil {
		return err
	}
	if !bytes.Equal(want.Sum(nil), got.Sum(nil)) {
		return fmt.Errorf("the copy of %s does not match", src)
	}
	_ = os.Chtimes(dst, st.ModTime(), st.ModTime()) // the search index and rescans compare times
	return nil
}

// RemoveOld deletes the copy the last move left behind: only the files that were copied, then the folder if
// that emptied it.
func RemoveOld(def string) error {
	s, err := Read(def)
	if err != nil || s.Old == "" {
		return err
	}
	cur, err := Current(def)
	if err != nil {
		return err // never delete the old copy while the new one cannot be found
	}
	if inside(resolve(cur), resolve(s.Old)) {
		return errors.New("the old folder is the one in use")
	}
	for _, name := range s.OldItems {
		if name == "" || name != filepath.Base(name) || name == PointerName {
			continue
		}
		if err := os.RemoveAll(filepath.Join(s.Old, name)); err != nil {
			return err
		}
	}
	if s.Old != def {
		_ = os.Remove(s.Old) // fails, and should, when something else is in it
	}
	s.Old, s.OldItems = "", nil
	return Write(def, s)
}
