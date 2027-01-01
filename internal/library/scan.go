package library

import (
	"context"
	"database/sql"
	"errors"
	"runtime"
	"sync"

	"github.com/Perlsowisdom/glossa/internal/cloudfolder"
	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// scanMu lets one scan run at a time, so the timed rescan and a scan the user asked for never
// both add the same new file.
var scanMu sync.Mutex

type ScanParams struct {
	FolderID string `json:"folder_id" required:"true" desc:"Scan only this library folder; every folder when omitted"`
	Verify   bool   `json:"verify,omitempty" desc:"Re-hash every file, even those whose size and time are unchanged"`
}

type FileError struct {
	RelPath string `json:"rel_path"`
	Error   string `json:"error"`
}

type ScanResult struct {
	FolderID  string      `json:"folder_id"`
	Path      string      `json:"path"`
	Added     int         `json:"added"`
	Changed   int         `json:"changed"`
	Unchanged int         `json:"unchanged"`
	Moved     int         `json:"moved" desc:"Files renamed or moved within the folder"`
	Restored  int         `json:"restored" desc:"Files that had vanished and are back"`
	Removed   int         `json:"removed"`
	Errors    []FileError `json:"errors"`
	Typed     int         `json:"typed" desc:"New books given a type automatically"`
	Licensed  int         `json:"licensed" desc:"Books given a licence: the one their own details name, or Personal copy"`
}

// fileRow is a files row, as far as scanning needs it.
type fileRow struct {
	ID      string `json:"id"`
	ItemID  string `json:"item_id"`
	SHA     string `json:"sha"`
	Deleted bool   `json:"deleted"`
	rel     string
	size    int64
}

type diskFile struct {
	rel, abs, format string
	size, mtime      int64
}

// job is a file that must be read: new, or possibly changed.
type job struct {
	disk  diskFile
	known *fileRow
	sha   string
	meta  Meta
	err   error
}

type scanner struct {
	ctx    context.Context
	s      *store.Store
	folder folderRow
	res    ScanResult
	gone   map[string][]*fileRow
	newIDs []string // items this scan made
}

func scan(ctx context.Context, env *command.Env, p ScanParams) (ScanResult, error) {
	scanMu.Lock()
	defer scanMu.Unlock()
	f, err := liveFolder(ctx, env.Store, p.FolderID)
	if err != nil {
		return ScanResult{}, err
	}
	l, err := newLocator(ctx, env.Store, true)
	if err != nil {
		return ScanResult{}, err
	}
	dir := l.find(f)
	if dir == "" {
		return ScanResult{}, command.Errorf("unavailable", "library folder %q is offline (last seen at %s); "+
			"connect its drive, or use library.relocate_folder if it has moved", f.label, f.path)
	}
	start := now()
	since, err := lastScan(ctx, env.Store, f.id)
	if err != nil {
		return ScanResult{}, err
	}
	sc := &scanner{ctx: ctx, s: env.Store, folder: f,
		res: ScanResult{FolderID: f.id, Path: dir, Errors: []FileError{}}}
	if err := sc.run(dir, since, p.Verify); err != nil {
		return sc.res, err
	}
	err = env.Store.WriteCommandAs(ctx, "library.scan", "library.scanned", map[string]any{
		"folder_id": f.id, "setting": scanKey(f.id), "dir": dir, "start": start}, nil)
	if err != nil {
		return sc.res, err
	}
	if sc.res.Licensed, err = fillDefaults(ctx, env.Store, "library.scan", f.id); err != nil {
		return sc.res, err
	}
	pruneCovers(ctx, env.Store)
	applied, err := autoNew(ctx, env.Store, "library.scan", sc.newIDs)
	sc.res.Typed = applied.Typed
	return sc.res, err
}

func scanKey(folderID string) string { return "library.scanned_at." + folderID }

// lastScan is when the folder's last completed scan started; files modified after it are re-read.
func lastScan(ctx context.Context, s *store.Store, folderID string) (int64, error) {
	var t int64
	err := s.QueryRow(ctx, `SELECT CAST(value_json AS INTEGER) FROM settings WHERE key = ?`, scanKey(folderID)).Scan(&t)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, nil
	}
	return t, err
}

func (sc *scanner) run(dir string, since int64, verify bool) error {
	known, err := sc.knownFiles()
	if err != nil {
		return err
	}
	ignored, err := ignoredIn(sc.ctx, sc.s, sc.folder.id)
	if err != nil {
		return err
	}
	disk, err := sc.walk(dir)
	if err != nil {
		return err
	}
	var jobs []*job
	seen := map[string]bool{}
	for _, d := range disk {
		seen[d.rel] = true
		if ignored[d.rel] { // the person removed this book: not revived, not added again, not counted
			continue
		}
		k := known[d.rel]
		if k != nil && !k.Deleted && !verify && k.size == d.size && d.mtime < since {
			sc.res.Unchanged++
			continue
		}
		jobs = append(jobs, &job{disk: d, known: k})
	}
	sc.gone = map[string][]*fileRow{}
	for rel, k := range known {
		if !seen[rel] && !k.Deleted {
			sc.gone[k.SHA] = append(sc.gone[k.SHA], k)
		}
	}
	for _, batch := range chunks(jobs, batchSize) {
		if err := sc.ctx.Err(); err != nil {
			return err
		}
		if err := sc.apply(batch); err != nil {
			return err
		}
	}
	var vanished []fileRow
	for _, rows := range sc.gone {
		for _, k := range rows {
			vanished = append(vanished, *k)
		}
	}
	for _, batch := range chunks(vanished, batchSize) {
		if _, err := deleteFiles(sc.ctx, sc.s, "library.scan", batch); err != nil {
			return err
		}
		sc.res.Removed += len(batch)
	}
	return nil
}

func (sc *scanner) knownFiles() (map[string]*fileRow, error) {
	rows, err := sc.s.Query(sc.ctx, `SELECT id, item_id, rel_path, COALESCE(sha256, ''), COALESCE(size_bytes, -1),
		deleted_at IS NOT NULL FROM files WHERE folder_id = ?`, sc.folder.id)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := map[string]*fileRow{}
	for rows.Next() {
		f := &fileRow{}
		if err := rows.Scan(&f.ID, &f.ItemID, &f.rel, &f.SHA, &f.size, &f.Deleted); err != nil {
			return nil, err
		}
		out[f.rel] = f
	}
	return out, rows.Err()
}

// walk lists the book files under dir, skipping hidden files and folders.
func (sc *scanner) walk(dir string) ([]diskFile, error) {
	got, err := store.Pure[struct {
		Files []struct {
			Rel    string `json:"rel"`
			Abs    string `json:"abs"`
			Format string `json:"format"`
			Size   int64  `json:"size"`
			Mtime  int64  `json:"mtime"`
		} `json:"files"`
		Errors []FileError `json:"errors"`
	}]("disk.walk", map[string]any{"path": dir})
	if err != nil {
		return nil, err
	}
	sc.res.Errors = append(sc.res.Errors, got.Errors...)
	out := make([]diskFile, len(got.Files))
	for i, f := range got.Files {
		out[i] = diskFile{rel: f.Rel, abs: f.Abs, format: f.Format, size: f.Size, mtime: f.Mtime}
	}
	return out, nil
}

// read has the core hash the batch's files and read the details of new ones, several at a time. A PDF's details
// are read here (ADR 0040).
func read(batch []*job) {
	type want struct {
		Path    string `json:"path"`
		Format  string `json:"format"`
		Details bool   `json:"details"`
	}
	var wanted []want
	var asked []*job
	for _, j := range batch {
		if j.err = placeholderCheck(j.disk.abs); j.err != nil { // only in the cloud: say so rather than start a download
			continue
		}
		wanted = append(wanted, want{j.disk.abs, j.disk.format, j.known == nil && j.disk.format != "pdf"})
		asked = append(asked, j)
	}
	got, err := store.Pure[[]struct {
		SHA   string `json:"sha"`
		Meta  Meta   `json:"meta"`
		Error string `json:"error"`
	}]("disk.read", map[string]any{"files": wanted})
	if err == nil && len(got) != len(asked) {
		err = errors.New("the files could not be read")
	}
	var wg sync.WaitGroup
	sem := make(chan struct{}, runtime.NumCPU())
	for i, j := range asked {
		switch {
		case err != nil:
			j.err = err
		case got[i].Error != "":
			j.err = errors.New(got[i].Error)
		default:
			j.sha, j.meta = got[i].SHA, got[i].Meta
			if j.known == nil && j.disk.format == "pdf" {
				wg.Add(1)
				sem <- struct{}{}
				go func() {
					defer func() { <-sem; wg.Done() }()
					j.meta, _ = extract(j.disk.abs, j.disk.format) // unreadable details fall back to the file name
				}()
			}
		}
	}
	wg.Wait()
}

// placeholderCheck is cloudfolder.Check; a test swaps it, because a real placeholder needs a cloud app.
var placeholderCheck = cloudfolder.Check

func hashFile(p string) (string, error) {
	if err := placeholderCheck(p); err != nil {
		return "", err
	}
	return store.Pure[string]("disk.hash", map[string]any{"path": p})
}

// apply reads a batch of files and has the core record them.
func (sc *scanner) apply(batch []*job) error {
	read(batch)
	type readFile struct {
		Rel    string   `json:"rel"`
		Format string   `json:"format"`
		Size   int64    `json:"size"`
		SHA    string   `json:"sha"`
		Meta   *Meta    `json:"meta"`
		Known  *fileRow `json:"known"`
	}
	jobs := []readFile{}
	for _, j := range batch {
		if j.err != nil {
			continue
		}
		f := readFile{Rel: j.disk.rel, Format: j.disk.format, Size: j.disk.size, SHA: j.sha, Known: j.known}
		if j.known == nil {
			f.Meta = &j.meta
		}
		jobs = append(jobs, f)
	}
	var done struct {
		Added     int                   `json:"added"`
		Changed   int                   `json:"changed"`
		Unchanged int                   `json:"unchanged"`
		Moved     int                   `json:"moved"`
		Restored  int                   `json:"restored"`
		NewIDs    []string              `json:"new_ids"`
		Gone      map[string][]*fileRow `json:"gone"`
	}
	err := sc.s.WriteCommandAs(sc.ctx, "library.scan", "library.scan_apply",
		map[string]any{"folder_id": sc.folder.id, "jobs": jobs, "gone": sc.gone}, &done)
	if err != nil {
		return err
	}
	for _, j := range batch {
		if j.err != nil {
			sc.res.Errors = append(sc.res.Errors, FileError{RelPath: j.disk.rel, Error: j.err.Error()})
		}
	}
	sc.res.Added += done.Added
	sc.res.Changed += done.Changed
	sc.res.Unchanged += done.Unchanged
	sc.res.Moved += done.Moved
	sc.res.Restored += done.Restored
	sc.newIDs = append(sc.newIDs, done.NewIDs...)
	sc.gone = done.Gone
	return nil
}

func liveFiles(ctx context.Context, s *store.Store, folderID string) ([]fileRow, error) {
	rows, err := s.Query(ctx, `SELECT id, item_id FROM files WHERE folder_id = ? AND deleted_at IS NULL`, folderID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []fileRow
	for rows.Next() {
		var f fileRow
		if err := rows.Scan(&f.ID, &f.ItemID); err != nil {
			return nil, err
		}
		out = append(out, f)
	}
	return out, rows.Err()
}

// deleteFiles soft-deletes files, and their items when no other live file remains. It returns how
// many items it deleted.
func deleteFiles(ctx context.Context, s *store.Store, cmd string, files []fileRow) (int, error) {
	var items int
	err := s.WriteCommandAs(ctx, cmd, "library.delete_files", map[string]any{"files": files}, &items)
	return items, err
}
