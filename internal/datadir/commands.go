package datadir

import (
	"context"
	"io/fs"
	"path/filepath"

	"github.com/Perlsowisdom/glossa/internal/cloudfolder"
	"github.com/Perlsowisdom/glossa/internal/command"
)

// Info is where the data is, as the settings page shows it.
type Info struct {
	Dir     string `json:"dir"`
	Bytes   int64  `json:"bytes"`
	Movable bool   `json:"movable" desc:"False when the library was named by GLOSSA_LIBRARY or -library"`
	Pending string `json:"pending,omitempty" desc:"Where it will move at the next start"`
	Old     string `json:"old,omitempty" desc:"The copy the last move left behind"`
	Error   string `json:"error,omitempty" desc:"Why the last move did not happen"`
}

type MoveParams struct {
	Path       string `json:"path" required:"true" desc:"The folder to move the library to"`
	AllowCloud bool   `json:"allow_cloud,omitempty" desc:"Move even into a folder a sync service copies"`
}

// Register adds the location commands. dataDir is the folder in use. defaultDir names the default data folder;
// it is only asked when a command runs, because finding it can rename a folder from before the app was renamed.
func Register(r *command.Registry, defaultDir func() (string, error), dataDir string) {
	// The library can be moved only when the app chose it: a folder named on the command line stays put.
	movable := func() bool {
		def, err := defaultDir()
		if err != nil {
			return false
		}
		cur, err := Current(def)
		return err == nil && filepath.Clean(cur) == filepath.Clean(dataDir)
	}
	info := func() (Info, error) {
		def, err := defaultDir()
		if err != nil {
			return Info{}, err
		}
		s, err := Read(def)
		if err != nil {
			return Info{}, err
		}
		out := Info{Dir: dataDir, Movable: movable(), Pending: s.Pending, Old: s.Old, Error: s.Error}
		_ = filepath.WalkDir(dataDir, func(_ string, d fs.DirEntry, err error) error {
			if err == nil && d.Type().IsRegular() {
				if fi, err := d.Info(); err == nil {
					out.Bytes += fi.Size()
				}
			}
			return nil
		})
		return out, nil
	}
	change := func(edit func(*State) error) (Info, error) {
		def, err := defaultDir()
		if err != nil {
			return Info{}, err
		}
		s, err := Read(def)
		if err != nil {
			return Info{}, err
		}
		if err := edit(&s); err != nil {
			return Info{}, err
		}
		if err := Write(def, s); err != nil {
			return Info{}, err
		}
		return info()
	}
	r.Add(
		command.Define("location.get", "Show which folder holds your library, and its size.", false,
			func(context.Context, *command.Env, struct{}) (Info, error) { return info() }),
		command.Define("location.move", "Move your library to another folder the next time OpenGlossa starts. The old copy is kept.", true,
			func(_ context.Context, _ *command.Env, p MoveParams) (Info, error) {
				if !movable() {
					return Info{}, command.Errorf("unavailable", "this library was opened from a path you gave, so move it yourself")
				}
				to, err := Target(dataDir, p.Path)
				if err != nil {
					return Info{}, command.Errorf("bad_params", "%v", err)
				}
				// A database written to while a sync service copies it can be damaged.
				if c, ok := cloudfolder.SystemEnv().Detect(to); ok && !p.AllowCloud {
					return Info{}, command.Errorf("cloud_folder", "That folder is copied by %s, which can damage a library while it is open. To use your library on several devices, set up Sync instead.", c.Name)
				}
				return change(func(s *State) error { s.Pending, s.Error = to, ""; return nil })
			}),
		command.Define("location.cancel", "Cancel a move of your library that has not happened yet.", true,
			func(context.Context, *command.Env, struct{}) (Info, error) {
				return change(func(s *State) error { s.Pending, s.Error = "", ""; return nil })
			}),
		command.Define("location.delete_old", "Delete the copy of your library that the last move left in its old folder.", true,
			func(context.Context, *command.Env, struct{}) (Info, error) {
				def, err := defaultDir()
				if err != nil {
					return Info{}, err
				}
				if err := RemoveOld(def); err != nil {
					return Info{}, command.Errorf("failed", "%v", err)
				}
				return info()
			}),
	)
}
