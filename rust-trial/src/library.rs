//! The library commands the trial ports: add, folders, items.
//! Left out: covers, automatic book type, collections, duplicates, moved drives, Word/PDF edge cases.
use crate::store::{Store, Tx};
use crate::util::*;
use regex::Regex;
use rusqlite::{OptionalExtension, params, params_from_iter, types::Value};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

const MARKER: &str = ".glossa-library.json";

#[derive(Serialize, Clone)]
pub struct Folder { pub id: String, pub label: String, pub marker_id: String, pub path: String, pub online: bool,
    #[serde(skip_serializing_if = "is_zero")] pub last_seen_at: i64 }
fn is_zero(v: &i64) -> bool { *v == 0 }

fn marker_id(dir: &Path) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join(MARKER)).ok()?).ok()?;
    v["id"].as_str().map(str::to_string)
}

pub fn folders(s: &Store) -> Res<Vec<Folder>> {
    let c = s.conn();
    let mut q = c.prepare_cached("SELECT id, label, volume_id, path_on_volume, COALESCE(last_seen_at, 0) FROM library_folders WHERE deleted_at IS NULL ORDER BY label, id")?;
    let rows = q.query_map([], |r| Ok(Folder { id: r.get(0)?, label: r.get(1)?, marker_id: r.get(2)?, path: r.get(3)?, online: false, last_seen_at: r.get(4)? }))?;
    let mut out = rows.collect::<Result<Vec<_>, _>>()?;
    for f in &mut out { f.online = marker_id(Path::new(&f.path)).as_deref() == Some(&f.marker_id) }
    Ok(out)
}

fn text(s: &str) -> Value { if s.is_empty() { Value::Null } else { Value::Text(s.into()) } }
fn int(i: i64) -> Value { if i == 0 { Value::Null } else { Value::Integer(i) } }
fn t(s: impl Into<String>) -> Value { Value::Text(s.into()) }
fn i(n: i64) -> Value { Value::Integer(n) }

fn format_of(p: &Path) -> Option<&'static str> {
    Some(match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "epub" => "epub", "pdf" => "pdf", "docx" => "docx", "html" | "htm" | "xhtml" => "html",
        "md" | "markdown" => "md", "txt" => "txt", _ => return None,
    })
}

#[derive(Default)]
struct Meta { title: String, subtitle: String, language: String, publisher: String, isbn: String, series: String,
    series_no: String, rights: String, year: i64, people: Vec<(String, String, String)>, subjects: Vec<String> }

static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|[^0-9])([0-9]{4})").unwrap());
fn year_of(s: &str) -> i64 { YEAR.captures(s).and_then(|c| c[1].parse().ok()).unwrap_or(0) }
fn split_list(s: &str) -> impl Iterator<Item = &str> { s.split([',', ';']).filter(|p| !p.is_empty()) }

fn zip_text(z: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    let mut s = String::new();
    z.by_name(name).ok()?.take(4 << 20).read_to_string(&mut s).ok()?;
    Some(s)
}

fn epub_meta(p: &Path) -> Option<Meta> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(p).ok()?).ok()?;
    let c = zip_text(&mut z, "META-INF/container.xml")?;
    let opf = roxmltree::Document::parse(&c).ok()?.descendants().find(|n| n.has_tag_name_local("rootfile"))?.attribute("full-path")?.to_string();
    let x = zip_text(&mut z, &opf)?;
    let d = roxmltree::Document::parse(&x).ok()?;
    let md = d.descendants().find(|n| n.has_tag_name_local("metadata"))?;
    let attr = |n: roxmltree::Node, a: &str| n.attributes().find(|x| x.name() == a).map(|x| x.value().to_string()).unwrap_or_default();
    let mut refines: HashMap<String, HashMap<String, String>> = HashMap::new();
    for e in md.children().filter(|n| n.is_element() && n.tag_name().name() == "meta") {
        let r = attr(e, "refines");
        if !r.is_empty() {
            refines.entry(r.trim_start_matches('#').into()).or_default().insert(attr(e, "property"), e.text().unwrap_or("").trim().into());
        }
    }
    let mut m = Meta::default();
    for e in md.children().filter(|n| n.is_element()) {
        let re = refines.get(&attr(e, "id"));
        let rf = |k: &str| re.and_then(|r| r.get(k)).cloned().unwrap_or_default();
        let v = e.text().unwrap_or("").trim().to_string();
        match e.tag_name().name() {
            "title" => if rf("title-type") == "subtitle" { m.subtitle = v } else if m.title.is_empty() { m.title = v },
            n @ ("creator" | "contributor") => {
                let mut role = attr(e, "role");
                if role.is_empty() { role = rf("role") }
                let r = match role.as_str() { "aut" => "author", "edt" => "editor", "trl" => "translator", _ => if n == "contributor" { continue } else { "" } };
                let mut sort = attr(e, "file-as");
                if sort.is_empty() { sort = rf("file-as") }
                m.people.push((v, sort, r.into()));
            }
            "language" => if m.language.is_empty() { m.language = v },
            "date" => if m.year == 0 { m.year = year_of(&v) },
            "publisher" => m.publisher = v,
            "identifier" => if m.isbn.is_empty() {
                let u = v.to_uppercase();
                let u = u.trim_start_matches("URN:ISBN:").trim_start_matches("ISBN:").replace(['-', ' '], "");
                let digits = u.len() == 10 || (u.len() == 13 && (u.starts_with("978") || u.starts_with("979")));
                if digits && u.chars().take(u.len() - 1).all(|c| c.is_ascii_digit()) { m.isbn = u }
            },
            "subject" => m.subjects.push(v),
            "rights" => m.rights = v,
            _ => {}
        }
    }
    Some(m)
}

fn docx_meta(p: &Path) -> Option<Meta> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(p).ok()?).ok()?;
    let x = zip_text(&mut z, "docProps/core.xml")?;
    let d = roxmltree::Document::parse(&x).ok()?;
    let get = |n: &str| d.descendants().find(|e| e.tag_name().name() == n).and_then(|e| e.text()).unwrap_or("").to_string();
    let mut m = Meta { title: get("title"), language: get("language"), year: year_of(&get("created")), ..Default::default() };
    for n in get("creator").split(';') { m.people.push((n.into(), String::new(), String::new())) }
    m.subjects = split_list(&get("subject")).chain(split_list(&get("keywords"))).map(str::to_string).collect();
    Some(m)
}

/// Reads Title, Author, Keywords and date from the Info dictionary near the end of a PDF.
fn pdf_meta(p: &Path) -> Option<Meta> {
    let mut f = std::fs::File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    let mut whole = vec![];
    f.seek(SeekFrom::Start(0)).ok()?;
    f.read_to_end(&mut whole).ok()?;
    let tail = String::from_utf8_lossy(&whole[len.saturating_sub(64 << 10) as usize..]);
    static INFO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/Info\s+(\d+)\s+(\d+)\s+R").unwrap());
    let r = INFO.captures_iter(&tail).last()?;
    let all = String::from_utf8_lossy(&whole);
    let start = all.rfind(&format!("\n{} {} obj", &r[1], &r[2]))?;
    let dict = &all[start..start + all[start..].find("endobj")?];
    let get = |k: &str| {
        let Some(at) = dict.find(&format!("/{k}")) else { return String::new() };
        let rest = dict[at + k.len() + 1..].trim_start();
        rest.strip_prefix('(').and_then(|s| s.find(')').map(|e| s[..e].to_string())).unwrap_or_default()
    };
    let mut m = Meta { title: get("Title"), year: year_of(&get("CreationDate")), ..Default::default() };
    for n in split_list(&get("Author")) { m.people.push((n.into(), String::new(), String::new())) }
    m.subjects = split_list(&get("Keywords")).map(str::to_string).collect();
    Some(m)
}

fn sort_name(n: &str) -> String {
    let p: Vec<&str> = n.split_whitespace().collect();
    if n.contains(',') || p.len() < 2 { return n.into() }
    format!("{}, {}", p[p.len() - 1], p[..p.len() - 1].join(" "))
}

fn meta_of(p: &Path, format: &str) -> Meta {
    let mut m = match format { "epub" => epub_meta(p), "docx" => docx_meta(p), "pdf" => pdf_meta(p), _ => None }.unwrap_or_default();
    for s in [&mut m.title, &mut m.subtitle, &mut m.language, &mut m.publisher, &mut m.rights] { *s = clean(s) }
    let mut people: Vec<(String, String, String)> = vec![];
    for (n, sort, role) in std::mem::take(&mut m.people) {
        let n = clean(&n);
        let role = if role.is_empty() { "author".to_string() } else { role };
        if n.is_empty() || people.iter().any(|p| p.0 == n && p.2 == role) { continue }
        let sort = if sort.is_empty() { sort_name(&n) } else { clean(&sort) };
        people.push((n, sort, role));
    }
    m.people = people;
    let mut seen = std::collections::HashSet::new();
    m.subjects = std::mem::take(&mut m.subjects).iter().map(|s| clean(s)).filter(|s| !s.is_empty() && seen.insert(s.to_lowercase())).collect();
    if m.title.is_empty() { m.title = p.file_stem().unwrap_or_default().to_string_lossy().replace('_', " ").trim().to_string() }
    m
}

struct Found { rel: String, abs: PathBuf, format: &'static str, size: i64 }

fn walk(root: &Path, dir: &Path, out: &mut Vec<Found>) -> Res<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if e.file_name().to_string_lossy().starts_with('.') { continue }
        let p = e.path();
        let kind = e.file_type()?;
        if kind.is_dir() { walk(root, &p, out)? } else if kind.is_file() {
            if let Some(format) = format_of(&p) {
                let rel = p.strip_prefix(root)?.to_string_lossy().replace('\\', "/");
                out.push(Found { rel, size: e.metadata()?.len() as i64, format, abs: p });
            }
        }
    }
    Ok(())
}

fn hash(p: &Path) -> Res<String> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 32 << 10];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 { break }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}

/// Runs f over items on every core, keeping order.
pub fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut all: Vec<(usize, R)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..n).map(|_| s.spawn(|| {
            let mut out = vec![];
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(x) = items.get(i) else { break };
                out.push((i, f(x)));
            }
            out
        })).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    all.sort_by_key(|x| x.0);
    all.into_iter().map(|x| x.1).collect()
}

fn create_item(tx: &Tx, folder: &str, d: &Found, sha: &str, m: &Meta, people: &mut HashMap<String, String>) -> Res<()> {
    let (id, ms) = (new_id(), now());
    tx.create("items", &["id"], vec![("id", t(&id)), ("kind", t("book")), ("title", t(&m.title)), ("subtitle", text(&m.subtitle)),
        ("language", text(&m.language)), ("year", int(m.year)), ("publisher", text(&m.publisher)), ("series", text(&m.series)),
        ("series_no", text(&m.series_no)), ("isbn", text(&m.isbn)), ("source", t("import")), ("created_at", i(ms)), ("updated_at", i(ms))])?;
    tx.create("files", &["id"], vec![("id", t(new_id())), ("item_id", t(&id)), ("folder_id", t(folder)), ("rel_path", t(&d.rel)),
        ("format", t(d.format)), ("size_bytes", i(d.size)), ("sha256", t(sha))])?;
    for (pos, (name, sort, role)) in m.people.iter().enumerate() {
        let pid = match people.get(name) {
            Some(p) => p.clone(),
            None => {
                let found: Option<String> = tx.tx.query_row("SELECT MIN(id) FROM people WHERE name = ?", [name], |r| r.get(0))?;
                let p = match found {
                    Some(p) => p,
                    None => {
                        let p = new_id();
                        tx.create("people", &["id"], vec![("id", t(&p)), ("name", t(name)), ("sort_name", t(sort))])?;
                        p
                    }
                };
                people.insert(name.clone(), p.clone());
                p
            }
        };
        tx.create("item_people", &["item_id", "person_id", "role"], vec![("item_id", t(&id)), ("person_id", t(pid)), ("role", t(role)), ("position", i(pos as i64))])?;
    }
    let rights = (!m.rights.is_empty()).then_some(("rights", &m.rights));
    for (facet, v) in m.subjects.iter().map(|s| ("subject", s)).chain(rights) {
        tx.create("item_facets", &["item_id", "facet", "value"], vec![("item_id", t(&id)), ("facet", t(facet)), ("value", t(v)), ("origin", t("metadata"))])?;
    }
    // A public-domain statement is honoured; anything else is a personal copy.
    let public = m.rights.to_lowercase().contains("public domain");
    let limit = if public { Value::Null } else { t(PERSONAL_LIMIT) };
    let yes = i(public as i64);
    tx.create("licences", &["id"], vec![("id", t(new_id())), ("item_id", t(&id)), ("type", t(if public { "public_domain" } else { "personal_purchase" })),
        ("print_limit", limit.clone()), ("export_limit", limit), ("commercial_allowed", yes.clone()), ("share_allowed", yes),
        ("store_allowed", i(1)), ("confirmed_by_user", i(0)), ("origin", t(if public { "file" } else { "default" })), ("updated_at", i(now()))])
}

fn scan(s: &Store, folder: &str, root: &Path, errors: &mut Vec<serde_json::Value>) -> Res<usize> {
    let mut disk = vec![];
    walk(root, root, &mut disk)?;
    let known: std::collections::HashSet<String> = {
        let c = s.conn();
        let mut q = c.prepare("SELECT rel_path FROM files WHERE folder_id = ? AND deleted_at IS NULL")?;
        q.query_map([folder], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    // Trial: new files only. Changed, moved and removed files are not handled.
    disk.retain(|d| !known.contains(&d.rel));
    let (mut added, mut people) = (0, HashMap::new());
    for batch in disk.chunks(500) {
        let read = parallel(batch, |d| hash(&d.abs).map(|h| (h, meta_of(&d.abs, d.format))));
        s.write("library.scan", |tx| {
            for (d, r) in batch.iter().zip(&read) {
                match r {
                    Ok((sha, m)) => { create_item(tx, folder, d, sha, m, &mut people)?; added += 1 }
                    Err(e) => errors.push(json!({"rel_path": d.rel, "error": e.message})),
                }
            }
            Ok(())
        })?;
    }
    Ok(added)
}

/// Adds folders of books and scans them. (Adding loose files is left out of the trial.)
pub fn add(s: &Store, paths: &[String]) -> Res<serde_json::Value> {
    let since = now();
    let (mut shown, mut errors, mut added) = (vec![], vec![], 0);
    for raw in paths {
        let path = match std::path::absolute(raw) {
            Ok(p) if p.is_dir() => p,
            _ => { errors.push(json!({"rel_path": raw, "error": "not a folder; the Rust trial adds folders only"})); continue }
        };
        let p = path.to_string_lossy().to_string();
        let found = folders(s)?.into_iter().find(|f| f.path == p);
        let id = match found {
            Some(f) => f.id,
            None => {
                let mid = match marker_id(&path) {
                    Some(m) => m,
                    None => {
                        let m = new_id();
                        std::fs::write(path.join(MARKER), format!("{}\n", serde_json::to_string_pretty(&json!({"glossa_library": 1, "id": m}))?))?;
                        m
                    }
                };
                let id = new_id();
                let label = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                s.write("library.add_folder", |tx| tx.create("library_folders", &["id"], vec![("id", t(&id)), ("label", t(&label)),
                    ("volume_id", t(&mid)), ("path_on_volume", t(&p)), ("last_seen_at", i(since))]))?;
                id
            }
        };
        added += scan(s, &id, &path, &mut errors)?;
        shown.extend(folders(s)?.into_iter().filter(|f| f.id == id));
    }
    let summary = format!("{added} books added");
    Ok(json!({"added": added, "copied": 0, "folders": shown, "licences": [], "since": since, "errors": errors, "summary": summary}))
}

pub const PERSONAL_LIMIT: &str = r#"{"percent":10}"#;

/// The catalogue list: text, kind, paging and added_since filters.
pub fn items(s: &Store, p: &serde_json::Value) -> Res<serde_json::Value> {
    let mut cond = vec!["i.deleted_at IS NULL".to_string()];
    let mut args: Vec<Value> = vec![];
    if let Some(x) = p["text"].as_str().filter(|x| !x.is_empty()) {
        cond.push("(i.title LIKE ?1 OR i.subtitle LIKE ?1 OR EXISTS (SELECT 1 FROM item_people ip JOIN people pe ON pe.id = ip.person_id WHERE ip.item_id = i.id AND pe.name LIKE ?1))".into());
        args.push(t(format!("%{x}%")));
    }
    if let Some(x) = p["kind"].as_str().filter(|x| !x.is_empty()) { args.push(t(x)); cond.push(format!("i.kind = ?{}", args.len())) }
    if let Some(x) = p["added_since"].as_i64().filter(|x| *x > 0) { args.push(i(x)); cond.push(format!("i.created_at >= ?{}", args.len())) }
    let w = cond.join(" AND ");
    let limit = p["limit"].as_i64().filter(|n| *n > 0).unwrap_or(100).min(1000);
    let offset = p["offset"].as_i64().unwrap_or(0).max(0);
    let online: HashMap<String, bool> = folders(s)?.into_iter().map(|f| (f.id, f.online)).collect();
    let c = s.conn();
    let total: i64 = c.query_row(&format!("SELECT COUNT(*) FROM items i WHERE {w}"), params_from_iter(&args), |r| r.get(0))?;
    let mut q = c.prepare(&format!("SELECT i.id, i.kind, i.title, COALESCE(i.subtitle,''), COALESCE(i.year,0), COALESCE(i.language,''), COALESCE(l.type,''), COALESCE(l.origin,'') FROM items i LEFT JOIN licences l ON l.item_id = i.id WHERE {w} ORDER BY i.title COLLATE NOCASE, i.id LIMIT {limit} OFFSET {offset}"))?;
    let rows = q.query_map(params_from_iter(&args), |r| {
        let kind: String = r.get(6)?;
        let public = kind == "public_domain";
        Ok((r.get::<_, String>(0)?, json!({"id": r.get::<_, String>(0)?, "kind": r.get::<_, String>(1)?, "title": r.get::<_, String>(2)?,
            "subtitle": r.get::<_, String>(3)?, "year": r.get::<_, i64>(4)?, "language": r.get::<_, String>(5)?,
            "licence": kind, "licence_origin": r.get::<_, String>(7)?,
            "licence_name": if public { "Free to use" } else { "Personal copy" },
            "licence_kind": {"kind": if public { "free" } else { "personal" }, "name": if public { "Free to use" } else { "Personal copy" }, "sentence": "", "tags": []}})))
    })?.collect::<Result<Vec<_>, _>>()?;
    let mut out = vec![];
    let mut authors = c.prepare("SELECT pe.name FROM item_people ip JOIN people pe ON pe.id = ip.person_id WHERE ip.item_id = ? AND ip.role = 'author' ORDER BY ip.position")?;
    let mut file = c.prepare("SELECT folder_id FROM files WHERE item_id = ? AND deleted_at IS NULL LIMIT 1")?;
    for (id, mut v) in rows {
        let a: Vec<String> = authors.query_map([&id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let folder: Option<String> = file.query_row(params![id], |r| r.get(0)).optional()?;
        v["authors"] = json!(a);
        v["status"] = json!(match folder { Some(f) if online.get(&f) == Some(&true) => "online", Some(_) => "offline", None => "missing" });
        out.push(v);
    }
    Ok(json!({"items": out, "total": total}))
}

trait Local { fn has_tag_name_local(&self, n: &str) -> bool; }
impl Local for roxmltree::Node<'_, '_> {
    fn has_tag_name_local(&self, n: &str) -> bool { self.is_element() && self.tag_name().name() == n }
}
