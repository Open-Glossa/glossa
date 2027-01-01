//! Unpacking a plugin's zip. It refuses paths outside the folder, links, repeated names, and archives with too many
//! files or too much data (counting what is really there, not only what the headers say). A zip whose only content is
//! one folder is unpacked from inside that folder. Go writes the files; the rules are all here.

use std::collections::HashSet;
use std::io::{Cursor, Read};

use serde::Serialize;

use crate::manifest::quote;

const MAX_FILES: usize = 200;
const MAX_FILE_BYTES: u64 = 5 << 20;
const MAX_TOTAL_BYTES: u64 = 20 << 20;

const TOO_BIG: &str = "it holds too much (more than 200 files or 20 MB)";
const UNREADABLE: &str = "that is not a zip file OpenGlossa can read";

#[derive(Serialize)]
struct Entry {
    name: String,
    dir: bool,
    size: usize,
}

#[derive(Serialize, Default)]
struct Header {
    #[serde(skip_serializing_if = "String::is_empty")]
    error: String,
    files: Vec<Entry>,
}

/// The reply: the header's length (four bytes, low first), the header as JSON, then each file's bytes in order.
fn reply(header: &Header, data: &[u8]) -> Vec<u8> {
    let json = serde_json::to_vec(header).unwrap_or_default();
    let mut out = Vec::with_capacity(4 + json.len() + data.len());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(data);
    out
}

/// Unpacks a zip held in memory. A refusal is the header's error, with no files.
pub fn unpack(zip: &[u8]) -> Vec<u8> {
    let mut header = Header::default();
    let mut data = Vec::new();
    match read(zip, &mut header.files, &mut data) {
        Ok(()) => reply(&header, &data),
        Err(error) => reply(
            &Header {
                error,
                files: Vec::new(),
            },
            &[],
        ),
    }
}

/// One name from a zip as a clean relative path inside the folder: no "..", drive, backslash or stream name.
pub(crate) fn safe_name(name: &str) -> Option<String> {
    if name.is_empty() || name.contains(['\\', ':', '\0']) || name.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for p in name.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// "dir/" when every entry is inside one folder that holds plugin.json, else "".
fn common_folder(entries: &[(String, bool)]) -> String {
    let mut prefix = String::new();
    let mut has_manifest = false;
    for (name, is_dir) in entries {
        let slashed = name.replace('\\', "/");
        let name = safe_name(slashed.trim_start_matches('/')).unwrap_or_default();
        if name == "plugin.json" {
            return String::new();
        }
        let (first, rest) = match name.split_once('/') {
            Some(parts) => parts,
            None if *is_dir => (name.as_str(), ""),
            None => return String::new(),
        };
        if prefix.is_empty() {
            prefix = format!("{first}/");
        } else if prefix.strip_suffix('/') != Some(first) {
            return String::new();
        }
        has_manifest |= rest == "plugin.json";
    }
    if has_manifest { prefix } else { String::new() }
}

/// How many entries the zip's own closing record counts. The library keeps only one entry of each name, so this
/// is how a repeated name shows.
fn counted(zip: &[u8], comment: usize) -> Option<usize> {
    let at = zip.len().checked_sub(22 + comment)?;
    let end = zip.get(at..at + 22)?;
    (end.starts_with(b"PK\x05\x06")).then(|| usize::from(u16::from_le_bytes([end[10], end[11]])))
}

fn read(zip: &[u8], files: &mut Vec<Entry>, data: &mut Vec<u8>) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip)).map_err(|_| UNREADABLE)?;
    let n = archive.len();
    let listed = counted(zip, archive.comment().len()).unwrap_or(n);
    if n > MAX_FILES * 2 || listed > MAX_FILES * 2 {
        return Err(TOO_BIG.into());
    }
    if listed != n {
        return Err("the zip holds the same file twice".into());
    }
    let mut entries = Vec::with_capacity(n);
    for i in 0..n {
        let file = archive.by_index_raw(i).map_err(|_| UNREADABLE)?;
        let name = std::str::from_utf8(file.name_raw())
            .map_err(|_| "a file in the zip has a name that is not allowed")?;
        let kind = file.unix_mode().unwrap_or(0) & 0o170000;
        let is_dir = name.ends_with('/') || kind == 0o040000;
        // Anything but a plain file or a folder: a link, a device, a pipe or a socket.
        let special = !matches!(kind, 0 | 0o100000 | 0o040000);
        entries.push((name.to_string(), is_dir, special, file.size()));
    }
    let names: Vec<(String, bool)> = entries.iter().map(|e| (e.0.clone(), e.1)).collect();
    let prefix = common_folder(&names);
    let mut seen = HashSet::new();
    let (mut count, mut total) = (0, 0u64);
    for (i, (raw, is_dir, special, stated)) in entries.into_iter().enumerate() {
        let Some(name) = safe_name(&raw) else {
            return Err(format!("the file name {} is not allowed", quote(&raw)));
        };
        if special {
            return Err(format!(
                "the zip holds a link or special file ({name}), which is not allowed"
            ));
        }
        let name = name.strip_prefix(&prefix).unwrap_or(&name).to_string();
        if name.is_empty() {
            continue;
        }
        if !seen.insert(name.to_lowercase()) {
            return Err(format!("the zip holds {name} twice"));
        }
        if is_dir {
            files.push(Entry {
                name,
                dir: true,
                size: 0,
            });
            continue;
        }
        count += 1;
        if count > MAX_FILES || stated > MAX_FILE_BYTES || total + stated > MAX_TOTAL_BYTES {
            return Err(TOO_BIG.into());
        }
        let file = archive.by_index(i).map_err(|_| UNREADABLE)?;
        let start = data.len();
        file.take(MAX_FILE_BYTES + 1)
            .read_to_end(data)
            .map_err(|_| UNREADABLE)?;
        let size = data.len() - start;
        total += size as u64;
        if size as u64 > MAX_FILE_BYTES || total > MAX_TOTAL_BYTES {
            return Err(TOO_BIG.into());
        }
        files.push(Entry {
            name,
            dir: false,
            size,
        });
    }
    Ok(())
}
