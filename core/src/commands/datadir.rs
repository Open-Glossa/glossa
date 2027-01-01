//! Which folder holds the person's data (library.db and what lives beside it), and moving it
//! (internal/datadir).
//!
//! location.json in the default folder says where the data went. A move copies every file, checks
//! the copy, and only then does location.json point at it. The old copy stays until the person
//! deletes it. The app copies library.db itself, between move_begin and move_files.

use super::{Res, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{ErrorKind, Read, Write as _};
use std::path::{Component, Path, PathBuf};

/// The file in the default folder that says where the data is.
const POINTER: &str = "location.json";
const LIBRARY: &str = "library.db";

/// What location.json holds.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct State {
    /// Where the data is; empty means the default folder.
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "String::is_empty"
    )]
    dir: String,
    /// Where to move it at the next start.
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "String::is_empty"
    )]
    pending: String,
    /// The folder the last move left behind.
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "String::is_empty"
    )]
    old: String,
    /// What was copied out of old, so that deleting the old copy removes nothing else.
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    old_items: Vec<String>,
    /// Why the last move did not happen.
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "String::is_empty"
    )]
    error: String,
}

/// null reads as the zero value, as it did in Go.
fn or_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

type Done<T = ()> = Result<T, String>;

fn said(path: &Path) -> impl Fn(std::io::Error) -> String {
    let path = path.display().to_string();
    move |e| format!("{path}: {e}")
}

fn read(def: &Path) -> Done<State> {
    let file = def.join(POINTER);
    let bytes = match fs::read(&file) {
        Ok(b) => b,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(State::default()),
        Err(e) => return Err(said(&file)(e)),
    };
    serde_json::from_slice::<Option<State>>(&bytes)
        .map(Option::unwrap_or_default)
        .map_err(|e| format!("{} is damaged: {e}", file.display()))
}

/// Indented as Go's encoder wrote it, with the same characters escaped.
fn indented(s: &State) -> Done<String> {
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    Ok(text
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
        + "\n")
}

/// Replaces the state in one step, so a crash leaves the old file or the new one.
fn write(def: &Path, s: &State) -> Done {
    fs::create_dir_all(def).map_err(said(def))?;
    let tmp = def.join(format!("{POINTER}.tmp"));
    fs::write(&tmp, indented(s)?).map_err(said(&tmp))?;
    fs::rename(&tmp, def.join(POINTER)).map_err(said(&tmp))
}

/// The folder to use, or the chosen folder when it cannot be found. It never falls back to the
/// default then, because that would open an empty or out-of-date library.
fn current(def: &Path) -> Done<Result<PathBuf, String>> {
    let s = read(def)?;
    if s.dir.is_empty() {
        return Ok(Ok(def.to_path_buf()));
    }
    if fs::metadata(Path::new(&s.dir).join(LIBRARY)).is_err() {
        return Ok(Err(s.dir));
    }
    Ok(Ok(PathBuf::from(s.dir)))
}

fn missing(dir: &str) -> String {
    format!(
        "your OpenGlossa library is in {dir}, which cannot be found. Connect that drive or folder and try again."
    )
}

/// filepath.Clean.
pub(super) fn clean(p: &Path) -> PathBuf {
    let mut out: Vec<Component> = Vec::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => match out.last() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir) => {}
                _ => out.push(c),
            },
            _ => out.push(c),
        }
    }
    if out.is_empty() {
        return PathBuf::from(".");
    }
    out.iter().collect()
}

/// Whether path is dir or lies under it. Windows ignores case in names.
fn inside(path: &Path, dir: &Path) -> bool {
    let (path, dir) = (clean(path), clean(dir));
    let same = |a: Component, b: Component| {
        if cfg!(windows) {
            a.as_os_str().to_string_lossy().to_lowercase()
                == b.as_os_str().to_string_lossy().to_lowercase()
        } else {
            a == b
        }
    };
    let mut have = path.components();
    dir.components()
        .all(|d| have.next().is_some_and(|h| same(h, d)))
        && path.is_absolute() == dir.is_absolute()
}

/// Follows links in the part of path that exists.
fn resolve(path: &Path) -> PathBuf {
    if let Ok(p) = fs::canonicalize(path) {
        return p;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => {
            let parent = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            if parent == path {
                return path.to_path_buf();
            }
            resolve(parent).join(name)
        }
        _ => path.to_path_buf(),
    }
}

/// The names in a folder, sorted.
fn names(dir: &Path) -> std::io::Result<Vec<std::ffi::OsString>> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir)? {
        out.push(e?.file_name());
    }
    out.sort();
    Ok(out)
}

/// What a move leaves behind: the pointer and the window link's folder.
fn left_behind(name: &std::ffi::OsStr) -> bool {
    name == POINTER || name == "window"
}

/// Whether a folder has nothing in it, or does not exist yet. What a move leaves behind does not
/// count, so the data can go back to the default folder.
fn is_empty(dir: &Path) -> Done<bool> {
    match names(dir) {
        Ok(all) => Ok(all.iter().all(|n| left_behind(n))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(true),
        Err(e) => Err(said(dir)(e)),
    }
}

/// The folder the data will go in, from the one the person picked: that folder when it is empty,
/// otherwise an OpenGlossa folder inside it.
fn target(current: &Path, picked: &Path) -> Done<PathBuf> {
    if !picked.is_absolute() {
        return Err("choose a folder with its full path".into());
    }
    let mut picked = clean(picked);
    if !is_empty(&picked)? {
        picked = picked.join("OpenGlossa");
        if !is_empty(&picked)? {
            return Err(format!(
                "{} already has files in it; choose an empty folder",
                picked.display()
            ));
        }
    }
    let (real, cur) = (resolve(&picked), resolve(current));
    if inside(&real, &cur) || inside(&cur, &real) {
        return Err("choose a folder outside the one your library is in now".into());
    }
    Ok(picked)
}

/// What a move leaves where it is: the pointer, the window link's heartbeat, and the database,
/// which the app copies through SQLite.
fn skipped(name: &str) -> bool {
    let library = [LIBRARY, "library.db-wal", "library.db-shm"];
    name == POINTER || name == "location.json.tmp" || name == "window" || library.contains(&name)
}

#[cfg(unix)]
fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    let from = link.parent().unwrap_or(Path::new("")).join(target);
    if from.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

#[cfg(not(any(unix, windows)))]
fn symlink(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(ErrorKind::Unsupported.into())
}

fn copy_tree(src: &Path, dst: &Path) -> Done {
    let m = fs::symlink_metadata(src).map_err(said(src))?;
    if m.is_dir() {
        fs::create_dir_all(dst).map_err(said(dst))?;
        for name in names(src).map_err(said(src))? {
            copy_tree(&src.join(&name), &dst.join(&name))?;
        }
    } else if m.is_symlink() {
        let link = fs::read_link(src).map_err(said(src))?;
        symlink(&link, dst).map_err(said(dst))?;
    } else if m.is_file() {
        copy_file(src, dst)?;
    } // a socket or pipe is remade by whoever needs it
    Ok(())
}

fn digest(r: &mut impl Read, mut copy_to: Option<&mut fs::File>) -> std::io::Result<Vec<u8>> {
    let mut sum = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            return Ok(sum.finalize().to_vec());
        }
        sum.update(&buf[..n]);
        if let Some(out) = copy_to.as_deref_mut() {
            out.write_all(&buf[..n])?;
        }
    }
}

/// Copies one file and reads the copy back to compare it.
fn copy_file(src: &Path, dst: &Path) -> Done {
    let mut from = fs::File::open(src).map_err(said(src))?;
    let meta = from.metadata().map_err(said(src))?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(meta.permissions().mode() & 0o777);
    }
    let mut out = options.open(dst).map_err(said(dst))?;
    let copying = |e| format!("copying {}: {e}", src.display());
    let want = digest(&mut from, Some(&mut out)).map_err(copying)?;
    out.sync_all().map_err(copying)?;
    let mut back = fs::File::open(dst).map_err(said(dst))?;
    if digest(&mut back, None).map_err(said(dst))? != want {
        return Err(format!("the copy of {} does not match", src.display()));
    }
    // The search index and rescans compare times.
    if let Ok(t) = meta.modified() {
        let _ = out.set_times(fs::FileTimes::new().set_accessed(t).set_modified(t));
    }
    Ok(())
}

/// Checks that dst can take the data, makes it, and lists what is in src.
fn move_begin(src: &Path, dst: &Path) -> Done<Json> {
    if !is_empty(dst)? {
        return Err(format!("{} already has files in it", dst.display()));
    }
    let existed = fs::metadata(dst).is_ok();
    fs::create_dir_all(dst).map_err(said(dst))?;
    let listed = names(src).map_err(said(src));
    if listed.is_err() {
        discard(dst, existed);
    }
    let names: Vec<String> = listed?
        .iter()
        .map(|n| n.to_string_lossy().into_owned())
        .collect();
    Ok(json!({"existed": existed, "names": names}))
}

/// Copies everything but the database from src to dst and returns the names that were copied.
fn move_files(src: &Path, dst: &Path) -> Done<Vec<String>> {
    let mut items: Vec<String> = [LIBRARY, "library.db-wal", "library.db-shm"]
        .map(String::from)
        .to_vec();
    for name in names(src).map_err(said(src))? {
        let text = name.to_string_lossy().into_owned();
        if skipped(&text) || items.contains(&text) {
            continue;
        }
        copy_tree(&src.join(&name), &dst.join(&name))?;
        items.push(text);
    }
    Ok(items)
}

fn remove_all(p: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(p),
        Ok(_) => fs::remove_file(p),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Removes what a move wrote into dst, which was empty before it, and dst itself if it was new.
fn discard(dst: &Path, existed: bool) {
    for name in names(dst).unwrap_or_default() {
        if !left_behind(&name) {
            let _ = remove_all(&dst.join(name));
        }
    }
    if !existed {
        let _ = fs::remove_dir(dst);
    }
}

/// Deletes the copy the last move left behind: only the files that were copied, then the folder
/// if that emptied it.
fn remove_old(def: &Path) -> Done {
    let mut s = read(def)?;
    if s.old.is_empty() {
        return Ok(());
    }
    // Never delete the old copy while the new one cannot be found.
    let cur = current(def)?.map_err(|dir| missing(&dir))?;
    let old = PathBuf::from(&s.old);
    if inside(&resolve(&cur), &resolve(&old)) {
        return Err("the old folder is the one in use".into());
    }
    for name in &s.old_items {
        // Only a plain name in the old folder: never the folder itself or the one above it.
        if Path::new(name).file_name().and_then(|n| n.to_str()) != Some(name) || name == POINTER {
            continue;
        }
        let path = old.join(name);
        remove_all(&path).map_err(said(&path))?;
    }
    if old != def {
        let _ = fs::remove_dir(&old); // fails, and should, when something else is in it
    }
    s.old.clear();
    s.old_items.clear();
    write(def, &s)
}

/// The bytes in every file under dir.
fn size(dir: &Path) -> u64 {
    let Ok(m) = fs::symlink_metadata(dir) else {
        return 0;
    };
    if m.is_dir() {
        let all = names(dir).unwrap_or_default();
        all.iter().map(|n| size(&dir.join(n))).sum()
    } else if m.is_file() {
        m.len()
    } else {
        0
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct At {
    def: PathBuf,
    dir: PathBuf,
    from: PathBuf,
    to: PathBuf,
    path: PathBuf,
    existed: bool,
    state: State,
}

pub fn run(name: &str, p: Json) -> Res {
    let p: At = params(p)?;
    Ok(match name {
        "datadir.read" => json!(read(&p.def)?),
        "datadir.write" => json!(write(&p.def, &p.state)?),
        "datadir.current" => match current(&p.def)? {
            Ok(dir) => json!({"dir": dir}),
            Err(dir) => json!({"dir": dir, "missing": true, "message": missing(&dir)}),
        },
        "datadir.target" => json!(target(&p.from, &p.path)?),
        // The same place under to as path has under from, or null when path is not in from.
        "datadir.under" => {
            let (from, path) = (resolve(&p.from), resolve(&p.path));
            match path.strip_prefix(&from) {
                Ok(rel) if !p.path.as_os_str().is_empty() => {
                    json!(clean(&p.to.join(rel)))
                }
                _ => Json::Null,
            }
        }
        "datadir.move_begin" => move_begin(&p.from, &p.to)?,
        "datadir.move_files" => json!(move_files(&p.from, &p.to)?),
        "datadir.discard" => json!(discard(&p.dir, p.existed)),
        "datadir.remove_old" => json!(remove_old(&p.def)?),
        "datadir.size" => json!(size(&p.dir)),
        _ => return Err(format!("core: no command {name}").into()),
    })
}
