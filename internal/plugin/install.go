package plugin

import (
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
)

// Limits on what a plugin folder or zip may hold.
const (
	MaxFiles      = 200
	MaxFileBytes  = 5 << 20
	MaxTotalBytes = 20 << 20
)

var errTooBig = errors.New("it holds too much (more than 200 files or 20 MB)")

// UnzipSafely unpacks a plugin zip into dest. The Rust core (core/src/unzip.rs) reads the zip and refuses paths
// outside dest, links, repeated names, and archives with too many files or too much data.
func UnzipSafely(zipPath, dest string) error { return askInto(new(any), "files.unzip", zipPath, dest) }

// CopyFolder copies a plugin folder into dest, with the same limits as a zip, and refuses links.
func CopyFolder(src, dest string) error { return askInto(new(any), "files.copy", src, dest) }

// copyFS copies a folder from an embedded file system.
func copyFS(fsys fs.FS, root, dest string) error {
	return fs.WalkDir(fsys, root, func(p string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		rel := strings.TrimPrefix(strings.TrimPrefix(p, root), "/")
		if rel == "" {
			return nil
		}
		target := filepath.Join(dest, filepath.FromSlash(rel))
		if d.IsDir() {
			return os.MkdirAll(target, 0o755)
		}
		b, err := fs.ReadFile(fsys, p)
		if err != nil {
			return err
		}
		return os.WriteFile(target, b, 0o644)
	})
}

// stage unpacks a plugin folder or zip into a new folder next to the installed plugins and returns it.
// The caller removes it.
func (m *Manager) stage(src string) (string, error) {
	if err := os.MkdirAll(m.dir, 0o755); err != nil {
		return "", err
	}
	dir, err := os.MkdirTemp(m.dir, ".staging-")
	if err != nil {
		return "", err
	}
	if err := askInto(new(any), "files.stage", src, dir); err != nil {
		os.RemoveAll(dir)
		return "", err
	}
	return dir, nil
}
