// Package found looks for folders other programs on this computer already know, so a person can pick one
// from a button instead of browsing for it: Obsidian's vaults and Calibre's library. It reads only the one
// small settings file each program keeps for that, and changes nothing.
package found

import (
	"context"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"runtime"
	"slices"

	"github.com/Perlsowisdom/glossa/internal/appdir"
	"github.com/Perlsowisdom/glossa/internal/command"
)

// configEnv names a folder to look in instead of the person's own, for tests.
const configEnv = "GLOSSA_FOUND_DIR"

type Params struct {
	App string `json:"app" required:"true" desc:"obsidian or calibre"`
}

// Register adds found.folders to r.
func Register(r *command.Registry) {
	r.Add(command.Define("found.folders", "List the Obsidian vaults or the Calibre library that those programs on this computer know about. Uses no network.",
		false, func(_ context.Context, _ *command.Env, p Params) ([]string, error) {
			switch p.App {
			case "obsidian":
				return obsidian(), nil
			case "calibre":
				return calibre(), nil
			}
			return nil, command.Errorf("bad_params", "use obsidian or calibre")
		}))
}

// base is where programs keep their settings.
func base() string {
	if d := appdir.Getenv(configEnv); d != "" {
		return d
	}
	d, _ := os.UserConfigDir()
	return d
}

func read(file string, into any) bool {
	f, err := os.Open(file)
	if err != nil {
		return false
	}
	defer f.Close()
	return json.NewDecoder(io.LimitReader(f, 4<<20)).Decode(into) == nil
}

// folders keeps the paths that are folders here, once each, in order.
func folders(paths []string) []string {
	out := []string{}
	for _, p := range paths {
		if info, err := os.Stat(p); p != "" && filepath.IsAbs(p) && err == nil && info.IsDir() && !slices.Contains(out, p) {
			out = append(out, p)
		}
	}
	return out
}

func obsidian() []string {
	var c struct {
		Vaults map[string]struct {
			Path string `json:"path"`
			TS   int64  `json:"ts"`
		} `json:"vaults"`
	}
	if b := base(); b == "" || !read(filepath.Join(b, "obsidian", "obsidian.json"), &c) {
		return []string{}
	}
	ids := make([]string, 0, len(c.Vaults))
	for id := range c.Vaults {
		ids = append(ids, id)
	}
	// The one used last comes first.
	slices.SortFunc(ids, func(a, b string) int {
		if d := c.Vaults[b].TS - c.Vaults[a].TS; d != 0 {
			if d > 0 {
				return 1
			}
			return -1
		}
		return 0
	})
	paths := make([]string, len(ids))
	for i, id := range ids {
		paths[i] = c.Vaults[id].Path
	}
	return folders(paths)
}

func calibre() []string {
	dir := filepath.Join(base(), "calibre")
	// A Mac keeps Calibre's settings in Library/Preferences, not Application Support.
	if runtime.GOOS == "darwin" && appdir.Getenv(configEnv) == "" {
		home, err := os.UserHomeDir()
		if err != nil {
			return []string{}
		}
		dir = filepath.Join(home, "Library", "Preferences", "calibre")
	}
	var c struct {
		Library string `json:"library_path"`
	}
	if !read(filepath.Join(dir, "global.py.json"), &c) {
		return []string{}
	}
	return folders([]string{c.Library})
}
