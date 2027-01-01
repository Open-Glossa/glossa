//! What a scan of a library folder records, and the folders themselves. Walking the disk, hashing
//! files and finding folders that have moved are still done by the app.

use super::{BATCH, marks};
use crate::bookmeta::{Meta, sort_name};
use crate::commands::tx::{Tx, by_id, int, nullable, row, string, text};
use crate::commands::{Res, params};
use crate::store::{Row, Val};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::HashMap;

/// A files row, as far as scanning needs it.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
struct FileRow {
    id: String,
    item_id: String,
    sha: String,
    deleted: bool,
}

/// A file that was read: new, or possibly changed.
#[derive(Deserialize)]
struct Job {
    rel: String,
    format: String,
    size: i64,
    sha: String,
    /// For a new file, what it says about itself.
    #[serde(default)]
    meta: Option<Meta>,
    #[serde(default)]
    known: Option<FileRow>,
}

#[derive(Deserialize)]
struct Apply {
    folder_id: String,
    jobs: Vec<Job>,
    /// Files that are no longer where they were, by what they hold: a new file holding the same
    /// was moved.
    #[serde(default)]
    gone: HashMap<String, Vec<FileRow>>,
}

#[derive(Default, Serialize)]
struct Applied {
    added: usize,
    changed: usize,
    unchanged: usize,
    moved: usize,
    restored: usize,
    new_ids: Vec<String>,
    gone: HashMap<String, Vec<FileRow>>,
}

fn restore_item(tx: &mut Tx, id: &str) -> Res<()> {
    let Some(item) = tx.get("items", &by_id(id))? else {
        return Err(crate::commands::not_found("items: not found"));
    };
    if matches!(item.value("deleted_at"), Val::Null) {
        return Ok(());
    }
    let fields = row([
        ("deleted_at", Val::Null),
        ("updated_at", Val::Int(tx.ctx.now)),
    ]);
    tx.update("items", &by_id(id), &fields)
}

/// The id of the person with this name, who is created if there is none.
fn person_id(tx: &mut Tx, name: &str, sort: &str) -> Res<String> {
    let sql = "SELECT MIN(id) AS id FROM people WHERE name = ?";
    if let Some(r) = tx.first(sql, &[text(name)])? {
        let id = string(&r, "id");
        if !id.is_empty() {
            return Ok(id);
        }
    }
    let id = tx.new_id()?;
    let sort = match sort {
        "" => sort_name(name),
        s => s.to_string(),
    };
    let person = row([
        ("id", text(&id)),
        ("name", text(name)),
        ("sort_name", text(sort)),
    ]);
    tx.create("people", &person)?;
    Ok(id)
}

fn create_item(tx: &mut Tx, folder: &str, job: &Job) -> Res<String> {
    let blank = Meta::default();
    let m = job.meta.as_ref().unwrap_or(&blank);
    let (id, now) = (tx.new_id()?, tx.ctx.now);
    let year = if m.year == 0 {
        Val::Null
    } else {
        Val::Int(m.year)
    };
    let item = row([
        ("id", text(&id)),
        ("kind", text("book")),
        ("title", text(&m.title)),
        ("subtitle", nullable(&m.subtitle)),
        ("language", nullable(&m.language)),
        ("year", year),
        ("publisher", nullable(&m.publisher)),
        ("series", nullable(&m.series)),
        ("series_no", nullable(&m.series_no)),
        ("isbn", nullable(&m.isbn)),
        ("source", text("import")),
        ("created_at", Val::Int(now)),
        ("updated_at", Val::Int(now)),
    ]);
    tx.create("items", &item)?;
    let file = row([
        ("id", text(tx.new_id()?)),
        ("item_id", text(&id)),
        ("folder_id", text(folder)),
        ("rel_path", text(&job.rel)),
        ("format", text(&job.format)),
        ("size_bytes", Val::Int(job.size)),
        ("sha256", text(&job.sha)),
    ]);
    tx.create("files", &file)?;
    for (position, p) in m.people.iter().enumerate() {
        let person = person_id(tx, &p.name, &p.sort_name)?;
        let credit = row([
            ("item_id", text(&id)),
            ("person_id", text(person)),
            ("role", text(&p.role)),
            ("position", Val::Int(position as i64)),
        ]);
        tx.create("item_people", &credit)?;
    }
    let subjects = m.subjects.iter().map(|s| ("subject", s.as_str()));
    let rights = (!m.rights.is_empty()).then_some(("rights", m.rights.as_str()));
    for (facet, value) in subjects.chain(rights) {
        let facet = row([
            ("item_id", text(&id)),
            ("facet", text(facet)),
            ("value", text(value)),
            ("origin", text("metadata")),
        ]);
        tx.create("item_facets", &facet)?;
    }
    Ok(id)
}

fn apply(tx: &mut Tx, p: Apply) -> Res {
    let mut out = Applied {
        gone: p.gone,
        ..Applied::default()
    };
    for job in &p.jobs {
        let Some(known) = &job.known else {
            let moved = out
                .gone
                .get_mut(&job.sha)
                .filter(|rows| !rows.is_empty() && !job.sha.is_empty())
                .map(|rows| rows.remove(0));
            match moved {
                Some(file) => {
                    out.moved += 1;
                    let fields = row([("rel_path", text(&job.rel))]);
                    tx.update("files", &by_id(&file.id), &fields)?;
                }
                None => {
                    out.new_ids.push(create_item(tx, &p.folder_id, job)?);
                    out.added += 1;
                }
            }
            continue;
        };
        let mut fields = vec![("size_bytes", Val::Int(job.size))];
        if known.deleted {
            fields.push(("deleted_at", Val::Null));
            out.restored += 1;
            restore_item(tx, &known.item_id)?;
        } else if job.sha != known.sha {
            out.changed += 1;
        } else {
            out.unchanged += 1;
        }
        if job.sha != known.sha {
            fields.push(("sha256", text(&job.sha)));
            fields.push(("indexed_at", Val::Null));
        }
        let mut set = Row::default();
        for (column, value) in fields {
            set.set(column, value);
        }
        tx.update("files", &by_id(&known.id), &set)?;
    }
    Ok(json!(out))
}

#[derive(Deserialize)]
struct Files {
    files: Vec<FileRow>,
}

/// Soft-deletes files, and their books when no other live file remains. Returns how many books.
fn delete_files(tx: &mut Tx, p: Files) -> Res {
    let mut live: HashMap<String, i64> = HashMap::new();
    for batch in p.files.chunks(BATCH) {
        let ids: Vec<&str> = batch.iter().map(|f| f.item_id.as_str()).collect();
        let (marks, args) = marks(&ids);
        let sql = format!(
            "SELECT item_id, COUNT(*) AS n FROM files WHERE deleted_at IS NULL AND item_id IN ({marks}) GROUP BY item_id"
        );
        for r in tx.query(&sql, &args)? {
            live.insert(string(&r, "item_id"), int(&r, "n"));
        }
    }
    let mut items = 0;
    for file in &p.files {
        tx.delete("files", &by_id(&file.id))?;
        let left = live.entry(file.item_id.clone()).or_default();
        *left -= 1;
        if *left == 0 {
            tx.delete("items", &by_id(&file.item_id))?;
            items += 1;
        }
    }
    Ok(items.into())
}

#[derive(Deserialize)]
struct Scanned {
    folder_id: String,
    setting: String,
    dir: String,
    start: i64,
}

fn put_setting(tx: &mut Tx, key: &str, value: String) -> Res<()> {
    let at = row([("key", text(key))]);
    if tx.get("settings", &at)?.is_some() {
        tx.update("settings", &at, &row([("value_json", text(value))]))
    } else {
        tx.create(
            "settings",
            &row([("key", text(key)), ("value_json", text(value))]),
        )
    }
}

/// Records that a scan of a folder, which began at `start`, is complete.
fn scanned(tx: &mut Tx, p: Scanned) -> Res {
    put_setting(tx, &p.setting, p.start.to_string())?;
    seen(
        tx,
        Seen {
            id: p.folder_id,
            path: p.dir,
            at: p.start,
        },
    )
}

#[derive(Deserialize)]
struct Seen {
    id: String,
    path: String,
    at: i64,
}

/// Records where a folder was found.
fn seen(tx: &mut Tx, p: Seen) -> Res {
    let fields = row([
        ("path_on_volume", text(p.path)),
        ("last_seen_at", Val::Int(p.at)),
    ]);
    tx.update("library_folders", &by_id(&p.id), &fields)?;
    Ok(Json::Null)
}

#[derive(Deserialize)]
struct Folder {
    /// The folder's row, when it was a library folder before and comes back.
    #[serde(default)]
    id: String,
    label: String,
    marker_id: String,
    path: String,
}

fn add_folder(tx: &mut Tx, p: Folder) -> Res {
    let now = Val::Int(tx.ctx.now);
    if !p.id.is_empty() {
        let fields = row([
            ("label", text(p.label)),
            ("path_on_volume", text(p.path)),
            ("last_seen_at", now),
            ("deleted_at", Val::Null),
        ]);
        tx.update("library_folders", &by_id(&p.id), &fields)?;
        return Ok(p.id.into());
    }
    let id = tx.new_id()?;
    let folder = row([
        ("id", text(&id)),
        ("label", text(p.label)),
        ("volume_id", text(p.marker_id)),
        ("path_on_volume", text(p.path)),
        ("last_seen_at", now),
    ]);
    tx.create("library_folders", &folder)?;
    Ok(id.into())
}

#[derive(Deserialize)]
struct Rename {
    id: String,
    label: String,
}

#[derive(Deserialize)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
struct Roots {
    key: String,
    roots: Vec<String>,
}

#[derive(Deserialize)]
struct Attach {
    item_id: String,
    folder_id: String,
    rel: String,
    format: String,
    sha: String,
    size: i64,
}

/// Records a file that is on this device for a book that is already in the library. A deleted
/// record at the same place is used again.
fn attach(tx: &mut Tx, p: Attach) -> Res {
    let sql = "SELECT id FROM files WHERE folder_id = ? AND rel_path = ?";
    let old = tx.first(sql, &[text(&p.folder_id), text(&p.rel)])?;
    let mut fields = vec![
        ("item_id", text(&p.item_id)),
        ("format", text(&p.format)),
        ("size_bytes", Val::Int(p.size)),
        ("sha256", text(&p.sha)),
    ];
    let id = match &old {
        Some(r) => {
            fields.push(("indexed_at", Val::Null));
            fields.push(("deleted_at", Val::Null));
            string(r, "id")
        }
        None => {
            fields.push(("folder_id", text(&p.folder_id)));
            fields.push(("rel_path", text(&p.rel)));
            tx.new_id()?
        }
    };
    let mut set = Row::default();
    for (column, value) in fields {
        set.set(column, value);
    }
    if old.is_some() {
        tx.update("files", &by_id(&id), &set)?;
    } else {
        set.set("id", text(&id));
        tx.create("files", &set)?;
    }
    Ok(id.into())
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "library.scan_apply" => apply(tx, params(p)?),
        "library.delete_files" => delete_files(tx, params(p)?),
        "library.scanned" => scanned(tx, params(p)?),
        "library.folder_seen" => seen(tx, params(p)?),
        "library.put_folder" => add_folder(tx, params(p)?),
        "library.label_folder" => {
            let p: Rename = params(p)?;
            let fields = row([("label", text(p.label))]);
            tx.update("library_folders", &by_id(&p.id), &fields)?;
            Ok(Json::Null)
        }
        "library.drop_folder" => {
            let p: Id = params(p)?;
            tx.delete("library_folders", &by_id(&p.id))?;
            Ok(Json::Null)
        }
        "library.put_search_roots" => {
            let p: Roots = params(p)?;
            let value = crate::commands::stored(&p.roots)?;
            put_setting(tx, &p.key, value)?;
            Ok(Json::Null)
        }
        "library.attach_file" => attach(tx, params(p)?),
        _ => Err(format!("core: no command {name}").into()),
    }
}
