//! The pictures of notes and sermons (ADR 0021, internal/picture). A picture is stored once in the
//! library, named by the SHA-256 of its bytes: the pictures table says what it is (and is logged
//! and synced like any other row), picture_data holds this device's copy of the bytes. A note names
//! a picture with one Markdown line.

mod names;
mod sniff;
mod svg;
mod xml;

pub use sniff::ext_for;

use super::tx::{by_id, int, row, string, text};
use super::{Error, Res, Tx, bad_params, not_found, params};
use crate::store::{Val, base64};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};
use std::sync::LazyLock;

/// The largest picture: 10 MB, the size of the file as given.
pub const MAX_BYTES: u64 = 10 << 20;
/// The largest picture in pixels: a small file can still decode to an enormous bitmap.
const MAX_PIXELS: i64 = 64_000_000;

fn too_large(message: String) -> Error {
    Error {
        code: "too_large",
        message,
    }
}

fn oversize(n: u64) -> Error {
    let size = if n >= 1 << 20 {
        format!("{:.1} MB", n as f64 / f64::from(1 << 20))
    } else {
        format!("{} KB", n.div_ceil(1024))
    };
    too_large(format!(
        "This picture is {size}. Pictures can be up to {} MB.",
        MAX_BYTES >> 20
    ))
}

/// Standard base64 with padding, as Go reads it: line breaks are passed over and anything else
/// that is not base64 is refused.
fn decode(s: &str) -> Option<Vec<u8>> {
    let s: Vec<u8> = s.bytes().filter(|&b| b != b'\r' && b != b'\n').collect();
    if !s.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let quads = s.len() / 4;
    for (i, quad) in s.chunks_exact(4).enumerate() {
        let padding = if i + 1 == quads {
            quad.iter().rev().take_while(|&&b| b == b'=').count()
        } else {
            0
        };
        if padding > 2 {
            return None;
        }
        let mut n = 0u32;
        for &b in &quad[..4 - padding] {
            let v = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            n = n << 6 | u32::from(v);
        }
        n <<= 6 * padding;
        out.extend_from_slice(&n.to_be_bytes()[1..4 - padding]);
    }
    Some(out)
}

/// Removes the metadata segments of a JPEG (Exif, which can hold where a photo was taken, and
/// XMP), keeping everything that draws the picture. A file it cannot walk is returned unchanged.
fn strip_jpeg(d: &[u8]) -> Vec<u8> {
    walk_jpeg(d).unwrap_or_else(|| d.to_vec())
}

fn walk_jpeg(d: &[u8]) -> Option<Vec<u8>> {
    if d.len() < 4 {
        return None;
    }
    let mut out = d[..2].to_vec(); // SOI
    let mut i = 2;
    while i + 4 <= d.len() {
        if d[i] != 0xff {
            return None;
        }
        let m = d[i + 1];
        if m == 0xd8 || m == 0x01 || (0xd0..=0xd7).contains(&m) {
            out.extend_from_slice(&d[i..i + 2]);
            i += 2;
            continue;
        }
        if m == 0xff {
            i += 1; // fill byte
            continue;
        }
        let n = usize::from(u16::from_be_bytes([d[i + 2], d[i + 3]]));
        if n < 2 || i + 2 + n > d.len() {
            return None;
        }
        let segment = &d[i..i + 2 + n];
        if m == 0xda {
            out.extend_from_slice(&d[i..]); // start of scan: the rest is image data
            return Some(out);
        }
        let metadata = m == 0xe1
            && (segment[4..].starts_with(b"Exif\0")
                || segment[4..].starts_with(b"http://ns.adobe.com/xap/"));
        if !metadata {
            out.extend_from_slice(segment);
        }
        i += 2 + n;
    }
    None
}

/// Removes the text and Exif chunks of a PNG.
fn strip_png(d: &[u8]) -> Vec<u8> {
    walk_png(d).unwrap_or_else(|| d.to_vec())
}

fn walk_png(d: &[u8]) -> Option<Vec<u8>> {
    let mut out = d.get(..8)?.to_vec();
    let mut i = 8;
    while i + 12 <= d.len() {
        let n = u32::from_be_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
        let end = i
            .checked_add(12)?
            .checked_add(n)
            .filter(|&e| e <= d.len())?;
        if !matches!(&d[i + 4..i + 8], b"tEXt" | b"zTXt" | b"iTXt" | b"eXIf") {
            out.extend_from_slice(&d[i..end]);
        }
        i = end;
    }
    (i == d.len()).then_some(out)
}

/// One picture line: `![A caption](picture:<sha256>?w=480)`. "]" and "\" in the caption are
/// written with a "\" before them. frontend/src/editor/pictures.ts reads and writes the same line.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Ref {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "Caption")]
    pub caption: String,
    /// Pixels; 0 when the picture has its natural size.
    #[serde(rename = "Width")]
    pub width: i64,
}

static LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^!\[((?:[^\]\\\n]|\\.)*)\]\(picture:([0-9a-f]{64})(?:\?w=([0-9]{1,4}))?\)$")
        .expect("a fixed pattern")
});

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match chars.peek() {
            Some(_) if c == '\\' => out.extend(chars.next()),
            _ => out.push(c),
        }
    }
    out
}

/// A block that is exactly one picture line.
pub fn parse_line(s: &str) -> Option<Ref> {
    let m = LINE.captures(s)?;
    Some(Ref {
        id: m[2].to_string(),
        caption: unescape(&m[1]),
        width: m.get(3).and_then(|w| w.as_str().parse().ok()).unwrap_or(0),
    })
}

fn line(r: &Ref) -> String {
    let caption = r.caption.replace('\r', "");
    let caption = caption.split_whitespace().collect::<Vec<_>>().join(" ");
    let caption = caption.replace('\\', "\\\\").replace(']', "\\]");
    let width = if r.width > 0 {
        format!("?w={}", r.width)
    } else {
        String::new()
    };
    format!("![{caption}](picture:{}{width})", r.id)
}

/// The pictures a Markdown text uses, in order, once each line.
pub fn refs(md: &str) -> Vec<Ref> {
    md.split('\n').filter_map(parse_line).collect()
}

/// Each picture a text uses, once.
pub fn ids(md: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let all = refs(md).into_iter().map(|r| r.id);
    all.filter(|id| seen.insert(id.clone())).collect()
}

/// The text with every picture line replaced by "[picture: caption]".
fn placeholders(md: &str) -> String {
    let lines: Vec<String> = md
        .split('\n')
        .map(|l| match parse_line(l) {
            Some(r) if r.caption.is_empty() => "[picture]".to_string(),
            Some(r) => format!("[picture: {}]", r.caption),
            None => l.to_string(),
        })
        .collect();
    lines.join("\n")
}

/// Checks, cleans and keeps a picture.
pub fn add(tx: &mut Tx, data: Vec<u8>) -> Res {
    if data.len() as u64 > MAX_BYTES {
        return Err(oversize(data.len() as u64));
    }
    let Some((kind, mut w, mut h)) = sniff::sniff(&data) else {
        return Err(bad_params(
            "Only PNG, JPEG, GIF, WebP and SVG pictures can be added.",
        ));
    };
    let data = match kind.ext {
        "svg" => {
            let (clean, sw, sh) = svg::sanitise(&data).map_err(bad_params)?;
            (w, h) = (sw, sh);
            clean
        }
        "jpg" => strip_jpeg(&data),
        "png" => strip_png(&data),
        _ => data,
    };
    if w.saturating_mul(h) > MAX_PIXELS {
        return Err(too_large(format!(
            "This picture is {w} × {h} pixels, more than OpenGlossa can keep (about 64 million pixels)."
        )));
    }
    let size = data.len() as i64;
    if size as u64 > MAX_BYTES {
        return Err(oversize(size as u64));
    }
    let id: String = Sha256::digest(&data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    tx.query(
        "INSERT INTO picture_data (id, data) VALUES (?, ?) ON CONFLICT(id) DO NOTHING",
        &[text(&id), Val::Blob(data)],
    )?;
    let existed = match tx.get("pictures", &by_id(&id))? {
        None => {
            let new = row([
                ("id", text(&id)),
                ("mime", text(kind.mime)),
                ("size_bytes", Val::Int(size)),
                ("width", Val::Int(w)),
                ("height", Val::Int(h)),
                ("created_at", Val::Int(tx.ctx.now)),
            ]);
            tx.create("pictures", &new)?;
            false
        }
        Some(cur) if matches!(cur.value("deleted_at"), Val::Null) => true,
        Some(_) => {
            tx.update("pictures", &by_id(&id), &row([("deleted_at", Val::Null)]))?;
            false
        }
    };
    Ok(
        json!({"id": id, "mime": kind.mime, "size_bytes": size, "width": w, "height": h,
        "present": true, "existed": existed}),
    )
}

/// The bytes given to picture.add, as base64 or a file.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Source {
    data: String,
    path: String,
}

impl Source {
    fn read(self) -> Res<Vec<u8>> {
        match (self.data.is_empty(), self.path.is_empty()) {
            (false, false) => Err(bad_params(
                "give the picture as data or as a path, not both",
            )),
            (false, true) => {
                let n = self.data.len() as u64;
                if n > MAX_BYTES * 4 / 3 + 8 {
                    return Err(oversize(n * 3 / 4));
                }
                decode(&self.data).ok_or_else(|| bad_params("the picture data is not base64"))
            }
            (true, false) => {
                let file = std::fs::metadata(&self.path)
                    .ok()
                    .filter(|m| m.is_file())
                    .ok_or_else(|| not_found(format!("no picture file at {}", self.path)))?;
                if file.len() > MAX_BYTES {
                    return Err(oversize(file.len()));
                }
                std::fs::read(&self.path).map_err(|e| format!("{}: {e}", self.path).into())
            }
            (true, true) => Err(bad_params("give the picture's data or a path")),
        }
    }
}

/// A picture's description and whether this device has its bytes.
pub fn lookup(tx: &mut Tx, id: &str) -> Res {
    let found = tx.first(
        "SELECT mime, size_bytes, width, height FROM pictures WHERE id = ?",
        &[text(id)],
    )?;
    let Some(p) = found else {
        return Err(not_found(format!("no picture {id}")));
    };
    let held = tx.first("SELECT 1 AS n FROM picture_data WHERE id = ?", &[text(id)])?;
    Ok(
        json!({"id": id, "mime": string(&p, "mime"), "size_bytes": int(&p, "size_bytes"),
        "width": int(&p, "width"), "height": int(&p, "height"), "present": held.is_some()}),
    )
}

/// A picture's bytes, or None while this device has no copy.
pub fn bytes(tx: &mut Tx, id: &str) -> Res<Option<Vec<u8>>> {
    let found = tx.first("SELECT data FROM picture_data WHERE id = ?", &[text(id)])?;
    Ok(found.map(|r| match r.value("data") {
        Val::Blob(b) => b,
        Val::Text(s) => s.into_bytes(),
        _ => Vec::new(),
    }))
}

/// The pictures the current text of any note or sermon names, the bin's included.
fn used(tx: &mut Tx) -> Res<HashSet<String>> {
    let mut used = HashSet::new();
    for table in ["notes", "documents"] {
        let sql = format!("SELECT body_md FROM {table} WHERE instr(body_md, '](picture:') > 0");
        for r in tx.query(&sql, &[])? {
            used.extend(ids(&string(&r, "body_md")));
        }
    }
    Ok(used)
}

/// Whether a note's or sermon's change history still holds a picture, so that restoring an earlier
/// version of the text keeps working.
fn in_history(tx: &mut Tx, id: &str) -> Res<bool> {
    let named = format!("picture:{id}");
    let found = tx.first(
        "SELECT 1 AS n FROM changes WHERE object_type IN ('notes', 'documents')
		AND (instr(COALESCE(after_json, ''), ?) > 0 OR instr(COALESCE(before_json, ''), ?) > 0) LIMIT 1",
        &[text(&named), text(&named)],
    )?;
    Ok(found.is_some())
}

fn forget(tx: &mut Tx, id: &str) -> Res<()> {
    tx.query("DELETE FROM picture_data WHERE id = ?", &[text(id)])?;
    Ok(())
}

/// Removes the pictures nothing uses: not a note or sermon, not one in the bin, not a version in a
/// note's history. Each is marked deleted (so other devices drop their copies too) and this
/// device's bytes are removed.
pub fn collect(tx: &mut Tx) -> Res<usize> {
    let used = used(tx)?;
    let mut gone = Vec::new();
    for r in tx.query("SELECT id FROM pictures WHERE deleted_at IS NULL", &[])? {
        let id = string(&r, "id");
        if !used.contains(&id) && !in_history(tx, &id)? {
            gone.push(id);
        }
    }
    for id in &gone {
        tx.delete("pictures", &by_id(id))?;
    }
    for id in &gone {
        forget(tx, id)?;
    }
    Ok(gone.len())
}

/// Settles this device's pictures with its notes after changes from other devices arrived. A
/// picture another device deleted that a note here still uses comes back, and the bytes of one
/// that is deleted and unused are removed from this device.
fn reconcile(tx: &mut Tx) -> Res<()> {
    let used = used(tx)?;
    let mut dropped = BTreeSet::new();
    for r in tx.query("SELECT id FROM pictures WHERE deleted_at IS NOT NULL", &[])? {
        let id = string(&r, "id");
        if used.contains(&id) {
            tx.update("pictures", &by_id(&id), &row([("deleted_at", Val::Null)]))?;
        } else {
            dropped.insert(id);
        }
    }
    for id in &dropped {
        forget(tx, id)?;
    }
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct At {
    id: String,
    text: String,
    picture: Ref,
    bytes: String,
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    if name == "picture.add" {
        let data = params::<Source>(p)?.read()?;
        return add(tx, data);
    }
    let p: At = params(p)?;
    // Bytes the app itself hands over, not a caller's.
    let given = || decode(&p.bytes).ok_or_else(|| bad_params("not base64"));
    Ok(match name {
        "picture.lookup" => lookup(tx, &p.id)?,
        "picture.get" => {
            let mut out = lookup(tx, &p.id)?;
            if out["present"] == true {
                match bytes(tx, &p.id)? {
                    Some(b) => out["data"] = base64(&b).into(),
                    None => out["present"] = false.into(),
                }
            }
            out
        }
        "picture.collect" => json!(collect(tx)?),
        "picture.reconcile" => json!(reconcile(tx)?),
        "picture.parse_line" => json!(parse_line(&p.text)),
        "picture.line" => json!(line(&p.picture)),
        "picture.refs" => json!(refs(&p.text)),
        "picture.placeholders" => json!(placeholders(&p.text)),
        "picture.sanitise" => {
            let (clean, w, h) = svg::sanitise(&given()?).map_err(bad_params)?;
            json!({"data": base64(&clean), "width": w, "height": h})
        }
        "picture.strip_jpeg" => json!(base64(&strip_jpeg(&given()?))),
        _ => return Err(format!("core: no command {name}").into()),
    })
}
