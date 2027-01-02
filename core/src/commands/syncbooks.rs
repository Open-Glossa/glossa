//! Sync's bookkeeping for books, Bibles and pictures (ADR 0013, ADR 0021): which files are shared,
//! which this device has, what to send, fetch and remove, and where everything is kept. The app
//! looks at the disk and moves the bytes; what it finds there comes in as parameters.

use super::tx::{by_id, int, nullable, row, string, text};
use super::{Res, Tx, params, stored};
use crate::store::{Row, Val};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashSet};

const HOLDS: &str = "storage.holds.";
/// The shared files the person took off this device, so a sync does not bring them back.
const STATE_FREED: &str = "freed";
const STATE_MODE: &str = "books_mode";

fn id_for(parts: &[&str]) -> String {
    let sum = Sha256::digest(parts.join("\0").as_bytes());
    sum[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// A module's name, which is also its file's on this device.
fn module_id(id: &str) -> bool {
    let b = id.as_bytes();
    let plain = |c: &u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    b.len() <= 64
        && b.first().is_some_and(plain)
        && b.iter().all(|c| plain(c) || *c == b'_' || *c == b'-')
}

/// A shared_files row, with whether the book it belongs to is deleted.
#[derive(Serialize, Clone)]
struct Shared {
    id: String,
    kind: String,
    item_id: String,
    module_id: String,
    name: String,
    format: String,
    sha: String,
    size: i64,
    #[serde(skip)]
    deleted_at: i64,
    #[serde(skip)]
    item_deleted_at: i64,
    #[serde(skip)]
    has_item: bool,
}

impl Shared {
    fn live(&self) -> bool {
        self.deleted_at == 0
            && (self.kind == "module" || (self.has_item && self.item_deleted_at == 0))
    }

    /// Since when the file has not been used.
    fn dead_since(&self) -> i64 {
        self.deleted_at.max(self.item_deleted_at).max(1)
    }
}

fn shared(tx: &Tx) -> Res<BTreeMap<String, Shared>> {
    let rows = tx.query(
        "SELECT s.id AS id, s.kind AS kind, COALESCE(s.item_id, '') AS item_id, COALESCE(s.module_id, '') AS module_id,
		s.name AS name, s.format AS format, s.size_bytes AS size, s.sha256 AS sha, COALESCE(s.deleted_at, 0) AS deleted_at,
		i.id IS NOT NULL AS has_item, COALESCE(i.deleted_at, 0) AS item_deleted_at
		FROM shared_files s LEFT JOIN items i ON i.id = s.item_id",
        &[],
    )?;
    Ok(rows
        .iter()
        .map(|r| {
            let s = Shared {
                id: string(r, "id"),
                kind: string(r, "kind"),
                item_id: string(r, "item_id"),
                module_id: string(r, "module_id"),
                name: string(r, "name"),
                format: string(r, "format"),
                sha: string(r, "sha"),
                size: int(r, "size"),
                deleted_at: int(r, "deleted_at"),
                item_deleted_at: int(r, "item_deleted_at"),
                has_item: int(r, "has_item") != 0,
            };
            (s.id.clone(), s)
        })
        .collect())
}

/// This device's record of a shared file it holds (sync_files; never logged or synced).
struct Record {
    file_id: String,
    sha: String,
    size: i64,
    mtime: i64,
    origin: String,
    local_file_id: String,
}

fn records(tx: &Tx) -> Res<BTreeMap<String, Record>> {
    let rows = tx.query(
        "SELECT file_id, sha256, size_bytes, mtime, origin, local_file_id FROM sync_files",
        &[],
    )?;
    Ok(rows
        .iter()
        .map(|r| {
            let record = Record {
                file_id: string(r, "file_id"),
                sha: string(r, "sha256"),
                size: int(r, "size_bytes"),
                mtime: int(r, "mtime"),
                origin: string(r, "origin"),
                local_file_id: string(r, "local_file_id"),
            };
            (record.file_id.clone(), record)
        })
        .collect())
}

fn put_record(tx: &Tx, r: &Record) -> Res<()> {
    tx.query(
        "INSERT INTO sync_files (file_id, sha256, size_bytes, mtime, origin, local_file_id)
		VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT(file_id) DO UPDATE SET sha256 = excluded.sha256,
		size_bytes = excluded.size_bytes, mtime = excluded.mtime, origin = excluded.origin, local_file_id = excluded.local_file_id",
        &[
            text(&r.file_id),
            text(&r.sha),
            Val::Int(r.size),
            Val::Int(r.mtime),
            text(&r.origin),
            nullable(&r.local_file_id),
        ],
    )?;
    Ok(())
}

fn delete_record(tx: &Tx, file_id: &str) -> Res<()> {
    tx.query("DELETE FROM sync_files WHERE file_id = ?", &[text(file_id)])?;
    Ok(())
}

fn state(tx: &Tx, key: &str) -> Res<String> {
    let row = tx.first("SELECT value FROM sync_state WHERE key = ?", &[text(key)])?;
    Ok(row.map_or_else(String::new, |r| string(&r, "value")))
}

fn freed(tx: &Tx) -> Res<BTreeSet<String>> {
    Ok(serde_json::from_str(&state(tx, STATE_FREED)?).unwrap_or_default())
}

fn set_freed(tx: &Tx, id: &str, on: bool) -> Res<()> {
    let mut set = freed(tx)?;
    let changed = if on {
        set.insert(id.to_string())
    } else {
        set.remove(id)
    };
    if changed {
        tx.query(
            "INSERT INTO sync_state (key, value) VALUES (?, ?)
		ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            &[text(STATE_FREED), text(stored(&set)?)],
        )?;
    }
    Ok(())
}

/// A file on this device: a folder and the path in it.
fn place_of(r: &Row) -> [String; 2] {
    [string(r, "dir"), string(r, "rel")]
}

/// Where this device has a book file with this hash.
fn book_paths(tx: &Tx, sha: &str) -> Res<Vec<[String; 2]>> {
    let rows = tx.query(
        "SELECT l.path_on_volume AS dir, f.rel_path AS rel FROM files f
		JOIN library_folders l ON l.id = f.folder_id
		WHERE f.deleted_at IS NULL AND l.deleted_at IS NULL AND f.sha256 = ? AND f.sha256 <> ''
		ORDER BY f.id",
        &[text(sha)],
    )?;
    Ok(rows.iter().map(place_of).collect())
}

fn file_place(tx: &Tx, file_id: &str) -> Res<Option<[String; 2]>> {
    let row = tx.first(
        "SELECT l.path_on_volume AS dir, f.rel_path AS rel FROM files f
		JOIN library_folders l ON l.id = f.folder_id WHERE f.id = ? AND f.deleted_at IS NULL",
        &[text(file_id)],
    )?;
    Ok(row.map(|r| place_of(&r)))
}

/// The books whose licence does not allow keeping a copy anywhere else.
fn no_store(tx: &Tx) -> Res<HashSet<String>> {
    let rows = tx.query("SELECT item_id FROM licences WHERE store_allowed = 0", &[])?;
    Ok(rows.iter().map(|r| string(r, "item_id")).collect())
}

fn count(tx: &Tx, sql: &str, args: &[Val]) -> Res<i64> {
    Ok(tx.first(sql, args)?.map_or(0, |r| int(&r, "n")))
}

/// Whether this device has a shared file. modules is what is installed, or none where this device
/// keeps no modules: there is then nothing to fetch.
fn present(
    tx: &Tx,
    s: &Shared,
    modules: Option<&HashSet<String>>,
    records: &BTreeMap<String, Record>,
) -> Res<bool> {
    if s.kind != "module" {
        let n = count(
            tx,
            "SELECT COUNT(*) AS n FROM files WHERE item_id = ? AND sha256 = ? AND deleted_at IS NULL",
            &[text(&s.item_id), text(&s.sha)],
        )?;
        return Ok(n > 0);
    }
    let Some(installed) = modules.filter(|_| module_id(&s.module_id)) else {
        return Ok(true);
    };
    Ok(installed.contains(&s.module_id) && records.get(&s.id).is_some_and(|r| r.sha == s.sha))
}

#[derive(Deserialize)]
struct Module {
    module: String,
    size: i64,
    mtime: i64,
    sha: String,
}

/// Lists this device's own books and modules in shared_files, so other devices learn of them. It
/// only adds or updates: a book that is not on this device is not "removed". A module taken out of
/// this device is the one thing that is marked deleted.
fn index(tx: &mut Tx, modules: Option<Vec<Module>>) -> Res {
    let all = shared(tx)?;
    let recs = records(tx)?;
    let no_store = no_store(tx)?;
    let mut skipped = 0;

    let books = tx.query(
        "SELECT f.item_id AS item_id, f.rel_path AS rel, f.format AS format, COALESCE(f.size_bytes, 0) AS size, f.sha256 AS sha
		FROM files f JOIN items i ON i.id = f.item_id
		WHERE f.deleted_at IS NULL AND i.deleted_at IS NULL AND f.sha256 IS NOT NULL AND f.sha256 <> ''
		ORDER BY f.item_id, f.rel_path",
        &[],
    )?;
    let mut planned = HashSet::new();
    for b in &books {
        let (item, sha) = (string(b, "item_id"), string(b, "sha"));
        if no_store.contains(&item) {
            skipped += 1;
            continue;
        }
        let id = format!("f{}", id_for(&[&item, &sha]));
        if !planned.insert(id.clone()) {
            continue;
        }
        let rel = string(b, "rel");
        let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
        match all.get(&id) {
            None => {
                // An older version of the same file is replaced.
                for o in all.values() {
                    if o.kind == "book"
                        && o.item_id == item
                        && o.name == name
                        && o.sha != sha
                        && o.deleted_at == 0
                    {
                        tx.delete("shared_files", &by_id(&o.id))?;
                    }
                }
                tx.create(
                    "shared_files",
                    &row([
                        ("id", text(&id)),
                        ("kind", text("book")),
                        ("item_id", text(&item)),
                        ("name", text(&name)),
                        ("format", text(string(b, "format"))),
                        ("size_bytes", Val::Int(int(b, "size"))),
                        ("sha256", text(&sha)),
                    ]),
                )?;
            }
            Some(cur) if cur.deleted_at != 0 => {
                tx.update(
                    "shared_files",
                    &by_id(&id),
                    &row([("deleted_at", Val::Null)]),
                )?;
            }
            Some(_) => {}
        }
    }

    let Some(modules) = modules else {
        return Ok(json!({"skipped": skipped}));
    };
    let mut have = HashSet::new();
    for m in modules {
        have.insert(m.module.clone());
        let id = format!("m{}", id_for(&[&m.module]));
        let rec = recs.get(&id);
        let new = Record {
            file_id: id.clone(),
            sha: m.sha.clone(),
            size: m.size,
            mtime: m.mtime,
            origin: rec.map_or_else(|| "local".to_string(), |r| r.origin.clone()),
            local_file_id: String::new(),
        };
        let ours = row([("sha256", text(&m.sha)), ("size_bytes", Val::Int(m.size))]);
        let unsent = rec.is_none_or(|r| r.sha != m.sha);
        match all.get(&id) {
            None => {
                tx.create(
                    "shared_files",
                    &row([
                        ("id", text(&id)),
                        ("kind", text("module")),
                        ("module_id", text(&m.module)),
                        ("name", text(format!("{}.db", m.module))),
                        ("format", text("module")),
                        ("size_bytes", Val::Int(m.size)),
                        ("sha256", text(&m.sha)),
                    ]),
                )?;
            }
            // Installed again here after it was removed elsewhere.
            Some(cur) if cur.deleted_at != 0 && rec.is_none() => {
                let mut fields = ours;
                fields.set("deleted_at", Val::Null);
                tx.update("shared_files", &by_id(&id), &fields)?;
            }
            // Removed on another device: cleanup takes it off this one.
            Some(cur) if cur.deleted_at != 0 => continue,
            // Changed here (a new licence, say), or a different build under the same ID: send ours.
            Some(cur) if cur.sha != m.sha && unsent => {
                tx.update("shared_files", &by_id(&id), &ours)?;
            }
            Some(cur) if cur.sha == m.sha && unsent => {}
            Some(_) => continue,
        }
        put_record(tx, &new)?;
    }
    // A module removed from this device: remove it from the list.
    for r in recs.values() {
        let Some(cur) = all.get(&r.file_id) else {
            continue;
        };
        if cur.kind != "module" || cur.deleted_at != 0 || have.contains(&cur.module_id) {
            continue;
        }
        tx.delete("shared_files", &by_id(&r.file_id))?;
        delete_record(tx, &r.file_id)?;
    }
    Ok(json!({"skipped": skipped}))
}

#[derive(Serialize, Deserialize, Default)]
struct Holdings {
    #[serde(default)]
    name: String,
    #[serde(default)]
    files: Option<Vec<String>>,
    #[serde(default)]
    at: i64,
}

/// What each device last said it holds. A list this version cannot read is left out.
fn holdings(tx: &Tx) -> Res<BTreeMap<String, Holdings>> {
    let rows = tx.query(
        "SELECT key, value_json FROM settings WHERE key LIKE ?",
        &[text(format!("{HOLDS}%"))],
    )?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let key = string(r, "key");
            let device = key.strip_prefix(HOLDS)?.to_string();
            Some((device, serde_json::from_str(&string(r, "value_json")).ok()?))
        })
        .collect())
}

/// Records which shared files this device has, and answers whether that changed.
fn hold(tx: &mut Tx, modules: Option<&HashSet<String>>, at: i64) -> Res {
    let recs = records(tx)?;
    let mut files = Vec::new();
    for s in shared(tx)?.values().filter(|s| s.live()) {
        if (s.kind != "module" || modules.is_some()) && present(tx, s, modules, &recs)? {
            files.push(s.id.clone());
        }
    }
    let device = tx.ctx.device.clone();
    let name = tx
        .first("SELECT name FROM devices WHERE id = ?", &[text(&device)])?
        .map_or_else(String::new, |r| string(&r, "name"));
    let old = holdings(tx)?.remove(&device);
    let unchanged = match &old {
        None => files.is_empty(),
        Some(o) => o.name == name && o.files.as_deref().unwrap_or_default() == files,
    };
    if unchanged {
        return Ok(json!(false));
    }
    let value = stored(&Holdings {
        name,
        files: Some(files),
        at,
    })?;
    let key = row([("key", text(format!("{HOLDS}{device}")))]);
    let fields = row([("value_json", text(value))]);
    if old.is_some() {
        tx.update("settings", &key, &fields)?;
    } else {
        let mut new = key;
        new.set("value_json", fields.value("value_json"));
        tx.create("settings", &new)?;
    }
    Ok(json!(true))
}

/// The copies of a book that sync put on this device. A file the person added themselves is not
/// one, and is never removed.
fn copies(tx: &Tx, item: &str, all: &BTreeMap<String, Shared>) -> Res<Vec<Json>> {
    let recs = records(tx)?;
    let mut out = Vec::new();
    for s in all.values() {
        if s.kind != "book" || s.item_id != item || !s.live() {
            continue;
        }
        let Some(rec) = recs.get(&s.id) else { continue };
        if rec.origin != "synced" || rec.local_file_id.is_empty() {
            continue;
        }
        if let Some(path) = file_place(tx, &rec.local_file_id)? {
            out.push(
                json!({"id": s.id, "sha": s.sha, "name": s.name, "size": s.size,
                "file_id": rec.local_file_id, "path": path}),
            );
        }
    }
    Ok(out)
}

#[derive(Deserialize)]
struct FolderPlace {
    id: String,
    name: String,
    path: String,
    online: bool,
}

#[derive(Deserialize)]
struct FoundFile {
    item: String,
    folder: String,
    size: i64,
}

#[derive(Deserialize)]
struct Bible {
    module: String,
    size: i64,
}

#[derive(Deserialize)]
struct SyncPlace {
    path: String,
    #[serde(default)]
    note: String,
    /// The hashes the synced copy holds; none when it could not be looked at.
    have: Option<HashSet<String>>,
}

#[derive(Deserialize)]
struct Overview {
    /// This device, whose own list is not another device's.
    device: String,
    /// The folders on this device.
    folders: Option<Vec<FolderPlace>>,
    /// The files in them that are still there.
    files: Option<Vec<FoundFile>>,
    bibles: Option<Vec<Bible>>,
    #[serde(default)]
    bibles_path: String,
    sync: Option<SyncPlace>,
}

#[derive(Serialize, Default)]
struct Place {
    id: String,
    kind: &'static str,
    name: String,
    path: String,
    online: bool,
    note: String,
    count: i64,
    bytes: i64,
    at: i64,
}

#[derive(Serialize, Default, Clone)]
struct Book {
    id: String,
    kind: &'static str,
    title: String,
    bytes: i64,
    places: Vec<String>,
    here: bool,
    can_keep: bool,
    can_free: bool,
}

#[derive(Default)]
struct Kept {
    books: BTreeMap<String, Book>,
    /// place, book: bytes
    has: BTreeMap<String, BTreeMap<String, i64>>,
}

impl Kept {
    fn add(&mut self, place: &str, book: &str, size: i64) {
        let n = self
            .has
            .entry(place.to_string())
            .or_default()
            .entry(book.to_string())
            .or_default();
        *n = (*n).max(size);
        if let Some(b) = self.books.get_mut(book) {
            b.bytes = b.bytes.max(size);
        }
    }

    fn bible(&mut self, module: &str) -> String {
        let id = format!("bible:{module}");
        self.books.entry(id.clone()).or_insert_with(|| Book {
            id: id.clone(),
            kind: "bible",
            title: module.to_string(),
            ..Book::default()
        });
        id
    }

    /// The book or Bible a shared file is of, if it is still listed.
    fn of(&mut self, s: &Shared) -> Option<String> {
        if s.kind == "module" {
            Some(self.bible(&s.module_id))
        } else {
            self.books
                .contains_key(&s.item_id)
                .then(|| s.item_id.clone())
        }
    }
}

/// Where books and Bibles are kept: the folders on this device, the synced copy and the other
/// devices. Another device's list is only as new as its last sync.
fn overview(tx: &Tx, p: Overview) -> Res {
    let mut kept = Kept::default();
    let mut places = Vec::new();
    let titles = tx.query(
        "SELECT id, title FROM items i WHERE deleted_at IS NULL AND (
		EXISTS (SELECT 1 FROM files f WHERE f.item_id = i.id AND f.deleted_at IS NULL) OR
		EXISTS (SELECT 1 FROM shared_files s WHERE s.item_id = i.id AND s.deleted_at IS NULL))",
        &[],
    )?;
    for r in &titles {
        let id = string(r, "id");
        let book = Book {
            id: id.clone(),
            kind: "book",
            title: string(r, "title"),
            ..Book::default()
        };
        kept.books.insert(id, book);
    }

    let mut online = HashSet::new();
    for f in p.folders.unwrap_or_default() {
        if f.online {
            online.insert(f.id.clone());
        }
        places.push(Place {
            note: if f.online {
                String::new()
            } else {
                "Not connected".into()
            },
            id: f.id,
            kind: "folder",
            name: f.name,
            path: f.path,
            online: f.online,
            ..Place::default()
        });
    }
    for f in p.files.unwrap_or_default() {
        let Some(b) = kept.books.get_mut(&f.item) else {
            continue;
        };
        b.here |= online.contains(&f.folder);
        kept.add(&f.folder, &f.item, f.size);
    }

    let all = shared(tx)?;
    let bibles = p.bibles.unwrap_or_default();
    if !bibles.is_empty() {
        places.push(Place {
            id: "bibles".into(),
            kind: "bibles",
            name: "Bibles on this device".into(),
            path: p.bibles_path,
            online: true,
            ..Place::default()
        });
    }
    for b in bibles {
        let id = kept.bible(&b.module);
        if let Some(book) = kept.books.get_mut(&id) {
            book.here = true;
        }
        kept.add("bibles", &id, b.size);
    }

    let mut synced_reachable = false;
    if let Some(s) = p.sync {
        synced_reachable = s.have.is_some();
        if let Some(have) = &s.have {
            for file in all.values().filter(|f| f.live() && have.contains(&f.sha)) {
                if let Some(id) = kept.of(file) {
                    kept.add("sync", &id, file.size);
                }
            }
        }
        places.push(Place {
            id: "sync".into(),
            kind: "sync",
            name: "Synced copy".into(),
            path: s.path,
            online: synced_reachable,
            note: s.note,
            ..Place::default()
        });
    }

    for (device, h) in holdings(tx)? {
        if device == p.device {
            continue;
        }
        places.push(Place {
            id: device.clone(),
            kind: "device",
            name: if h.name.is_empty() {
                device.clone()
            } else {
                h.name
            },
            at: h.at,
            ..Place::default()
        });
        for id in h.files.unwrap_or_default() {
            if let Some(file) = all.get(&id).filter(|f| f.live())
                && let Some(book) = kept.of(file)
            {
                kept.add(&device, &book, file.size);
            }
        }
    }

    for place in &mut places {
        if let Some(books) = kept.has.get(&place.id) {
            place.count = books.len() as i64;
            place.bytes = books.values().sum();
        }
    }
    let mut books = Vec::new();
    for (id, b) in &kept.books {
        let mut b = b.clone();
        let has = |place: &str| kept.has.get(place).is_some_and(|h| h.contains_key(id));
        b.places = places
            .iter()
            .filter(|p| has(&p.id))
            .map(|p| p.id.clone())
            .collect();
        if b.kind == "book" && synced_reachable {
            let synced = has("sync");
            b.can_keep = !b.here && synced;
            b.can_free = synced && !copies(tx, id, &all)?.is_empty();
        }
        books.push(b);
    }
    books.sort_by_cached_key(|b| (b.title.to_lowercase(), b.id.clone()));
    Ok(json!({"places": places, "books": books}))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Params {
    device: String,
    item_id: String,
    sha: String,
    /// What is installed; null where this device keeps no modules.
    modules: Option<HashSet<String>>,
    /// The hashes the synced copy holds.
    have: Option<HashSet<String>>,
    grace: i64,
    now: i64,
    file_id: String,
    local_file_id: String,
    size: i64,
    mtime: i64,
    origin: String,
    on: bool,
}

pub(super) fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "syncbooks.index" => {
            #[derive(Deserialize)]
            struct Index {
                modules: Option<Vec<Module>>,
            }
            return index(tx, params::<Index>(p)?.modules);
        }
        "syncbooks.overview" => return overview(tx, params(p)?),
        _ => {}
    }
    let p: Params = if p.is_null() {
        Params::default()
    } else {
        params(p)?
    };
    let have = p.have.unwrap_or_default();
    match name {
        // The shared files in use, with whether each is here.
        "syncbooks.state" => {
            let (recs, freed) = (records(tx)?, freed(tx)?);
            let mut files = Vec::new();
            for s in shared(tx)?.values().filter(|s| s.live()) {
                if !p.item_id.is_empty() && (s.kind != "book" || s.item_id != p.item_id) {
                    continue;
                }
                let mut out = json!(s);
                out["present"] = present(tx, s, p.modules.as_ref(), &recs)?.into();
                out["freed"] = freed.contains(&s.id).into();
                files.push(out);
            }
            let has_files = count(
                tx,
                "SELECT COUNT(*) AS n FROM files WHERE item_id = ? AND deleted_at IS NULL",
                &[text(&p.item_id)],
            )? > 0;
            Ok(json!({"files": files, "mode": state(tx, STATE_MODE)?, "has_files": has_files}))
        }
        // What this device holds that the synced copy does not.
        "syncbooks.upload" => {
            let (recs, no_store) = (records(tx)?, no_store(tx)?);
            let mut seen = HashSet::new();
            let mut out = Vec::new();
            for s in shared(tx)?.values().filter(|s| s.live()) {
                if have.contains(&s.sha) || seen.contains(&s.sha) {
                    continue;
                }
                let mut paths = Vec::new();
                let mut module = "";
                if s.kind == "book" {
                    if !no_store.contains(&s.item_id) {
                        paths = book_paths(tx, &s.sha)?;
                    }
                } else if p.modules.is_some() && recs.get(&s.id).is_some_and(|r| r.sha == s.sha) {
                    module = &s.module_id;
                }
                if paths.is_empty() && module.is_empty() {
                    continue;
                }
                seen.insert(s.sha.clone());
                out.push(json!({"name": s.name, "sha": s.sha, "size": s.size, "module": module, "paths": paths}));
            }
            Ok(json!(out))
        }
        "syncbooks.paths" => Ok(json!(book_paths(tx, &p.sha)?)),
        // Files on this device that were deleted on another.
        "syncbooks.dead" => {
            let all = shared(tx)?;
            let mut out = Vec::new();
            for r in records(tx)?.values() {
                let Some(s) = all.get(&r.file_id).filter(|s| !s.live()) else {
                    continue;
                };
                // Only a book sync itself put here is ever removed.
                let path = if s.kind != "module" && r.origin == "synced" {
                    file_place(tx, &r.local_file_id)?
                } else {
                    None
                };
                out.push(
                    json!({"file_id": r.file_id, "kind": s.kind, "module": s.module_id,
                    "local_file_id": r.local_file_id, "path": path}),
                );
            }
            Ok(json!(out))
        }
        // A file of sync's has left this device.
        "syncbooks.removed" => {
            if !p.local_file_id.is_empty() {
                tx.delete("files", &by_id(&p.local_file_id))?;
            }
            delete_record(tx, &p.file_id)?;
            Ok(Json::Null)
        }
        "syncbooks.got" => {
            set_freed(tx, &p.file_id, false)?;
            put_record(
                tx,
                &Record {
                    file_id: p.file_id,
                    sha: p.sha,
                    size: p.size,
                    mtime: p.mtime,
                    origin: p.origin,
                    local_file_id: p.local_file_id,
                },
            )?;
            Ok(Json::Null)
        }
        "syncbooks.set_freed" => {
            set_freed(tx, &p.file_id, p.on)?;
            Ok(Json::Null)
        }
        // Blobs of the synced copy no file has used for the grace period. One this library has
        // never heard of is left: it may be another device's upload, not yet announced.
        "syncbooks.collect" => {
            let mut uses: BTreeMap<String, (bool, i64)> = BTreeMap::new();
            for s in shared(tx)?.values() {
                let u = uses.entry(s.sha.clone()).or_default();
                if s.live() {
                    u.0 = true;
                } else {
                    u.1 = u.1.max(s.dead_since());
                }
            }
            let dead: Vec<String> = uses
                .into_iter()
                .filter(|(sha, (live, since))| {
                    have.contains(sha) && !live && p.now - since >= p.grace.max(0)
                })
                .map(|(sha, _)| sha)
                .collect();
            Ok(json!(dead))
        }
        // Pictures to send, to fetch and to remove from the synced copy.
        "syncbooks.pictures" => {
            let rows = tx.query(
                "SELECT id, COALESCE(deleted_at, 0) AS deleted, id IN (SELECT id FROM picture_data) AS mine
		FROM pictures ORDER BY id",
                &[],
            )?;
            let (mut send, mut receive, mut collect) = (Vec::new(), Vec::new(), Vec::new());
            for r in &rows {
                let (id, deleted, mine) = (string(r, "id"), int(r, "deleted"), int(r, "mine") != 0);
                if deleted == 0 {
                    if mine && !have.contains(&id) {
                        send.push(id);
                    } else if !mine {
                        receive.push(id);
                    }
                } else if have.contains(&id) && p.now - deleted >= p.grace.max(0) {
                    collect.push(id);
                }
            }
            Ok(json!({"send": send, "receive": receive, "collect": collect}))
        }
        "syncbooks.hold" => hold(tx, p.modules.as_ref(), p.now),
        "syncbooks.drop_holds" => {
            if holdings(tx)?.contains_key(&p.device) {
                let key = row([("key", text(format!("{HOLDS}{}", p.device)))]);
                tx.delete("settings", &key)?;
            }
            Ok(Json::Null)
        }
        "syncbooks.copies" => Ok(json!(copies(tx, &p.item_id, &shared(tx)?)?)),
        // The files the library has in its folders, for the app to look for.
        "syncbooks.files" => {
            let rows = tx.query(
                "SELECT item_id AS item, folder_id AS folder, rel_path AS rel, COALESCE(size_bytes, 0) AS size
		FROM files WHERE deleted_at IS NULL",
                &[],
            )?;
            Ok(Json::Array(rows.iter().map(Row::json).collect()))
        }
        _ => Err(format!("core: no command {name}").into()),
    }
}
