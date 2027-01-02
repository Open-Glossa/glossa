package sync

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"strings"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/library"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// Books and modules (ADR 0013, T20b). The synced thing is a shared_files row: a file's identity
// (hash, name, size), never a path. The bytes travel as blobs. Each device keeps its own record of
// what it holds in sync_files.

const (
	// stateBooksMode is this device's choice of when to download books.
	stateBooksMode = "books_mode"
	// BooksAll downloads every book at sync time; BooksWhenOpened only when one is opened.
	BooksAll        = "all"
	BooksWhenOpened = "opened"
)

// Locations are the folders on this device that synced files go to.
type Locations struct {
	// BooksDir is the library folder books from other devices are copied into.
	BooksDir string
	// ModulesDir holds modules/<id>.db.
	ModulesDir string
	// ReleaseModule closes a module that is open, so its file can be replaced or removed. Optional.
	ReleaseModule func(id string)
	// Plugins is the plugin host, which keeps the sync files for a device whose sync goes through a sync plugin (ADR 0017). Nil in
	// tests of the engine and wherever there is no plugin host: the folder is then used directly.
	Plugins Plugins
}

// Plugins is what the sync commands ask of the plugin host. The host does everything to do with plugins; the sync package keeps
// the encryption, the change records, the merge and the bin rules, and sees a plugin only as a Transport.
type Plugins interface {
	// Prepare runs the first start after an update (it installs the built-in plugins and moves this device's sync over). It is
	// safe to call often.
	Prepare(ctx context.Context, env *command.Env)
	// SyncTransport is the transport of the sync plugin with this id, as it is turned on and off.
	SyncTransport(env *command.Env, id string) Transport
	// SyncLocation is the folder the sync plugin was told to use ("" when it has none).
	SyncLocation(ctx context.Context, env *command.Env, id string) (string, error)
	// UseFolderSync makes the built-in folder-sync plugin the one that keeps the sync files on this device, pointed at the folder,
	// turned on. It returns the plugin's id and the folder as the plugin keeps it, and a function that puts everything back as it was
	// (for a setup that fails). The id is "" when this device has no folder-sync plugin (the person removed it): setup then stops
	// and says how to add it back.
	UseFolderSync(ctx context.Context, env *command.Env, folder string) (id, kept string, undo func(), err error)
}

var moduleIDRE = regexp.MustCompile(`^[a-z0-9][a-z0-9_-]{0,63}$`)

// BlobProgress is how far a transfer has got, for the interface to show.
type BlobProgress struct {
	Active     bool   `json:"active"`
	Direction  string `json:"direction,omitempty" enum:"upload,download" desc:"upload: this device's books and modules going to the folder; download: other devices' coming here"`
	Name       string `json:"name,omitempty" desc:"The file being transferred"`
	BytesDone  int64  `json:"bytes_done"`
	BytesTotal int64  `json:"bytes_total"`
	FilesDone  int    `json:"files_done"`
	FilesTotal int    `json:"files_total"`
}

// BlobFailure is a file that could not be transferred.
type BlobFailure struct {
	Name  string `json:"name"`
	Error string `json:"error" desc:"In plain words"`
}

// BlobResult is what the book and module part of a sync did.
type BlobResult struct {
	Uploaded         int           `json:"uploaded" desc:"Files this device added to the folder"`
	Downloaded       int           `json:"downloaded" desc:"Files copied from the folder to this device"`
	Linked           int           `json:"linked" desc:"Files that were already on this device, so nothing was downloaded"`
	Removed          int           `json:"removed" desc:"Files taken off this device because they were deleted on another"`
	Collected        int           `json:"collected" desc:"Files removed from the folder because no device uses them any more"`
	OnDemand         int           `json:"on_demand" desc:"Books left in the folder until they are opened"`
	Waiting          int           `json:"waiting" desc:"Files other devices have listed that have not reached the folder yet"`
	Skipped          int           `json:"skipped" desc:"Files not sent because their licence does not allow a stored copy"`
	PicturesSent     int           `json:"pictures_sent" desc:"Pictures in notes and sermons this device added to the folder"`
	PicturesReceived int           `json:"pictures_received" desc:"Pictures copied from the folder to this device"`
	PicturesWaiting  int           `json:"pictures_waiting" desc:"Pictures a note names that have not reached the folder yet; the note shows a placeholder meanwhile"`
	Failed           []BlobFailure `json:"failed,omitempty"`
}

// FileStats says how many books and modules are shared and how many are on this device.
type FileStats struct {
	Mode       string `json:"mode" enum:"all,opened" desc:"all: download every book at sync time; opened: only when a book is opened"`
	Files      int    `json:"files" desc:"Books and modules in the shared list"`
	Bytes      int64  `json:"bytes"`
	OnDevice   int    `json:"on_device"`
	RemoteOnly int    `json:"remote_only" desc:"Shared files not on this device yet"`
	RemoteSize int64  `json:"remote_bytes"`
}

// Progress is the state of the transfer under way, or the last one.
func (e *Engine) Progress() BlobProgress {
	e.pmu.Lock()
	defer e.pmu.Unlock()
	return e.prog
}

func (e *Engine) report(fn func(p *BlobProgress)) {
	e.pmu.Lock()
	fn(&e.prog)
	p := e.prog
	cb := e.OnProgress
	e.pmu.Unlock()
	if cb != nil {
		cb(p)
	}
}

func (e *Engine) beginRun(dir string, files int, bytes int64) {
	e.report(func(p *BlobProgress) {
		*p = BlobProgress{Active: true, Direction: dir, FilesTotal: files, BytesTotal: bytes}
	})
}

func (e *Engine) endRun() {
	e.report(func(p *BlobProgress) { p.Active, p.Name = false, "" })
}

func (e *Engine) advance(n int64) { e.report(func(p *BlobProgress) { p.BytesDone += n }) }

func (e *Engine) startFile(name string) { e.report(func(p *BlobProgress) { p.Name = name }) }

func (e *Engine) finishFile() { e.report(func(p *BlobProgress) { p.FilesDone++ }) }

func (e *Engine) blobChunk() int {
	if e.BlobChunk > 0 && e.BlobChunk <= maxBlobChunk {
		return e.BlobChunk
	}
	return defaultBlobChunk
}

// BooksMode is this device's setting for when to download books.
func (e *Engine) BooksMode(ctx context.Context) string {
	v, ok, _ := e.st.SyncState(ctx, stateBooksMode)
	if ok && v == BooksWhenOpened {
		return BooksWhenOpened
	}
	return BooksAll
}

// SetBooksMode chooses when this device downloads books: BooksAll or BooksWhenOpened.
func (e *Engine) SetBooksMode(ctx context.Context, mode string) error {
	if mode != BooksAll && mode != BooksWhenOpened {
		return fmt.Errorf("books can be kept %q or %q", BooksAll, BooksWhenOpened)
	}
	return e.st.SetSyncState(ctx, stateBooksMode, mode)
}

// shared is a shared file in use, as core/src/commands/syncbooks.rs gives it.
type shared struct {
	ID       string `json:"id"`
	Kind     string `json:"kind"`
	ItemID   string `json:"item_id"`
	ModuleID string `json:"module_id"`
	Name     string `json:"name"`
	Format   string `json:"format"`
	SHA      string `json:"sha"`
	Size     int64  `json:"size"`
	Present  bool   `json:"present"` // on this device
	Freed    bool   `json:"freed"`   // taken off this device by the person
}

type sharedState struct {
	Files    []shared `json:"files"`
	Mode     string   `json:"mode"`
	HasFiles bool     `json:"has_files"` // the book asked about has files here
}

// installed is the modules on this device, or nil where it keeps none.
func installed(dir string) []string {
	if dir == "" {
		return nil
	}
	return append([]string{}, moduleIDs(dir)...)
}

// state lists the shared files in use, or only those of one book.
func (e *Engine) state(ctx context.Context, itemID string) (sharedState, error) {
	return store.Read[sharedState](ctx, e.st, "syncbooks.state",
		map[string]any{"item_id": itemID, "modules": installed(e.Local.ModulesDir)})
}

// bookFile is the first of these places, each a folder and a path in it, that holds a file.
func bookFile(places [][2]string) string {
	for _, at := range places {
		p := filepath.Join(at[0], filepath.FromSlash(at[1]))
		if st, err := os.Stat(p); err == nil && st.Mode().IsRegular() {
			return p
		}
	}
	return ""
}

func idFor(parts ...string) string {
	h := sha256.Sum256([]byte(strings.Join(parts, "\x00")))
	return hex.EncodeToString(h[:16])
}

func moduleFileID(module string) string { return "m" + idFor(module) }

func (e *Engine) modulePath(id string) string { return filepath.Join(e.Local.ModulesDir, id+".db") }

func moduleIDs(dir string) []string {
	es, err := os.ReadDir(dir)
	if err != nil {
		return nil
	}
	var out []string
	for _, en := range es {
		if id, ok := strings.CutSuffix(en.Name(), ".db"); ok && !en.IsDir() && moduleIDRE.MatchString(id) {
			out = append(out, id)
		}
	}
	return out
}

// indexLocal lists this device's own books and modules in shared_files, so other devices learn of them.
func (e *Engine) indexLocal(ctx context.Context, res *BlobResult) error {
	type module struct {
		Module string `json:"module"`
		Size   int64  `json:"size"`
		MTime  int64  `json:"mtime"`
		SHA    string `json:"sha"`
	}
	var modules []module
	if dir := e.Local.ModulesDir; dir != "" {
		modules = []module{}
		for _, mid := range moduleIDs(dir) {
			st, err := os.Stat(e.modulePath(mid))
			if err != nil {
				continue
			}
			rec, has, err := e.st.SyncFile(ctx, moduleFileID(mid))
			if err != nil {
				return err
			}
			// A file is only read through again when its size or time has changed.
			sha, size, mtime := rec.SHA256, st.Size(), st.ModTime().UnixMilli()
			if !has || rec.Size != size || rec.MTime != mtime {
				if sha, size, err = hashFile(e.modulePath(mid)); err != nil {
					continue
				}
			}
			modules = append(modules, module{mid, size, mtime, sha})
		}
	}
	var out struct {
		Skipped int `json:"skipped"`
	}
	err := e.st.WriteCommandAs(ctx, "sync.index", "syncbooks.index", map[string]any{"modules": modules}, &out)
	res.Skipped += out.Skipped
	return err
}

// uploadAll puts every file this device holds that the folder does not have yet into the folder.
func (e *Engine) uploadAll(ctx context.Context, res *BlobResult) error {
	have, err := e.blobsInFolder(ctx)
	if err != nil {
		return err
	}
	candidates, err := store.Read[[]struct {
		Name   string      `json:"name"`
		SHA    string      `json:"sha"`
		Size   int64       `json:"size"`
		Module string      `json:"module"`
		Paths  [][2]string `json:"paths"`
	}](ctx, e.st, "syncbooks.upload", map[string]any{"have": keys(have), "modules": installed(e.Local.ModulesDir)})
	if err != nil {
		return err
	}
	type up struct{ name, sha, path string }
	var todo []up
	var total int64
	for _, c := range candidates {
		path := bookFile(c.Paths)
		if c.Module != "" {
			path = e.modulePath(c.Module)
		}
		if path == "" {
			continue
		}
		todo = append(todo, up{c.Name, c.SHA, path})
		total += c.Size
	}
	if len(todo) == 0 {
		return nil
	}
	e.beginRun("upload", len(todo), total)
	defer e.endRun()
	for _, u := range todo {
		if err := ctx.Err(); err != nil {
			return err
		}
		e.startFile(u.name)
		wrote, err := e.putBlob(ctx, u.sha, u.path, e.advance)
		switch {
		case errors.Is(err, errChanged) || errors.Is(err, os.ErrNotExist):
			// Edited or moved since it was listed: the next sync lists it again.
		case err != nil:
			if errors.Is(err, ErrFolderMissing) || errors.Is(err, context.Canceled) {
				return err
			}
			res.Failed = append(res.Failed, BlobFailure{Name: u.name, Error: plain(err)})
		case wrote:
			res.Uploaded++
		}
		e.finishFile()
	}
	return nil
}

func plain(err error) string {
	switch {
	case errors.Is(err, ErrCorrupt):
		return "its copy in the sync folder is damaged, incomplete or has been changed, so it was not used"
	case errors.Is(err, ErrMissingFile):
		return "it has not finished arriving in the sync folder yet"
	case errors.Is(err, ErrDiskFull):
		return "the disk is full"
	}
	return err.Error()
}

// downloadAll brings books (all, or none in on-demand mode) and modules from the folder.
func (e *Engine) downloadAll(ctx context.Context, res *BlobResult) error {
	all, err := e.state(ctx, "")
	if err != nil {
		return err
	}
	var todo []shared
	var total int64
	for _, s := range all.Files {
		if s.Present {
			continue
		}
		if s.Kind == "book" && (all.Mode == BooksWhenOpened || s.Freed) {
			res.OnDemand++
			continue
		}
		todo = append(todo, s)
		total += s.Size
	}
	if len(todo) == 0 {
		return nil
	}
	e.beginRun("download", len(todo), total)
	defer e.endRun()
	for _, s := range todo {
		if err := ctx.Err(); err != nil {
			return err
		}
		e.startFile(s.Name)
		linked, err := e.fetchFile(ctx, s)
		switch {
		case errors.Is(err, ErrMissingFile):
			res.Waiting++
		case err != nil:
			if errors.Is(err, ErrFolderMissing) || errors.Is(err, context.Canceled) {
				return err
			}
			res.Failed = append(res.Failed, BlobFailure{Name: s.Name, Error: plain(err)})
		case linked:
			res.Linked++
		default:
			res.Downloaded++
		}
		e.finishFile()
	}
	return nil
}

// fetchFile puts one shared file on this device. A book whose hash is already here is copied, not
// downloaded. Nothing is put in place until the whole file has been checked; a failure leaves
// nothing behind.
func (e *Engine) fetchFile(ctx context.Context, s shared) (linked bool, err error) {
	if s.Kind == "module" {
		return false, e.fetchModule(ctx, s)
	}
	dir := e.Local.BooksDir
	if dir == "" {
		return false, errors.New("there is no folder to keep books in")
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return false, wrapDisk(err)
	}
	var tmp string
	places, err := store.Read[[][2]string](ctx, e.st, "syncbooks.paths", map[string]any{"sha": s.SHA})
	if have := bookFile(places); err == nil && have != "" {
		if tmp, err = copyChecked(have, dir, s.SHA, e.advance); err == nil {
			linked = true
		} else {
			tmp = ""
		}
	}
	if tmp == "" {
		if tmp, err = e.getBlob(ctx, s.SHA, dir, e.advance); err != nil {
			return false, err
		}
	}
	name := uniqueName(dir, s.Name)
	final := filepath.Join(dir, name)
	if err := os.Rename(tmp, final); err != nil {
		os.Remove(tmp)
		return false, wrapDisk(err)
	}
	fid, err := library.AttachFile(ctx, e.st, s.ItemID, dir, name, s.Format, s.SHA, s.Size)
	if err != nil {
		os.Remove(final)
		return false, err
	}
	return linked, e.got(ctx, s, 0, fid)
}

// got records that sync has put a shared file on this device.
func (e *Engine) got(ctx context.Context, s shared, mtime int64, fileID string) error {
	return e.st.WriteCommand(ctx, "syncbooks.got", map[string]any{"file_id": s.ID, "sha": s.SHA, "size": s.Size,
		"mtime": mtime, "origin": "synced", "local_file_id": fileID}, nil)
}

func (e *Engine) fetchModule(ctx context.Context, s shared) error {
	if !moduleIDRE.MatchString(s.ModuleID) {
		return fmt.Errorf("%w: a module has a bad name", ErrCorrupt)
	}
	tmp, err := e.getBlob(ctx, s.SHA, e.Local.ModulesDir, e.advance)
	if err != nil {
		return err
	}
	if e.Local.ReleaseModule != nil {
		e.Local.ReleaseModule(s.ModuleID)
	}
	final := e.modulePath(s.ModuleID)
	if err := os.Rename(tmp, final); err != nil {
		os.Remove(tmp)
		return fmt.Errorf("the module %s could not be replaced (is it in use?): %w", s.ModuleID, wrapDisk(err))
	}
	var mtime int64
	if st, err := os.Stat(final); err == nil {
		mtime = st.ModTime().UnixMilli()
	}
	return e.got(ctx, s, mtime, "")
}

// copyChecked copies a local file into dir as a temporary file, checking that it is the file the
// hash names.
func copyChecked(src, dir, sha string, advance func(int64)) (string, error) {
	in, err := os.Open(src)
	if err != nil {
		return "", err
	}
	defer in.Close()
	out, err := os.CreateTemp(dir, ".glossa-download-*")
	if err != nil {
		return "", wrapDisk(err)
	}
	h := sha256.New()
	buf := make([]byte, 1<<20)
	for {
		n, rerr := in.Read(buf)
		if n > 0 {
			h.Write(buf[:n])
			if _, err := out.Write(buf[:n]); err != nil {
				out.Close()
				os.Remove(out.Name())
				return "", wrapDisk(err)
			}
			advance(int64(n))
		}
		if rerr == io.EOF {
			break
		}
		if rerr != nil {
			out.Close()
			os.Remove(out.Name())
			return "", rerr
		}
	}
	if err := out.Close(); err != nil {
		os.Remove(out.Name())
		return "", wrapDisk(err)
	}
	if hex.EncodeToString(h.Sum(nil)) != sha {
		os.Remove(out.Name())
		return "", errChanged
	}
	return out.Name(), nil
}

// removeDeleted takes files off this device that were deleted on another: modules, and books sync
// itself put here. A file the person added themselves is never deleted by sync.
func (e *Engine) removeDeleted(ctx context.Context, res *BlobResult) error {
	dead, err := store.Read[[]struct {
		FileID      string     `json:"file_id"`
		Kind        string     `json:"kind"`
		Module      string     `json:"module"`
		LocalFileID string     `json:"local_file_id"`
		Path        *[2]string `json:"path"`
	}](ctx, e.st, "syncbooks.dead", nil)
	if err != nil {
		return err
	}
	for _, d := range dead {
		var gone string // the book's file row, if it went
		if d.Kind == "module" {
			if moduleIDRE.MatchString(d.Module) && e.Local.ModulesDir != "" {
				if e.Local.ReleaseModule != nil {
					e.Local.ReleaseModule(d.Module)
				}
				if err := os.Remove(e.modulePath(d.Module)); err != nil && !errors.Is(err, os.ErrNotExist) {
					continue // in use: try again next time
				}
				res.Removed++
			}
		} else if d.Path != nil {
			if err := os.Remove(filepath.Join(d.Path[0], filepath.FromSlash(d.Path[1]))); err != nil && !errors.Is(err, os.ErrNotExist) {
				continue
			}
			gone = d.LocalFileID
			res.Removed++
		}
		if err := e.removed(ctx, "sync.book.remove", d.FileID, gone); err != nil {
			return err
		}
	}
	return nil
}

// removed records that a file of sync's has left this device.
func (e *Engine) removed(ctx context.Context, command, fileID, localFileID string) error {
	return e.st.WriteCommandAs(ctx, command, "syncbooks.removed",
		map[string]any{"file_id": fileID, "local_file_id": localFileID}, nil)
}

// collectBlobs removes blobs no device uses any more, after the grace period, which keeps the bin able to restore a book.
func (e *Engine) collectBlobs(ctx context.Context, res *BlobResult) error {
	have, err := e.blobsInFolder(ctx)
	if err != nil {
		return err
	}
	shas, err := store.Read[[]string](ctx, e.st, "syncbooks.collect",
		map[string]any{"have": keys(have), "grace": e.BlobGrace.Milliseconds(), "now": e.Now().UnixMilli()})
	if err != nil {
		return err
	}
	for _, sha := range shas {
		if err := e.removeBlob(ctx, sha); err != nil {
			return err
		}
		res.Collected++
	}
	return nil
}

func keys[V any](m map[string]V) []string {
	out := make([]string, 0, len(m))
	for k := range m {
		out = append(out, k)
	}
	return out
}

// Stats counts the shared books and modules, and how many are on this device.
func (e *Engine) Stats(ctx context.Context) (FileStats, error) {
	st := FileStats{Mode: e.BooksMode(ctx)}
	all, err := e.state(ctx, "")
	if err != nil {
		return st, err
	}
	for _, s := range all.Files {
		st.Files++
		st.Bytes += s.Size
		if s.Present {
			st.OnDevice++
		} else {
			st.RemoteOnly++
			st.RemoteSize += s.Size
		}
	}
	return st, nil
}

// Fetched says what opening a book had to do.
type Fetched struct {
	Downloaded int  `json:"downloaded" desc:"Files copied from the sync folder"`
	Linked     int  `json:"linked" desc:"Files already on this device under another book, copied without downloading"`
	OnDevice   bool `json:"on_device" desc:"The book was already here"`
}

// ErrNotShared is returned for a book that no device has put in the sync folder.
var ErrNotShared = errors.New("this book is not in the sync folder")

// EnsureBook makes sure the files of a library book are on this device, downloading them if the
// book came from another device and has not been opened here yet. Call it when a book is opened.
func (e *Engine) EnsureBook(ctx context.Context, itemID string) (Fetched, error) {
	e.fmu.Lock()
	defer e.fmu.Unlock()
	var f Fetched
	all, err := e.state(ctx, itemID)
	if err != nil {
		return f, err
	}
	var todo []shared
	var total int64
	for _, s := range all.Files {
		if !s.Present {
			todo = append(todo, s)
			total += s.Size
		}
	}
	if len(all.Files) == 0 && !all.HasFiles {
		return f, ErrNotShared
	}
	if len(todo) == 0 {
		f.OnDevice = true
		return f, nil
	}
	e.beginRun("download", len(todo), total)
	defer e.endRun()
	var firstErr error
	for _, s := range todo {
		e.startFile(s.Name)
		linked, err := e.fetchFile(ctx, s)
		e.finishFile()
		switch {
		case err != nil:
			if firstErr == nil {
				firstErr = err
			}
		case linked:
			f.Linked++
		default:
			f.Downloaded++
		}
	}
	if f.Downloaded+f.Linked > 0 {
		return f, nil // some of its files are here; the rest will come with the next sync
	}
	return f, firstErr
}

// FetchAll downloads every book and module now, whatever the mode.
func (e *Engine) FetchAll(ctx context.Context) (BlobResult, error) {
	e.fmu.Lock()
	defer e.fmu.Unlock()
	var res BlobResult
	all, err := e.state(ctx, "")
	if err != nil {
		return res, err
	}
	var todo []shared
	var total int64
	for _, s := range all.Files {
		if !s.Present {
			todo = append(todo, s)
			total += s.Size
		}
	}
	e.beginRun("download", len(todo), total)
	defer e.endRun()
	for _, s := range todo {
		if err := ctx.Err(); err != nil {
			return res, err
		}
		e.startFile(s.Name)
		linked, err := e.fetchFile(ctx, s)
		e.finishFile()
		switch {
		case errors.Is(err, ErrMissingFile):
			res.Waiting++
		case err != nil:
			res.Failed = append(res.Failed, BlobFailure{Name: s.Name, Error: plain(err)})
		case linked:
			res.Linked++
		default:
			res.Downloaded++
		}
	}
	return res, nil
}

// receiveFiles is the download half of a sync: it takes off this device what was deleted elsewhere,
// then downloads what is new (modules always, books according to the setting).
func (e *Engine) receiveFiles(ctx context.Context, res *BlobResult) error {
	e.fmu.Lock()
	defer e.fmu.Unlock()
	if err := e.removeDeleted(ctx, res); err != nil {
		return err
	}
	return e.downloadAll(ctx, res)
}
