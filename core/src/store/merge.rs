//! Merging other devices' changes (ADR 0013). Merging is a function of the history alone, so it
//! gives the same result whatever order changes arrived in.

use super::value::{self, Row, Val};
use super::{Conn, Error, Res, Table, insert_row, row};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Serialize, Deserialize, Clone)]
pub struct Change {
    pub id: String,
    pub device: String,
    pub hlc: String,
    pub command: String,
    pub object_type: String,
    pub object_id: String,
    pub op: String,
    #[serde(default)]
    pub field: String,
    #[serde(default)]
    pub before: Json,
    #[serde(default)]
    pub after: Json,
    pub created_at: i64,
}

impl Change {
    fn is_purge(&self) -> bool {
        self.op == "delete" && self.field == "purge"
    }

    fn after_row(&self) -> Option<Row> {
        self.after.as_object().map(Row::from_history)
    }
}

const COLUMNS: &str = "SELECT id, device_id, hlc, command, object_type, object_id, op, field, before_json, after_json, created_at FROM changes";

fn history(conn: &Conn, table: &str, id: &str) -> Res<Vec<Change>> {
    let rows = conn.query(
        &format!("{COLUMNS} WHERE object_type = ? AND object_id = ? ORDER BY hlc, id"),
        &[Val::Text(table.into()), Val::Text(id.into())],
    )?;
    rows.iter()
        .map(|r| {
            let text = |c: &str| match r.value(c) {
                Val::Text(s) => s,
                _ => String::new(),
            };
            let value = |c: &str| match r.value(c) {
                Val::Text(s) => serde_json::from_str(&s).map_err(|e| Error::Other(e.to_string())),
                _ => Ok(Json::Null),
            };
            Ok(Change {
                id: text("id"),
                device: text("device_id"),
                hlc: text("hlc"),
                command: text("command"),
                object_type: text("object_type"),
                object_id: text("object_id"),
                op: text("op"),
                field: text("field"),
                before: value("before_json")?,
                after: value("after_json")?,
                created_at: match r.value("created_at") {
                    Val::Int(i) => i,
                    _ => 0,
                },
            })
        })
        .collect()
}

/// Removes the values from an object's history: what is deleted for good cannot be read back.
pub fn erase(conn: &Conn, table: &str, id: &str) -> Res<()> {
    conn.run(
        "UPDATE changes SET before_json = NULL, after_json = NULL
		WHERE object_type = ? AND object_id = ?",
        &[Val::Text(table.into()), Val::Text(id.into())],
    )?;
    Ok(())
}

/// Adds a received change to the history if it is not there yet, and says whether it was new. One
/// that names an unknown field is refused: it comes from a newer OpenGlossa, and applying part of it
/// would lose data.
pub fn insert(conn: &Conn, table: &Table, mut c: Change) -> Res<bool> {
    let newer = |column: &str| {
        Error::Other(format!(
            "change {} sets {}.{column}, which this version of OpenGlossa does not have",
            c.id, c.object_type
        ))
    };
    match c.op.as_str() {
        "create" => {
            if let Some(m) = c.after.as_object()
                && let Some(column) = m.keys().find(|k| !table.has(k))
            {
                return Err(newer(column));
            }
        }
        "update" => {
            if !table.has(&c.field) || table.is_key(&c.field) {
                return Err(newer(&c.field));
            }
        }
        "delete" => {}
        op => {
            return Err(Error::Other(format!(
                "change {} has an unknown kind {op:?}",
                c.id
            )));
        }
    }
    table
        .parse_object_id(&c.object_id)
        .map_err(|e| Error::Other(format!("change {}: {e}", c.id)))?;
    let key = [
        Val::Text(c.object_type.clone()),
        Val::Text(c.object_id.clone()),
    ];
    let purged = !conn
        .query(
            "SELECT 1 FROM changes WHERE object_type = ? AND object_id = ?
		AND op = 'delete' AND field = 'purge' LIMIT 1",
            &key,
        )?
        .is_empty();
    let is_purge = c.is_purge();
    if purged || is_purge {
        (c.before, c.after) = (Json::Null, Json::Null);
    }
    let text = |v: &Json| {
        if v.is_null() {
            Val::Null
        } else {
            Val::Text(value::text(v))
        }
    };
    let added = conn.run(
        "INSERT OR IGNORE INTO changes
		(id, device_id, hlc, command, object_type, object_id, op, field, before_json, after_json, created_at)
		VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        &[
            Val::Text(c.id.clone()),
            Val::Text(c.device.clone()),
            Val::Text(c.hlc.clone()),
            Val::Text(c.command.clone()),
            key[0].clone(),
            key[1].clone(),
            Val::Text(c.op.clone()),
            if c.field.is_empty() {
                Val::Null
            } else {
                Val::Text(c.field.clone())
            },
            text(&c.before),
            text(&c.after),
            Val::Int(c.created_at),
        ],
    )?;
    if added == 0 {
        return Ok(false);
    }
    if is_purge {
        erase(conn, &c.object_type, &c.object_id)?;
    }
    Ok(true)
}

/// Brings an object to the state its whole history gives: the latest change to each field wins, a
/// delete is a tombstone, a purge removes the row. Concurrent edits of a text field are kept as
/// conflicts. The reply is {"outcome": n, "conflicts": [...]}; the numbers are store.Outcome's.
pub fn materialize(conn: &Conn, table: &Table, id: &str, text: &[String], now: i64) -> Res<Json> {
    const UNCHANGED: u8 = 0;
    const CREATED: u8 = 1;
    const UPDATED: u8 = 2;
    const DELETED: u8 = 3;
    const PURGED: u8 = 4;
    let reply =
        |outcome: u8, conflicts: Vec<Json>| Ok(json!({"outcome": outcome, "conflicts": conflicts}));

    let key = table.parse_object_id(id)?;
    let changes = history(conn, &table.name, id)?;
    let current = row(conn, table, &key)?;
    let (clause, args) = table.key_clause(&key);
    let delete = format!("DELETE FROM {} WHERE {clause}", table.name);
    if changes.iter().any(Change::is_purge) {
        if current.is_some() {
            conn.run(&delete, &args)?;
            return reply(PURGED, vec![]);
        }
        return reply(UNCHANGED, vec![]);
    }

    let has_create = changes.iter().any(|c| c.op == "create");
    let mut merged: Option<Row> = if has_create { None } else { current.clone() };
    // The change that gave each field its present value.
    let mut set_by: HashMap<String, usize> = HashMap::new();
    let mut conflicts = Vec::new();
    let mut kept = HashSet::new();
    for (i, c) in changes.iter().enumerate() {
        match c.op.as_str() {
            "create" => {
                let new = c.after_row().unwrap_or_default();
                for (f, _) in &new.0 {
                    set_by.insert(f.clone(), i);
                }
                merged = Some(new);
            }
            "update" => {
                let Some(r) = merged.as_mut() else { continue };
                if text.contains(&c.field)
                    && !c.before.is_null()
                    && let Some(&p) = set_by.get(&c.field)
                {
                    let prev = &changes[p];
                    let lost = r.value(&c.field);
                    if prev.device != c.device && !Val::from_json(&c.before).same(&lost) {
                        conflicts.push(record(conn, table, id, prev, c, &lost, now)?);
                        kept.insert(format!("{}:{}", prev.id, c.id));
                    }
                }
                r.set(&c.field, Val::from_json(&c.after));
                set_by.insert(c.field.clone(), i);
            }
            "delete" => {
                if !table.soft {
                    merged = None;
                } else if let Some(r) = merged.as_mut() {
                    r.set("deleted_at", Val::Int(c.created_at));
                    set_by.insert("deleted_at".into(), i);
                }
            }
            _ => {}
        }
    }

    if !text.is_empty() {
        // Conflicts are a function of the whole history: drop any recorded from a partial view.
        let recorded = conn.query(
            "SELECT id FROM sync_conflicts WHERE object_type = ? AND object_id = ?",
            &[Val::Text(table.name.clone()), Val::Text(id.into())],
        )?;
        for r in recorded {
            let Val::Text(stale) = r.value("id") else {
                continue;
            };
            if !kept.contains(&stale) {
                conn.run(
                    "DELETE FROM sync_conflicts WHERE id = ?",
                    &[Val::Text(stale)],
                )?;
            }
        }
    }

    match (merged, current) {
        (None, None) => reply(UNCHANGED, conflicts),
        (None, Some(_)) => {
            conn.run(&delete, &args)?;
            reply(DELETED, conflicts)
        }
        (Some(mut new), None) => {
            for c in &table.pk {
                if new.get(c).is_none() {
                    new.set(c, key.value(c));
                }
            }
            insert_row(conn, &table.name, &new)?;
            let gone = table.soft && new.value("deleted_at") != Val::Null;
            reply(if gone { DELETED } else { CREATED }, conflicts)
        }
        (Some(new), Some(current)) => {
            let mut outcome = UNCHANGED;
            let mut changed = false;
            for (c, v) in &new.0 {
                let old = current.value(c);
                // Two deletion times both set count as the same: the moment is not worth rewriting.
                let same =
                    (c == "deleted_at" && old != Val::Null && *v != Val::Null) || old.same(v);
                if table.is_key(c) || !table.has(c) || same {
                    continue;
                }
                let mut with = args.clone();
                with.insert(0, v.clone());
                conn.run(
                    &format!("UPDATE {} SET {c} = ? WHERE {clause}", table.name),
                    &with,
                )?;
                changed = true;
                if c == "deleted_at" && old == Val::Null {
                    outcome = DELETED;
                }
            }
            if changed && outcome != DELETED {
                outcome = UPDATED;
            }
            reply(outcome, conflicts)
        }
    }
}

fn record(
    conn: &Conn,
    table: &Table,
    id: &str,
    loser: &Change,
    winner: &Change,
    lost: &Val,
    now: i64,
) -> Res<Json> {
    let name = conn
        .query(
            "SELECT name FROM devices WHERE id = ?",
            &[Val::Text(loser.device.clone())],
        )?
        .first()
        .map(|r| r.value("name"));
    let name = match name {
        Some(Val::Text(n)) if !n.is_empty() => n,
        _ => loser.device.clone(),
    };
    let lost = match lost {
        Val::Null => Val::Null,
        v => Val::Text(value::text(&v.json())),
    };
    let added = conn.run(
        "INSERT OR IGNORE INTO sync_conflicts
		(id, object_type, object_id, field, loser_change_id, loser_device, loser_value, winner_change_id, note, created_at)
		VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        &[
            Val::Text(format!("{}:{}", loser.id, winner.id)),
            Val::Text(table.name.clone()),
            Val::Text(id.into()),
            Val::Text(winner.field.clone()),
            Val::Text(loser.id.clone()),
            Val::Text(loser.device.clone()),
            lost,
            Val::Text(winner.id.clone()),
            Val::Text(format!("Changed on {name} too")),
            Val::Int(now),
        ],
    )?;
    Ok(json!({"field": winner.field, "loser": loser, "winner": winner, "new": added > 0}))
}

/// A compact set of changes that rebuilds the current state on a device that has none: for each
/// object its create, the latest change to each field, and its latest delete or purge. The input is
/// sorted by object and clock, the output by clock.
pub fn compact(changes: &[Change]) -> Json {
    let mut out: Vec<Change> = Vec::new();
    for object in
        changes.chunk_by(|a, b| a.object_type == b.object_type && a.object_id == b.object_id)
    {
        let (mut create, mut delete, mut purged) = (None, None, false);
        let mut latest: BTreeMap<&str, &Change> = BTreeMap::new();
        for c in object {
            match c.op.as_str() {
                "create" => create = Some(c),
                "update" => {
                    latest.insert(&c.field, c);
                }
                "delete" => {
                    delete = Some(c);
                    purged |= c.is_purge();
                }
                _ => {}
            }
        }
        out.extend(create.cloned());
        // A purged object keeps only its create (already erased) and the purge.
        if !purged {
            out.extend(latest.values().map(|&u| {
                let mut u = u.clone();
                // Without the value before, the gap is not mistaken for a text conflict.
                u.before = Json::Null;
                u
            }));
        }
        out.extend(delete.cloned());
    }
    out.sort_by(|a, b| a.hlc.cmp(&b.hlc));
    json!(out)
}

/// The row as it was just after the change, or null if the object did not exist then. The reply is
/// {"found": bool, "row": ...}.
pub fn replay(history: &[Change], change: &str) -> Json {
    let mut state: Option<Row> = None;
    for c in history {
        match c.op.as_str() {
            "create" => state = c.after_row(),
            "update" => {
                if let Some(r) = state.as_mut() {
                    r.set(&c.field, Val::from_json(&c.after));
                }
            }
            "delete" => state = None,
            _ => {}
        }
        if c.id == change {
            return json!({"found": true, "row": state.map(|r| r.wire())});
        }
    }
    json!({"found": false})
}
