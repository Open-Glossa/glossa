// Package cloudfolder recognises a folder that lives inside a cloud service's local folder (Google Drive for desktop,
// iCloud Drive, OneDrive, Dropbox) and finds files the cloud app has not downloaded yet. Glossa syncs and reads books
// through ordinary folders, so a cloud folder needs no sign-in: this package only tells the person which one they chose
// and what to set in that service's app. It reads well-known locations and environment variables, and Dropbox's own
// info.json, and nothing else: it never changes a cloud app's settings and never starts a download.
package cloudfolder

import (
	"encoding/base64"
	"log/slog"
	"os"
	"path/filepath"
	"runtime"

	"github.com/Perlsowisdom/glossa/internal/store"
)

// Service is a cloud service whose local folder Glossa recognises.
type Service string

const (
	GoogleDrive Service = "google-drive"
	ICloud      Service = "icloud"
	OneDrive    Service = "onedrive"
	Dropbox     Service = "dropbox"
)

// OnlineOnlyMessage is what the person is told when a file is only in the cloud.
const OnlineOnlyMessage = "This file is only in the cloud. Choose 'Always keep on this device' for the folder in your cloud app."

// Place says which cloud folder a path is in.
type Place struct {
	Service Service `json:"service"`
	Name    string  `json:"name"`
	Root    string  `json:"root"` // the cloud folder itself, as found
	Tip     string  `json:"tip"`  // one line for the person
}

// Env is everything detection looks at, so tests can describe any computer. OS is a GOOS name.
type Env struct {
	OS       string
	Home     string
	Getenv   func(string) string
	ReadFile func(string) ([]byte, error)
}

// SystemEnv is this computer.
func SystemEnv() Env {
	home, _ := os.UserHomeDir()
	return Env{OS: runtime.GOOS, Home: home, Getenv: os.Getenv, ReadFile: os.ReadFile}
}

// Detect says whether p is inside a cloud folder on this computer.
func Detect(p string) (Place, bool) { return SystemEnv().Detect(p) }

// ask runs a command of the Rust core (core/src/commands/cloudfolder.rs). None of them can fail:
// a failure is a fault in the core, and is answered with the zero value, which says "not in a cloud".
func ask[T any](name string, params map[string]any) T {
	out, err := store.Pure[T](name, params)
	if err != nil {
		slog.Warn("cloud folder check failed", "command", name, "error", err)
	}
	return out
}

// computer is what the core is told of e: the variables it looks at and the contents of the files
// in which Dropbox says which folders it uses. Nothing else of Dropbox's is read.
func (e Env) computer() map[string]any {
	vars := map[string]string{}
	if e.Getenv != nil {
		for _, k := range []string{"APPDATA", "LOCALAPPDATA", "OneDrive", "OneDriveConsumer", "OneDriveCommercial"} {
			if v := e.Getenv(k); v != "" {
				vars[k] = v
			}
		}
	}
	c := map[string]any{"os": e.OS, "home": e.Home, "env": vars}
	if e.ReadFile == nil {
		return c
	}
	files := []string{}
	for _, f := range ask[[]string]("cloud.info_files", map[string]any{"computer": c}) {
		if b, err := e.ReadFile(filepath.FromSlash(f)); err == nil {
			files = append(files, base64.StdEncoding.EncodeToString(b))
		}
	}
	c["files"] = files
	return c
}

// Detect says whether p is inside a cloud folder. It looks at well-known places only: environment variables, folders
// under the home folder, the folders cloud apps mount, and Dropbox's info.json. It does not touch the folder itself.
func (e Env) Detect(p string) (Place, bool) {
	if p == "" {
		return Place{}, false
	}
	got := ask[*Place]("cloud.detect", map[string]any{"computer": e.computer(), "path": p})
	if got == nil {
		return Place{}, false
	}
	return *got, true
}
