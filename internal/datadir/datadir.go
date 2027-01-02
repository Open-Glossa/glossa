// Package datadir decides which folder holds the person's data (library.db and what lives beside it) and moves it.
//
// The default is the per-user folder appdir.DataDir names. Once moved, a small file there, location.json, says
// where the data went. A move is asked for while the app runs and carried out at its next start, before anything
// is open: every file is copied, the copy is checked, and only then does location.json point at it. The old copy
// stays until the person deletes it. The files are handled by the Rust core (core/src/commands/datadir.rs).
package datadir

import (
	"fmt"
	"log/slog"
	"path/filepath"

	"github.com/Perlsowisdom/glossa/internal/store"
)

// PointerName is the file in the default folder that says where the data is.
const PointerName = "location.json"

const libraryName = "library.db"

// do runs a command of the Rust core.
func do[T any](name string, params map[string]any) (T, error) {
	return store.Pure[T]("datadir."+name, params)
}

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
	return do[State]("read", map[string]any{"def": def})
}

// Write replaces the state in one step, so a crash leaves the old file or the new one.
func Write(def string, s State) error {
	_, err := do[any]("write", map[string]any{"def": def, "state": s})
	return err
}

// MissingError says the data was moved to a folder that cannot be found, such as one on an unplugged drive.
type MissingError struct{ Dir string }

func (e *MissingError) Error() string {
	return "your OpenGlossa library is in " + e.Dir + ", which cannot be found. Connect that drive or folder and try again."
}

// Current is the folder to use. It never falls back to the default when the chosen folder is missing, because
// that would open an empty or out-of-date library and the person's next notes would land in it.
func Current(def string) (string, error) {
	got, err := do[struct {
		Dir     string `json:"dir"`
		Missing bool   `json:"missing"`
	}]("current", map[string]any{"def": def})
	if err != nil {
		return "", err
	}
	if got.Missing {
		return "", &MissingError{got.Dir}
	}
	return got.Dir, nil
}

// Target turns the folder the person picked into the folder the data will go in: the folder itself when it is
// empty, otherwise an OpenGlossa folder inside it. It refuses places that would mix or overwrite data.
func Target(current, picked string) (string, error) {
	return do[string]("target", map[string]any{"from": current, "path": picked})
}

// CopyDatabase writes a consistent, checked copy of the database at src to dst.
type CopyDatabase func(src, dst string) error

// Move copies the data in src into dst and checks every file, and returns the names it copied. On failure it
// removes what it wrote, and src is untouched.
func Move(src, dst string, copyDB CopyDatabase) (items []string, err error) {
	begun, err := do[struct {
		Existed bool `json:"existed"`
	}]("move_begin", map[string]any{"from": src, "to": dst})
	if err != nil {
		return nil, err
	}
	defer func() {
		if err != nil {
			discard(dst, begun.Existed)
		}
	}()
	if err := copyDB(filepath.Join(src, libraryName), filepath.Join(dst, libraryName)); err != nil {
		return nil, fmt.Errorf("copying your library: %w", err)
	}
	return do[[]string]("move_files", map[string]any{"from": src, "to": dst})
}

// discard removes what a move wrote into dst, and dst itself if the move made it.
func discard(dst string, existed bool) {
	if _, err := do[any]("discard", map[string]any{"dir": dst, "existed": existed}); err != nil {
		slog.Warn("removing a partly copied library failed", "error", err)
	}
}

// RemoveOld deletes the copy the last move left behind: only the files that were copied, then the folder if
// that emptied it.
func RemoveOld(def string) error {
	_, err := do[any]("remove_old", map[string]any{"def": def})
	return err
}
