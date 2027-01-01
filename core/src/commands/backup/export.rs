//! export.data: the person's notes, highlights, lists, collections, reading plans and documents,
//! written to a folder or a .zip in open formats.

use super::model::{ANCHOR_FIELDS, Field, ITEM, Kind, TYPES, Type};
use super::{fault, gojson, model, open_read_only, said, vacuum_into};
use crate::annotations::time;
use crate::commands::datadir::clean;
use crate::commands::reference;
use crate::commands::tx::{int, string, text};
use crate::commands::{Res, Tx, bad_params, picture};
use crate::store::sql::Conn;
use crate::store::{Row, Val};
use crate::verse::Range;
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};

const FORMAT_VERSION: i64 = 1;
pub const FORMAT: &str = "glossa-export";

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Params {
    path: String,
    types: Option<Vec<String>>,
    history: bool,
    data_dir: String,
    /// The time by the app's clock.
    at: i64,
    app_version: String,
    device: String,
    /// An empty folder of the app's own for the snapshot the export reads.
    temp: PathBuf,
}

/// The groups chosen by name: all of them when none is named.
pub fn choose(names: &Option<Vec<String>>) -> Res<BTreeSet<&'static str>> {
    let all = names.as_ref().is_none_or(Vec::is_empty);
    let mut groups = BTreeSet::new();
    if all {
        groups.extend(model::GROUPS);
    }
    for n in names.iter().flatten() {
        let Some(g) = model::GROUPS.iter().find(|g| *g == n) else {
            return Err(bad_params(format!(
                "unknown type {n:?} (use {})",
                model::GROUPS.join(", ")
            )));
        };
        groups.insert(*g);
    }
    // Notes and documents refer to their folders, so the folders travel with them.
    if groups.contains("note") || groups.contains("document") {
        groups.insert("folder");
    }
    Ok(groups)
}

/// Where the files of an export go.
enum Sink {
    Folder(PathBuf),
    Zip {
        writer: Box<zip::ZipWriter<std::fs::File>>,
        prefix: String,
        modified: zip::DateTime,
    },
}

impl Sink {
    fn write(&mut self, name: &str, data: &[u8]) -> Res<()> {
        match self {
            Sink::Folder(root) => {
                let path = root.join(name);
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(said(dir))?;
                }
                std::fs::write(&path, data).map_err(said(&path))
            }
            Sink::Zip {
                writer,
                prefix,
                modified,
            } => {
                let options = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated)
                    .large_file(data.len() >= u32::MAX as usize)
                    .last_modified_time(*modified);
                writer
                    .start_file(format!("{prefix}/{name}"), options)
                    .map_err(|e| fault(e.to_string()))?;
                writer.write_all(data).map_err(|e| fault(e.to_string()))
            }
        }
    }

    fn close(self) -> Res<()> {
        if let Sink::Zip { writer, .. } = self {
            writer.finish().map_err(|e| fault(e.to_string()))?;
        }
        Ok(())
    }
}

/// {"$date": "2006-01-02T15:04:05.000Z"}.
fn date(ms: i64) -> String {
    let whole = time::stamp(ms);
    let text = format!("{}.{:03}Z", &whole[..whole.len() - 1], ms.rem_euclid(1000));
    gojson::object([("$date", gojson::string(&text).as_str())])
}

/// Milliseconds at the start of an ISO date.
fn day(s: &str) -> Option<i64> {
    (s.len() == 10)
        .then(|| time::parse_rfc3339(&format!("{s}T00:00:00Z")))
        .flatten()
}

/// A column's value as the export writes it.
fn encode(f: &Field, v: &Val) -> Res<String> {
    if matches!(v, Val::Null) {
        return Ok("null".into());
    }
    let one = |s: String| gojson::array(&[gojson::string(&s)]);
    Ok(match f.kind {
        Kind::Text => gojson::string(&gojson::sprint(v)),
        Kind::Number => gojson::value(v),
        Kind::DateTime => match v {
            Val::Int(ms) => date(*ms),
            _ => {
                return Err(fault(format!(
                    "{}: not a timestamp: {}",
                    f.name,
                    gojson::sprint(v)
                )));
            }
        },
        Kind::Date => {
            let s = gojson::sprint(v);
            day(&s).map_or_else(|| gojson::string(&s), date)
        }
        Kind::Choice(_) => one(gojson::sprint(v)),
        Kind::Relation(_) => one(format!("any://{}", gojson::sprint(v))),
        Kind::Json => {
            // JSON that is already compact goes in as it is; anything else stays a string.
            let s = gojson::sprint(v);
            let object = s.starts_with('{') || s.starts_with('[');
            let valid = || serde_json::from_str::<serde::de::IgnoredAny>(&s).is_ok();
            if object && valid() && gojson::compact(&s) == s {
                s
            } else {
                gojson::string(&s)
            }
        }
        Kind::Body => return Err(fault(format!("{}: unsupported kind", f.name))),
    })
}

/// The file name stem of a row: the id, or the key parts joined by "." (IDs never contain a dot).
/// A NULL key part is written "_".
fn object_id(t: &Type, r: &Row) -> String {
    let parts: Vec<String> = t
        .key
        .iter()
        .map(|c| match r.value(c) {
            Val::Null => "_".into(),
            v => gojson::sprint(&v),
        })
        .collect();
    parts.join(".")
}

/// The readable reference for verse columns, such as "Romans 8:28".
fn reference_of(start: &Val, end: &Val) -> Option<String> {
    let Val::Int(s) = *start else { return None };
    let e = match *end {
        Val::Int(e) => e,
        _ => s,
    };
    let valid = |id: i64| {
        let (b, c, v) = reference::parts(id);
        reference::book(b).is_some_and(|b| reference::make(b, c, v).is_ok())
    };
    (valid(s) && valid(e)).then(|| reference::display(Range { start: s, end: e }))
}

struct Export {
    out: Sink,
    anchors: HashMap<String, Row>,
    /// The books that what is exported refers to.
    items: BTreeSet<String>,
    pictures: BTreeSet<String>,
    counts: BTreeMap<String, String>,
    count: BTreeMap<String, usize>,
}

impl Export {
    fn counted(&mut self, name: &str) {
        let n = self.count.entry(name.to_string()).or_default();
        *n += 1;
        self.counts.insert(name.to_string(), n.to_string());
    }

    /// The anchor's verse range and locator, as properties of the object.
    fn anchor(&mut self, props: &mut BTreeMap<String, String>, r: &Row) -> Res<()> {
        let id = r.value("anchor_id");
        if matches!(id, Val::Null) {
            props.insert("anchor_id".into(), "null".into());
            return Ok(());
        }
        let Some(a) = self.anchors.get(&gojson::sprint(&id)) else {
            return Err(fault(format!("anchor {} is missing", gojson::sprint(&id))));
        };
        props.insert("anchor_id".into(), gojson::value(&id));
        for f in ANCHOR_FIELDS {
            props.insert(f.name.into(), encode(f, &a.value(f.column))?);
        }
        if let Some(text) = reference_of(&a.value("verse_start"), &a.value("verse_end")) {
            props.insert("ref".into(), gojson::string(&text));
        }
        if !matches!(a.value("item_id"), Val::Null) {
            self.items.insert(gojson::sprint(&a.value("item_id")));
        }
        Ok(())
    }

    fn object(&mut self, t: &Type, r: &Row) -> Res<()> {
        let id = object_id(t, r);
        let failed = |e: crate::commands::Error| fault(format!("{} {id}: {}", t.name, e.message));
        let mut props = BTreeMap::new();
        props.insert("id".to_string(), gojson::string(&id));
        props.insert("type".to_string(), gojson::string(t.name));
        let mut body = None;
        for f in t.fields {
            let v = r.value(f.column);
            if f.kind == Kind::Body {
                let text = gojson::sprint(&v);
                self.pictures.extend(picture::ids(&text));
                body = Some(text);
                continue;
            }
            props.insert(f.name.into(), encode(f, &v).map_err(failed)?);
            if f.kind == Kind::Relation("item") && !matches!(v, Val::Null) {
                self.items.insert(gojson::sprint(&v));
            }
        }
        if t.anchor {
            self.anchor(&mut props, r).map_err(failed)?;
        }
        if t.name == "plan_day"
            && let Some(text) = reference_of(&r.value("verse_start"), &r.value("verse_end"))
        {
            props.insert("ref".into(), gojson::string(&text));
        }
        let stem = format!("objects/{}/{id}", t.name);
        self.out
            .write(&format!("{stem}.json"), &gojson::file(&gojson::map(&props)))?;
        if let Some(body) = body {
            // One newline ends the file; an empty body is an empty file.
            let body = if body.is_empty() { body } else { body + "\n" };
            self.out.write(&format!("{stem}.md"), body.as_bytes())?;
        }
        self.counted(t.name);
        Ok(())
    }
}

/// Every row of a table, ordered by the given columns.
fn rows(sn: &Conn, table: &str, order: &[&str]) -> Res<Vec<Row>> {
    let mut sql = format!("SELECT * FROM {table}");
    if !order.is_empty() {
        sql = format!("{sql} ORDER BY {}", order.join(", "));
    }
    Ok(sn.query(&sql, &[])?)
}

/// types.json: the properties of each type written.
fn types_json(used: &[Type]) -> Vec<u8> {
    let property = |key: &str, kind: &str, format: &str, config: Option<String>, file: &str| {
        let (key, kind_json) = (gojson::string(key), gojson::string(kind));
        let (format_json, file_json) = (gojson::string(format), gojson::string(file));
        let mut fields = vec![("key", key.as_str()), ("kind", kind_json.as_str())];
        if !format.is_empty() {
            fields.push(("xFormat", &format_json));
        }
        if let Some(c) = &config {
            fields.push(("config", c));
        }
        if !file.is_empty() {
            fields.push(("file", &file_json));
        }
        gojson::object(fields)
    };
    let of = |f: &Field| {
        let (kind, format, config, file) = match f.kind {
            Kind::Text => ("string", "text", None, ""),
            Kind::Number => ("number", "number", None, ""),
            Kind::DateTime => ("datetime", "datetime", None, ""),
            Kind::Date => ("datetime", "date", None, ""),
            Kind::Choice(options) => {
                let all: Vec<String> = options.iter().map(|o| gojson::string(o)).collect();
                let c = gojson::object([("options", gojson::array(&all).as_str())]);
                ("array", "choice", Some(c), "")
            }
            Kind::Relation(target) => {
                let c = gojson::object([("target", gojson::string(target).as_str())]);
                ("array", "relation", Some(c), "")
            }
            Kind::Json => ("object", "", None, ""),
            Kind::Body => ("string", "markdown", None, ".md"),
        };
        property(f.name, kind, format, config, file)
    };
    let plain = |key: &str| property(key, "string", "text", None, "");
    let entries: Vec<String> = used
        .iter()
        .map(|t| {
            let mut all = vec![plain("id")];
            all.extend(t.fields.iter().map(of));
            if t.anchor {
                all.extend([plain("anchor_id"), plain("ref")]);
                all.extend(ANCHOR_FIELDS.iter().map(of));
            }
            gojson::object([
                ("xKey", gojson::string(t.name).as_str()),
                ("name", gojson::string(&t.name.replace('_', " ")).as_str()),
                ("properties", gojson::array(&all).as_str()),
            ])
        })
        .collect();
    gojson::file(&gojson::array(&entries))
}

/// The change log for the exported tables, one change per line.
fn history(sn: &Conn, out: &mut Sink, used: &[Type]) -> Res<usize> {
    let mut tables: Vec<&str> = used.iter().map(|t| t.table).collect();
    tables.push("anchors");
    tables.sort_unstable();
    let marks = vec!["?"; tables.len()].join(",");
    let args: Vec<Val> = tables.iter().map(|&t| text(t)).collect();
    let changes = sn.query(
        &format!(
            "SELECT id, device_id, hlc, command, object_type, object_id, op, field,
		before_json, after_json, created_at FROM changes WHERE object_type IN ({marks}) ORDER BY hlc, id"
        ),
        &args,
    )?;
    let mut lines = String::new();
    for r in &changes {
        let mut line = BTreeMap::new();
        for (key, column) in [
            ("id", "id"),
            ("device", "device_id"),
            ("hlc", "hlc"),
            ("command", "command"),
            ("object_type", "object_type"),
            ("object_id", "object_id"),
            ("op", "op"),
        ] {
            line.insert(key.to_string(), gojson::string(&string(r, column)));
        }
        line.insert("created_at".into(), date(int(r, "created_at")));
        if !matches!(r.value("field"), Val::Null) {
            line.insert("field".into(), gojson::string(&string(r, "field")));
        }
        for (key, column) in [("before", "before_json"), ("after", "after_json")] {
            if !matches!(r.value(column), Val::Null) {
                let raw = string(r, column);
                serde_json::from_str::<serde::de::IgnoredAny>(&raw)?;
                line.insert(key.to_string(), gojson::compact(&raw));
            }
        }
        lines.push_str(&gojson::escape(&gojson::map(&line)));
        lines.push('\n');
    }
    out.write("history.jsonl", lines.as_bytes())?;
    Ok(changes.len())
}

fn write_export(
    tx: &mut Tx,
    sn: &Conn,
    out: Sink,
    groups: &BTreeSet<&str>,
    p: &Params,
) -> Res<(Sink, BTreeMap<String, usize>)> {
    let anchors = rows(sn, "anchors", &[])?;
    let mut e = Export {
        out,
        anchors: anchors.into_iter().map(|r| (string(&r, "id"), r)).collect(),
        items: BTreeSet::new(),
        pictures: BTreeSet::new(),
        counts: BTreeMap::new(),
        count: BTreeMap::new(),
    };
    let mut used = Vec::new();
    for t in TYPES.iter().filter(|t| groups.contains(t.group)) {
        used.push(*t);
        for r in rows(sn, t.table, t.key)? {
            e.object(t, &r)?;
        }
    }
    if !e.items.is_empty() {
        let wanted = std::mem::take(&mut e.items);
        for r in rows(sn, ITEM.table, ITEM.key)? {
            if wanted.contains(&string(&r, "id")) {
                e.object(&ITEM, &r)?;
            }
        }
        used.push(ITEM);
    }
    // The pictures the exported notes and sermons use, so that text and pictures travel together.
    // One this device does not have yet is left out.
    for id in std::mem::take(&mut e.pictures) {
        let Ok(info) = picture::lookup(tx, &id) else {
            continue;
        };
        let Ok(Some(data)) = picture::bytes(tx, &id) else {
            continue;
        };
        let ext = picture::ext_for(info["mime"].as_str().unwrap_or_default());
        e.out.write(&format!("pictures/{id}.{ext}"), &data)?;
        e.counted("picture");
    }
    e.out.write("types.json", &types_json(&used))?;
    let changes = if p.history {
        history(sn, &mut e.out, &used)?
    } else {
        0
    };
    let version = sn.query("PRAGMA user_version", &[])?;
    let version = version.first().map_or(0, |r| int(r, "user_version"));
    let texts = [
        gojson::string(FORMAT),
        FORMAT_VERSION.to_string(),
        gojson::string(&p.app_version),
        version.to_string(),
        gojson::string(&p.device),
        date(p.at),
        gojson::string(
            "any value encodings: docs.any.org/database/data-types and /database/markdown-import-export",
        ),
        gojson::map(&e.counts),
        p.history.to_string(),
        changes.to_string(),
    ];
    let names = [
        "format",
        "format_version",
        "app_version",
        "schema_version",
        "device",
        "exported_at",
        "encoding",
        "counts",
        "history",
        "history_changes",
    ];
    let fields = names
        .into_iter()
        .zip(texts.iter().map(String::as_str))
        .filter(|&(name, _)| name != "history_changes" || changes > 0);
    e.out
        .write("manifest.json", &gojson::file(&gojson::object(fields)))?;
    Ok((e.out, e.count))
}

/// parent/name, or parent/name-2 and so on if it exists, made new.
fn fresh_dir(parent: &Path, name: &str) -> Res<PathBuf> {
    std::fs::create_dir_all(parent).map_err(said(parent))?;
    for i in 1.. {
        let mut dir = clean(&parent.join(name));
        if i > 1 {
            dir.as_mut_os_string().push(format!("-{i}"));
        }
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(said(&dir)(e)),
        }
    }
    Err(fault("no folder to export to"))
}

fn open_sink(p: &Params) -> Res<(Sink, PathBuf)> {
    let stamp = time::stamp(p.at);
    let name = format!("glossa-export-{}", &stamp[..10]);
    if p.path.to_lowercase().ends_with(".zip") {
        let path = PathBuf::from(&p.path);
        if std::fs::metadata(&path).is_ok() {
            return Err(bad_params(format!("{} already exists", p.path)));
        }
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(said(dir))?;
        }
        let file = std::fs::File::create(&path).map_err(said(&path))?;
        let number = |from: usize, to: usize| stamp[from..to].parse::<u8>().unwrap_or(0);
        let modified = zip::DateTime::from_date_and_time(
            stamp[..4].parse().unwrap_or(1980),
            number(5, 7),
            number(8, 10),
            number(11, 13),
            number(14, 16),
            number(17, 19),
        )
        .unwrap_or_default();
        let sink = Sink::Zip {
            writer: Box::new(zip::ZipWriter::new(file)),
            prefix: name,
            modified,
        };
        return Ok((sink, path));
    }
    let parent = if p.path.is_empty() {
        Path::new(&p.data_dir).join("exports")
    } else {
        PathBuf::from(&p.path)
    };
    let root = fresh_dir(&parent, &name)?;
    Ok((Sink::Folder(root.clone()), root))
}

pub fn run(tx: &mut Tx, p: Params) -> Res {
    let groups = choose(&p.types)?;
    let (out, result) = open_sink(&p)?;
    // Every table is read from one snapshot, so that the export comes from one moment.
    let written = (|| {
        let snapshot = p.temp.join("snapshot.db");
        vacuum_into(tx, &snapshot)?;
        let db = open_read_only(&snapshot)?;
        let sn = Conn(unsafe { db.handle() });
        let (out, counts) = write_export(tx, &sn, out, &groups, &p)?;
        out.close()?;
        Ok(counts)
    })();
    let counts = match written {
        Ok(c) => c,
        Err(e) => {
            if result.is_dir() {
                let _ = std::fs::remove_dir_all(&result);
            } else {
                let _ = std::fs::remove_file(&result);
            }
            return Err(e);
        }
    };
    let bytes = std::fs::metadata(&result)
        .ok()
        .filter(|m| !m.is_dir())
        .map_or(0, |m| m.len());
    Ok(json!({"path": result.to_string_lossy(), "counts": counts, "bytes": bytes}) as Json)
}
