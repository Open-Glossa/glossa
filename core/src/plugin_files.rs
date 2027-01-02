//! The installed plugins' files: staging a folder or zip, putting it in place, its state and the switch that turns
//! every plugin off. The web version's files are the Go program's too (frontend/src/web/wasi.ts).

use crate::plugin_items::{Stop, refused};
use serde_json::{Map, Value as Json, json};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

const MAX_FILES: u64 = 200;
const MAX_FILE_BYTES: u64 = 5 << 20;
const MAX_TOTAL_BYTES: u64 = 20 << 20;
/// The most of a zip file that is read: what it may hold, and room for the zip's own records.
const MAX_ZIP_BYTES: u64 = 2 * MAX_TOTAL_BYTES;
const TOO_BIG: &str = "it holds too much (more than 200 files or 20 MB)";
const UNREADABLE: &str = "that is not a zip file OpenGlossa can read";
/// Next to the plugins: the person turned every plugin off at once. Each plugin's own switch is left alone.
const ALL_OFF: &str = "all-off";
const STATE: &str = "install.json";

type Res = Result<(), String>;

fn why(e: std::io::Error) -> String {
    e.to_string()
}

/// A file that was not there.
fn write_new(path: &Path, data: &[u8]) -> Res {
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(why)?;
    out.write_all(data).map_err(why)
}

/// Unpacks a plugin zip into dest (unzip.rs has the rules).
fn unzip(zip: &Path, dest: &Path) -> Res {
    let mut data = Vec::new();
    fs::File::open(zip)
        .and_then(|f| f.take(MAX_ZIP_BYTES + 1).read_to_end(&mut data))
        .map_err(|_| UNREADABLE)?;
    if data.len() as u64 > MAX_ZIP_BYTES {
        return Err(TOO_BIG.into());
    }
    crate::unzip::entries(&data, |name, content| {
        let target = dest.join(name);
        let Some(content) = content else {
            return fs::create_dir_all(target).map_err(why);
        };
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(why)?;
        }
        write_new(&target, content)
    })
}

/// Copies a plugin folder into dest, with the same limits as a zip, and refuses links.
fn copy_folder(src: &Path, dest: &Path) -> Res {
    if !fs::metadata(src).is_ok_and(|m| m.is_dir()) {
        return Err("that is not a folder".into());
    }
    copy_inside(src, dest, "", &mut (0, 0))
}

fn copy_inside(src: &Path, dest: &Path, rel: &str, used: &mut (u64, u64)) -> Res {
    let mut names = fs::read_dir(src)
        .and_then(|d| {
            d.map(|e| e.map(|e| e.file_name()))
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(why)?;
    names.sort();
    for name in names {
        let (from, to) = (src.join(&name), dest.join(&name));
        let shown = name.to_string_lossy();
        let rel = format!("{rel}{shown}");
        let meta = fs::symlink_metadata(&from).map_err(why)?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "the folder holds a link ({rel}), which is not allowed"
            ));
        }
        if meta.is_dir() {
            if !shown.starts_with('.') {
                fs::create_dir_all(&to).map_err(why)?;
                copy_inside(&from, &to, &format!("{rel}/"), used)?;
            }
            continue;
        }
        if !meta.is_file() {
            return Err(format!("{rel} is not an ordinary file"));
        }
        *used = (used.0 + 1, used.1 + meta.len());
        if used.0 > MAX_FILES || used.1 > MAX_TOTAL_BYTES || meta.len() > MAX_FILE_BYTES {
            return Err(TOO_BIG.into());
        }
        let mut data = Vec::new();
        fs::File::open(&from)
            .and_then(|f| f.take(MAX_FILE_BYTES + 1).read_to_end(&mut data))
            .map_err(why)?;
        write_new(&to, &data)?;
    }
    Ok(())
}

/// Puts a plugin folder or zip, as the person chose it, into the new folder dir.
fn stage(src: &Path, dir: &Path) -> Res {
    match fs::metadata(src) {
        Err(_) => Err("that file or folder cannot be found".into()),
        Ok(m) if m.is_dir() => copy_folder(src, dir),
        Ok(_) if src.to_string_lossy().to_lowercase().ends_with(".zip") => unzip(src, dir),
        Ok(_) => Err("choose a plugin folder or a .zip file".into()),
    }
}

/// How long a delete that meets a file in use is tried again.
const REMOVE_FOR: std::time::Duration = std::time::Duration::from_secs(5);

/// Deletes a plugin's folder. On Windows a file cannot be deleted while anything has it open, and a plugin's files
/// are opened briefly by others all the time (the list being re-read, a virus scanner), so a delete that meets a
/// file in use is tried again for a short while.
fn remove_folder(dir: &Path, patience: std::time::Duration) -> Res {
    let mut wait = std::time::Duration::from_millis(20);
    let start = std::time::Instant::now();
    loop {
        let Err(e) = fs::remove_dir_all(dir) else {
            return Ok(());
        };
        if e.kind() == std::io::ErrorKind::NotFound {
            return Ok(());
        }
        // Access denied, sharing violation, lock violation.
        let in_use = cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33));
        if !in_use || start.elapsed() > patience {
            return Err(why(e));
        }
        std::thread::sleep(wait);
        if wait.as_millis() < 250 {
            wait *= 2;
        }
    }
}

fn save_state(dir: &Path, state: &Json) -> Res {
    let text = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    fs::write(dir.join(STATE), text).map_err(why)
}

/// The state a plugin has once what is staged is installed. from is "file", "builtin" or "store"; current is the
/// installed version's state, which keeps its switch and the port the person allowed.
fn new_state(from: &str, theme: bool, granted: &Json, now: &Json, current: Option<&Json>) -> Json {
    let built_in = from == "builtin";
    let mut state = Map::new();
    // A theme runs no code, and is only offered in Settings → Appearance.
    state.insert("enabled".into(), theme.into());
    state.insert("not_reviewed".into(), (from == "file").into());
    state.insert("built_in".into(), built_in.into());
    state.insert("granted".into(), granted.clone());
    state.insert("installed_at".into(), now.clone());
    if let Some(current) = current {
        state.insert("enabled".into(), (current["enabled"] == true).into());
        state.insert(
            "built_in".into(),
            (built_in || current["built_in"] == true).into(),
        );
        if current["asked_port"].as_i64().is_some_and(|p| p > 0) {
            state.insert("asked_port".into(), current["asked_port"].clone());
        }
    }
    state.into()
}

/// Puts the staged folder in place of target, the plugin's own, and writes its state.
fn install(staged: &Path, target: &Path, how: &Json) -> Res {
    // An installed version is one whose manifest is there.
    let current = target.join("plugin.json").exists().then(|| {
        fs::read(target.join(STATE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_else(|| json!({}))
    });
    let state = new_state(
        how["from"].as_str().unwrap_or_default(),
        how["theme"] == true,
        &how["granted"],
        &how["now"],
        current.as_ref(),
    );
    if current.is_some() {
        remove_folder(target, REMOVE_FOR)?;
    }
    fs::rename(staged, target).map_err(why)?;
    save_state(target, &state)
}

fn set_all_off(plugins: &Path, off: bool) -> Res {
    let file = plugins.join(ALL_OFF);
    if !off {
        return match fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(why(e)),
            _ => Ok(()),
        };
    }
    fs::create_dir_all(plugins).map_err(why)?;
    fs::write(file, "1").map_err(why)
}

/// The calls about plugin files, by name.
pub fn run(name: &str, args: &[Json]) -> Result<Json, Stop> {
    let path = |i: usize| Path::new(args.get(i).and_then(Json::as_str).unwrap_or_default());
    let arg = |i: usize| args.get(i).unwrap_or(&Json::Null);
    let done = match name {
        "files.stage" => stage(path(0), path(1)),
        "files.unzip" => unzip(path(0), path(1)),
        "files.copy" => copy_folder(path(0), path(1)),
        "files.install" => install(path(0), path(1), arg(2)),
        "files.save" => save_state(path(0), arg(1)),
        "files.remove" => remove_folder(path(0), REMOVE_FOR),
        "files.allOff" => return Ok(path(0).join(ALL_OFF).exists().into()),
        "files.setAllOff" => set_all_off(path(0), arg(1) == &Json::Bool(true)),
        _ => return refused("that is not something a plugin may do"),
    };
    done.map(|()| Json::Null).or_else(refused)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::{Duration, Instant};

    /// A folder with a file held open as another program might: shared for reading only.
    fn held(name: &str) -> (std::path::PathBuf, fs::File) {
        let dir = std::env::temp_dir().join(format!("glossa-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("plugin.json"), "{}").unwrap();
        let file = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(dir.join("plugin.json"))
            .unwrap();
        (dir, file)
    }

    #[test]
    fn removing_a_folder_waits_for_a_file_someone_has_open() {
        let (dir, file) = held("waits");
        let other = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(file);
        });
        remove_folder(&dir, REMOVE_FOR).unwrap();
        other.join().unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn removing_a_folder_gives_up_when_the_file_stays_open() {
        let (dir, file) = held("stays");
        let start = Instant::now();
        assert!(remove_folder(&dir, Duration::from_millis(200)).is_err());
        assert!(start.elapsed() < Duration::from_secs(2));
        drop(file);
        fs::remove_dir_all(dir).unwrap();
    }
}
