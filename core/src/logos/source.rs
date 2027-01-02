//! Finding the user's Logos data and copying their data files, which are only read.

use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, UNIX_EPOCH};

/// The user's own data files and the catalogue, relative to their folder under Documents or (for
/// the catalogue) Data. These are all the importer reads.
const FILES: [(&str, &str, bool); 8] = [
    ("notes", "NotesToolManager/notestool.db", false),
    ("clippings", "Documents/Clippings/Clippings.db", false),
    ("passages", "Documents/PassageList/PassageList.db", false),
    ("words", "Documents/WordList/wordlist.db", false),
    ("prayers", "Documents/PrayerList/PrayerList.db", false),
    ("plans", "Documents/ReadingPlan/ReadingPlan.db", false),
    ("sermons", "Documents/Sermon/Sermon.db", false),
    ("catalog", "LibraryCatalog/catalog.db", true),
];

/// A folder with Logos data: its Data and Documents folders for one user.
#[derive(Serialize)]
pub struct Source {
    pub root: String,
    pub data: String,
    pub documents: String,
}

fn shown(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// The places Logos keeps its data.
fn usual_places() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        let local = PathBuf::from(local);
        out.extend([local.join("Logos"), local.join("Verbum")]);
    }
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    if let Some(home) = std::env::var_os(home).filter(|v| !v.is_empty()) {
        let home = PathBuf::from(home);
        if cfg!(target_os = "macos") {
            out.push(home.join("Library/Application Support/Logos4"));
        }
        out.push(home.join("AppData").join("Local").join("Logos"));
    }
    out
}

/// The user's folder inside parent: the most recently changed one.
fn user_folder(parent: &Path) -> Option<PathBuf> {
    let mut found: Vec<_> = fs::read_dir(parent)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.into_iter().next().map(|(_, path)| path)
}

/// Looks for Logos data. root is a folder holding Data and Documents; empty means the usual
/// places. With several Logos users the most recently used is taken.
pub fn find(root: &str) -> Option<Source> {
    let roots = if root.is_empty() {
        usual_places()
    } else {
        vec![PathBuf::from(root)]
    };
    roots.into_iter().find_map(|r| {
        let documents = user_folder(&r.join("Documents"));
        let data = user_folder(&r.join("Data"));
        (documents.is_some() || data.is_some()).then(|| Source {
            root: shown(&r),
            data: data.as_deref().map(shown).unwrap_or_default(),
            documents: documents.as_deref().map(shown).unwrap_or_default(),
        })
    })
}

/// A file's size and modification time, or nothing if it is missing.
fn stamp(path: &Path) -> Option<(u64, u128)> {
    let m = fs::metadata(path).ok()?;
    let changed = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((m.len(), changed.as_nanos()))
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// Copies the bytes into a new file, so the copy has none of the original's attributes.
fn copy_file(from: &Path, to: &Path) -> std::io::Result<()> {
    std::io::copy(&mut fs::File::open(from)?, &mut fs::File::create(to)?).map(drop)
}

/// Copies a database and its write-ahead log so the two match: if the running app changed either
/// during the copy, it copies again. The -shm index is left out; SQLite rebuilds it from the log.
fn copy_database(from: &Path, to: &Path) -> Result<(), String> {
    let log = beside(from, "-wal");
    for attempt in 0.. {
        let before = (stamp(from), stamp(&log));
        copy_file(from, to).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(beside(to, "-wal"));
        if log.exists() {
            copy_file(&log, &beside(to, "-wal")).map_err(|e| e.to_string())?;
        }
        if (stamp(from), stamp(&log)) == before {
            break;
        }
        if attempt == 4 {
            return Err(
                "the file kept changing while it was copied; close Logos and try again".into(),
            );
        }
        sleep(Duration::from_millis(200));
    }
    Ok(())
}

/// Copies the data files that are there into dir, and returns each copy's path by its name.
pub fn copy(
    data: &str,
    documents: &str,
    dir: &str,
) -> Result<BTreeMap<&'static str, String>, String> {
    let mut have = BTreeMap::new();
    for (name, relative, in_data) in FILES {
        let base = if in_data { data } else { documents };
        if base.is_empty() {
            continue;
        }
        let from = Path::new(base).join(relative);
        if !from.exists() {
            continue;
        }
        let to = Path::new(dir).join(format!("{name}.db"));
        copy_database(&from, &to).map_err(|e| format!("copy {name}: {e}"))?;
        have.insert(name, shown(&to));
    }
    Ok(have)
}
