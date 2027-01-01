package mcp

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"runtime"

	"github.com/Perlsowisdom/glossa/internal/appdir"
	"github.com/Perlsowisdom/glossa/internal/command"
)

// Connecting Claude Desktop: Claude Desktop starts the local MCP servers listed under "mcpServers" in its
// claude_desktop_config.json. These commands add or remove OpenGlossa's entry there, so nobody has to edit
// the file or type a path. Everything else in the file is kept.

const (
	desktopEntry  = "openglossa"
	desktopConfig = "claude_desktop_config.json"
	// desktopEnv names the folder to use instead of Claude Desktop's own, for tests.
	desktopEnv = "GLOSSA_CLAUDE_DIR"
)

// DesktopApp says whether Claude Desktop is here and reads this library.
type DesktopApp struct {
	Found     bool `json:"found" desc:"Claude Desktop is on this computer"`
	Connected bool `json:"connected" desc:"It is set to start OpenGlossa with this library"`
}

// desktopDirs are the folders Claude Desktop may keep its settings in, those that exist.
func desktopDirs() []string {
	var all []string
	if d := appdir.Getenv(desktopEnv); d != "" {
		all = []string{d}
	} else if base, err := os.UserConfigDir(); err == nil {
		// %APPDATA% on Windows, ~/Library/Application Support on a Mac, ~/.config on Linux.
		all = []string{filepath.Join(base, "Claude")}
		if runtime.GOOS == "windows" {
			// The packaged app keeps its own copy of %APPDATA%.
			packaged, _ := filepath.Glob(filepath.Join(os.Getenv("LOCALAPPDATA"), "Packages", "Claude_*", "LocalCache", "Roaming", "Claude"))
			all = append(all, packaged...)
		}
	}
	var out []string
	for _, d := range all {
		if info, err := os.Stat(d); err == nil && info.IsDir() {
			out = append(out, d)
		}
	}
	return out
}

type desktopServer struct {
	Command string   `json:"command"`
	Args    []string `json:"args"`
}

// thisServer is how to start this program as an MCP server for the open library.
func thisServer(ctx context.Context, env *command.Env) (desktopServer, error) {
	if env.Store == nil {
		return desktopServer{}, command.Errorf("unavailable", "no library is open")
	}
	var seq int
	var name, lib string
	if err := env.Store.QueryRow(ctx, `SELECT seq, name, file FROM pragma_database_list WHERE name = 'main'`).Scan(&seq, &name, &lib); err != nil {
		return desktopServer{}, err
	}
	// An AppImage's own program disappears when it closes; the AppImage file stays.
	exe := os.Getenv("APPIMAGE")
	if exe == "" {
		var err error
		if exe, err = os.Executable(); err != nil {
			return desktopServer{}, err
		}
	}
	return desktopServer{Command: exe, Args: []string{"-library", lib, "mcp"}}, nil
}

// readDesktop reads a config file into its top level and its servers, both as they were written.
func readDesktop(file string) (top, servers map[string]json.RawMessage, raw []byte, err error) {
	top, servers = map[string]json.RawMessage{}, map[string]json.RawMessage{}
	raw, err = os.ReadFile(file)
	if errors.Is(err, fs.ErrNotExist) {
		return top, servers, nil, nil
	}
	if err != nil {
		return nil, nil, nil, err
	}
	text := bytes.TrimSpace(bytes.TrimPrefix(raw, []byte("\ufeff")))
	if len(text) == 0 {
		return top, servers, raw, nil
	}
	bad := command.Errorf("failed", "Claude Desktop's settings file could not be read, so OpenGlossa left it alone: %s", file)
	if json.Unmarshal(text, &top) != nil || top == nil {
		return nil, nil, nil, bad
	}
	if s, ok := top["mcpServers"]; ok && json.Unmarshal(s, &servers) != nil {
		return nil, nil, nil, bad
	}
	if servers == nil {
		servers = map[string]json.RawMessage{}
	}
	return top, servers, raw, nil
}

// writeDesktop replaces the file in one step, keeping the old one beside it.
func writeDesktop(file string, top, servers map[string]json.RawMessage, old []byte) error {
	s, err := json.Marshal(servers)
	if err != nil {
		return err
	}
	top["mcpServers"] = s
	b, err := json.MarshalIndent(top, "", "  ")
	if err != nil {
		return err
	}
	if old != nil {
		if err := os.WriteFile(file+".before-openglossa", old, 0o600); err != nil {
			return err
		}
	}
	tmp := file + ".tmp"
	if err := os.WriteFile(tmp, b, 0o600); err != nil {
		return err
	}
	if err := os.Rename(tmp, file); err != nil {
		os.Remove(tmp)
		return err
	}
	return nil
}

func desktopState(ctx context.Context, env *command.Env, _ struct{}) (DesktopApp, error) {
	want, err := thisServer(ctx, env)
	if err != nil {
		return DesktopApp{}, err
	}
	dirs := desktopDirs()
	st := DesktopApp{Found: len(dirs) > 0, Connected: len(dirs) > 0}
	for _, d := range dirs {
		_, servers, _, err := readDesktop(filepath.Join(d, desktopConfig))
		if err != nil {
			return DesktopApp{}, err
		}
		var have desktopServer
		if json.Unmarshal(servers[desktopEntry], &have) != nil || have.Command != want.Command || len(have.Args) != len(want.Args) {
			st.Connected = false
			continue
		}
		for i := range want.Args {
			st.Connected = st.Connected && have.Args[i] == want.Args[i]
		}
	}
	return st, nil
}

// changeDesktop sets OpenGlossa's entry in every config, or takes it out when entry is nil.
func changeDesktop(entry *desktopServer) error {
	dirs := desktopDirs()
	if len(dirs) == 0 {
		return command.Errorf("unavailable", "Claude Desktop was not found on this computer. Install it and open it once, then try again.")
	}
	for _, d := range dirs {
		file := filepath.Join(d, desktopConfig)
		top, servers, old, err := readDesktop(file)
		if err != nil {
			return err
		}
		if entry == nil {
			if _, ok := servers[desktopEntry]; !ok {
				continue
			}
			delete(servers, desktopEntry)
		} else {
			raw, err := json.Marshal(entry)
			if err != nil {
				return err
			}
			servers[desktopEntry] = raw
		}
		if err := writeDesktop(file, top, servers, old); err != nil {
			return command.Errorf("failed", "could not change Claude Desktop's settings: %v", err)
		}
	}
	return nil
}

func desktopConnect(ctx context.Context, env *command.Env, _ struct{}) (DesktopApp, error) {
	entry, err := thisServer(ctx, env)
	if err != nil {
		return DesktopApp{}, err
	}
	if err := changeDesktop(&entry); err != nil {
		return DesktopApp{}, err
	}
	return desktopState(ctx, env, struct{}{})
}

func desktopDisconnect(ctx context.Context, env *command.Env, _ struct{}) (DesktopApp, error) {
	if err := changeDesktop(nil); err != nil {
		return DesktopApp{}, err
	}
	return desktopState(ctx, env, struct{}{})
}
