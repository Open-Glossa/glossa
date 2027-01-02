// Package atlas holds the Bible's people, places and events: the Theographic Bible Metadata
// (CC BY-SA 4.0), downloaded when the person asks for it and kept in dataDir/atlas/atlas.db.
package atlas

import (
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"sync"

	_ "github.com/Perlsowisdom/glossa/internal/sqldriver"

	"github.com/Perlsowisdom/glossa/internal/corecmd"
)

// source is where the data is fetched from: a fixed commit, so the files match their checksums.
const source = "https://raw.githubusercontent.com/robertrouse/theographic-bible-metadata/4886c5adb73e2237463cc35d3e97cb4a8614fabd/CSV/"

// Attribution is the credit the licence asks for. It goes out with every result.
const Attribution = "Theographic Bible Metadata (viz.bible), CC BY-SA 4.0. Dates follow Floyd Nolen Jones's chronology, " +
	"and those in Acts follow Todd Atwood. Place coordinates from OpenBible.info, CC BY 4.0. Descriptions from Easton's Bible Dictionary (public domain)."

const licenceURL = "https://creativecommons.org/licenses/by-sa/4.0/"

// file is one file of the data, kept only when its size and SHA-256 match.
type file struct {
	Name   string
	Size   int64
	SHA256 string
}

var files = []file{
	{"People.csv", 1504163, "8ef05a757f26c990a27dd75db843d0048561b832e7090166ea6906c98b84c1d4"},
	{"Places.csv", 984141, "3fd1c84f8a68540206865f162e18b5099bbf6e11173c6ac5f6899ce0c193b294"},
	{"Events.csv", 269975, "12d8f07ae6d15b562298c52910d78f3b675bdea30228ca6ffb6685641b7709f9"},
}

// Service reads and installs the data.
type Service struct {
	Dir   string // atlas/ in the data folder
	Base  string
	Files []file
	HTTP  *http.Client
	mu    sync.Mutex // one install or removal at a time
}

func (s *Service) path() string { return filepath.Join(s.Dir, "atlas.db") }

var errNotInstalled = errors.New("the people, places and timeline data is not installed yet")

// open returns the database. Callers close it, so the file can be removed or replaced at any time.
func (s *Service) open() (*sql.DB, error) {
	if _, err := os.Stat(s.path()); err != nil {
		return nil, errNotInstalled
	}
	return sql.Open("sqlite", "file:"+filepath.ToSlash(s.path())+"?mode=ro")
}

// install downloads the files and builds the database, replacing any earlier one only on success.
func (s *Service) install(ctx context.Context) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if err := os.MkdirAll(s.Dir, 0o755); err != nil {
		return err
	}
	tmp, err := os.MkdirTemp(s.Dir, "get-*")
	if err != nil {
		return err
	}
	defer os.RemoveAll(tmp)
	for _, f := range s.Files {
		if err := s.download(ctx, f, filepath.Join(tmp, f.Name)); err != nil {
			return err
		}
	}
	db := filepath.Join(tmp, "atlas.db")
	if err := build(ctx, db, tmp); err != nil {
		return err
	}
	return os.Rename(db, s.path())
}

func (s *Service) download(ctx context.Context, f file, dest string) error {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, s.Base+f.Name, nil)
	if err != nil {
		return err
	}
	req.Header.Set("User-Agent", "Glossa")
	resp, err := s.HTTP.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("download %s: %s", f.Name, resp.Status)
	}
	out, err := os.Create(dest)
	if err != nil {
		return err
	}
	h := sha256.New()
	n, err := io.Copy(io.MultiWriter(out, h), io.LimitReader(resp.Body, f.Size+1))
	if cerr := out.Close(); err == nil {
		err = cerr
	}
	if err != nil {
		return err
	}
	if n != f.Size || hex.EncodeToString(h.Sum(nil)) != f.SHA256 {
		return fmt.Errorf("download %s: not the expected file; nothing was kept", f.Name)
	}
	return nil
}

// build makes the database from the downloaded tables in dir; the core reads them (core/src/atlas.rs).
func build(ctx context.Context, path, dir string) error {
	db, err := sql.Open("sqlite", path)
	if err != nil {
		return err
	}
	defer db.Close()
	c, err := db.Conn(ctx)
	if err != nil {
		return err
	}
	defer c.Close()
	if _, err := c.ExecContext(ctx, "BEGIN"); err != nil {
		return err
	}
	if err := corecmd.On(c, "core.atlas.build", map[string]string{"dir": filepath.ToSlash(dir)}, new(any)); err != nil {
		c.ExecContext(context.WithoutCancel(ctx), "ROLLBACK")
		return err
	}
	_, err = c.ExecContext(ctx, "COMMIT")
	return err
}
