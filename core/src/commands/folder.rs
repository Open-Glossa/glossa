//! The folders that organise the person's own writing (internal/folder). A folder holds notes and
//! documents together and can sit inside one other folder. Deleting a folder puts it in the bin
//! with everything in it; restoring it brings them back together. The bin is in bin.rs.

use super::tx::{by_id, int, nullable, row, string, text};
use super::{Res, Tx, bad_params, not_found, params};
use crate::store::{Row, Val};
use serde::Deserialize;
use serde_json::{Value as Json, json};

const MAX_NAME: usize = 120;

fn clean_name(s: &str) -> Res<String> {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.is_empty() || s.chars().count() > MAX_NAME {
        return Err(bad_params(format!(
            "give the folder a name of up to {MAX_NAME} characters"
        )));
    }
    Ok(s)
}

/// A folder that is not in the bin.
fn live(tx: &mut Tx, id: &str) -> Res<Row> {
    let Some(cur) = tx.get("folders", &by_id(id))? else {
        return Err(not_found(format!("no folder {id}")));
    };
    if !matches!(cur.value("deleted_at"), Val::Null) {
        return Err(not_found(format!("folder {id} is in the bin")));
    }
    Ok(cur)
}

/// Checks that id can hold another folder: folders nest one level.
fn parent_for(tx: &mut Tx, id: &str) -> Res<()> {
    let cur = live(tx, id)?;
    if !matches!(cur.value("parent_id"), Val::Null) {
        return Err(bad_params(format!(
            "folders nest one level: {:?} is already inside another folder",
            string(&cur, "name")
        )));
    }
    Ok(())
}

/// The id column of every row a query finds.
pub fn ids(tx: &mut Tx, sql: &str, args: &[Val]) -> Res<Vec<String>> {
    let rows = tx.query(sql, args)?;
    Ok(rows
        .iter()
        .map(|r| r.0.first().map(|(c, _)| string(r, c)).unwrap_or_default())
        .collect())
}

/// "?,?,?" for the ids.
pub fn marks(ids: &[String]) -> String {
    vec!["?"; ids.len()].join(",")
}

pub fn values(ids: &[String]) -> Vec<Val> {
    ids.iter().map(text).collect()
}

const SELECT: &str =
    "SELECT f.id, f.name, COALESCE(f.parent_id, '') AS parent, f.sort, f.created_at, f.updated_at,
	(SELECT COUNT(*) FROM notes n WHERE n.folder_id = f.id AND n.deleted_at IS NULL) AS notes,
	(SELECT COUNT(*) FROM documents d WHERE d.folder_id = f.id AND d.deleted_at IS NULL) AS documents
	FROM folders f";

fn folders(tx: &mut Tx, clause: &str, args: &[Val]) -> Res<Vec<Json>> {
    let rows = tx.query(&format!("{SELECT} {clause}"), args)?;
    Ok(rows
        .iter()
        .map(|r| {
            json!({"id": string(r, "id"), "name": string(r, "name"), "parent_id": string(r, "parent"),
                "sort": int(r, "sort"), "notes": int(r, "notes"), "documents": int(r, "documents"),
                "created_at": int(r, "created_at"), "updated_at": int(r, "updated_at")})
        })
        .collect())
}

fn get(tx: &mut Tx, id: &str) -> Res {
    folders(tx, "WHERE f.id = ? AND f.deleted_at IS NULL", &[text(id)])?
        .pop()
        .ok_or_else(|| not_found(format!("no folder {id}")))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Params {
    id: String,
    name: String,
    parent_id: String,
    position: Option<i64>,
}

fn create(tx: &mut Tx, p: Params) -> Res {
    let name = clean_name(&p.name)?;
    // One more than the highest among the folders beside it.
    let last = tx.first(
        "SELECT MAX(sort) AS n FROM folders WHERE deleted_at IS NULL AND COALESCE(parent_id, '') = ?",
        &[text(&p.parent_id)],
    )?;
    let sort = match last.map(|r| r.value("n")) {
        Some(Val::Int(n)) => n + 1,
        _ => 0,
    };
    let id = tx.new_id()?;
    if !p.parent_id.is_empty() {
        parent_for(tx, &p.parent_id)?;
    }
    let now = tx.ctx.now;
    let new = row([
        ("id", text(&id)),
        ("name", text(name)),
        ("parent_id", nullable(&p.parent_id)),
        ("sort", Val::Int(sort)),
        ("created_at", Val::Int(now)),
        ("updated_at", Val::Int(now)),
    ]);
    tx.create("folders", &new)?;
    get(tx, &id)
}

fn rename(tx: &mut Tx, p: Params) -> Res {
    let name = clean_name(&p.name)?;
    let cur = live(tx, &p.id)?;
    if string(&cur, "name") != name {
        let now = tx.ctx.now;
        let fields = row([("name", text(name)), ("updated_at", Val::Int(now))]);
        tx.update("folders", &by_id(&p.id), &fields)?;
    }
    get(tx, &p.id)
}

fn move_folder(tx: &mut Tx, p: Params) -> Res {
    if p.parent_id == p.id {
        return Err(bad_params("a folder cannot go inside itself"));
    }
    let children = tx.first(
        "SELECT COUNT(*) AS n FROM folders WHERE parent_id = ? AND deleted_at IS NULL",
        &[text(&p.id)],
    )?;
    if children.is_some_and(|r| int(&r, "n") > 0) && !p.parent_id.is_empty() {
        return Err(bad_params(
            "folders nest one level: move the folders inside this one out first",
        ));
    }
    let mut order = ids(
        tx,
        "SELECT id FROM folders WHERE deleted_at IS NULL AND COALESCE(parent_id, '') = ? AND id <> ?
		ORDER BY sort, name COLLATE NOCASE, id",
        &[text(&p.parent_id), text(&p.id)],
    )?;
    let at = p
        .position
        .and_then(|n| usize::try_from(n).ok())
        .filter(|&n| n < order.len())
        .unwrap_or(order.len());
    order.insert(at, p.id.clone());
    let cur = live(tx, &p.id)?;
    if !p.parent_id.is_empty() {
        parent_for(tx, &p.parent_id)?;
    }
    if string(&cur, "parent_id") != p.parent_id {
        let now = tx.ctx.now;
        let fields = row([
            ("parent_id", nullable(&p.parent_id)),
            ("updated_at", Val::Int(now)),
        ]);
        tx.update("folders", &by_id(&p.id), &fields)?;
    }
    for (i, id) in order.iter().enumerate() {
        tx.update("folders", &by_id(id), &row([("sort", Val::Int(i as i64))]))?;
    }
    get(tx, &p.id)
}

fn delete(tx: &mut Tx, p: Params) -> Res {
    let mut all = vec![p.id.clone()];
    all.extend(ids(
        tx,
        "SELECT id FROM folders WHERE parent_id = ? AND deleted_at IS NULL",
        &[text(&p.id)],
    )?);
    let within = format!("deleted_at IS NULL AND folder_id IN ({})", marks(&all));
    let notes = ids(
        tx,
        &format!("SELECT id FROM notes WHERE {within}"),
        &values(&all),
    )?;
    let documents = ids(
        tx,
        &format!("SELECT id FROM documents WHERE {within}"),
        &values(&all),
    )?;
    // Everything that goes now goes with this one id (ADR 0015).
    let batch = tx.new_id()?;
    live(tx, &p.id)?;
    for (table, gone) in [
        ("folders", &all),
        ("notes", &notes),
        ("documents", &documents),
    ] {
        for id in gone {
            tx.update(table, &by_id(id), &row([("deletion_batch", text(&batch))]))?;
            tx.delete(table, &by_id(id))?;
        }
    }
    Ok(json!({"folders": all.len(), "notes": notes.len(), "documents": documents.len()}))
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    let p: Params = params(p)?;
    match name {
        "folder.create" => create(tx, p),
        "folder.rename" => rename(tx, p),
        "folder.move" => move_folder(tx, p),
        "folder.delete" => delete(tx, p),
        // Top-level folders in order, each followed by its own subfolders in order.
        "folder.list" => Ok(Json::Array(folders(
            tx,
            "LEFT JOIN folders p ON p.id = f.parent_id WHERE f.deleted_at IS NULL
		ORDER BY COALESCE(p.sort, f.sort), COALESCE(p.name, f.name) COLLATE NOCASE, COALESCE(p.id, f.id),
		f.parent_id IS NOT NULL, f.sort, f.name COLLATE NOCASE, f.id",
            &[],
        )?)),
        _ => Err(format!("core: no command {name}").into()),
    }
}
