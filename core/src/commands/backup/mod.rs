//! Backup copies of library.db and the schedule that makes them (internal/backup). The export and
//! import of the person's data in open formats are in export.rs and import.rs.

mod export;
mod gojson;
mod import;
mod model;

use super::datadir::clean;
use super::tx::{row, string, text};
use super::{Error, Res, Tx, bad_params, params, stored};
use crate::annotations::time;
use crate::store::sql::Conn;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::path::{Path, PathBuf};

const MANUAL_PREFIX: &str = "library-";
const AUTO_PREFIX: &str = "library-auto-";
const SCHEDULE_KEY: &str = "backup.schedule";
const DAY: i64 = 86_400_000;

fn fault(message: impl Into<String>) -> Error {
    Error::from(message.into())
}

fn said(path: &Path) -> impl Fn(std::io::Error) -> Error {
    let path = path.display().to_string();
    move |e| fault(format!("{path}: {e}"))
}

/// Milliseconds as 20060102T150405Z, as backup files are named.
fn file_stamp(ms: i64) -> String {
    time::stamp(ms).replace(['-', ':'], "")
}

/// The time in a backup file's name.
fn parse_stamp(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let digits = |from: usize, to: usize| b[from..to].iter().all(u8::is_ascii_digit);
    if b.len() != 16
        || !s.is_ascii()
        || !digits(0, 8)
        || b[8] != b'T'
        || !digits(9, 15)
        || b[15] != b'Z'
    {
        return None;
    }
    time::parse_rfc3339(&format!(
        "{}-{}-{}T{}:{}:{}Z",
        &s[..4],
        &s[4..6],
        &s[6..8],
        &s[9..11],
        &s[11..13],
        &s[13..15]
    ))
}

/// Opens a database file for reading only.
fn open_read_only(path: &Path) -> Res<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    #[cfg(not(target_os = "wasi"))]
    let opened = Connection::open_with_flags(path, flags);
    #[cfg(target_os = "wasi")]
    let opened = Connection::open_with_flags_and_vfs(path, flags, crate::webvfs::NAME);
    let c = opened.map_err(|e| fault(e.to_string()))?;
    c.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| fault(e.to_string()))?;
    Ok(c)
}

/// Writes a consistent copy of the open library to dest, which must not exist. VACUUM INTO reads
/// one transaction snapshot, so the copy is correct while the app keeps writing.
fn vacuum_into(tx: &mut Tx, dest: &Path) -> Res<()> {
    if std::fs::metadata(dest).is_ok() {
        return Err(fault(format!("{} already exists", dest.display())));
    }
    if let Some(dir) = dest.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(said(dir))?;
    }
    let path = dest.to_string_lossy().into_owned();
    if let Err(e) = tx.query("VACUUM INTO ?", &[text(path)]) {
        let _ = std::fs::remove_file(dest);
        return Err(e);
    }
    Ok(())
}

/// Checks that a copy opens and passes SQLite's integrity check, and gives its schema version.
fn verify(path: &Path) -> Result<i64, String> {
    let c = open_read_only(path).map_err(|e| e.message)?;
    let conn = Conn(unsafe { c.handle() });
    let check = conn.query("PRAGMA integrity_check", &[])?;
    let check = check
        .first()
        .map(|r| string(r, "integrity_check"))
        .unwrap_or_default();
    if check != "ok" {
        return Err(format!("integrity check failed: {check}"));
    }
    let v = conn.query("PRAGMA user_version", &[])?;
    Ok(v.first().map_or(0, |r| super::tx::int(r, "user_version")))
}

/// path with "-n" before its extension.
fn numbered(path: &Path, n: u32) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let (stem, ext) = match name.rfind('.') {
        Some(i) => name.split_at(i),
        None => (&*name, ""),
    };
    path.with_file_name(format!("{stem}-{n}{ext}"))
}

#[derive(Serialize)]
struct Copied {
    path: String,
    bytes: u64,
    schema_version: i64,
}

fn copy_library(tx: &mut Tx, mut dest: PathBuf) -> Res<Copied> {
    // Two backups in the same second get different names.
    let mut i = 2;
    while std::fs::metadata(&dest).is_ok() {
        dest = numbered(&dest, i);
        if i > 1000 {
            return Err(fault("too many backups with the same name"));
        }
        i += 1;
    }
    vacuum_into(tx, &dest)?;
    let schema_version = match verify(&dest) {
        Ok(v) => v,
        Err(e) => {
            let _ = std::fs::remove_file(&dest);
            return Err(fault(format!("backup is not usable: {e}")));
        }
    };
    let bytes = std::fs::metadata(&dest).map_err(said(&dest))?.len();
    Ok(Copied {
        path: dest.to_string_lossy().into_owned(),
        bytes,
        schema_version,
    })
}

#[derive(Serialize)]
struct Schedule {
    every: String,
    keep: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    dir: String,
}

impl Schedule {
    fn interval(&self) -> i64 {
        match self.every.as_str() {
            "daily" => DAY,
            "weekly" => 7 * DAY,
            _ => 0,
        }
    }

    fn folder(&self, data_dir: &str) -> PathBuf {
        if self.dir.is_empty() {
            clean(&Path::new(data_dir).join("backups"))
        } else {
            PathBuf::from(&self.dir)
        }
    }
}

fn schedule(tx: &mut Tx) -> Res<Schedule> {
    let mut out = Schedule {
        every: "off".into(),
        keep: 7,
        dir: String::new(),
    };
    let found = tx.first(
        "SELECT value_json FROM settings WHERE key = ?",
        &[text(SCHEDULE_KEY)],
    )?;
    let Some(r) = found else {
        return Ok(out);
    };
    #[derive(Deserialize)]
    struct Stored {
        every: Option<String>,
        keep: Option<i64>,
        dir: Option<String>,
    }
    let stored: Option<Stored> = serde_json::from_str(&string(&r, "value_json"))
        .map_err(|e| fault(format!("settings {SCHEDULE_KEY}: {e}")))?;
    if let Some(s) = stored {
        out.every = s.every.unwrap_or(out.every);
        out.keep = s.keep.unwrap_or(out.keep);
        out.dir = s.dir.unwrap_or(out.dir);
    }
    if !(1..=100).contains(&out.keep) {
        out.keep = 7; // a stored 0 would make pruning delete every scheduled copy
    }
    Ok(out)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Params {
    path: String,
    dir: Option<String>,
    data_dir: String,
    /// The time by the app's clock, which tests move.
    at: i64,
    every: String,
    keep: i64,
    text: String,
    blocks: Vec<String>,
}

fn set_schedule(tx: &mut Tx, p: Params) -> Res {
    let mut s = schedule(tx)?;
    s.every = p.every;
    if p.keep != 0 {
        if !(1..=100).contains(&p.keep) {
            return Err(bad_params("keep must be between 1 and 100"));
        }
        s.keep = p.keep;
    }
    if let Some(dir) = p.dir {
        s.dir = dir;
    }
    let raw = stored(&s)?;
    let key = row([("key", text(SCHEDULE_KEY))]);
    let fields = row([("value_json", text(raw))]);
    if tx.get("settings", &key)?.is_none() {
        let mut new = key;
        new.set("value_json", fields.value("value_json"));
        tx.create("settings", &new)?;
    } else {
        tx.update("settings", &key, &fields)?;
    }
    Ok(serde_json::to_value(s)?)
}

struct Found {
    path: String,
    bytes: u64,
    time: i64,
    scheduled: bool,
}

/// The library-*.db files in dir whose names start with prefix, newest first. The time comes from
/// the timestamp in the name, which survives copying the folder.
fn backups(dir: &Path, prefix: &str) -> Res<Vec<Found>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(said(dir)(e)),
    };
    let mut out = Vec::new();
    for e in entries {
        let e = e.map_err(said(dir))?;
        let name = e.file_name().to_string_lossy().into_owned();
        let meta = e.metadata().map_err(said(dir))?;
        if meta.is_dir() || !name.ends_with(".db") {
            continue;
        }
        let Some(mut rest) = name.strip_prefix(prefix) else {
            continue;
        };
        if prefix == MANUAL_PREFIX {
            rest = rest.strip_prefix("auto-").unwrap_or(rest);
        }
        let Some(time) = rest.get(..16).and_then(parse_stamp) else {
            continue;
        };
        out.push(Found {
            path: clean(&dir.join(&name)).to_string_lossy().into_owned(),
            bytes: meta.len(),
            time,
            scheduled: name.starts_with(AUTO_PREFIX),
        });
    }
    out.sort_by(|a, b| (b.time, &b.path).cmp(&(a.time, &a.path)));
    Ok(out)
}

fn create(tx: &mut Tx, p: Params) -> Res {
    let database = |s: &str| s.to_lowercase().ends_with(".db");
    let mut dest = PathBuf::from(&p.path);
    if p.path.is_empty() {
        dest = clean(&Path::new(&p.data_dir).join("backups"));
    } else if database(&p.path) && std::fs::metadata(&dest).is_ok() {
        return Err(bad_params(format!("{} already exists", p.path)));
    }
    if !database(&dest.to_string_lossy()) {
        let name = format!("{MANUAL_PREFIX}{}.db", file_stamp(p.at));
        dest = clean(&dest.join(name));
    }
    Ok(serde_json::to_value(copy_library(tx, dest)?)?)
}

/// Makes a scheduled backup if one is due and deletes copies beyond the number to keep.
fn auto(tx: &mut Tx, p: Params) -> Res {
    let s = schedule(tx)?;
    let interval = s.interval();
    let mut out = json!({"ran": false});
    if interval == 0 {
        return Ok(out);
    }
    let dir = s.folder(&p.data_dir);
    let mut files = backups(&dir, AUTO_PREFIX)?;
    if files.first().is_none_or(|f| p.at - f.time >= interval) {
        let name = format!("{AUTO_PREFIX}{}.db", file_stamp(p.at));
        let made = copy_library(tx, clean(&dir.join(name)))?;
        out = json!({"ran": true, "path": made.path});
        files = backups(&dir, AUTO_PREFIX)?;
    }
    let mut pruned = Vec::new();
    for old in files.iter().skip(s.keep as usize) {
        let path = Path::new(&old.path);
        std::fs::remove_file(path).map_err(said(path))?;
        pruned.push(old.path.clone());
    }
    if !pruned.is_empty() {
        out["pruned"] = json!(pruned);
    }
    if let Some(newest) = files.first() {
        out["next_at"] = time::stamp(newest.time + interval).into();
    }
    Ok(out)
}

/// Document bodies use any's canonical Markdown (docs.any.org/database/markdown-import-export):
/// blocks are separated by one blank line, every further blank line is an empty paragraph, and at
/// the edges of the text every blank line is one. A block here is a run of non-blank lines.
fn parse_blocks(md: &str) -> Vec<String> {
    if md.is_empty() {
        return Vec::new();
    }
    let mut blocks = Vec::new();
    let mut run: Vec<&str> = Vec::new();
    let (mut blanks, mut started) = (0usize, false);
    for line in md.split('\n') {
        if line.is_empty() {
            if !run.is_empty() {
                blocks.push(run.join("\n"));
                run.clear();
            }
            blanks += 1;
            continue;
        }
        if blanks > 0 {
            let empty = if started { blanks - 1 } else { blanks };
            blocks.extend(std::iter::repeat_n(String::new(), empty));
            blanks = 0;
        }
        started = true;
        run.push(line);
    }
    if !run.is_empty() {
        blocks.push(run.join("\n"));
    }
    blocks.extend(std::iter::repeat_n(String::new(), blanks));
    blocks
}

/// The inverse of parse_blocks.
fn render_blocks(blocks: &[String]) -> String {
    let mut out = String::new();
    let (mut empties, mut seen) = (0, false);
    for b in blocks {
        if b.is_empty() {
            empties += 1;
            continue;
        }
        let lines = if seen { empties + 2 } else { empties };
        out.push_str(&"\n".repeat(lines));
        out.push_str(b);
        (seen, empties) = (true, 0);
    }
    if seen {
        out.push_str(&"\n".repeat(empties));
    } else if empties > 1 {
        out.push_str(&"\n".repeat(empties - 1));
    }
    out
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "export.data" => return export::run(tx, params(p)?),
        "import.data" => return import::run(tx, params(p)?),
        _ => {}
    }
    let p: Params = params(p)?;
    match name {
        "backup.create" => create(tx, p),
        "backup.copy" => Ok(serde_json::to_value(copy_library(
            tx,
            PathBuf::from(p.path),
        )?)?),
        "backup.auto" => auto(tx, p),
        "backup.list" => {
            let dir = match p.dir.filter(|d| !d.is_empty()) {
                Some(d) => PathBuf::from(d),
                None => schedule(tx)?.folder(&p.data_dir),
            };
            let all = backups(&dir, MANUAL_PREFIX)?;
            let all = all.iter().map(|f| {
                json!({"path": f.path, "bytes": f.bytes, "time": time::stamp(f.time),
                    "scheduled": f.scheduled})
            });
            Ok(Json::Array(all.collect()))
        }
        "backup.settings.get" => Ok(serde_json::to_value(schedule(tx)?)?),
        "backup.settings.set" => set_schedule(tx, p),
        "backup.parse_blocks" => Ok(json!(parse_blocks(&p.text))),
        "backup.render_blocks" => Ok(json!(render_blocks(&p.blocks))),
        _ => Err(format!("core: no command {name}").into()),
    }
}
