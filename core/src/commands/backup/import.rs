//! import.data: merges an export back in. Matching IDs are updated, new ones created, and every
//! change is logged.

use super::export::{FORMAT, choose};
use super::model::{ANCHOR, ANCHOR_FIELDS, Field, ITEM, Kind, TYPES, Type};
use super::{fault, gojson};
use crate::annotations::time;
use crate::commands::datadir::clean;
use crate::commands::{Error, Res, Tx, bad_params, picture};
use crate::store::{Row, Val};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// What exports made before the rename (Xegesis) say; they still import.
const LEGACY_FORMAT: &str = "xegesis-export";
/// The largest single file read from an export.
const MAX_FILE: u64 = 256 << 20;

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Params {
    path: String,
    types: Option<Vec<String>>,
}

/// An export folder or .zip file, opened.
enum Source {
    Folder(PathBuf),
    Zip {
        archive: zip::ZipArchive<std::fs::File>,
        /// The files by their cleaned names.
        files: BTreeMap<String, usize>,
        /// The folder in the zip that holds the export, with its slash, or "".
        root: String,
    },
}

/// A zip entry's name as a path inside the zip: no leading slash and no "..".
fn inside_zip(name: &str) -> String {
    let parts = Path::new(name).components().filter_map(|c| match c {
        Component::Normal(p) => p.to_str(),
        _ => None,
    });
    parts.collect::<Vec<_>>().join("/")
}

impl Source {
    /// A file's contents, or None when there is no such file.
    fn read(&mut self, name: &str) -> Res<Option<Vec<u8>>> {
        let limited = |r: &mut dyn Read| {
            let mut out = Vec::new();
            r.take(MAX_FILE + 1)
                .read_to_end(&mut out)
                .map_err(|e| fault(format!("{name}: {e}")))?;
            if out.len() as u64 > MAX_FILE {
                return Err(fault(format!("{name} is too large")));
            }
            Ok(Some(out))
        };
        match self {
            Source::Folder(dir) => match std::fs::File::open(dir.join(name)) {
                Ok(mut f) => limited(&mut f),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(fault(format!("{name}: {e}"))),
            },
            Source::Zip {
                archive,
                files,
                root,
            } => {
                let Some(&i) = files.get(&format!("{root}{name}")) else {
                    return Ok(None);
                };
                let mut f = archive.by_index(i).map_err(|e| fault(e.to_string()))?;
                limited(&mut f)
            }
        }
    }

    /// The names in a folder of the export, in order, and whether each is a folder. None when
    /// there is no such folder.
    fn list(&self, dir: &str) -> Res<Option<Vec<(String, bool)>>> {
        match self {
            Source::Folder(root) => {
                let read = std::fs::read_dir(root.join(dir));
                let entries = match read {
                    Ok(e) => e,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                    Err(e) => return Err(fault(format!("{dir}: {e}"))),
                };
                let mut out = Vec::new();
                for e in entries {
                    let e = e.map_err(|e| fault(format!("{dir}: {e}")))?;
                    let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
                    out.push((e.file_name().to_string_lossy().into_owned(), is_dir));
                }
                out.sort();
                Ok(Some(out))
            }
            Source::Zip { files, root, .. } => {
                let mut start = format!("{root}{dir}");
                if !dir.is_empty() {
                    start.push('/');
                }
                let mut out = BTreeMap::new();
                for name in files.keys().filter_map(|n| n.strip_prefix(&start)) {
                    match name.split_once('/') {
                        Some((folder, _)) => out.insert(folder.to_string(), true),
                        None => out.insert(name.to_string(), false),
                    };
                }
                Ok((!out.is_empty()).then(|| out.into_iter().collect()))
            }
        }
    }

    fn has_manifest(&mut self, root: &str) -> bool {
        match self {
            Source::Folder(dir) => dir.join(root).join("manifest.json").exists(),
            Source::Zip { files, .. } => files.contains_key(&format!("{root}manifest.json")),
        }
    }
}

/// Opens an export folder or .zip. A zip may hold the export at its root or in one folder, as the
/// exporter writes it.
fn open(path: &str) -> Res<Source> {
    let meta = std::fs::metadata(path).map_err(|e| bad_params(format!("stat {path}: {e}")))?;
    let mut source = if meta.is_dir() {
        Source::Folder(clean(Path::new(path)))
    } else {
        let not = |e: String| bad_params(format!("{path} is not a folder or zip file: {e}"));
        let file = std::fs::File::open(path).map_err(|e| not(e.to_string()))?;
        let mut archive = zip::ZipArchive::new(file).map_err(|e| not(e.to_string()))?;
        let mut files = BTreeMap::new();
        for i in 0..archive.len() {
            let entry = archive.by_index_raw(i).map_err(|e| not(e.to_string()))?;
            if !entry.is_dir() {
                files.insert(inside_zip(entry.name()), i);
            }
        }
        Source::Zip {
            archive,
            files,
            root: String::new(),
        }
    };
    if source.has_manifest("") {
        return Ok(source);
    }
    for (name, is_dir) in source.list("")?.unwrap_or_default() {
        if is_dir && source.has_manifest(&format!("{name}/")) {
            match &mut source {
                Source::Folder(dir) => dir.push(&name),
                Source::Zip { root, .. } => *root = format!("{name}/"),
            }
            return Ok(source);
        }
    }
    Err(bad_params(format!(
        "{path} has no manifest.json: not a OpenGlossa export"
    )))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Manifest {
    format: Option<String>,
    format_version: Option<i64>,
}

fn check_manifest(source: &mut Source) -> Res<()> {
    let Some(b) = source.read("manifest.json")? else {
        return Err(fault("manifest.json is missing"));
    };
    let m: Option<Manifest> =
        serde_json::from_slice(&b).map_err(|e| bad_params(format!("manifest.json: {e}")))?;
    let m = m.unwrap_or_default();
    let format = m.format.unwrap_or_default();
    if format != FORMAT && format != LEGACY_FORMAT {
        return Err(bad_params(format!(
            "manifest.json: format is {format:?}, not {FORMAT:?}"
        )));
    }
    let version = m.format_version.unwrap_or(0);
    if version > 1 {
        return Err(bad_params(format!(
            "this export is format version {version}; this OpenGlossa reads up to 1"
        )));
    }
    Ok(())
}

type Props = BTreeMap<String, Box<RawValue>>;

struct Object {
    t: Type,
    file: String,
    props: Props,
    body: Option<String>,
}

/// A property that is a string, or "" when it is not.
fn string_prop(props: &Props, name: &str) -> String {
    props
        .get(name)
        .and_then(|v| serde_json::from_str(v.get()).ok())
        .unwrap_or_default()
}

/// The one object a relation property names, or "".
fn relation_prop(props: &Props, name: &str) -> String {
    let list: Vec<String> = props
        .get(name)
        .and_then(|v| serde_json::from_str(v.get()).ok())
        .unwrap_or_default();
    match list.as_slice() {
        [one] => one.strip_prefix("any://").unwrap_or(one).to_string(),
        _ => String::new(),
    }
}

/// Puts parents before children.
fn parents_first(objects: &mut [Object]) {
    let parent: HashMap<String, String> = objects
        .iter()
        .map(|o| {
            (
                string_prop(&o.props, "id"),
                relation_prop(&o.props, "parent"),
            )
        })
        .collect();
    let depth = |o: &Object| {
        let mut d = 0;
        let mut p = parent.get(&string_prop(&o.props, "id"));
        while let Some(id) = p.filter(|id| !id.is_empty() && d < parent.len()) {
            p = parent.get(id);
            d += 1;
        }
        d
    };
    objects.sort_by_cached_key(depth);
}

fn load_type(source: &mut Source, t: Type) -> Res<Vec<Object>> {
    let dir = format!("objects/{}", t.name);
    let mut out = Vec::new();
    for (name, is_dir) in source.list(&dir)?.unwrap_or_default() {
        let Some(stem) = name.strip_suffix(".json").filter(|_| !is_dir) else {
            continue;
        };
        let file = format!("{dir}/{name}");
        let b = source.read(&file)?.unwrap_or_default();
        let props: Option<Props> =
            serde_json::from_slice(&b).map_err(|e| bad_params(format!("{file}: {e}")))?;
        let body = source.read(&format!("{dir}/{stem}.md"))?.map(|md| {
            let md = String::from_utf8_lossy(&md).into_owned();
            md.strip_suffix('\n').map(str::to_string).unwrap_or(md)
        });
        out.push(Object {
            t,
            file,
            props: props.unwrap_or_default(),
            body,
        });
    }
    Ok(out)
}

/// A number written as JSON or, as Go also took it, as a string holding one.
fn number(raw: &str) -> Option<Val> {
    let n: serde_json::Number = match serde_json::from_str::<String>(raw) {
        Ok(s) => serde_json::from_str(&s).ok()?,
        Err(_) => serde_json::from_str(raw).ok()?,
    };
    n.as_i64()
        .map(Val::Int)
        .or_else(|| n.as_f64().map(Val::Real))
}

/// {"$date": "..."} or {"$date": milliseconds}.
fn decode_date(f: &Field, raw: &str) -> Res<Val> {
    // A start_date that was not an ISO date.
    if f.kind == Kind::Date && raw.starts_with('"') {
        return Ok(Val::Text(serde_json::from_str(raw)?));
    }
    let wanted = || fault(format!(r#"{}: want {{"$date": ...}}"#, f.name));
    let object: BTreeMap<String, Box<RawValue>> =
        serde_json::from_str(raw).map_err(|_| wanted())?;
    let d = object.get("$date").ok_or_else(wanted)?.get();
    let bad = |e: &str| fault(format!("{}: {e}", f.name));
    let ms = if d.starts_with('"') {
        let s: String = serde_json::from_str(d)?;
        time::parse_rfc3339(&s).ok_or_else(|| bad("not a time"))?
    } else {
        let n: Option<i64> = serde_json::from_str(d).map_err(|e| bad(&e.to_string()))?;
        n.unwrap_or(0)
    };
    Ok(match f.kind {
        Kind::Date => Val::Text(time::stamp(ms)[..10].to_string()),
        _ => Val::Int(ms),
    })
}

/// A property as read from the file, as the value its column holds.
fn decode(f: &Field, raw: &RawValue) -> Res<Val> {
    let raw = raw.get();
    if raw == "null" {
        return Ok(Val::Null);
    }
    let bad = |e: &str| fault(format!("{}: {e}", f.name));
    Ok(match f.kind {
        Kind::Text => Val::Text(serde_json::from_str(raw).map_err(|e| bad(&e.to_string()))?),
        Kind::Number => number(raw).ok_or_else(|| bad("not a number"))?,
        Kind::DateTime | Kind::Date => decode_date(f, raw)?,
        Kind::Choice(_) | Kind::Relation(_) => {
            let list: Vec<String> =
                serde_json::from_str(raw).map_err(|_| bad("want an array with one value"))?;
            let [one] = list.as_slice() else {
                return Err(bad("want an array with one value"));
            };
            Val::Text(one.strip_prefix("any://").unwrap_or(one).to_string())
        }
        Kind::Json if raw.starts_with('"') => Val::Text(serde_json::from_str(raw)?),
        Kind::Json => Val::Text(gojson::compact(raw)),
        Kind::Body => return Err(bad("unsupported kind")),
    })
}

/// An object's properties as a table row. A property that is absent leaves the column out; one
/// that is null sets it to NULL.
fn row_of(o: &Object) -> Res<Row> {
    let mut out = Row::default();
    for f in o.t.fields {
        if f.kind == Kind::Body {
            out.set(f.column, Val::Text(o.body.clone().unwrap_or_default()));
        } else if let Some(raw) = o.props.get(f.name) {
            out.set(f.column, decode(f, raw)?);
        }
    }
    if let [key] = o.t.key
        && matches!(out.value(key), Val::Null)
    {
        let id = string_prop(&o.props, "id");
        if !id.is_empty() {
            out.set(key, Val::Text(id));
        }
    }
    Ok(out)
}

/// Whether two values are written the same in JSON.
fn same_value(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Int(i), Val::Real(f)) | (Val::Real(f), Val::Int(i)) => *f == *i as f64,
        _ => gojson::value(a) == gojson::value(b),
    }
}

/// Whether time stamp a is later than b. A missing or unreadable stamp is never newer.
fn newer(a: &Val, b: &Val) -> bool {
    let number = |v: &Val| match v {
        Val::Int(i) => Some(*i as f64),
        Val::Real(f) => Some(*f),
        _ => None,
    };
    matches!((number(a), number(b)), (Some(x), Some(y)) if x > y)
}

#[derive(Default)]
struct Counts {
    created: BTreeMap<&'static str, usize>,
    updated: BTreeMap<&'static str, usize>,
    unchanged: BTreeMap<&'static str, usize>,
}

/// Creates the row, or updates the existing row with the same key. Items are only created.
fn upsert(tx: &mut Tx, t: &Type, new: &Row, counts: &mut Counts) -> Res<()> {
    let mut key = Row::default();
    for c in t.key {
        let v = new.value(c);
        if matches!(v, Val::Null) {
            return Err(fault(format!("missing key {c}")));
        }
        key.set(c, v);
    }
    let Some(before) = tx.get(t.table, &key)? else {
        tx.create(t.table, new)?;
        *counts.created.entry(t.name).or_default() += 1;
        return Ok(());
    };
    let mut changed = Row::default();
    for (c, v) in &new.0 {
        if !t.key.contains(&c.as_str()) && !same_value(&before.value(c), v) {
            changed.set(c, v.clone());
        }
    }
    // An older export must not undo edits made since it was taken.
    if changed.0.is_empty()
        || t.name == "item"
        || newer(&before.value("updated_at"), &new.value("updated_at"))
    {
        *counts.unchanged.entry(t.name).or_default() += 1;
        return Ok(());
    }
    tx.update(t.table, &key, &changed)?;
    *counts.updated.entry(t.name).or_default() += 1;
    Ok(())
}

fn apply(tx: &mut Tx, o: &Object, counts: &mut Counts) -> Res<()> {
    let mut new = row_of(o)?;
    if o.t.anchor
        && let Some(raw) = o.props.get("anchor_id")
    {
        if raw.get() == "null" {
            new.set("anchor_id", Val::Null);
        } else {
            let id: String =
                serde_json::from_str(raw.get()).map_err(|e| fault(format!("anchor_id: {e}")))?;
            let mut anchor = Row::default();
            anchor.set("id", Val::Text(id.clone()));
            for f in ANCHOR_FIELDS {
                if let Some(raw) = o.props.get(f.name) {
                    anchor.set(f.column, decode(f, raw)?);
                }
            }
            upsert(tx, &ANCHOR, &anchor, counts)?;
            new.set("anchor_id", Val::Text(id));
        }
    }
    upsert(tx, &o.t, &new, counts)
}

/// A fault says which file it came from; an answer to the caller is left as it is.
fn named(file: &str, mut e: Error) -> Error {
    if e.code.is_empty() {
        e.message = format!("{file}: {}", e.message);
    }
    e
}

/// Keeps the pictures of an export (pictures/<id>.<ext>) before its notes arrive, so no note is
/// without its picture. Each goes through the same checks as one added in the app, and is logged
/// as one.
fn pictures(tx: &mut Tx, source: &mut Source) -> Res<()> {
    let command = tx.ctx.command.clone();
    tx.ctx.command = command.replacen("import.data", "picture.add", 1);
    for (name, is_dir) in source.list("pictures").ok().flatten().unwrap_or_default() {
        if is_dir {
            continue;
        }
        let file = format!("pictures/{name}");
        let data = source.read(&file)?.unwrap_or_default();
        picture::add(tx, data).map_err(|e| named(&file, e))?;
    }
    tx.ctx.command = command;
    Ok(())
}

pub fn run(tx: &mut Tx, p: Params) -> Res {
    let groups = choose(&p.types)?;
    let mut source = open(&p.path)?;
    check_manifest(&mut source)?;
    // Everything is read before anything is written, in an order that satisfies foreign keys.
    let mut objects = Vec::new();
    let chosen = TYPES.iter().filter(|t| groups.contains(t.group));
    for t in std::iter::once(&ITEM).chain(chosen) {
        let mut all = load_type(&mut source, *t)?;
        if t.name == "collection" || t.name == "folder" {
            parents_first(&mut all);
        }
        objects.extend(all);
    }
    pictures(tx, &mut source)?;
    let mut counts = Counts::default();
    for o in &objects {
        apply(tx, o, &mut counts).map_err(|e| named(&o.file, e))?;
    }
    Ok(json!({"created": counts.created, "updated": counts.updated,
        "unchanged": counts.unchanged}) as Json)
}
