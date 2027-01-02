package store

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
)

// This file is the store's side of folder sync (ADR 0013): it lets the sync package export this
// device's changes and merge other devices' changes into the library. Nothing here talks to a
// folder or encrypts anything.

// SetNow replaces the wall clock this store's hybrid clock reads, so tests can simulate a device
// whose clock is wrong. The function returns UTC milliseconds.
func (s *Store) SetNow(now func() int64) {
	s.clock.mu.Lock()
	s.clock.now = now
	s.clock.mu.Unlock()
}

// ObserveClock moves the store's clock past a timestamp received from another device.
func (s *Store) ObserveClock(hlc string) error { return s.clock.Observe(hlc) }

// SetDeviceName changes the name shown for this device.
func (s *Store) SetDeviceName(ctx context.Context, name string) error {
	_, err := s.db.ExecContext(ctx, `UPDATE devices SET name = ? WHERE id = ?`, name, s.device)
	return err
}

// DeviceName returns the name of a device this library knows of.
func (s *Store) DeviceName(ctx context.Context, id string) (string, error) {
	var n string
	err := s.db.QueryRowContext(ctx, `SELECT name FROM devices WHERE id = ?`, id).Scan(&n)
	if errors.Is(err, sql.ErrNoRows) {
		return "", ErrNotFound
	}
	return n, err
}

// Devices maps the ID of every device this library knows of to its name.
func (s *Store) Devices(ctx context.Context) (map[string]string, error) {
	rows, err := s.db.QueryContext(ctx, `SELECT id, name FROM devices`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := map[string]string{}
	for rows.Next() {
		var id, name string
		if err := rows.Scan(&id, &name); err != nil {
			return nil, err
		}
		out[id] = name
	}
	return out, rows.Err()
}

// SyncState reads one of this device's sync bookkeeping values.
func (s *Store) SyncState(ctx context.Context, key string) (string, bool, error) {
	var v string
	err := s.db.QueryRowContext(ctx, `SELECT value FROM sync_state WHERE key = ?`, key).Scan(&v)
	if errors.Is(err, sql.ErrNoRows) {
		return "", false, nil
	}
	return v, err == nil, err
}

// SetSyncState writes one of this device's sync bookkeeping values; an empty value deletes it.
func (s *Store) SetSyncState(ctx context.Context, key, value string) error {
	return setState(ctx, s.db, key, value)
}

type execer interface {
	ExecContext(ctx context.Context, q string, args ...any) (sql.Result, error)
}

func setState(ctx context.Context, db execer, key, value string) error {
	if value == "" {
		_, err := db.ExecContext(ctx, `DELETE FROM sync_state WHERE key = ?`, key)
		return err
	}
	_, err := db.ExecContext(ctx, `INSERT INTO sync_state (key, value) VALUES (?, ?)
		ON CONFLICT(key) DO UPDATE SET value = excluded.value`, key, value)
	return err
}

// LocalChanges lists this device's own changes made after the clock value after, oldest first.
// Changes received from other devices are never returned, so each change travels from the device
// that made it.
func (s *Store) LocalChanges(ctx context.Context, after string, limit int) ([]Change, error) {
	return Read[[]Change](ctx, s, "sync.changes", map[string]any{"device": s.device, "after": after, "limit": limit})
}

// CountLocalChanges counts this device's own changes made after the clock value after.
func (s *Store) CountLocalChanges(ctx context.Context, after string) (int, error) {
	return Read[int](ctx, s, "sync.count_changes", map[string]any{"device": s.device, "after": after})
}

const changeSelect = `SELECT id, device_id, hlc, command, object_type, object_id, op, field, before_json, after_json, created_at FROM changes`

func scanChanges(rows *sql.Rows) ([]Change, error) {
	defer rows.Close()
	var out []Change
	for rows.Next() {
		var c Change
		var field, before, after sql.NullString
		if err := rows.Scan(&c.ID, &c.Device, &c.HLC, &c.Command, &c.ObjectType, &c.ObjectID, &c.Op,
			&field, &before, &after, &c.CreatedAt); err != nil {
			return nil, err
		}
		var err error
		c.Field = field.String
		if c.Before, err = decode(before); err != nil {
			return nil, err
		}
		if c.After, err = decode(after); err != nil {
			return nil, err
		}
		out = append(out, c)
	}
	return out, rows.Err()
}

// SnapshotChanges returns a compact set of changes that rebuilds the library's current state on a
// device that has none.
func (s *Store) SnapshotChanges(ctx context.Context) ([]Change, error) {
	return Read[[]Change](ctx, s, "sync.snapshot_changes", nil)
}

// CountObjects counts the live objects (rows not deleted) in each table that syncs.
func (s *Store) CountObjects(ctx context.Context) (map[string]int, error) {
	return Read[map[string]int](ctx, s, "sync.count_objects", nil)
}

// MergeCommand runs a command of the Rust core that merges other devices' changes, in one
// transaction that is committed only if it succeeds. With dryRun the transaction is always rolled
// back, so the command can report what a merge would do without doing it. Foreign keys are checked
// when the transaction commits, so changes may arrive in any order.
func (s *Store) MergeCommand(ctx context.Context, name string, dryRun bool, params, out any) error {
	tx, err := s.begin(ctx)
	if err != nil {
		return err
	}
	if _, err := tx.ExecContext(ctx, `PRAGMA defer_foreign_keys = ON`); err != nil {
		tx.Rollback()
		return err
	}
	request := map[string]any{"id": name, "params": params, "device": s.device, "now": nowMS()}
	if _, err := run(tx.conn, request, out); err != nil {
		tx.Rollback()
		return err
	}
	if dryRun {
		return tx.Rollback()
	}
	return tx.Commit()
}

// SyncConflict is a text edit that lost to a newer edit on another device.
type SyncConflict struct {
	ID          string `json:"id"`
	ObjectType  string `json:"object_type"`
	ObjectID    string `json:"object_id"`
	Field       string `json:"field"`
	ChangeID    string `json:"change_id" desc:"The change in the history that holds the replaced text; restore it to get the text back"`
	Device      string `json:"device"`
	Text        string `json:"text"`
	Note        string `json:"note"`
	CreatedAt   int64  `json:"created_at"`
	DismissedAt int64  `json:"dismissed_at,omitempty"`
}

// SyncConflicts lists the text edits replaced by newer edits, newest first. Dismissed ones are
// left out unless all is true.
func (s *Store) SyncConflicts(ctx context.Context, all bool) ([]SyncConflict, error) {
	q := `SELECT id, object_type, object_id, field, loser_change_id, loser_device, loser_value, note, created_at, dismissed_at
		FROM sync_conflicts`
	if !all {
		q += ` WHERE dismissed_at IS NULL`
	}
	rows, err := s.db.QueryContext(ctx, q+` ORDER BY created_at DESC, id`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []SyncConflict
	for rows.Next() {
		var c SyncConflict
		var val sql.NullString
		var dis sql.NullInt64
		if err := rows.Scan(&c.ID, &c.ObjectType, &c.ObjectID, &c.Field, &c.ChangeID, &c.Device, &val, &c.Note, &c.CreatedAt, &dis); err != nil {
			return nil, err
		}
		if v, err := decode(val); err == nil {
			c.Text, _ = v.(string)
		}
		c.DismissedAt = dis.Int64
		out = append(out, c)
	}
	return out, rows.Err()
}

// DismissSyncConflict marks a replaced edit as dealt with. The text stays in the change history.
func (s *Store) DismissSyncConflict(ctx context.Context, id string) error {
	res, err := s.db.ExecContext(ctx, `UPDATE sync_conflicts SET dismissed_at = ? WHERE id = ?`, nowMS(), id)
	if err != nil {
		return err
	}
	if n, _ := res.RowsAffected(); n == 0 {
		return fmt.Errorf("conflict %s: %w", id, ErrNotFound)
	}
	return nil
}

// PerDevice tells whether a change to this object stays on the device that made it.
func PerDevice(objectType, objectID string) bool { return perDeviceObject(objectType, objectID) }

func perDeviceObject(objectType, objectID string) bool {
	per, err := Pure[bool]("sync.per_device", map[string]any{"object_type": objectType, "object_id": objectID})
	return err == nil && per
}
