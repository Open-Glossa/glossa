package plugin

import (
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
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

// budget keeps count of what is copied from a folder.
type budget struct{ files, bytes int64 }

func (b *budget) file(size int64) error {
	b.files++
	b.bytes += size
	if b.files > MaxFiles || b.bytes > MaxTotalBytes || size > MaxFileBytes {
		return errTooBig
	}
	return nil
}

// maxZipBytes is the most of a zip file that is read: what it may hold, and room for the zip's own records.
const maxZipBytes = 2 * MaxTotalBytes

// UnzipSafely unpacks a plugin zip into dest. The Rust core (core/src/unzip.rs) reads the zip and refuses paths
// outside dest, links, repeated names, and archives with too many files or too much data.
func UnzipSafely(zipPath, dest string) error {
	unreadable := errors.New("that is not a zip file OpenGlossa can read")
	f, err := os.Open(zipPath)
	if err != nil {
		return unreadable
	}
	defer f.Close()
	data, err := io.ReadAll(io.LimitReader(f, maxZipBytes+1))
	if err != nil {
		return unreadable
	}
	if len(data) > maxZipBytes {
		return errTooBig
	}
	var head struct {
		Error string `json:"error"`
		Files []struct {
			Name string `json:"name"`
			Dir  bool   `json:"dir"`
			Size int    `json:"size"`
		} `json:"files"`
	}
	reply := corePluginUnzip(data)
	if len(reply) < 4 {
		return unreadable
	}
	n := int(binary.LittleEndian.Uint32(reply))
	if n > len(reply)-4 || json.Unmarshal(reply[4:4+n], &head) != nil {
		return unreadable
	}
	if head.Error != "" {
		return errors.New(head.Error)
	}
	rest := reply[4+n:]
	for _, entry := range head.Files {
		target := filepath.Join(dest, filepath.FromSlash(entry.Name))
		if entry.Dir {
			if err := os.MkdirAll(target, 0o755); err != nil {
				return err
			}
			continue
		}
		if entry.Size > len(rest) {
			return unreadable
		}
		if err := os.MkdirAll(filepath.Dir(target), 0o755); err != nil {
			return err
		}
		if err := writeNew(target, rest[:entry.Size]); err != nil {
			return err
		}
		rest = rest[entry.Size:]
	}
	return nil
}

// writeNew makes a file that was not there.
func writeNew(target string, data []byte) error {
	out, err := os.OpenFile(target, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o644)
	if err != nil {
		return err
	}
	_, err = out.Write(data)
	if cerr := out.Close(); err == nil {
		err = cerr
	}
	return err
}

// CopyFolder copies a plugin folder into dest, with the same limits as a zip, and refuses links.
func CopyFolder(src, dest string) error {
	var b budget
	root, err := os.Stat(src)
	if err != nil || !root.IsDir() {
		return errors.New("that is not a folder")
	}
	return filepath.WalkDir(src, func(p string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		rel, _ := filepath.Rel(src, p)
		if rel == "." {
			return nil
		}
		st, err := d.Info()
		if err != nil {
			return err
		}
		if st.Mode()&(fs.ModeSymlink|fs.ModeIrregular) != 0 {
			return fmt.Errorf("the folder holds a link (%s), which is not allowed", filepath.ToSlash(rel))
		}
		target := filepath.Join(dest, rel)
		if d.IsDir() {
			if strings.HasPrefix(d.Name(), ".") {
				return fs.SkipDir
			}
			return os.MkdirAll(target, 0o755)
		}
		if !st.Mode().IsRegular() {
			return fmt.Errorf("%s is not an ordinary file", filepath.ToSlash(rel))
		}
		if err := b.file(st.Size()); err != nil {
			return err
		}
		return copyFile(p, target)
	})
}

func copyFile(src, dst string) error {
	in, err := os.Open(src)
	if err != nil {
		return err
	}
	defer in.Close()
	out, err := os.OpenFile(dst, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o644)
	if err != nil {
		return err
	}
	_, err = io.Copy(out, io.LimitReader(in, MaxFileBytes+1))
	if cerr := out.Close(); err == nil {
		err = cerr
	}
	return err
}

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
	st, err := os.Stat(src)
	switch {
	case err != nil:
		err = errors.New("that file or folder cannot be found")
	case st.IsDir():
		err = CopyFolder(src, dir)
	case strings.HasSuffix(strings.ToLower(src), ".zip"):
		err = UnzipSafely(src, dir)
	default:
		err = errors.New("choose a plugin folder or a .zip file")
	}
	if err != nil {
		os.RemoveAll(dir)
		return "", err
	}
	return dir, nil
}
