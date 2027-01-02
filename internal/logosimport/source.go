package logosimport

import (
	"errors"
	"os"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/corecmd"
)

// Source is a folder with Logos data: its Data and Documents folders for one user.
type Source struct {
	Root      string `json:"root" desc:"The Logos data folder"`
	Data      string `json:"-"`
	Documents string `json:"-"`
}

// ErrNotFound means there is no Logos data to read.
var ErrNotFound = errors.New("no Logos data found")

// Find looks for Logos data. root is a folder holding Data and Documents (the Logos folder under
// the user's local application data); empty means the usual places. With several Logos users the
// most recently used is taken. The core looks (core/src/logos/source.rs).
func Find(root string) (Source, error) {
	var got struct{ Root, Data, Documents string }
	err := corecmd.Pure("core.logos.find", map[string]string{"folder": root}, &got)
	var failed *command.Error
	if errors.As(err, &failed) && failed.Code == "not_found" {
		return Source{}, ErrNotFound
	}
	return Source(got), err
}

// Snapshot is a temporary copy of the data files. Everything is read from it; Close deletes it.
type Snapshot struct {
	dir  string
	have map[string]string // file name -> path of the copy
}

// Snapshot copies the user's data files (and their write-ahead logs, so recent changes are
// included) into a temporary folder. The originals are only read.
func (s Source) Snapshot(tmpParent string) (*Snapshot, error) {
	dir, err := os.MkdirTemp(tmpParent, "glossa-logos-")
	if err != nil {
		return nil, err
	}
	snap := &Snapshot{dir: dir}
	err = corecmd.Pure("core.logos.copy", map[string]string{"data": s.Data, "documents": s.Documents, "dir": dir}, &snap.have)
	if err == nil && len(snap.have) == 0 {
		err = ErrNotFound
	}
	if err != nil {
		snap.Close()
		return nil, err
	}
	return snap, nil
}

// Has reports whether a data file was found.
func (s *Snapshot) Has(name string) bool { _, ok := s.have[name]; return ok }

// Close deletes the copy.
func (s *Snapshot) Close() error {
	return os.RemoveAll(s.dir)
}
