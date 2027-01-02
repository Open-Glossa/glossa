package logosimport

// Keeping what was read is done by the core (core/src/commands/logos.rs). Sermons are written here,
// because the documents they become are still written in Go.

import (
	"context"
	"encoding/json"
	"fmt"
	"slices"
	"time"

	"github.com/Perlsowisdom/glossa/internal/command"
	"github.com/Perlsowisdom/glossa/internal/corecmd"
	"github.com/Perlsowisdom/glossa/internal/store"
)

func nowMS() int64 { return time.Now().UnixMilli() }

// logRow is a line of the import log: what a Logos thing became in Glossa.
type logRow struct {
	changed string
	objType string
	objID   string
	runID   string
	detail  string
}

func logKey(kind, key string) string { return kind + "\x00" + key }

func loadLog(ctx context.Context, env *command.Env) (map[string]logRow, error) {
	rows, err := env.Store.Query(ctx, `SELECT kind, logos_key, changed, object_type, object_id, run_id, COALESCE(detail_json, '')
		FROM logos_import_log`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := map[string]logRow{}
	for rows.Next() {
		var kind, key string
		var r logRow
		if err := rows.Scan(&kind, &key, &r.changed, &r.objType, &r.objID, &r.runID, &r.detail); err != nil {
			return nil, err
		}
		out[logKey(kind, key)] = r
	}
	return out, rows.Err()
}

// live reports whether a row of a table with deleted_at is still there and not deleted.
func live(ctx context.Context, env *command.Env, table, id string) bool {
	var n int
	err := env.Store.QueryRow(ctx, "SELECT COUNT(*) FROM "+table+" WHERE id = ? AND deleted_at IS NULL", id).Scan(&n)
	return err == nil && n > 0
}

// ImportParams are logos.import's parameters.
type ImportParams struct {
	Folder string   `json:"folder,omitempty" desc:"A folder holding Logos's Data and Documents folders; leave out to look where Logos keeps them"`
	Kinds  []string `json:"kinds,omitempty" desc:"Only these kinds: note, highlight, clipping, passage_list, word_list, prayer_list, reading_plan, sermon; default all"`
}

// KindResult is what an import did with one kind.
type KindResult struct {
	Kind    Kind   `json:"kind"`
	Label   string `json:"label"`
	Created int    `json:"created"`
	Updated int    `json:"updated" desc:"Imported before and changed in Logos since, so changed here"`
	Skipped int    `json:"skipped" desc:"Already imported and unchanged, or deleted here since"`
	Failed  int    `json:"failed"`
}

// ImportResult is the report of one import.
type ImportResult struct {
	RunID    string          `json:"run_id" desc:"Give this to logos.undo to take the import back"`
	Kinds    []KindResult    `json:"kinds"`
	Folders  int             `json:"folders" desc:"Folders made"`
	Unmapped []UnmappedGroup `json:"unmapped"`
	Notes    []string        `json:"notes"`
	Failures []string        `json:"failures,omitempty" desc:"What went wrong, for the first few that failed"`
}

// importRun is the part of an import that writes the sermons.
type importRun struct {
	id string
	// The Bibles installed in Glossa, and what had to be said about verse quotes.
	bibles       []bibleMod
	biblesLoaded bool
	notes        map[string]int
}

// inCore runs one of the core's logos commands and reads its result into out.
func inCore(ctx context.Context, env *command.Env, id string, writes bool, params, out any) error {
	if env.Store == nil && writes {
		return command.Errorf("unavailable", "no library is open")
	}
	raw, err := json.Marshal(params)
	if err != nil {
		return err
	}
	got, err := corecmd.Call(ctx, env, id, writes, "", raw)
	if err != nil {
		return err
	}
	return json.Unmarshal(got, out)
}

func (s *service) importCmd(ctx context.Context, env *command.Env, p ImportParams) (ImportResult, error) {
	for _, k := range p.Kinds {
		if !slices.Contains(Kinds, Kind(k)) {
			return ImportResult{}, command.Errorf("bad_params", "logos.import: %q is not a kind of thing that can be imported", k)
		}
	}
	res, root, err := s.read(p.Folder)
	if err != nil {
		return ImportResult{}, err
	}
	var done struct {
		RunID    string       `json:"run_id"`
		Kinds    []KindResult `json:"kinds"`
		Folders  int          `json:"folders"`
		Failures []string     `json:"failures"`
		Sermons  []struct {
			Key      string `json:"key"`
			FolderID string `json:"folder_id"`
		} `json:"sermons"`
	}
	if err := inCore(ctx, env, "logos.import", true, map[string]any{"source": root, "kinds": p.Kinds, "found": res,
		"today": time.Now().Format("2006-01-02")}, &done); err != nil {
		return ImportResult{}, err
	}
	r := &importRun{id: done.RunID, notes: map[string]int{}}
	if len(done.Sermons) > 0 {
		log, err := loadLog(ctx, env)
		if err != nil {
			return ImportResult{}, err
		}
		items := map[string]Item{}
		for _, it := range res.Items {
			if it.Kind == KindSermon {
				items[it.Key] = it
			}
		}
		kr := &done.Kinds[slices.Index(Kinds, KindSermon)]
		for _, sermon := range done.Sermons {
			it := items[sermon.Key]
			out, err := s.apply(ctx, env, r, log, it, sermon.FolderID)
			switch {
			case err != nil:
				kr.Failed++
				if len(done.Failures) < 20 {
					done.Failures = append(done.Failures, fmt.Sprintf("sermons %q: %v", it.Title, err))
				}
			case out == "created":
				kr.Created++
			case out == "updated":
				kr.Updated++
			default:
				kr.Skipped++
			}
		}
	}
	var result ImportResult
	err = inCore(ctx, env, "logos.import.finish", true, map[string]any{"run_id": done.RunID, "kinds": done.Kinds,
		"folders": done.Folders, "failures": done.Failures, "found": Result{Unmapped: res.Unmapped, Notes: res.Notes},
		"notes": r.notes}, &result)
	return result, err
}

// call runs another command and reads its result.
func (s *service) call(ctx context.Context, env *command.Env, id string, params, out any) error {
	raw, err := json.Marshal(params)
	if err != nil {
		return err
	}
	res, err := s.r.Run(ctx, env, id, raw)
	if err != nil {
		return err
	}
	if out == nil {
		return nil
	}
	b, err := json.Marshal(res)
	if err != nil {
		return err
	}
	return json.Unmarshal(b, out)
}

// writeLog records, or updates, what a Logos thing became.
func (s *service) writeLog(ctx context.Context, env *command.Env, log map[string]logRow, kind, key, changed, objType, objID, runID, detail string) error {
	k := logKey(kind, key)
	err := env.Store.Write(ctx, "logos.import", func(tx *store.Tx) error {
		return putLog(tx, kind, key, changed, objType, objID, runID, detail, log[k].objID != "")
	})
	if err != nil {
		return err
	}
	log[k] = logRow{changed: changed, objType: objType, objID: objID, runID: runID, detail: detail}
	return nil
}

func putLog(tx *store.Tx, kind, key, changed, objType, objID, runID, detail string, exists bool) error {
	row := store.Row{"changed": changed, "object_type": objType, "object_id": objID}
	if detail != "" {
		row["detail_json"] = detail
	}
	if exists {
		return tx.Update("logos_import_log", store.Row{"kind": kind, "logos_key": key}, row)
	}
	row["kind"], row["logos_key"], row["run_id"], row["created_at"] = kind, key, runID, nowMS()
	return tx.Create("logos_import_log", row)
}

// apply brings one sermon in: made if new, changed if it changed in Logos since, else left alone.
func (s *service) apply(ctx context.Context, env *command.Env, r *importRun, log map[string]logRow, it Item, folderID string) (string, error) {
	prev, seen := log[logKey(string(it.Kind), it.Key)]
	// One deleted here since is not brought back.
	if seen && (!live(ctx, env, prev.objType, prev.objID) || prev.changed == it.Changed) {
		return "skipped", nil
	}
	return s.applySermon(ctx, env, r, log, it, folderID, prev, seen)
}

// RunInfo describes one earlier import.
type RunInfo struct {
	ID        string        `json:"id"`
	StartedAt int64         `json:"started_at"`
	Source    string        `json:"source,omitempty"`
	Report    *ImportResult `json:"report,omitempty"`
	Added     int           `json:"added" desc:"Things it added that are still here"`
	Undone    bool          `json:"undone"`
}

func (s *service) runs(ctx context.Context, env *command.Env, _ struct{}) ([]RunInfo, error) {
	if env.Store == nil {
		return nil, command.Errorf("unavailable", "no library is open")
	}
	var out []RunInfo
	err := inCore(ctx, env, "logos.runs", false, struct{}{}, &out)
	return out, err
}

// UndoParams are logos.undo's parameters.
type UndoParams struct {
	RunID string `json:"run_id" required:"true" desc:"The import to take back, from logos.runs"`
}

// UndoResult says what was taken back.
type UndoResult struct {
	Removed int `json:"removed" desc:"Things that went to the bin"`
	Folders int `json:"folders" desc:"Folders that went to the bin, because nothing of yours was in them"`
	Kept    int `json:"kept" desc:"Things already deleted here, left as they are"`
}

func (s *service) undo(ctx context.Context, env *command.Env, p UndoParams) (UndoResult, error) {
	var out UndoResult
	err := inCore(ctx, env, "logos.undo", true, p, &out)
	return out, err
}
