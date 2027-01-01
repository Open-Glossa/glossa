//! Reading the files of books: the contents, a section as sanitised HTML, where text sits in an
//! EPUB, and narration. These are not commands of the app's own: the Go commands that open books
//! (internal/reader) find the file and ask here. Nothing here reads the database.

mod cfipath;
mod epub;
mod narration;
mod sanitize;
mod tokens;

use crate::commands::{Error, Res, params};
use crate::extract;
use cfipath::utf16_len;

/// Text with its character references read, as in an HTML attribute.
pub(crate) fn pieces_text(s: &str) -> String {
    let escaped = s.replace('<', "&lt;");
    let mut out = String::new();
    for piece in tokens::pieces(escaped.as_bytes()) {
        if let tokens::Piece::Text(t) = piece {
            out.push_str(&t);
        }
    }
    out
}

type Archive = zip::ZipArchive<std::io::BufReader<std::fs::File>>;

fn archive(path: &str) -> Result<Archive, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|_| "zip: not a valid zip file".to_string())
}

pub(crate) fn zip_check(path: &str) -> Result<(), String> {
    archive(path).map(drop)
}

/// The start of an entry of a zip file, at most 4 MiB.
pub(crate) fn zip_entry(path: &str, name: &str) -> Result<Vec<u8>, String> {
    read_entry(path, name, 4 << 20)
}

/// An entry of a zip file of no more than `limit` bytes, or nothing.
pub(crate) fn zip_bytes(path: &str, name: &str, limit: u64) -> Option<Vec<u8>> {
    let bytes = read_entry(path, name, limit + 1).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn read_entry(path: &str, name: &str, limit: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut zip = archive(path)?;
    let found = zip.by_name(name).map_err(|_| format!("{name} not found"))?;
    let mut out = Vec::new();
    found
        .take(limit)
        .read_to_end(&mut out)
        .map_err(|e| e.to_string())?;
    Ok(out)
}
use epub::{Chapter, Epub};
use sanitize::{Document, Rendered, sanitize};
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::path::Path;

/// The most of a recording one read gives.
const MAX_CHUNK: u64 = 4 << 20;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Params {
    path: String,
    format: String,
    section: i64,
    /// Also give where each piece of text sits in the element tree.
    runs: bool,
    /// Leave out the bytes of images.
    no_data: bool,
    /// With the outline, also the contents.
    toc: bool,
    /// Pieces of text to find references in.
    texts: Vec<String>,
    /// A recording inside the book, and where in it to start.
    name: String,
    offset: i64,
}

/// A file that cannot be read.
fn unreadable(message: impl std::fmt::Display) -> Error {
    Error {
        code: "failed",
        message: format!("the book cannot be read: {message}"),
    }
}

fn fail(code: &'static str, message: String) -> Error {
    Error { code, message }
}

fn open(p: &Params) -> Res<Epub> {
    Epub::open(&p.path).map_err(unreadable)
}

fn spine_index(e: &Epub, section: i64) -> Res<usize> {
    if section < 1 || section > e.spine.len() as i64 {
        let n = e.spine.len();
        return Err(fail("not_found", format!("the book has {n} sections")));
    }
    Ok(section as usize - 1)
}

/// An EPUB's reading order and contents.
fn outline(p: &Params) -> Res {
    let mut e = open(p)?;
    let toc = if p.toc { e.toc() } else { Vec::new() };
    let narrated = e.spine.iter().any(|s| !s.overlay.is_empty());
    let cfis: Vec<String> = (1..=e.spine.len()).map(|n| e.cfi(n)).collect();
    Ok(json!({"spine": e.spine, "cfis": cfis, "toc": toc, "narrated": narrated}))
}

fn answer(r: Rendered, href: &str, cfi: &str, sections: usize) -> Res {
    let mut out = serde_json::to_value(r)?;
    out["href"] = json!(href);
    out["cfi"] = json!(cfi);
    out["sections"] = json!(sections);
    Ok(out)
}

/// One section, sanitised.
fn section(p: &Params) -> Res {
    if p.format == "epub" {
        let mut e = open(p)?;
        let i = spine_index(&e, p.section)?;
        let (cfi, count) = (e.cfi(i + 1), e.spine.len());
        let (href, path, html) = {
            let s = &e.spine[i];
            (s.href.clone(), s.path.clone(), s.html)
        };
        if !html {
            let mut out = answer(Rendered::default(), &href, &cfi, count)?;
            out["no_text"] = json!(true);
            return Ok(out);
        }
        let doc = e.read(&path).map_err(unreadable)?;
        let mut res = Chapter {
            epub: &mut e,
            base: path,
            no_data: p.no_data,
        };
        return answer(sanitize(&doc, &mut res, p.runs), &href, &cfi, count);
    }
    if p.section != 1 {
        let message = format!("{} books have one section", p.format);
        return Err(fail("not_found", message));
    }
    let r = if p.format == "html" {
        let doc = std::fs::read(&p.path).map_err(unreadable)?;
        sanitize(&doc, &mut Document, p.runs)
    } else {
        let sections = extract::sections(Path::new(&p.path), &p.format).map_err(unreadable)?;
        sanitize::blocks(sections.into_iter().flat_map(|s| s.blocks).collect())
    };
    answer(r, "", "", 1)
}

fn narration(p: &Params) -> Res {
    let mut e = open(p)?;
    let i = spine_index(&e, p.section)?;
    let (overlay, path) = (e.spine[i].overlay.clone(), e.spine[i].path.clone());
    if overlay.is_empty() {
        return Ok(json!([]));
    }
    let smil = e.read(&overlay).map_err(unreadable)?;
    Ok(serde_json::to_value(narration::clips(
        &e.audio, &smil, &overlay, &path,
    ))?)
}

/// Part of a recording. Only what the book itself lists as a recording is served.
fn audio(p: &Params) -> Res {
    let mut e = open(p)?;
    let missing = || fail("not_found", "the book has no such recording".into());
    let media = e
        .audio
        .get(&p.name.to_lowercase())
        .cloned()
        .ok_or_else(missing)?;
    let size = e.size(&p.name).ok_or_else(missing)?;
    if size > epub::MAX_ENTRY * 4 {
        return Err(fail("failed", "the recording is too large to play".into()));
    }
    let offset = p.offset;
    if offset < 0 || offset as u64 > size {
        let message = format!("offset {offset} is outside the recording ({size} bytes)");
        return Err(fail("bad_params", message));
    }
    let data = e
        .part(&p.name, offset as u64, MAX_CHUNK)
        .map_err(unreadable)?;
    let eof = offset as u64 + data.len() as u64 >= size;
    Ok(json!({"type": media, "size": size, "offset": offset,
        "data": crate::store::base64(&data), "eof": eof}))
}

/// Bible references in text the core did not render itself, such as a PDF's text layer. Places
/// count UTF-16 code units, as JavaScript strings do.
fn references(p: &Params) -> Res {
    let found: Vec<Vec<Json>> = p
        .texts
        .iter()
        .map(|t| {
            let mut out = Vec::new();
            let mut pos = 0;
            for c in crate::refs::find(t) {
                if c.start < pos {
                    continue; // a further reference in a list already found
                }
                out.push(
                    json!({"start": utf16_len(&t[..c.start]), "end": utf16_len(&t[..c.end]),
                    "ref": sanitize::osis(c.range)}),
                );
                pos = c.end;
            }
            out
        })
        .collect();
    Ok(json!(found))
}

pub fn run(name: &str, p: Json) -> Res {
    let p: Params = params(p)?;
    match name {
        "reader.outline" => outline(&p),
        "reader.section" => section(&p),
        "reader.narration" => narration(&p),
        "reader.audio" => audio(&p),
        "reader.refs" => references(&p),
        _ => Err(format!("core: no command {name}").into()),
    }
}
