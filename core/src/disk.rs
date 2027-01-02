//! Library folders on disk: the marker file that identifies a folder wherever its drive is
//! mounted, finding a folder again, listing its book files, and reading and hashing them.

use crate::commands::{Error, Res, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The file written in the root of every library folder.
const MARKER: &str = ".glossa-library.json";
/// The name folders got before the rename (Xegesis); it is still read.
const OLD_MARKER: &str = ".xegesis-library.json";

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Marker {
    glossa_library: i64,
    id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    label: String,
}

fn fault(message: impl ToString) -> Error {
    Error {
        code: "failed",
        message: message.to_string(),
    }
}

/// The folder's marker, or None when it has none.
fn read_marker(dir: &Path) -> Result<Option<Marker>, String> {
    let found = std::fs::read(dir.join(MARKER)).or_else(|e| match e.kind() {
        std::io::ErrorKind::NotFound => std::fs::read(dir.join(OLD_MARKER)),
        _ => Err(e),
    });
    let bytes = match found {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    match serde_json::from_slice::<Marker>(&bytes) {
        Ok(m) if !m.id.is_empty() => Ok(Some(m)),
        _ => Err(format!(
            "{} is not a library marker",
            dir.join(MARKER).display()
        )),
    }
}

fn has_marker(dir: &Path, id: &str) -> bool {
    matches!(read_marker(dir), Ok(Some(m)) if m.id == id)
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct At {
    path: String,
    id: String,
    label: String,
}

// Finding folders ---------------------------------------------------------------------------------

/// The mount point holding path, judged from its prefix so that it also works for a volume that
/// is no longer mounted.
#[cfg(not(windows))]
fn volume_of(path: &str) -> String {
    for (dir, depth) in MOUNT_PARENTS {
        let Some(rest) = path.strip_prefix(dir).and_then(|r| r.strip_prefix('/')) else {
            continue;
        };
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() > depth {
            return format!("{dir}/{}", parts[..depth].join("/"));
        }
    }
    "/".into()
}

#[cfg(windows)]
fn volume_of(path: &str) -> String {
    match Path::new(path).components().next() {
        Some(std::path::Component::Prefix(p)) => format!("{}\\", p.as_os_str().to_string_lossy()),
        _ => "\\".into(),
    }
}

/// The directories removable volumes are mounted under, and how many levels below each the mount
/// point is (/media/<user>/<volume> is two).
#[cfg(not(windows))]
const MOUNT_PARENTS: [(&str, usize); 5] = [
    ("/Volumes", 1),
    ("/run/media", 2),
    ("/media", 2),
    ("/media", 1),
    ("/mnt", 1),
];

/// The mount points of the volumes mounted now.
#[cfg(not(windows))]
fn mounted_roots() -> Vec<PathBuf> {
    let mut out = vec![PathBuf::from("/")];
    for (dir, depth) in MOUNT_PARENTS {
        let mut level = vec![PathBuf::from(dir)];
        for _ in 0..depth {
            level = level
                .iter()
                .flat_map(|d| entries(d))
                .map(|e| e.path())
                .collect();
        }
        out.extend(level);
    }
    out
}

#[cfg(windows)]
fn mounted_roots() -> Vec<PathBuf> {
    ('A'..='Z')
        .map(|c| PathBuf::from(format!("{c}:\\")))
        .filter(|root| root.exists())
        .collect()
}

/// A folder's entries in the order of their names; none when it cannot be read.
fn entries(dir: &Path) -> Vec<std::fs::DirEntry> {
    let mut out: Vec<_> = std::fs::read_dir(dir)
        .map(|r| r.filter_map(Result::ok).collect())
        .unwrap_or_default();
    out.sort_by_key(std::fs::DirEntry::file_name);
    out
}

fn hidden(e: &std::fs::DirEntry) -> bool {
    e.file_name().to_string_lossy().starts_with('.')
}

/// Looks for the marker in dir and its subfolders down to depth levels.
fn search_under(dir: &Path, id: &str, depth: usize) -> Option<PathBuf> {
    if has_marker(dir, id) {
        return Some(dir.to_path_buf());
    }
    if depth == 0 {
        return None;
    }
    entries(dir)
        .iter()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !hidden(e))
        .find_map(|e| search_under(&e.path(), id, depth - 1))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Wanted {
    /// Where the folder was last found, and its marker ID.
    path: String,
    marker_id: String,
    /// The volume holding path, when the app says.
    volume: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Find {
    folders: Vec<Wanted>,
    /// The person's search roots; searching them is slower, so catalogue queries leave them out.
    roots: Vec<String>,
    /// The mounted volumes, when the app says.
    mounted: Option<Vec<String>>,
}

/// Where each folder is now, "" when it is offline: at its last path, at the same path on every
/// mounted volume (a changed drive letter or mount point), then under the search roots.
fn find(p: Find) -> Res {
    let mut mounted: Option<Vec<PathBuf>> =
        p.mounted.map(|m| m.iter().map(PathBuf::from).collect());
    let found: Vec<String> = p
        .folders
        .iter()
        .map(|f| {
            let id = &f.marker_id;
            if has_marker(Path::new(&f.path), id) {
                return f.path.clone();
            }
            let volume = match f.volume.as_str() {
                "" => volume_of(&f.path),
                v => v.to_string(),
            };
            let rest = f.path.strip_prefix(&volume).unwrap_or(&f.path);
            let rest = rest.trim_start_matches(['/', '\\']);
            let at = mounted
                .get_or_insert_with(mounted_roots)
                .iter()
                .map(|root| {
                    if rest.is_empty() {
                        root.clone()
                    } else {
                        root.join(rest)
                    }
                })
                .find(|at| has_marker(at, id))
                .or_else(|| {
                    p.roots
                        .iter()
                        .find_map(|root| search_under(Path::new(root), id, 2))
                });
            at.map(|a| a.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect();
    Ok(json!(found))
}

// Walking and reading -----------------------------------------------------------------------------

/// The formats the library keeps, by file extension.
fn format_of(name: &str) -> Option<&'static str> {
    Some(match name.rsplit_once('.')?.1.to_lowercase().as_str() {
        "epub" => "epub",
        "pdf" => "pdf",
        "docx" => "docx",
        "html" | "htm" | "xhtml" => "html",
        "md" | "markdown" => "md",
        "txt" => "txt",
        _ => return None,
    })
}

#[derive(Serialize)]
struct Found {
    rel: String,
    abs: String,
    format: &'static str,
    size: u64,
    /// Milliseconds since 1970.
    mtime: i64,
}

fn millis(t: std::time::SystemTime) -> i64 {
    match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

/// The book files under a folder, skipping hidden files and folders. Links are not followed.
fn walk(p: At) -> Res {
    let (mut files, mut errors) = (Vec::new(), Vec::new());
    let mut stack = vec![(PathBuf::from(&p.path), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        let mut list: Vec<_> = match std::fs::read_dir(&dir).and_then(Iterator::collect) {
            Ok(list) => list,
            Err(e) => {
                let rel = if rel.is_empty() { ".".into() } else { rel };
                errors.push(json!({"rel_path": rel, "error": e.to_string()}));
                continue;
            }
        };
        list.sort_by_key(std::fs::DirEntry::file_name);
        for e in list.iter().filter(|e| !hidden(e)) {
            let name = e.file_name().to_string_lossy().into_owned();
            let rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                stack.push((e.path(), rel));
                continue;
            }
            let Some(format) = format_of(&name).filter(|_| kind.is_file()) else {
                continue;
            };
            match e.metadata().and_then(|m| Ok((m.len(), m.modified()?))) {
                Ok((size, modified)) => files.push(Found {
                    abs: e.path().to_string_lossy().into_owned(),
                    rel,
                    format,
                    size,
                    mtime: millis(modified),
                }),
                Err(e) => errors.push(json!({"rel_path": rel, "error": e.to_string()})),
            }
        }
    }
    files.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(json!({"files": files, "errors": errors}))
}

/// The SHA-256 of a file, in hex.
fn hash(path: &str) -> Result<String, String> {
    let fail = |e: std::io::Error| format!("{path}: {e}");
    let mut f = std::fs::File::open(path).map_err(fail)?;
    let mut h = Sha256::new();
    let mut buf = vec![0; 1 << 16];
    loop {
        match f.read(&mut buf).map_err(fail)? {
            0 => break,
            n => h.update(&buf[..n]),
        }
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Wants {
    path: String,
    format: String,
    /// Also read the file's details.
    details: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Batch {
    files: Vec<Wants>,
}

fn read_one(w: &Wants) -> Json {
    let sha = match hash(&w.path) {
        Ok(sha) => sha,
        Err(e) => return json!({"error": e}),
    };
    let mut out = json!({"sha": sha});
    if w.details {
        // Details that cannot be read fall back to the file name.
        let q = json!({"path": w.path, "format": w.format});
        if let Ok(mut got) = crate::bookmeta::run("meta.extract", q) {
            out["meta"] = got["meta"].take();
        }
    }
    out
}

/// Hashes files, and reads the details of some, several at a time where there are threads.
fn read_files(p: Batch) -> Res {
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(p.files.len());
    if cfg!(target_os = "wasi") || workers < 2 {
        return Ok(json!(p.files.iter().map(read_one).collect::<Vec<_>>()));
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out = vec![Json::Null; p.files.len()];
    std::thread::scope(|s| {
        let running: Vec<_> = (0..workers)
            .map(|_| {
                s.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(w) = p.files.get(i) else { break };
                        let one = std::panic::catch_unwind(|| read_one(w));
                        let bad = || json!({"error": format!("{}: cannot be read", w.path)});
                        done.push((i, one.unwrap_or_else(|_| bad())));
                    }
                    done
                })
            })
            .collect();
        for (i, one) in running.into_iter().filter_map(|t| t.join().ok()).flatten() {
            out[i] = one;
        }
    });
    Ok(json!(out))
}

pub fn run(name: &str, p: Json) -> Res {
    match name {
        // The marker, or null when the folder has none.
        "disk.read_marker" => {
            let p: At = params(p)?;
            let m = read_marker(Path::new(&p.path)).map_err(fault)?;
            Ok(json!(m))
        }
        "disk.write_marker" => {
            let p: At = params(p)?;
            let m = Marker {
                glossa_library: 1,
                id: p.id,
                label: p.label,
            };
            let text = serde_json::to_string_pretty(&m)? + "\n";
            std::fs::write(Path::new(&p.path).join(MARKER), text).map_err(fault)?;
            Ok(Json::Null)
        }
        "disk.find" => find(params(p)?),
        "disk.walk" => walk(params(p)?),
        "disk.hash" => {
            let p: At = params(p)?;
            Ok(json!(hash(&p.path).map_err(fault)?))
        }
        "disk.read" => read_files(params(p)?),
        _ => Err(format!("core: no command {name}").into()),
    }
}
