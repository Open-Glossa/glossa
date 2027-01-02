// Package sync keeps a Glossa library in step across devices through a folder the user already
// syncs (OneDrive, Dropbox, Google Drive, iCloud, Syncthing). See ADR 0013.
//
// Each device writes only its own encrypted, append-only change files into
// <folder>/Glossa Sync/<device-id>/ and reads everyone else's, so the user's sync service never sees
// two devices write the same file. Merging is last-writer-wins per field by hybrid logical clock,
// with tombstones for deletes, purges that stay purges, and both versions kept when a text document
// was edited on two devices. Glossa itself sends nothing over the network.
package sync

import (
	"context"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"regexp"
	gosync "sync"
	"time"

	"github.com/Perlsowisdom/glossa/internal/store"
)

const (
	keyName        = "key.json"
	forgottenDir   = "forgotten"
	maxClockAhead  = 24 * time.Hour
	stateExported  = "exported_hlc"
	stateAppliedP  = "applied:"
	stateLastSync  = "last_sync"
	defaultChunk   = 5000
	defaultCompact = 50
)

// textFields are the text fields whose edits on two devices are both kept (ADR 0013).
var textFields = map[string][]string{
	"notes":     {"body_md", "title"},
	"documents": {"body_md", "title"},
}

var (
	deviceRE = regexp.MustCompile(`^[0-9A-Z]{26}$`)
	changeRE = regexp.MustCompile(`^(\d{8})\.chg$`)
	snapRE   = regexp.MustCompile(`^snap-(\d{8})\.snap$`)
)

func changeName(seq uint64) string { return fmt.Sprintf("%08d.chg", seq) }
func snapName(seq uint64) string   { return fmt.Sprintf("snap-%08d.snap", seq) }

// fileBody is the plain text inside a change file or snapshot, before it is compressed and encrypted.
type fileBody struct {
	Format     int               `json:"format"`
	Kind       string            `json:"kind"` // "change" or "snapshot"
	Device     string            `json:"device"`
	DeviceName string            `json:"device_name"`
	Seq        uint64            `json:"seq"` // a snapshot's seq is the last change file of its device it covers
	Schema     int               `json:"schema"`
	Created    int64             `json:"created"`
	Devices    map[string]string `json:"devices,omitempty"` // snapshots: names of the devices in it
	Changes    []store.Change    `json:"changes"`
}

// Engine syncs one library with one folder. Make it with Open after Initialize, or on a folder
// another device has set up.
type Engine struct {
	st  *store.Store
	t   Transport
	key []byte
	mu  gosync.Mutex

	// Now is the wall clock. Tests replace it.
	Now func() time.Time
	// ChunkSize is how many changes go in one file.
	ChunkSize int
	// CompactAfter is how many change files of this device pile up before a snapshot is made and the
	// old files removed.
	CompactAfter int

	// Local says where books and modules from other devices are kept. Without it they are not downloaded.
	Local Locations
	// BlobChunk is the size of one piece of a large file in the folder (default 4 MiB); memory use
	// while sending or receiving is about one piece.
	BlobChunk int
	// BlobGrace is how long a deleted book stays in the folder before it is removed, so the bin can
	// still restore it (default 30 days).
	BlobGrace time.Duration
	// OnProgress, if set, is called as bytes of books and modules move. It must not block.
	OnProgress func(BlobProgress)

	fmu  gosync.Mutex // one download or removal of files at a time
	pmu  gosync.Mutex
	prog BlobProgress
}

// Initialize sets up an empty folder for sync: it makes the key file with a random salt, and
// refuses a folder that already has one. The password is not stored anywhere.
func Initialize(ctx context.Context, t Transport, password string, p KDFParams) error {
	if err := CheckPassword(password); err != nil {
		return err
	}
	return initialize(ctx, t, password, false, p)
}

// InitializeOpen sets up an empty folder for sync without a password: the files are encrypted with a random secret that
// is written into the key file, so any device that can read the folder can join.
func InitializeOpen(ctx context.Context, t Transport, p KDFParams) error {
	b := make([]byte, 32)
	if _, err := rand.Read(b); err != nil {
		return err
	}
	return initialize(ctx, t, base64.RawStdEncoding.EncodeToString(b), true, p)
}

func initialize(ctx context.Context, t Transport, secret string, open bool, p KDFParams) error {
	if err := p.valid(); err != nil {
		return err
	}
	if _, err := t.Read(ctx, keyName); err == nil {
		return ErrAlreadyExists
	} else if !errors.Is(err, ErrNotExist) {
		return err
	}
	d, err := newKeyDoc(secret, p, time.Now().UnixMilli())
	if err != nil {
		return err
	}
	if open {
		d.Open = secret
	}
	raw, _ := json.Marshal(d)
	if err := t.Create(ctx, keyName, raw); err != nil {
		if errors.Is(err, ErrExists) {
			return ErrAlreadyExists
		}
		return err
	}
	return nil
}

// IsInitialised tells whether the folder already holds sync data.
func IsInitialised(ctx context.Context, t Transport) (bool, error) {
	_, err := t.Read(ctx, keyName)
	if errors.Is(err, ErrNotExist) {
		return false, nil
	}
	return err == nil, err
}

// Open derives the key from the password (empty for a copy made without one) and checks it against the folder. A wrong password is
// ErrWrongPassword; nothing is read or written until the password is right.
func Open(ctx context.Context, st *store.Store, t Transport, password string) (*Engine, error) {
	raw, err := t.Read(ctx, keyName)
	if errors.Is(err, ErrNotExist) {
		return nil, ErrNotInitialised
	}
	if err != nil {
		return nil, err
	}
	key, err := keyFrom(raw, password)
	if err != nil {
		return nil, err
	}
	return &Engine{st: st, t: t, key: key, Now: time.Now, ChunkSize: defaultChunk, CompactAfter: defaultCompact,
		BlobChunk: defaultBlobChunk, BlobGrace: 30 * 24 * time.Hour}, nil
}

// Summary counts what a merge did, or would do, on this device.
type Summary struct {
	Changes   int `json:"changes" desc:"Change records that were new to this device"`
	Created   int `json:"created"`
	Updated   int `json:"updated"`
	Deleted   int `json:"deleted"`
	Purged    int `json:"purged"`
	Conflicts int `json:"conflicts" desc:"Text documents edited on two devices: the older edit was kept in the history"`
}

// Result is what a sync did.
type Result struct {
	Pulled    Summary    `json:"pulled"`
	Pushed    int        `json:"pushed" desc:"Changes from this device written to the folder"`
	Files     int        `json:"files" desc:"Change files written"`
	Compacted bool       `json:"compacted"`
	Blobs     BlobResult `json:"blobs" desc:"Books, Bibles and modules: what moved between this device and the folder"`
	At        int64      `json:"at"`
}

// Preview says what the first (or next) sync would do, without doing any of it.
type Preview struct {
	FolderHasData bool           `json:"folder_has_data"`
	Devices       []string       `json:"devices" desc:"Names of the other devices that have written to the folder"`
	ThisDevice    map[string]int `json:"this_device" desc:"Objects on this device now, by kind"`
	InFolder      map[string]int `json:"in_folder" desc:"Objects the folder holds, by kind"`
	AfterMerge    map[string]int `json:"after_merge" desc:"Objects on this device after merging"`
	ToThisDevice  Summary        `json:"to_this_device"`
	ToFolder      int            `json:"to_folder" desc:"Changes from this device the folder does not have yet"`
	NewFolder     bool           `json:"new_folder,omitempty" desc:"The folder has no sync data yet: syncing starts it, with this device's data"`
}

type unit struct {
	device   string
	seq      uint64 // a change file's number, or a snapshot's last covered number
	snapshot bool
}

func (u unit) name() string {
	if u.snapshot {
		return u.device + "/" + snapName(u.seq)
	}
	return u.device + "/" + changeName(u.seq)
}

type fetched struct {
	unit
	body fileBody
}

// devFiles is what one device has in the folder (core/src/sync/folder.rs).
type devFiles struct {
	changes map[uint64]bool
	snaps   []uint64 // in rising order
	maxSeq  uint64
	bytes   int64
}

func (d *devFiles) UnmarshalJSON(raw []byte) error {
	var got struct {
		Changes []uint64 `json:"changes"`
		Snaps   []uint64 `json:"snaps"`
		MaxSeq  uint64   `json:"max_seq"`
		Bytes   int64    `json:"bytes"`
	}
	if err := json.Unmarshal(raw, &got); err != nil {
		return err
	}
	*d = devFiles{changes: map[uint64]bool{}, snaps: got.Snaps, maxSeq: got.MaxSeq, bytes: got.Bytes}
	for _, n := range got.Changes {
		d.changes[n] = true
	}
	return nil
}

// folder runs a piece of work on the change files and reads its answer into out, which may be nil.
func (e *Engine) folder(ctx context.Context, spec taskSpec, data []byte, out any) error {
	raw, err := e.run(ctx, spec, data, nil)
	if err != nil || out == nil {
		return err
	}
	return json.Unmarshal(raw, out)
}

func (e *Engine) listDevice(ctx context.Context, dev string) (devFiles, error) {
	var d devFiles
	err := e.folder(ctx, taskSpec{Work: "folder.files", Device: dev}, nil, &d)
	return d, err
}

// devices lists the devices with a directory in the folder, the forgotten ones too.
func (e *Engine) devices(ctx context.Context) ([]string, error) {
	var look [2][]string // the forgotten, the devices
	err := e.folder(ctx, taskSpec{Work: "folder.look"}, nil, &look)
	return look[1], err
}

// fetch reads, in order, the files this device has not applied yet, as core/src/sync gives them. A device that is
// new to another's folder starts from its newest snapshot; one that is behind a compaction jumps to it. All of them
// are read and checked, or none is given.
func (e *Engine) fetch(ctx context.Context) (json.RawMessage, error) {
	devs, err := e.devices(ctx)
	if err != nil {
		return nil, err
	}
	var applied struct {
		Schema  int               `json:"schema"`
		Cursors map[string]uint64 `json:"cursors"`
	}
	if err := e.st.ReadCommand(ctx, "sync.applied", map[string]any{"devices": devs}, &applied); err != nil {
		return nil, err
	}
	var files json.RawMessage
	spec := taskSpec{Work: "folder.fetch", Device: e.st.Device(), Schema: applied.Schema, Cursors: applied.Cursors}
	err = e.folder(ctx, spec, nil, &files)
	return files, err
}

type pullInfo struct {
	Sum    Summary           `json:"sum"`
	Counts map[string]int    `json:"counts"`    // after merge, when asked for
	InFold map[string]int    `json:"in_folder"` // objects the files hold
	Names  map[string]string `json:"names"`     // other devices in the files, by ID
	MaxHLC string            `json:"max_hlc"`
}

// pull applies every new file in one transaction, or, with dryRun, only works out what that would do.
func (e *Engine) pull(ctx context.Context, dryRun bool) (pullInfo, error) {
	var info pullInfo
	files, err := e.fetch(ctx)
	if err != nil {
		return info, err
	}
	params := map[string]any{"files": files, "now": e.Now().UnixMilli(), "dry_run": dryRun, "device": e.st.Device()}
	if err := e.st.MergeCommand(ctx, "sync.merge", dryRun, params, &info); err != nil {
		var ce *store.CoreError
		switch {
		case errors.As(err, &ce) && ce.Code == "corrupt":
			err = fmt.Errorf("%w: %s", ErrCorrupt, ce.Message)
		case errors.As(err, &ce) && ce.Code == "clock_skew":
			err = fmt.Errorf("%w (%s)", ErrClockSkew, ce.Message)
		}
		return pullInfo{}, err
	}
	if !dryRun && info.MaxHLC != "" {
		_ = e.st.ObserveClock(info.MaxHLC)
	}
	return info, nil
}

// Preview works out what the next sync would do on each side and changes nothing: not the library,
// not the folder. Use it before the first sync on a device that already has data.
func (e *Engine) Preview(ctx context.Context) (Preview, error) {
	e.mu.Lock()
	defer e.mu.Unlock()
	var p Preview
	devs, err := e.devices(ctx)
	if err != nil {
		return p, err
	}
	if p.ThisDevice, err = e.st.CountObjects(ctx); err != nil {
		return p, err
	}
	info, err := e.pull(ctx, true)
	if err != nil {
		return p, err
	}
	p.ToThisDevice, p.AfterMerge, p.InFolder = info.Sum, info.Counts, info.InFold
	for _, d := range devs {
		if f, err := e.listDevice(ctx, d); d != e.st.Device() && err == nil && len(f.changes)+len(f.snaps) > 0 {
			p.FolderHasData = true
			p.Devices = append(p.Devices, orID(info.Names[d], d))
		}
	}
	exported, _, err := e.st.SyncState(ctx, stateExported)
	if err != nil {
		return p, err
	}
	p.ToFolder, err = e.st.CountLocalChanges(ctx, exported)
	return p, err
}

// Sync brings this device and the folder level: it applies what other devices wrote, then writes
// this device's new changes. If any file cannot be read, nothing is applied or written.
func (e *Engine) Sync(ctx context.Context) (Result, error) {
	e.mu.Lock()
	defer e.mu.Unlock()
	var res Result
	pulled, err := e.pull(ctx, false)
	if err != nil {
		return res, err
	}
	res.Pulled = pulled.Sum
	if err := e.join(ctx); err != nil {
		return res, err
	}
	if err := e.indexLocal(ctx, &res.Blobs); err != nil {
		return res, err
	}
	if err := e.uploadAll(ctx, &res.Blobs); err != nil {
		return res, err
	}
	if err := e.sendPictures(ctx, &res.Blobs); err != nil {
		return res, err
	}
	pushed, files, purge, err := e.push(ctx)
	res.Pushed, res.Files = pushed, files
	if err != nil {
		return res, err
	}
	if err := e.receiveFiles(ctx, &res.Blobs); err != nil {
		return res, err
	}
	if err := e.receivePictures(ctx, &res.Blobs); err != nil {
		return res, err
	}
	// What this device holds is only known now that downloading is done, so it goes in a second push.
	if changed, err := e.publishHoldings(ctx); err != nil {
		return res, err
	} else if changed {
		n, f, p, err := e.push(ctx)
		res.Pushed, res.Files, purge = res.Pushed+n, res.Files+f, purge || p
		if err != nil {
			return res, err
		}
	}
	if purge || pulled.Sum.Purged > 0 || e.ownFileCount(ctx) > e.CompactAfter {
		if err := e.compact(ctx); err != nil {
			return res, err
		}
		res.Compacted = true
	}
	if err := e.collectBlobs(ctx, &res.Blobs); err != nil {
		return res, err
	}
	if err := e.collectPictures(ctx, &res.Blobs); err != nil {
		return res, err
	}
	res.At = e.Now().UnixMilli()
	err = e.st.SetSyncState(ctx, stateLastSync, fmt.Sprint(res.At))
	return res, err
}

func (e *Engine) ownFileCount(ctx context.Context) int {
	f, err := e.listDevice(ctx, e.st.Device())
	if err != nil {
		return 0
	}
	return len(f.changes)
}

// push writes this device's changes that are not in the folder yet.
func (e *Engine) push(ctx context.Context) (changes, files int, purge bool, err error) {
	self := e.st.Device()
	own, err := e.listDevice(ctx, self)
	if err != nil {
		return 0, 0, false, err
	}
	top := own.maxSeq
	if n := len(own.snaps); n > 0 {
		top = max(top, own.snaps[n-1])
	}
	var exported string
	if err := e.st.WriteCommand(ctx, "sync.push_start", map[string]any{"device": self, "top": top}, &exported); err != nil {
		return 0, 0, false, err
	}
	for {
		if err := ctx.Err(); err != nil {
			return changes, files, purge, err
		}
		var next struct {
			Count int             `json:"count"`
			Last  string          `json:"last"`
			Purge bool            `json:"purge"`
			Body  json.RawMessage `json:"body"`
		}
		params := map[string]any{"device": self, "after": exported, "limit": e.ChunkSize, "seq": top + 1}
		if err := e.st.ReadCommand(ctx, "sync.outgoing", params, &next); err != nil {
			return changes, files, purge, err
		}
		if next.Count == 0 {
			return changes, files, purge, nil
		}
		top++
		if err := e.folder(ctx, taskSpec{Work: "folder.write", Device: self, Seq: top}, next.Body, nil); err != nil {
			return changes, files, purge, err
		}
		exported = next.Last
		sent := map[string]any{"device": self, "after": exported, "seq": top}
		if err := e.st.WriteCommand(ctx, "sync.pushed", sent, nil); err != nil {
			return changes, files, purge, err
		}
		changes += next.Count
		files++
		purge = purge || next.Purge
	}
}

func (e *Engine) writeChange(ctx context.Context, body fileBody) error {
	plain, err := json.Marshal(body)
	if err != nil {
		return err
	}
	return e.folder(ctx, taskSpec{Work: "folder.write", Device: body.Device, Seq: body.Seq}, plain, nil)
}

// joinedName is the file a device writes when it joins, before it has any change to send; joinedTmpName is where a new one
// is written before it is renamed over the old one (core/src/sync/folder.rs names them the same).
const (
	joinedName    = "joined"
	joinedTmpName = "joined.new"
)

// Join leaves a small encrypted marker in this device's folder, so the other devices list it (and can
// forget it) as soon as it has joined, not only after its first change file. Doing it again is harmless,
// and a device that was forgotten is not brought back.
func (e *Engine) Join(ctx context.Context) error {
	e.mu.Lock()
	defer e.mu.Unlock()
	return e.join(ctx)
}

func (e *Engine) join(ctx context.Context) error {
	self := e.st.Device()
	name, _ := e.st.DeviceName(ctx, self)
	var marker json.RawMessage
	if err := e.st.ReadCommand(ctx, "sync.marker", map[string]any{"device": self}, &marker); err != nil {
		return err
	}
	return e.folder(ctx, taskSpec{Work: "folder.join", Device: self, Name: name}, marker, nil)
}

// joinedAs reads the name a device gave when it joined; empty if it left no marker or it cannot be read.
func (e *Engine) joinedAs(ctx context.Context, dev string) string {
	name, _ := e.run(ctx, taskSpec{Work: "folder.joined_as", Device: dev}, nil, nil)
	return string(name)
}

// Compact writes a snapshot of everything this device knows and removes this device's older change
// files and snapshots. Other devices that have not read those files yet start from the snapshot.
// Values erased by a purge are gone from the snapshot, so compacting also clears them from the folder.
func (e *Engine) Compact(ctx context.Context) error {
	e.mu.Lock()
	defer e.mu.Unlock()
	if _, err := e.pull(ctx, false); err != nil {
		return err
	}
	if _, _, _, err := e.push(ctx); err != nil {
		return err
	}
	return e.compact(ctx)
}

func (e *Engine) compact(ctx context.Context) error {
	self := e.st.Device()
	own, err := e.listDevice(ctx, self)
	if err != nil {
		return err
	}
	through := own.maxSeq
	if through == 0 {
		return nil
	}
	var snapshot json.RawMessage
	if err := e.st.ReadCommand(ctx, "sync.snapshot", map[string]any{"device": self, "seq": through}, &snapshot); err != nil {
		return err
	}
	return e.folder(ctx, taskSpec{Work: "folder.compact", Device: self, Seq: through}, snapshot, nil)
}

// DeviceInfo describes a device that has written to the folder.
type DeviceInfo struct {
	ID    string `json:"id"`
	Name  string `json:"name"`
	Self  bool   `json:"self"`
	Files int    `json:"files"`
	Bytes int64  `json:"bytes"`
}

// Usage lists the devices seen in the folder and how much space the folder uses.
type Usage struct {
	Devices   []DeviceInfo `json:"devices"`
	Bytes     int64        `json:"bytes" desc:"Everything in the Glossa Sync folder"`
	BlobBytes int64        `json:"blob_bytes" desc:"Of which books and modules"`
}

// Devices lists the devices that have written to the folder, and the space used.
func (e *Engine) Devices(ctx context.Context) (Usage, error) {
	names, _ := e.st.Devices(ctx)
	spec := taskSpec{Work: "folder.usage"}
	for id, name := range names {
		if name != "" {
			spec.Named = append(spec.Named, id)
		}
	}
	var got struct {
		Devices []struct {
			ID    string `json:"id"`
			Name  string `json:"name"`
			Files int    `json:"files"`
			Bytes int64  `json:"bytes"`
		} `json:"devices"`
		Bytes     int64 `json:"bytes"`
		BlobBytes int64 `json:"blob_bytes"`
	}
	var u Usage
	if err := e.folder(ctx, spec, nil, &got); err != nil {
		return u, err
	}
	for _, d := range got.Devices {
		name := orID(names[d.ID], d.Name)
		u.Devices = append(u.Devices, DeviceInfo{ID: d.ID, Name: orID(name, d.ID), Self: d.ID == e.st.Device(), Files: d.Files, Bytes: d.Bytes})
	}
	u.Bytes, u.BlobBytes = got.Bytes, got.BlobBytes
	return u, nil
}

// Forget removes another device from the folder: its files are deleted and a marker tells every
// device to ignore it. If that device syncs again it is told to set sync up afresh. Changes it
// already sent stay in every library.
func (e *Engine) Forget(ctx context.Context, device string) error {
	e.mu.Lock()
	defer e.mu.Unlock()
	if device == e.st.Device() {
		return errors.New("this device cannot forget itself; turn sync off instead")
	}
	if !deviceRE.MatchString(device) {
		return fmt.Errorf("%q is not a device ID", device)
	}
	if err := e.folder(ctx, taskSpec{Work: "folder.forget", Device: device}, nil, nil); err != nil {
		return err
	}
	return e.dropHoldings(ctx, device)
}

func orID(name, id string) string {
	if name == "" {
		return id
	}
	return name
}
