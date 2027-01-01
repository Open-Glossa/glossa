//! Folders that live inside a cloud service's local folder, and files a cloud app has not
//! downloaded (internal/cloudfolder). It reads names, attributes and what the app hands it:
//! it never changes a cloud app's settings and never starts a download.

use super::{Res, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::path::Path;

const ONLINE_ONLY: &str = "This file is only in the cloud. Choose 'Always keep on this device' for the folder in your cloud app.";
const SCAN_LIMIT: usize = 5000;

/// The computer, as the Go app describes it, so tests can describe any.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Env {
    os: String,
    home: String,
    env: BTreeMap<String, String>,
    /// The contents of the files info_files named that could be read, as base64.
    files: Vec<String>,
}

impl Env {
    fn var(&self, k: &str) -> &str {
        self.env.get(k).map_or("", String::as_str)
    }
}

#[derive(Serialize, Clone)]
struct Place {
    service: &'static str,
    name: &'static str,
    root: String,
    tip: &'static str,
}

struct Root {
    service: &'static str,
    /// Lower-case path segments; one ending in * matches any name that starts that way.
    segs: Vec<String>,
    written: String,
}

fn slashes(s: &str) -> String {
    s.replace('\\', "/")
}

/// path.Clean.
fn clean(p: &str) -> String {
    let rooted = p.starts_with('/');
    let mut out: Vec<&str> = Vec::new();
    for s in p.split('/') {
        match s {
            "" | "." => {}
            ".." => match out.last() {
                Some(&l) if l != ".." => {
                    out.pop();
                }
                _ if !rooted => out.push(".."),
                _ => {}
            },
            _ => out.push(s),
        }
    }
    let joined = out.join("/");
    match (rooted, joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".into(),
        _ => joined,
    }
}

/// strings.ToLower: each character on its own.
fn lower(s: &str) -> String {
    s.chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect()
}

/// A path as lower-case segments, whichever slash it uses; Linux names keep their case.
fn split(os: &str, p: &str) -> Vec<String> {
    let mut p = clean(&slashes(p));
    if os != "linux" {
        p = lower(&p);
    }
    p.split('/')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn under(have: &[String], want: &[String]) -> bool {
    have.len() >= want.len()
        && want
            .iter()
            .zip(have)
            .all(|(w, h)| match w.strip_suffix('*') {
                Some(start) => h.starts_with(start),
                None => h == w,
            })
}

/// Where Dropbox writes which folders it uses.
fn info_files(e: &Env) -> Vec<String> {
    let mut out = Vec::new();
    if e.os == "windows" {
        for k in ["APPDATA", "LOCALAPPDATA"] {
            let d = e.var(k);
            if !d.is_empty() {
                out.push(format!(
                    "{}/Dropbox/info.json",
                    slashes(d).trim_end_matches('/')
                ));
            }
        }
    } else if !e.home.is_empty() {
        out.push(format!(
            "{}/.dropbox/info.json",
            e.home.trim_end_matches('/')
        ));
    }
    out
}

fn dropbox_folders(e: &Env) -> Vec<String> {
    #[derive(Deserialize, Default)]
    struct Account {
        #[serde(default)]
        path: Option<String>,
    }
    let mut out = Vec::new();
    for f in &e.files {
        let bytes = crate::store::unbase64(f);
        let Ok(info) = serde_json::from_slice::<BTreeMap<String, Option<Account>>>(&bytes) else {
            continue;
        };
        out.extend(
            info.into_values()
                .filter_map(|a| a?.path)
                .filter(|p| !p.is_empty()),
        );
    }
    out
}

fn roots(e: &Env) -> Vec<Root> {
    let mut out = Vec::new();
    let mut add = |service, p: &str| {
        if !p.trim().is_empty() {
            out.push(Root {
                service,
                segs: split(&e.os, p),
                written: p.to_string(),
            });
        }
    };
    if !e.home.is_empty() {
        let home = |rel: &str| format!("{}/{rel}", slashes(&e.home).trim_end_matches('/'));
        add("onedrive", &home("OneDrive*"));
        add("dropbox", &home("Dropbox*"));
        add("google-drive", &home("Google Drive*"));
        add("icloud", &home("iCloudDrive"));
        add("icloud", &home("iCloud Drive*"));
        if e.os == "darwin" {
            add("icloud", &home("Library/Mobile Documents"));
            add("google-drive", &home("Library/CloudStorage/GoogleDrive-*"));
            add("onedrive", &home("Library/CloudStorage/OneDrive-*"));
            add("dropbox", &home("Library/CloudStorage/Dropbox*"));
        }
    }
    for k in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        add("onedrive", e.var(k));
    }
    for p in dropbox_folders(e) {
        add("dropbox", &p);
    }
    out
}

fn place(os: &str, service: &'static str, root: String) -> Place {
    let (name, tip) = match service {
        "google-drive" => (
            "Google Drive",
            "This folder is in Google Drive. In Google Drive for desktop, choose \"Mirror files\" (not streaming) so the files are kept on this computer.",
        ),
        "onedrive" => (
            "OneDrive",
            "This folder is in OneDrive. In File Explorer, right-click it and choose \"Always keep on this device\", so its files are not only in the cloud.",
        ),
        "dropbox" => (
            "Dropbox",
            "This folder is in Dropbox. Right-click it and choose \"Make available offline\" (or keep it local), so its files are not only in the cloud.",
        ),
        _ if os == "darwin" => (
            "iCloud Drive",
            "This folder is in iCloud Drive. If a file shows a cloud icon, choose Download Now, so its files are kept on this Mac.",
        ),
        _ => (
            "iCloud Drive",
            "This folder is in iCloud Drive. In iCloud for Windows, right-click it and choose \"Always keep on this device\", so its files are not only in the cloud.",
        ),
    };
    Place {
        service,
        name,
        root,
        tip,
    }
}

/// Which cloud folder p is in, by well-known places only. The folder itself is not touched.
fn detect(e: &Env, p: &str) -> Option<Place> {
    if p.trim().is_empty() {
        return None;
    }
    let have = split(&e.os, p);
    // Google Drive for desktop shows these inside a drive letter or a mount, wherever it is.
    for (i, s) in have.iter().enumerate() {
        let l = lower(s);
        if l == "my drive" || l == "shared drives" {
            return Some(place(&e.os, "google-drive", have[..=i].join("/")));
        }
    }
    roots(e)
        .into_iter()
        .find(|r| !r.segs.is_empty() && under(&have, &r.segs))
        .map(|r| place(&e.os, r.service, r.written))
}

// The attributes Windows gives a file a cloud app has not downloaded.
const ATTR_OFFLINE: u32 = 0x0000_1000;
const ATTR_RECALL_ON_OPEN: u32 = 0x0004_0000;
const ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

fn placeholder_attr(a: u32) -> bool {
    a & (ATTR_OFFLINE | ATTR_RECALL_ON_OPEN | ATTR_RECALL_ON_DATA_ACCESS) != 0
}

fn stub_for(name: &str) -> String {
    format!(".{name}.icloud")
}

fn is_stub(name: &str) -> bool {
    name.len() > ".x.icloud".len() && name.starts_with('.') && name.ends_with(".icloud")
}

/// iCloud left a stand-in for the file at p and the file itself is not there.
fn stub_exists(p: &Path) -> bool {
    if std::fs::symlink_metadata(p).is_ok() {
        return false;
    }
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let dir = p.parent().unwrap_or(Path::new(""));
    !name.is_empty() && std::fs::symlink_metadata(dir.join(stub_for(name))).is_ok()
}

#[cfg(windows)]
fn online_only(p: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    std::fs::symlink_metadata(p).is_ok_and(|m| placeholder_attr(m.file_attributes()))
}

/// macOS leaves an ".icloud" stand-in; elsewhere no cloud app leaves one.
#[cfg(not(windows))]
fn online_only(p: &Path) -> bool {
    cfg!(target_os = "macos") && stub_exists(p)
}

/// Counts the files under dir that are only in the cloud, looking at no more than limit entries,
/// in the order filepath.WalkDir walks. A folder it cannot read counts as none.
fn count(dir: &Path, limit: usize) -> usize {
    fn walk(p: &Path, is_dir: bool, limit: usize, seen: &mut usize, n: &mut usize) -> bool {
        *seen += 1;
        if *seen > limit {
            return false;
        }
        if !is_dir {
            let stub = p.file_name().is_some_and(|f| is_stub(&f.to_string_lossy()));
            if stub || online_only(p) {
                *n += 1;
            }
            return true;
        }
        let Ok(entries) = std::fs::read_dir(p) else {
            return true;
        };
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        entries.into_iter().all(|e| {
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
            walk(&e.path(), is_dir, limit, seen, n)
        })
    }
    let (mut seen, mut n) = (0, 0);
    if let Ok(m) = std::fs::symlink_metadata(dir) {
        walk(dir, m.is_dir(), limit, &mut seen, &mut n);
    }
    n
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct At {
    computer: Env,
    path: String,
    limit: i64,
    attributes: u32,
    name: String,
}

pub fn run(name: &str, p: Json) -> Res {
    let p: At = params(p)?;
    let path = Path::new(&p.path);
    Ok(match name {
        "cloud.info_files" => json!(info_files(&p.computer)),
        "cloud.detect" => json!(detect(&p.computer, &p.path)),
        "cloud.online_only" => json!(online_only(path)),
        "cloud.count" => json!(count(path, usize::try_from(p.limit).unwrap_or(0))),
        "cloud.placeholder_attr" => json!(placeholder_attr(p.attributes)),
        "cloud.stub_for" => json!(stub_for(&p.name)),
        "cloud.is_stub" => json!(is_stub(&p.name)),
        "cloud.stub_exists" => json!(stub_exists(path)),
        "cloud.check" => {
            let found = detect(&p.computer, &p.path);
            let online = count(path, SCAN_LIMIT);
            let mut out = json!({"cloud": found.is_some(), "online_only": online});
            let mut message = String::new();
            if let Some(f) = found {
                out["service"] = f.service.into();
                out["name"] = f.name.into();
                out["tip"] = f.tip.into();
                message = f.tip.into();
            }
            if online > 0 {
                if !message.is_empty() {
                    message.push(' ');
                }
                message.push_str(ONLINE_ONLY);
            }
            if !message.is_empty() {
                out["message"] = message.into();
            }
            out
        }
        _ => return Err(format!("core: no command {name}").into()),
    })
}
