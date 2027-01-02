// Package backup exports and imports the user's own data and keeps automatic backup copies of
// library.db. Exports use any's value encodings (see docs/tasks/T29-export-backup.md). The work is done by the Rust core
// (core/src/commands/backup); this package describes the commands to the app.
package backup

import (
	"context"
	"path/filepath"
	"time"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/store"
)

// Register adds the export, import and backup commands. dataDir holds library.db; exports go to
// dataDir/exports and backups to dataDir/backups unless a path is given.
func Register(r *command.Registry, dataDir string) {
	r.Add(
		command.Define("export.data", "Write your notes, highlights, lists, collections, reading plans and documents to a folder or .zip in open formats.", false,
			func(ctx context.Context, env *command.Env, p ExportParams) (ExportResult, error) {
				return exportData(ctx, env, dataDir, p)
			}),
		command.Define("import.data", "Merge an export back in: matching IDs are updated, new ones created. Every change is logged.", true, importData),
		command.Define("backup.create", "Make a consistent copy of library.db while the app runs.", false,
			func(ctx context.Context, env *command.Env, p BackupParams) (BackupResult, error) {
				return backupCreate(ctx, env, dataDir, p)
			}),
		command.Define("backup.list", "List the backup copies in the backup folder, newest first.", false,
			func(ctx context.Context, env *command.Env, p BackupListParams) ([]BackupInfo, error) {
				return backupList(ctx, env, dataDir, p)
			}),
		command.Define("backup.settings.get", "Show the automatic backup schedule.", false, settingsGet),
		command.Define("backup.settings.set", "Set the automatic backup schedule: off, daily or weekly, and how many copies to keep.", true, settingsSet),
		command.Define("backup.auto", "Make a scheduled backup if one is due and delete copies beyond the number to keep. The app calls this at start-up and now and then.", false,
			func(ctx context.Context, env *command.Env, _ struct{}) (AutoResult, error) {
				return backupAuto(ctx, env, dataDir)
			}),
	)
}

func needStore(env *command.Env) error {
	if env.Store == nil {
		return command.Errorf("unavailable", "no library is open")
	}
	return nil
}

type BackupParams struct {
	Path string `json:"path,omitempty" desc:"A .db file to write, or a folder to put it in. Default: the backups folder in the data folder"`
}

type BackupResult struct {
	Path          string `json:"path"`
	Bytes         int64  `json:"bytes"`
	SchemaVersion int    `json:"schema_version"`
}

const (
	manualPrefix = "library-"
	autoPrefix   = "library-auto-"
	stampLayout  = "20060102T150405Z"
)

// read runs a command of the core that changes nothing in the library.
func read[T any](ctx context.Context, env *command.Env, name string, params any) (T, error) {
	if err := needStore(env); err != nil {
		var none T
		return none, err
	}
	return store.Read[T](ctx, env.Store, name, params)
}

func backupCreate(ctx context.Context, env *command.Env, dataDir string, p BackupParams) (BackupResult, error) {
	return read[BackupResult](ctx, env, "backup.create", map[string]any{"path": p.Path, "data_dir": dataDir, "at": now().UnixMilli()})
}

// Copy writes a consistent copy of the open library to dest, which must not exist, and checks that it is whole.
func Copy(ctx context.Context, s *store.Store, dest string) error {
	return s.ReadCommand(ctx, "backup.copy", map[string]any{"path": dest}, nil)
}

// Schedule ---------------------------------------------------------------------------------------

const scheduleKey = "backup.schedule"

type Schedule struct {
	Every string `json:"every" enum:"off,daily,weekly" desc:"How often to back up"`
	Keep  int    `json:"keep" desc:"How many scheduled copies to keep (1 to 100)"`
	Dir   string `json:"dir,omitempty" desc:"Folder for scheduled copies. Default: the backups folder in the data folder"`
}

var defaultSchedule = Schedule{Every: "off", Keep: 7}

func loadSchedule(ctx context.Context, s *store.Store) (Schedule, error) {
	return store.Read[Schedule](ctx, s, "backup.settings.get", struct{}{})
}

func settingsGet(ctx context.Context, env *command.Env, _ struct{}) (Schedule, error) {
	if err := needStore(env); err != nil {
		return Schedule{}, err
	}
	return loadSchedule(ctx, env.Store)
}

type SettingsSetParams struct {
	Every string  `json:"every" required:"true" enum:"off,daily,weekly" desc:"How often to back up"`
	Keep  int     `json:"keep,omitempty" desc:"How many scheduled copies to keep (1 to 100). Default: keep the current number"`
	Dir   *string `json:"dir,omitempty" desc:"Folder for scheduled copies; an empty string means the default"`
}

func settingsSet(ctx context.Context, env *command.Env, p SettingsSetParams) (Schedule, error) {
	if err := needStore(env); err != nil {
		return Schedule{}, err
	}
	return store.Write[Schedule](ctx, env.Store, "backup.settings.set", p)
}

type AutoResult struct {
	Ran    bool     `json:"ran" desc:"A backup was made"`
	Path   string   `json:"path,omitempty"`
	Pruned []string `json:"pruned,omitempty" desc:"Old copies that were deleted"`
	NextAt string   `json:"next_at,omitempty" desc:"When the next backup is due (RFC 3339)"`
}

func backupAuto(ctx context.Context, env *command.Env, dataDir string) (AutoResult, error) {
	return read[AutoResult](ctx, env, "backup.auto", map[string]any{"data_dir": dataDir, "at": now().UnixMilli()})
}

// Listing ----------------------------------------------------------------------------------------

type BackupInfo struct {
	Path      string    `json:"path"`
	Bytes     int64     `json:"bytes"`
	Time      time.Time `json:"time" desc:"When the copy was made"`
	Scheduled bool      `json:"scheduled" desc:"Made by the automatic schedule"`
}

type BackupListParams struct {
	Dir string `json:"dir,omitempty" desc:"Folder to list. Default: the scheduled-backup folder, or the backups folder"`
}

func backupList(ctx context.Context, env *command.Env, dataDir string, p BackupListParams) ([]BackupInfo, error) {
	params := map[string]any{"dir": p.Dir, "data_dir": dataDir}
	if env.Store == nil {
		// No library, so no schedule to name another folder.
		dir := p.Dir
		if dir == "" {
			dir = filepath.Join(dataDir, "backups")
		}
		params["dir"] = dir
		return store.Pure[[]BackupInfo]("backup.list", params)
	}
	return store.Read[[]BackupInfo](ctx, env.Store, "backup.list", params)
}
