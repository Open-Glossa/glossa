package sync

// Where books and Bibles are kept: the folders on this device, the sync place, and the other devices.
// Each device publishes the shared files it holds in a setting of its own, "storage.holds.<device>",
// which only that device writes and which travels like any other setting. Another device's list is
// only as new as its last sync, so it is shown to the person but never relied on to delete anything.

import (
	"context"
	"errors"
	"os"
	"path/filepath"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/library"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// stateFreed lists the shared files the person took off this device, so a sync does not bring them back
// (core/src/commands/syncbooks.rs).
const stateFreed = "freed"

const (
	placeFolder = "folder"
	placeSync   = "sync"
	placeDevice = "device"
	placeBibles = "bibles"
	syncPlaceID = "sync"
)

// StoragePlace is somewhere books are kept.
type StoragePlace struct {
	ID     string `json:"id"`
	Kind   string `json:"kind" enum:"folder,bibles,sync,device" desc:"folder: a library folder here; bibles: this device's Bibles; sync: the synced copy; device: another device"`
	Name   string `json:"name"`
	Path   string `json:"path,omitempty"`
	Online bool   `json:"online" desc:"Reachable now. For another device this is always false: OpenGlossa cannot tell"`
	Note   string `json:"note,omitempty" desc:"Why it is not reachable"`
	Count  int    `json:"count" desc:"Books and Bibles known to be there"`
	Bytes  int64  `json:"bytes"`
	At     int64  `json:"at,omitempty" desc:"Another device: when its list was last changed, UTC milliseconds"`
}

// StorageBook is a book or Bible and the places that have it.
type StorageBook struct {
	ID      string   `json:"id" desc:"The library item, or for a Bible the module"`
	Kind    string   `json:"kind" enum:"book,bible"`
	Title   string   `json:"title"`
	Bytes   int64    `json:"bytes"`
	Places  []string `json:"places" desc:"Ids of the places that have it"`
	Here    bool     `json:"here" desc:"A file of it is on this device or a drive connected to it"`
	CanKeep bool     `json:"can_keep" desc:"Not here, and can be downloaded with sync.fetch"`
	CanFree bool     `json:"can_free" desc:"storage.free can remove the copy here"`
}

// Storage is what storage.overview returns.
type Storage struct {
	Places []StoragePlace `json:"places"`
	Books  []StorageBook  `json:"books"`
}

// Freed says what storage.free removed.
type Freed struct {
	Files int   `json:"files"`
	Bytes int64 `json:"bytes"`
}

// publishHoldings records which shared files this device has, and reports whether that changed.
func (e *Engine) publishHoldings(ctx context.Context) (bool, error) {
	var changed bool
	err := e.st.WriteCommandAs(ctx, "sync.holds", "syncbooks.hold",
		map[string]any{"modules": installed(e.Local.ModulesDir), "now": e.Now().UnixMilli()}, &changed)
	return changed, err
}

// dropHoldings removes a forgotten device's list.
func (e *Engine) dropHoldings(ctx context.Context, device string) error {
	return e.st.WriteCommandAs(ctx, "sync.holds", "syncbooks.drop_holds", map[string]any{"device": device}, nil)
}

func (e *Engine) setFreed(ctx context.Context, id string, on bool) error {
	return e.st.WriteCommand(ctx, "syncbooks.set_freed", map[string]any{"file_id": id, "on": on}, nil)
}

// verifyBlob reads the whole of a stored file back and checks it, writing nothing.
func (e *Engine) verifyBlob(ctx context.Context, sha string) error {
	_, err := e.run(ctx, taskSpec{Work: "verify", SHA: sha}, nil, nil)
	return err
}

// syncedCopy is a file of a book that sync put on this device.
type syncedCopy struct {
	ID     string    `json:"id"`
	SHA    string    `json:"sha"`
	Name   string    `json:"name"`
	Size   int64     `json:"size"`
	FileID string    `json:"file_id"`
	Path   [2]string `json:"path"`
}

func (c syncedCopy) file() string { return filepath.Join(c.Path[0], filepath.FromSlash(c.Path[1])) }

// Free removes this device's downloaded copy of a book, after reading the synced copy back to check
// it is whole. It refuses when the file here is not the one that was downloaded (it was edited).
func (e *Engine) Free(ctx context.Context, itemID string) (Freed, error) {
	e.fmu.Lock()
	defer e.fmu.Unlock()
	var out Freed
	copies, err := store.Read[[]syncedCopy](ctx, e.st, "syncbooks.copies", map[string]any{"item_id": itemID})
	if err != nil {
		return out, err
	}
	if len(copies) == 0 {
		return out, command.Errorf("not_allowed", "OpenGlossa only removes copies it downloaded itself. A file you added stays where you put it.")
	}
	// Check every file before removing any.
	for _, c := range copies {
		if err := e.verifyBlob(ctx, c.SHA); err != nil {
			if errors.Is(err, ErrMissingFile) || errors.Is(err, ErrCorrupt) {
				return out, command.Errorf("no_copy", "Nothing was removed: the synced copy of %s is missing or damaged.", c.Name)
			}
			return out, err
		}
		sha, _, err := hashFile(c.file())
		if err != nil && !errors.Is(err, os.ErrNotExist) {
			return out, err
		}
		if err == nil && sha != c.SHA {
			return out, command.Errorf("changed", "Nothing was removed: %s has been changed on this device since it was downloaded.", c.Name)
		}
	}
	for _, c := range copies {
		// Recorded first: if this stops half way, a sync must not fetch the file straight back.
		if err := e.setFreed(ctx, c.ID, true); err != nil {
			return out, err
		}
		if err := os.Remove(c.file()); err != nil && !errors.Is(err, os.ErrNotExist) {
			_ = e.setFreed(ctx, c.ID, false)
			return out, command.Errorf("failed", "%s could not be removed (is it open in another program?): %v", c.Name, err)
		}
		if err := e.removed(ctx, "sync.book.free", c.ID, c.FileID); err != nil {
			return out, err
		}
		out.Files++
		out.Bytes += c.Size
	}
	_, err = e.publishHoldings(ctx)
	return out, err
}

type FreeParams struct {
	ItemID string `json:"item_id" required:"true" desc:"The book, from storage.overview"`
}

func (m *manager) free(ctx context.Context, env *command.Env, p FreeParams) (Freed, error) {
	if err := needStore(env); err != nil {
		return Freed{}, err
	}
	e, _, err := m.engine(ctx, env, "", "")
	if err != nil {
		return Freed{}, fail(err)
	}
	f, err := e.Free(ctx, p.ItemID)
	return f, fail(err)
}

func (m *manager) overview(ctx context.Context, env *command.Env, _ struct{}) (Storage, error) {
	out := Storage{Places: []StoragePlace{}, Books: []StorageBook{}}
	if err := needStore(env); err != nil {
		return out, err
	}
	st := env.Store

	// The folders on this device, and the files still in them.
	folders, err := library.Folders(ctx, st)
	if err != nil {
		return out, err
	}
	type folderPlace struct {
		ID     string `json:"id"`
		Name   string `json:"name"`
		Path   string `json:"path"`
		Online bool   `json:"online"`
	}
	places := []folderPlace{}
	byID := map[string]library.Folder{}
	for _, f := range folders {
		byID[f.ID] = f
		p := folderPlace{f.ID, f.Label, f.Path, f.Online}
		if m.loc.BooksDir != "" && filepath.Clean(f.Path) == filepath.Clean(m.loc.BooksDir) {
			p.Name = "Downloaded from your other devices"
		}
		places = append(places, p)
	}
	type file struct {
		Item   string `json:"item"`
		Folder string `json:"folder"`
		Rel    string `json:"rel"`
		Size   int64  `json:"size"`
	}
	files, err := store.Read[[]file](ctx, st, "syncbooks.files", nil)
	if err != nil {
		return out, err
	}
	found := []file{}
	for _, x := range files {
		f, ok := byID[x.Folder]
		if !ok {
			continue
		}
		if f.Online { // a file deleted since the last scan is not a copy
			if fi, err := os.Stat(filepath.Join(f.Path, filepath.FromSlash(x.Rel))); err != nil || !fi.Mode().IsRegular() {
				continue
			}
		}
		found = append(found, x)
	}

	// Bibles.
	type bible struct {
		Module string `json:"module"`
		Size   int64  `json:"size"`
	}
	bibles := []bible{}
	if dir := m.loc.ModulesDir; dir != "" {
		for _, mid := range moduleIDs(dir) {
			if fi, err := os.Stat(filepath.Join(dir, mid+".db")); err == nil {
				bibles = append(bibles, bible{mid, fi.Size()})
			}
		}
	}

	// The synced copy.
	var synced map[string]any
	if folder, _, err := st.SyncState(ctx, stateFolder); err != nil {
		return out, err
	} else if folder != "" {
		synced = map[string]any{"path": folder}
		var have map[string]int64
		e, _, err := m.engine(ctx, env, "", "")
		if err == nil {
			have, err = e.blobsInFolder(ctx)
		}
		switch {
		case errors.Is(err, ErrLocked):
			synced["note"] = "enter your sync password to check it"
		case err != nil:
			synced["note"] = err.Error()
		default:
			synced["have"] = keys(have)
		}
	}

	err = st.ReadCommand(ctx, "syncbooks.overview", map[string]any{"device": st.Device(), "folders": places, "files": found, "bibles": bibles,
		"bibles_path": m.loc.ModulesDir, "sync": synced}, &out)
	return out, err
}
