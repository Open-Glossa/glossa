//! Sync's side of library.db (ADR 0013): this device's changes to send, and the merge of other
//! devices' changes into the library. The files in the synced copy are core/src/sync's work.

use super::tx::{int, string, text};
use super::{Error, Res, Tx, params};
use crate::store::{self, Change};
use serde::Deserialize;
use serde_json::{Map, Value as Json, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};

const STATE_APPLIED: &str = "applied:";
const STATE_EXPORTED: &str = "exported_hlc";
/// The version of the files in the synced copy (core/src/sync).
const FORMAT: i64 = 1;
const MAX_CLOCK_AHEAD: i64 = 24 * 60 * 60 * 1000;
/// Text fields whose edits on two devices are both kept.
const TEXT_FIELDS: [(&str, [&str; 2]); 2] = [
    ("documents", ["body_md", "title"]),
    ("notes", ["body_md", "title"]),
];

/// Tables that hold this device's own sync bookkeeping or identity, or that are worked out from
/// other tables. They are never logged or synced.
fn local_only_table(name: &str) -> bool {
    matches!(
        name,
        "changes"
            | "devices"
            | "reading_sessions"
            | "ai_sends"
            | "work_sizes"
            | "picture_data"
            | "schema_migrations"
    ) || name.starts_with("sync_")
        || name.starts_with("notes_fts")
        || name == "notes_vocab"
}

/// A table whose rows describe one device: paths on its disks. Writes to it are logged like any
/// other, but never sent to another device, and changes for it that arrive are ignored.
const PER_DEVICE_TABLES: [&str; 5] = [
    "files",
    "ignored_files",
    "library_folders",
    "any_links",
    "obsidian_links",
];

/// Settings that only mean something on the device that made them. A name ending in a dot is a
/// prefix.
const PER_DEVICE_SETTINGS: [&str; 7] = [
    "device_id",
    "library.search_roots",
    "library.scanned_at.",
    "backup.schedule",
    "update.settings",
    "connect.",
    "plugin.device.",
];

/// Whether a change to this object stays on the device that made it.
fn per_device(object_type: &str, id: &str) -> bool {
    if PER_DEVICE_TABLES.contains(&object_type) {
        return true;
    }
    let key = || serde_json::from_str::<Vec<String>>(id).unwrap_or_default();
    match object_type {
        // A plugin's links are per device when it said so: the first part of the key is the scope.
        "plugin_links" => key().first().is_some_and(|k| k == "device"),
        "settings" => match key().as_slice() {
            [k] => PER_DEVICE_SETTINGS
                .iter()
                .any(|p| k == p || (p.ends_with('.') && k.starts_with(p))),
            _ => false,
        },
        _ => false,
    }
}

const CHANGES: &str = "SELECT id, device_id, hlc, command, object_type, object_id, op, field, before_json, after_json, created_at FROM changes";

/// A condition on the changes table that leaves out per-device objects, as per_device does.
const SYNCABLE: &str = r#"object_type NOT IN ('files', 'ignored_files', 'library_folders', 'any_links', 'obsidian_links') AND NOT (object_type = 'settings' AND
	(object_id IN ('["device_id"]', '["library.search_roots"]', '["backup.schedule"]', '["update.settings"]') OR object_id LIKE '["library.scanned\_at.%' ESCAPE '\'
	OR object_id LIKE '["connect.%' OR object_id LIKE '["plugin.device.%'))
	AND NOT (object_type = 'plugin_links' AND object_id LIKE '["device"%')"#;

fn changes(tx: &Tx, rest: &str, args: &[store::Val]) -> Res<Vec<Change>> {
    tx.query(&format!("{CHANGES} WHERE {rest}"), args)?
        .iter()
        .map(|r| {
            let value = |column: &str| -> Res<Json> {
                match string(r, column).as_str() {
                    "" => Ok(Json::Null),
                    s => Ok(serde_json::from_str(s)?),
                }
            };
            Ok(Change {
                id: string(r, "id"),
                device: string(r, "device_id"),
                hlc: string(r, "hlc"),
                command: string(r, "command"),
                object_type: string(r, "object_type"),
                object_id: string(r, "object_id"),
                op: string(r, "op"),
                field: string(r, "field"),
                before: value("before_json")?,
                after: value("after_json")?,
                created_at: int(r, "created_at"),
            })
        })
        .collect()
}

/// This device's own changes made after a clock value, oldest first. Changes received from other
/// devices are never returned, so each change travels from the device that made it.
fn local_changes(tx: &Tx, device: &str, after: &str, limit: i64) -> Res<Vec<Change>> {
    changes(
        tx,
        &format!("device_id = ? AND hlc > ? AND {SYNCABLE} ORDER BY hlc LIMIT ?"),
        &[text(device), text(after), store::Val::Int(limit)],
    )
}

/// A compact set of changes that rebuilds the library's current state on a device that has none.
fn snapshot_changes(tx: &Tx) -> Res<Vec<Change>> {
    let all = changes(
        tx,
        &format!("{SYNCABLE} ORDER BY object_type, object_id, hlc"),
        &[],
    )?;
    let kept = store::compact(&all);
    let by_id: BTreeMap<&str, &Change> = all.iter().map(|c| (c.id.as_str(), c)).collect();
    Ok(kept
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|id| by_id.get(id.as_str()?))
        .map(|&c| {
            let mut c = c.clone();
            // Without it, the gap is not mistaken for a text conflict.
            if c.op == "update" {
                c.before = Json::Null;
            }
            c
        })
        .collect())
}

/// Counts the live objects (rows not deleted) in each table that syncs.
fn count_objects(tx: &mut Tx) -> Res<BTreeMap<String, i64>> {
    let names = tx.query(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
        &[],
    )?;
    let mut out = BTreeMap::new();
    for r in names {
        let name = string(&r, "name");
        if local_only_table(&name)
            || PER_DEVICE_TABLES.contains(&name.as_str())
            || name == "settings"
        {
            continue;
        }
        let mut q = format!("SELECT COUNT(*) AS n FROM {name}");
        if tx.store_table(&name)?.soft {
            q += " WHERE deleted_at IS NULL";
        } else if name == "plugin_links" {
            q += " WHERE scope = 'library'"; // device links stay on their device
        }
        let n = tx.first(&q, &[])?.map_or(0, |r| int(&r, "n"));
        if n > 0 {
            out.insert(name, n);
        }
    }
    Ok(out)
}

fn state(tx: &Tx, key: &str) -> Res<String> {
    let row = tx.first("SELECT value FROM sync_state WHERE key = ?", &[text(key)])?;
    Ok(row.map_or_else(String::new, |r| string(&r, "value")))
}

/// Writes one of this device's sync bookkeeping values; an empty value deletes it.
fn set_state(tx: &Tx, key: &str, value: &str) -> Res<()> {
    if value.is_empty() {
        tx.query("DELETE FROM sync_state WHERE key = ?", &[text(key)])?;
    } else {
        tx.query(
            "INSERT INTO sync_state (key, value) VALUES (?, ?)
		ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            &[text(key), text(value)],
        )?;
    }
    Ok(())
}

/// The number of the last file of a device this library has applied.
fn cursor(tx: &Tx, device: &str) -> Res<u64> {
    let v = state(tx, &format!("{STATE_APPLIED}{device}"))?;
    Ok(v.parse().unwrap_or(0))
}

fn schema(tx: &Tx) -> Res<i64> {
    let row = tx.first("PRAGMA user_version", &[])?;
    Ok(row.map_or(0, |r| int(&r, "user_version")))
}

fn device_name(tx: &Tx, device: &str) -> Res<String> {
    let row = tx.first("SELECT name FROM devices WHERE id = ?", &[text(device)])?;
    Ok(row.map_or_else(String::new, |r| string(&r, "name")))
}

/// What is inside a change file, snapshot or joining marker.
fn body(tx: &Tx, kind: &str, device: &str, seq: u64, changes: &[Change]) -> Res<Json> {
    Ok(json!({"format": FORMAT, "kind": kind, "device": device,
        "device_name": device_name(tx, device)?, "seq": seq, "schema": schema(tx)?,
        "created": tx.ctx.now, "changes": changes}))
}

/// Records another device and its current name. The ID stands for a name that is not known: a
/// known name is then kept.
fn ensure_device(tx: &Tx, id: &str, name: &str) -> Res<()> {
    if id.is_empty() {
        return Err("store: device without an ID".to_string().into());
    }
    let name = if name.is_empty() { id } else { name };
    tx.query(
        "INSERT INTO devices (id, name, created_at) VALUES (?, ?, ?)
		ON CONFLICT(id) DO UPDATE SET name = CASE WHEN excluded.name = excluded.id THEN devices.name ELSE excluded.name END",
        &[text(id), text(name), store::Val::Int(tx.ctx.now)],
    )?;
    Ok(())
}

/// The wall-clock part of a hybrid clock value (13 digits, a counter, the device).
fn clock_millis(hlc: &str) -> Option<i64> {
    let b = hlc.as_bytes();
    if b.len() < 20 || b[13] != b'.' || !b[..13].iter().all(u8::is_ascii_digit) {
        return None;
    }
    hlc[..13].parse().ok()
}

#[derive(Deserialize)]
struct Fetched {
    device: String,
    seq: u64,
    #[serde(default)]
    snapshot: bool,
    body: Json,
}

#[derive(Deserialize)]
struct Body {
    #[serde(default)]
    device_name: Option<String>,
    #[serde(default)]
    devices: Option<BTreeMap<String, String>>,
    #[serde(default)]
    changes: Option<Vec<Change>>,
}

#[derive(Deserialize)]
struct Merge {
    files: Option<Vec<Fetched>>,
    /// The time the other devices' clocks are held against.
    now: i64,
    /// Also count what the library would hold afterwards. The app then rolls the merge back.
    #[serde(default)]
    dry_run: bool,
    device: String,
}

fn corrupt(what: String) -> Error {
    Error {
        code: "corrupt",
        message: what,
    }
}

fn merge(tx: &mut Tx, p: Merge) -> Res {
    let mut names = BTreeMap::new();
    let mut touched = BTreeSet::new();
    let (mut created, mut gone) = (HashSet::new(), HashSet::new());
    let (mut max_hlc, mut max_own) = (String::new(), String::new());
    let mut applied: BTreeMap<String, u64> = BTreeMap::new();
    let mut new_changes = 0;
    for f in p.files.unwrap_or_default() {
        let file = if f.snapshot {
            format!("{}/snap-{:08}.snap", f.device, f.seq)
        } else {
            format!("{}/{:08}.chg", f.device, f.seq)
        };
        let body: Body = serde_json::from_value(f.body).map_err(|_| corrupt(file.clone()))?;
        let name = body
            .device_name
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| f.device.clone());
        names.insert(f.device.clone(), name.clone());
        ensure_device(tx, &f.device, &name)?;
        for (id, name) in body.devices.unwrap_or_default() {
            ensure_device(tx, &id, &name)?;
        }
        let last = applied.entry(f.device.clone()).or_default();
        *last = (*last).max(f.seq);
        for c in body.changes.unwrap_or_default() {
            if !f.snapshot && c.device != f.device {
                return Err(corrupt(file));
            }
            match clock_millis(&c.hlc) {
                None => return Err(corrupt(file)),
                Some(ms) if ms > p.now + MAX_CLOCK_AHEAD => {
                    return Err(Error {
                        code: "clock_skew",
                        message: name,
                    });
                }
                Some(_) => {}
            }
            ensure_device(tx, &c.device, &c.device)?;
            if per_device(&c.object_type, &c.object_id) {
                continue; // another device's paths and settings are not ours to apply
            }
            let object = (c.object_type.clone(), c.object_id.clone());
            match c.op.as_str() {
                "create" => {
                    created.insert(object.clone());
                }
                "delete" => {
                    gone.insert(object.clone());
                }
                _ => {}
            }
            let (hlc, own) = (c.hlc.clone(), c.device == p.device);
            let refused = |why: String| corrupt(format!("{file}: {why}"));
            if [&c.id, &c.device, &c.object_type, &c.object_id]
                .iter()
                .any(|s| s.is_empty())
            {
                return Err(refused("incomplete change record".into()));
            }
            // A change that names an unknown table comes from a newer OpenGlossa, and applying
            // part of it would lose data.
            let unknown = format!(
                "change {} is for {:?}, which this version of OpenGlossa does not have",
                c.id, c.object_type
            );
            if local_only_table(&c.object_type) {
                return Err(refused(unknown));
            }
            let table = tx
                .store_table(&c.object_type)
                .map_err(|_| refused(unknown))?;
            if store::insert(tx.conn(), &table, c).map_err(|e| refused(e.to_string()))? {
                new_changes += 1;
                touched.insert(object);
            }
            if hlc > max_hlc {
                max_hlc = hlc.clone();
            }
            if own && hlc > max_own {
                max_own = hlc;
            }
        }
    }
    // created, updated, deleted, purged: materialize's outcomes 1 to 4.
    let mut outcomes = [0i64; 5];
    let mut conflicts = 0;
    for (object_type, id) in touched {
        let table = tx.store_table(&object_type)?;
        let text_fields: Vec<String> = TEXT_FIELDS
            .iter()
            .filter(|(t, _)| *t == object_type)
            .flat_map(|(_, f)| f.iter().map(|f| f.to_string()))
            .collect();
        let merged = store::materialize(tx.conn(), &table, &id, &text_fields, tx.ctx.now)
            .map_err(|e| Error::from(format!("merging {object_type} {id}: {e}")))?;
        if let Some(n) = outcomes.get_mut(merged["outcome"].as_u64().unwrap_or(0) as usize) {
            *n += 1;
        }
        conflicts += merged["conflicts"]
            .as_array()
            .map_or(0, |c| c.iter().filter(|c| c["new"] == true).count());
    }
    let mut out = Map::new();
    if p.dry_run {
        out.insert("counts".into(), json!(count_objects(tx)?));
    } else {
        for (device, seq) in applied {
            set_state(tx, &format!("{STATE_APPLIED}{device}"), &seq.to_string())?;
        }
        if !max_own.is_empty() && max_own > state(tx, STATE_EXPORTED)? {
            set_state(tx, STATE_EXPORTED, &max_own)?;
        }
    }
    let mut in_folder: BTreeMap<&str, i64> = BTreeMap::new();
    for (object_type, _) in created.difference(&gone) {
        *in_folder.entry(object_type).or_default() += 1;
    }
    out.insert("in_folder".into(), json!(in_folder));
    out.insert("names".into(), json!(names));
    out.insert("max_hlc".into(), max_hlc.into());
    out.insert(
        "sum".into(),
        json!({"changes": new_changes, "created": outcomes[1], "updated": outcomes[2],
            "deleted": outcomes[3], "purged": outcomes[4], "conflicts": conflicts}),
    );
    Ok(Json::Object(out))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Params {
    device: String,
    devices: Option<Vec<String>>,
    after: String,
    limit: i64,
    /// The number of the last file this device has in the synced copy.
    top: u64,
    seq: u64,
    object_type: String,
    object_id: String,
}

pub(super) fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    if name == "sync.merge" {
        return merge(tx, params(p)?);
    }
    let p: Params = if p.is_null() {
        Params::default()
    } else {
        params(p)?
    };
    match name {
        "sync.per_device" => Ok(json!(per_device(&p.object_type, &p.object_id))),
        "sync.changes" => Ok(json!(local_changes(tx, &p.device, &p.after, p.limit)?)),
        "sync.snapshot_changes" => Ok(json!(snapshot_changes(tx)?)),
        "sync.count_changes" => {
            let q = format!(
                "SELECT COUNT(*) AS n FROM changes WHERE device_id = ? AND hlc > ? AND {SYNCABLE}"
            );
            let row = tx.first(&q, &[text(&p.device), text(&p.after)])?;
            Ok(json!(row.map_or(0, |r| int(&r, "n"))))
        }
        "sync.count_objects" => Ok(json!(count_objects(tx)?)),
        // What reading the synced copy needs to know of this library.
        "sync.applied" => {
            let mut cursors = BTreeMap::new();
            for d in p.devices.unwrap_or_default() {
                let n = cursor(tx, &d)?;
                cursors.insert(d, n);
            }
            Ok(json!({"schema": schema(tx)?, "cursors": cursors}))
        }
        // Where to carry on sending from. A synced copy that lost files this device had written
        // (a restored folder) gets them all again.
        "sync.push_start" => {
            if cursor(tx, &p.device)? > p.top {
                set_state(tx, STATE_EXPORTED, "")?;
                set_state(
                    tx,
                    &format!("{STATE_APPLIED}{}", p.device),
                    &p.top.to_string(),
                )?;
            }
            Ok(json!(state(tx, STATE_EXPORTED)?))
        }
        // The next change file: none when count is 0.
        "sync.outgoing" => {
            let list = local_changes(tx, &p.device, &p.after, p.limit)?;
            let last = list.last().map_or("", |c| c.hlc.as_str()).to_string();
            let purge = list.iter().any(|c| c.op == "delete" && c.field == "purge");
            Ok(json!({"count": list.len(), "last": last, "purge": purge,
                "body": body(tx, "change", &p.device, p.seq, &list)?}))
        }
        "sync.pushed" => {
            set_state(tx, STATE_EXPORTED, &p.after)?;
            set_state(
                tx,
                &format!("{STATE_APPLIED}{}", p.device),
                &p.seq.to_string(),
            )?;
            Ok(Json::Null)
        }
        "sync.marker" => body(tx, "join", &p.device, 0, &[]),
        "sync.snapshot" => {
            let list = snapshot_changes(tx)?;
            let mut out = body(tx, "snapshot", &p.device, p.seq, &list)?;
            let devices: BTreeMap<String, String> = tx
                .query("SELECT id, name FROM devices", &[])?
                .iter()
                .map(|r| (string(r, "id"), string(r, "name")))
                .collect();
            out["devices"] = json!(devices);
            Ok(out)
        }
        _ => Err(format!("core: no command {name}").into()),
    }
}
