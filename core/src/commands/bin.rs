//! The bin (internal/folder): deleted folders, notes, documents, lists, reading plans, collections
//! and books removed from the library, which can be brought back or deleted for good.

use super::folder::{ids, marks, values};
use super::tx::{by_id, int, row, string, text};
use super::{Res, Tx, bad_params, not_found, params};
use crate::store::{Row, Val};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::{BTreeSet, HashMap};

/// The table each kind of thing in the bin lives in.
fn table_of(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "folder" => "folders",
        "note" => "notes",
        "document" => "documents",
        "list" => "lists",
        "plan" => "reading_plans",
        "collection" => "collections",
        "book" => "items",
        _ => return None,
    })
}

/// Whether this kind of row carries a deletion batch.
fn has_batch(kind: &str) -> bool {
    matches!(kind, "folder" | "note" | "document" | "collection")
}

/// The condition that row c was deleted together with row p: the same deletion batch or, for rows
/// deleted before batches existed (no batch on p), a deleted_at no earlier than p's.
fn with(c: &str, p: &str) -> String {
    format!(
        "({c}.deleted_at IS NOT NULL AND ({p}.deletion_batch IS NOT NULL AND {c}.deletion_batch = {p}.deletion_batch OR {p}.deletion_batch IS NULL AND {c}.deleted_at >= {p}.deleted_at))"
    )
}

/// Everything in the bin. Things inside a deleted folder are listed with the folder, not alone.
fn union() -> String {
    let sub = with("s", "f");
    let within = format!(
        "(SELECT f.id UNION SELECT s.id FROM folders s WHERE s.parent_id = f.id AND {sub})"
    );
    format!(
        "
SELECT 'folder' AS kind, f.id AS id, f.name AS title, '' AS sort, f.deleted_at AS at,
	(SELECT COUNT(*) FROM folders s WHERE s.parent_id = f.id AND {sub}) AS folders,
	(SELECT COUNT(*) FROM notes n WHERE {notes} AND n.folder_id IN
		{within}) AS notes,
	(SELECT COUNT(*) FROM documents d WHERE {documents} AND d.folder_id IN
		{within}) AS documents
	FROM folders f LEFT JOIN folders p ON p.id = f.parent_id
	WHERE f.deleted_at IS NOT NULL AND (p.id IS NULL OR p.deleted_at IS NULL)
UNION ALL
SELECT 'note', n.id, COALESCE(n.title, ''), '', n.deleted_at, 0, 0, 0
	FROM notes n LEFT JOIN folders f ON f.id = n.folder_id
	WHERE n.deleted_at IS NOT NULL AND (f.id IS NULL OR f.deleted_at IS NULL)
UNION ALL
SELECT 'document', d.id, d.title, d.kind, d.deleted_at, 0, 0, 0
	FROM documents d LEFT JOIN folders f ON f.id = d.folder_id
	WHERE d.deleted_at IS NOT NULL AND (f.id IS NULL OR f.deleted_at IS NULL)
UNION ALL
SELECT 'list', l.id, l.name, l.kind, l.deleted_at, 0, 0, 0 FROM lists l WHERE l.deleted_at IS NOT NULL
UNION ALL
SELECT 'plan', p.id, p.name, '', p.deleted_at, 0, 0, 0 FROM reading_plans p WHERE p.deleted_at IS NOT NULL
UNION ALL
SELECT 'collection', c.id, c.name, '', c.deleted_at, 0, 0, 0
	FROM collections c LEFT JOIN collections p ON p.id = c.parent_id
	WHERE c.deleted_at IS NOT NULL AND (p.id IS NULL OR p.deleted_at IS NULL)
UNION ALL
SELECT 'book', i.id, i.title, '', i.deleted_at, 0, 0, 0 FROM items i
	WHERE i.deleted_at IS NOT NULL AND EXISTS (SELECT 1 FROM ignored_files g WHERE g.item_id = i.id)
",
        notes = with("n", "f"),
        documents = with("d", "f"),
    )
}

/// When a row in the bin was deleted and, if it has one, which deletion batch it went with (ADR
/// 0015).
struct Deletion {
    at: i64,
    batch: String,
}

impl Deletion {
    /// The condition that a row went with this deletion, and its argument.
    fn together(&self) -> (&'static str, Val) {
        if self.batch.is_empty() {
            ("deleted_at >= ?", Val::Int(self.at))
        } else {
            ("deletion_batch = ?", text(&self.batch))
        }
    }

    /// The opposite: not deleted with this deletion (a live row counts as apart).
    fn apart(&self) -> (&'static str, Val) {
        if self.batch.is_empty() {
            ("(deleted_at IS NULL OR deleted_at < ?)", Val::Int(self.at))
        } else {
            (
                "(deleted_at IS NULL OR COALESCE(deletion_batch, '') <> ?)",
                text(&self.batch),
            )
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Params {
    kind: String,
    id: String,
    limit: i64,
    offset: i64,
    after_deleted_at: i64,
    after_id: String,
}

/// A row in the bin and its deletion.
fn deleted(tx: &mut Tx, kind: &str, id: &str) -> Res<Deletion> {
    let Some(table) = table_of(kind) else {
        return Err(bad_params(
            "kind must be folder, note, document, list, plan, collection or book",
        ));
    };
    let batch = if has_batch(kind) {
        "deletion_batch"
    } else {
        "NULL"
    };
    let found = tx.first(
        &format!("SELECT deleted_at AS at, {batch} AS batch FROM {table} WHERE id = ?"),
        &[text(id)],
    )?;
    let Some(r) = found else {
        return Err(not_found(format!("no {kind} {id}")));
    };
    if matches!(r.value("at"), Val::Null) {
        return Err(bad_params(format!("{kind} {id} is not in the bin")));
    }
    Ok(Deletion {
        at: int(&r, "at"),
        batch: string(&r, "batch"),
    })
}

/// What was deleted with a folder: its subfolders, and the notes and documents in it or them.
fn folder_contents(
    tx: &mut Tx,
    id: &str,
    d: &Deletion,
) -> Res<(Vec<String>, Vec<String>, Vec<String>)> {
    let (cond, arg) = d.together();
    let subs = ids(
        tx,
        &format!("SELECT id FROM folders WHERE parent_id = ? AND {cond}"),
        &[text(id), arg.clone()],
    )?;
    let mut all = vec![id.to_string()];
    all.extend(subs.iter().cloned());
    let mut args = values(&all);
    args.push(arg);
    let mut within = |table: &str| {
        let sql = format!(
            "SELECT id FROM {table} WHERE folder_id IN ({}) AND {cond}",
            marks(&all)
        );
        ids(tx, &sql, &args)
    };
    let notes = within("notes")?;
    let documents = within("documents")?;
    Ok((subs, notes, documents))
}

/// The collections inside one that were deleted with it, at any depth, parents before children.
fn collection_contents(tx: &mut Tx, id: &str, d: &Deletion) -> Res<Vec<String>> {
    let (cond, arg) = d.together();
    let mut out = Vec::new();
    let mut next = vec![id.to_string()];
    while !next.is_empty() {
        let mut args = values(&next);
        args.push(arg.clone());
        let sql = format!(
            "SELECT id FROM collections WHERE parent_id IN ({}) AND {cond}",
            marks(&next)
        );
        next = ids(tx, &sql, &args)?;
        out.extend(next.iter().cloned());
    }
    Ok(out)
}

fn list(tx: &mut Tx, p: Params) -> Res {
    let limit = if p.limit <= 0 { 500 } else { p.limit };
    let cursor = i64::from(p.after_deleted_at != 0);
    // The next page is "older than the last row shown": deleted time, then id as the tiebreak, so
    // a bin that changes between two loads never repeats or skips a row.
    let sql = format!(
        "SELECT * FROM ({}) WHERE (? = 0 OR at < ? OR (at = ? AND id > ?)) ORDER BY at DESC, id LIMIT ? OFFSET ?",
        union()
    );
    let rows = tx.query(
        &sql,
        &[
            Val::Int(cursor),
            Val::Int(p.after_deleted_at),
            Val::Int(p.after_deleted_at),
            text(&p.after_id),
            Val::Int(limit),
            Val::Int(p.offset),
        ],
    )?;
    let mut out = Vec::new();
    for r in &rows {
        let (kind, id) = (string(r, "kind"), string(r, "id"));
        let mut collections = 0;
        if kind == "collection" {
            let d = deleted(tx, &kind, &id)?;
            collections = collection_contents(tx, &id, &d)?.len();
        }
        out.push(
            json!({"kind": kind, "id": id, "title": string(r, "title"), "sort": string(r, "sort"),
            "deleted_at": int(r, "at"), "folders": int(r, "folders"), "notes": int(r, "notes"),
            "documents": int(r, "documents"), "collections": collections}),
        );
    }
    Ok(Json::Array(out))
}

/// What a restore or a purge touched.
#[derive(Serialize, Default)]
struct Counts {
    folders: usize,
    notes: usize,
    documents: usize,
    lists: usize,
    plans: usize,
    collections: usize,
    books: usize,
}

fn counted(c: Counts) -> Res {
    Ok(serde_json::to_value(c)?)
}

/// The places of the files of a book in the bin: its ignored_files rows, which keep the scan from
/// adding them again.
fn removed_book(tx: &mut Tx, id: &str) -> Res<Vec<Row>> {
    let Some(item) = tx.first(
        "SELECT deleted_at AS at FROM items WHERE id = ?",
        &[text(id)],
    )?
    else {
        return Err(not_found(format!("no book {id}")));
    };
    let places = tx.query(
        "SELECT folder_id, rel_path FROM ignored_files WHERE item_id = ?",
        &[text(id)],
    )?;
    if matches!(item.value("at"), Val::Null) || places.is_empty() {
        return Err(bad_params(format!("book {id} is not in the bin")));
    }
    Ok(places)
}

fn restore_book(tx: &mut Tx, id: &str) -> Res {
    let places = removed_book(tx, id)?;
    let files = ids(
        tx,
        "SELECT f.id FROM files f JOIN ignored_files g ON g.folder_id = f.folder_id AND g.rel_path = f.rel_path
		WHERE f.item_id = ? AND g.item_id = ?",
        &[text(id), text(id)],
    )?;
    let back = row([("deleted_at", Val::Null)]);
    tx.update("items", &by_id(id), &back)?;
    for f in &files {
        tx.update("files", &by_id(f), &back)?;
    }
    for place in &places {
        tx.purge("ignored_files", place)?;
    }
    counted(Counts {
        books: 1,
        ..Counts::default()
    })
}

/// Deletes a removed book for good, with what only it owns. The ignored_files rows stay, so the
/// scan still leaves its files alone.
fn purge_book(tx: &mut Tx, id: &str) -> Res {
    removed_book(tx, id)?;
    let used = tx.first(
        "SELECT (SELECT COUNT(*) FROM anchors WHERE item_id = ?) +
		(SELECT COUNT(*) FROM plan_days WHERE item_id = ?) AS n",
        &[text(id), text(id)],
    )?;
    if used.is_some_and(|r| int(&r, "n") > 0) {
        return Err(bad_params(
            "notes, highlights or reading plans still point to this book; delete those first, or keep the book in the bin",
        ));
    }
    // Each table the book owns rows of, with the columns that make a row's key.
    let owned = [
        ("files", "id"),
        ("item_people", "item_id, person_id, role"),
        ("licences", "id"),
        ("item_facets", "item_id, facet, value"),
        ("collection_items", "collection_id, item_id"),
        ("copy_log", "id"),
        ("shared_files", "id"),
        ("unplaced_highlights", "id"),
        ("annotation_matches", "match_key"),
    ];
    let mut keys = Vec::new();
    for (table, columns) in owned {
        let sql = format!("SELECT {columns} FROM {table} WHERE item_id = ?");
        for key in tx.query(&sql, &[text(id)])? {
            keys.push((table, key));
        }
    }
    for (table, key) in &keys {
        tx.purge(table, key)?;
    }
    tx.purge("items", &by_id(id))?;
    counted(Counts {
        books: 1,
        ..Counts::default()
    })
}

/// Whether a row of table is there and not in the bin.
fn live(tx: &mut Tx, table: &str, id: &str) -> Res<bool> {
    let found = tx.get(table, &by_id(id))?;
    Ok(found.is_some_and(|r| matches!(r.value("deleted_at"), Val::Null)))
}

fn restore(tx: &mut Tx, p: Params) -> Res {
    if p.kind == "book" {
        return restore_book(tx, &p.id);
    }
    let d = deleted(tx, &p.kind, &p.id)?;
    let (mut folders, mut notes, mut documents, mut collections) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    if p.kind == "folder" {
        (folders, notes, documents) = folder_contents(tx, &p.id, &d)?;
    }
    if p.kind == "collection" {
        collections = collection_contents(tx, &p.id, &d)?;
    }
    let table = table_of(&p.kind).unwrap_or_default();
    let Some(cur) = tx.get(table, &by_id(&p.id))? else {
        return Err(not_found(format!("no {} {}", p.kind, p.id)));
    };
    let mut fields = row([("deleted_at", Val::Null)]);
    if has_batch(&p.kind) {
        fields.set("deletion_batch", Val::Null);
    }
    // Something whose folder is still in the bin comes back at the top.
    let holder = match p.kind.as_str() {
        "folder" => Some(("parent_id", "folders")),
        "note" | "document" => Some(("folder_id", "folders")),
        "collection" => Some(("parent_id", "collections")),
        _ => None,
    };
    if let Some((column, holds)) = holder
        && let Val::Text(parent) = cur.value(column)
        && !live(tx, holds, &parent)?
    {
        fields.set(column, Val::Null);
    }
    tx.update(table, &by_id(&p.id), &fields)?;
    let back = row([("deleted_at", Val::Null), ("deletion_batch", Val::Null)]);
    for (table, all) in [
        ("folders", &folders),
        ("notes", &notes),
        ("documents", &documents),
        ("collections", &collections),
    ] {
        for id in all {
            tx.update(table, &by_id(id), &back)?;
        }
    }
    let mut got = Counts {
        folders: folders.len(),
        notes: notes.len(),
        documents: documents.len(),
        collections: collections.len(),
        ..Counts::default()
    };
    match p.kind.as_str() {
        "folder" => got.folders += 1,
        "note" => got.notes += 1,
        "document" => got.documents += 1,
        "list" => got.lists += 1,
        "plan" => got.plans += 1,
        "collection" => got.collections += 1,
        _ => {}
    }
    counted(got)
}

/// Adds to found every anchor a row has pointed to, from its history and its current row.
fn past_anchors(tx: &mut Tx, table: &str, id: &str, found: &mut BTreeSet<String>) -> Res<()> {
    let rows = tx.query(
        "SELECT op, before_json, after_json FROM changes WHERE object_type = ? AND object_id = ?
		AND (field = 'anchor_id' OR op = 'create')",
        &[text(table), text(id)],
    )?;
    for r in &rows {
        let create = string(r, "op") == "create";
        for column in ["before_json", "after_json"] {
            let Val::Text(raw) = r.value(column) else {
                continue;
            };
            let anchor = serde_json::from_str::<Json>(&raw).ok().and_then(|v| {
                let v = if create {
                    v.get("anchor_id")?.clone()
                } else {
                    v
                };
                let s = v.as_str()?;
                (create || !s.is_empty()).then(|| s.to_string())
            });
            found.extend(anchor);
        }
    }
    let cur = tx.first(
        &format!("SELECT anchor_id FROM {table} WHERE id = ?"),
        &[text(id)],
    )?;
    if let Some(Val::Text(a)) = cur.map(|r| r.value("anchor_id")) {
        found.insert(a);
    }
    Ok(())
}

/// The anchors that still exist and that nothing outside the purge points to.
fn unused_anchors(
    tx: &mut Tx,
    places: &BTreeSet<String>,
    notes: &[String],
    entries: &[String],
) -> Res<Vec<String>> {
    let skipping = |rows: &[String]| {
        let mut all = vec![String::new()];
        all.extend(rows.iter().cloned());
        all
    };
    let (notes, entries) = (skipping(notes), skipping(entries));
    let sql = format!(
        "SELECT (SELECT COUNT(*) FROM anchors WHERE id = ?) AS found,
			(SELECT COUNT(*) FROM notes WHERE anchor_id = ? AND id NOT IN ({})) +
			(SELECT COUNT(*) FROM highlights WHERE anchor_id = ?) +
			(SELECT COUNT(*) FROM list_entries WHERE anchor_id = ? AND id NOT IN ({})) AS used",
        marks(&notes),
        marks(&entries)
    );
    let mut out = Vec::new();
    for a in places {
        let mut args = vec![text(a), text(a)];
        args.extend(values(&notes));
        args.extend([text(a), text(a)]);
        args.extend(values(&entries));
        if let Some(r) = tx.first(&sql, &args)?
            && int(&r, "found") == 1
            && int(&r, "used") == 0
        {
            out.push(a.clone());
        }
    }
    Ok(out)
}

/// The rows of a reading plan's days, readings and progress, which go when the plan does.
fn plan_children(tx: &mut Tx, id: &str) -> Res<Vec<(&'static str, Row)>> {
    let mut out = Vec::new();
    for (table, columns) in [
        ("plan_progress", "day_no"),
        ("plan_schedule", "day_no"),
        ("plan_days", "day_no, verse_start"),
    ] {
        let sql = format!("SELECT {columns} FROM {table} WHERE plan_id = ?");
        for r in tx.query(&sql, &[text(id)])? {
            let mut key = row([("plan_id", text(id))]);
            if table == "plan_days" {
                key.set("verse_start", Val::Int(int(&r, "verse_start")));
            }
            key.set("day_no", Val::Int(int(&r, "day_no")));
            out.push((table, key));
        }
    }
    Ok(out)
}

fn purge(tx: &mut Tx, p: Params) -> Res {
    if p.kind == "book" {
        return purge_book(tx, &p.id);
    }
    let d = deleted(tx, &p.kind, &p.id)?;
    let (mut folders, mut notes, mut documents, mut entries) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut lists, mut plans, mut collections) = (Vec::new(), Vec::new(), Vec::new());
    // Rows with keys of their own: a plan's days, a collection's books.
    let mut rows: Vec<(&str, Row)> = Vec::new();
    let one = vec![p.id.clone()];
    match p.kind.as_str() {
        "folder" => {
            let subs;
            (subs, notes, documents) = folder_contents(tx, &p.id, &d)?;
            folders = subs; // subfolders before the folder that holds them
            folders.push(p.id.clone());
        }
        "note" => notes = one,
        "document" => documents = one,
        "plan" => {
            rows = plan_children(tx, &p.id)?;
            plans = one;
        }
        "collection" => {
            let inside = collection_contents(tx, &p.id, &d)?;
            collections = one;
            collections.extend(inside);
            for c in &collections {
                let books = ids(
                    tx,
                    "SELECT item_id FROM collection_items WHERE collection_id = ?",
                    &[text(c)],
                )?;
                for b in books {
                    let key = row([("collection_id", text(c)), ("item_id", text(b))]);
                    rows.push(("collection_items", key));
                }
            }
            // The collections inside go before the one that holds them.
            collections.reverse();
        }
        "list" => {
            entries = ids(
                tx,
                "SELECT id FROM list_entries WHERE list_id = ?",
                &[text(&p.id)],
            )?;
            lists = one;
        }
        _ => {}
    }
    let out = Counts {
        folders: folders.len(),
        notes: notes.len(),
        documents: documents.len(),
        lists: lists.len(),
        plans: plans.len(),
        collections: collections.len(),
        books: 0,
    };

    // A note's tags and every place it was ever attached go with it, as do a list entry's places.
    let mut tags: HashMap<String, Vec<String>> = HashMap::new();
    let mut places = BTreeSet::new();
    for n in &notes {
        let found = ids(
            tx,
            "SELECT tag FROM note_tags WHERE note_id = ?",
            &[text(n)],
        )?;
        tags.insert(n.clone(), found);
        past_anchors(tx, "notes", n, &mut places)?;
    }
    for e in &entries {
        past_anchors(tx, "list_entries", e, &mut places)?;
    }
    let anchors = unused_anchors(tx, &places, &notes, &entries)?;

    // Anything else still filed in a purged folder or collection (deleted on its own before it
    // was) stays, at the top.
    if !collections.is_empty() {
        let sql = format!(
            "SELECT id FROM collections WHERE parent_id IN ({0}) AND id NOT IN ({0})",
            marks(&collections)
        );
        let mut args = values(&collections);
        args.extend(values(&collections));
        for id in ids(tx, &sql, &args)? {
            tx.update("collections", &by_id(&id), &row([("parent_id", Val::Null)]))?;
        }
    }
    if !folders.is_empty() {
        let (cond, arg) = d.apart();
        let mut args = values(&folders);
        args.push(arg);
        let clause = format!(" WHERE folder_id IN ({}) AND {cond}", marks(&folders));
        for table in ["notes", "documents"] {
            for id in ids(tx, &format!("SELECT id FROM {table}{clause}"), &args)? {
                tx.update(table, &by_id(&id), &row([("folder_id", Val::Null)]))?;
            }
        }
    }
    for n in &notes {
        for tag in tags.get(n).into_iter().flatten() {
            tx.purge(
                "note_tags",
                &row([("note_id", text(n)), ("tag", text(tag))]),
            )?;
        }
    }
    for (table, key) in &rows {
        tx.purge(table, key)?;
    }
    // Children first, so no foreign key ever points at a removed row.
    for (table, all) in [
        ("notes", &notes),
        ("documents", &documents),
        ("list_entries", &entries),
        ("lists", &lists),
        ("reading_plans", &plans),
        ("collections", &collections),
        ("folders", &folders),
        ("anchors", &anchors),
    ] {
        for id in all {
            tx.purge(table, &by_id(id))?;
        }
    }
    counted(out)
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    let p: Params = params(p)?;
    match name {
        "bin.list" => list(tx, p),
        "bin.count" => {
            let sql = format!("SELECT COUNT(*) AS n FROM ({})", union());
            let n = tx.first(&sql, &[])?.map_or(0, |r| int(&r, "n"));
            Ok(json!({"count": n}))
        }
        "bin.restore" => restore(tx, p),
        "bin.purge" => purge(tx, p),
        _ => Err(format!("core: no command {name}").into()),
    }
}
