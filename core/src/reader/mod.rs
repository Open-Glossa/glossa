//! Reading the files of books: the contents, a section as sanitised HTML, where text sits in an
//! EPUB, and narration. These are not commands of the app's own: the Go commands that open books
//! (internal/reader) find the file and ask here. Nothing here reads the database.

mod bible;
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
use crate::annotations::{Point, Step, parse_cfi};
use epub::{Chapter, Epub};
use sanitize::{Document, Rendered, sanitize};
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::io::{Read, Seek, SeekFrom};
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
    /// The chapters a Bible-type book was found to hold, and which of them is meant.
    entries: Vec<bible::Entry>,
    index: usize,
    /// Verses, and the place in the section to name the verses of.
    first: i64,
    last: i64,
    para: i64,
    end_para: i64,
    place: usize,
    end_place: usize,
    /// A recording inside the book, and where in it to start.
    name: String,
    offset: i64,
    /// The most bytes of a file to read.
    length: i64,
    /// A place in an EPUB as another app gives it: the chapter from 0, and a CFI.
    spine: Option<i64>,
    cfi: String,
    /// A chapter's path, from a search locator whose section is `section`.
    href: String,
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

/// One section, sanitised, with the chapter's path and CFI and how many sections there are. An
/// EPUB entry that is not a text gives nothing rendered.
fn rendered(p: &Params) -> Res<(Option<Rendered>, String, String, usize)> {
    if p.format == "epub" {
        let mut e = open(p)?;
        let i = spine_index(&e, p.section)?;
        let (cfi, count) = (e.cfi(i + 1), e.spine.len());
        let (href, path, html) = {
            let s = &e.spine[i];
            (s.href.clone(), s.path.clone(), s.html)
        };
        if !html {
            return Ok((None, href, cfi, count));
        }
        let doc = e.read(&path).map_err(unreadable)?;
        let mut res = Chapter {
            epub: &mut e,
            base: path,
            no_data: p.no_data,
        };
        let r = sanitize(&doc, &mut res, p.runs);
        return Ok((Some(r), href, cfi, count));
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
    Ok((Some(r), String::new(), String::new(), 1))
}

fn section(p: &Params) -> Res {
    let (r, href, cfi, count) = rendered(p)?;
    let no_text = r.is_none();
    let mut out = answer(r.unwrap_or_default(), &href, &cfi, count)?;
    if no_text {
        out["no_text"] = json!(true);
    }
    Ok(out)
}

/// A section whose verse numbers can be read: an EPUB chapter or an HTML document.
fn with_verses(p: &Params) -> Option<Rendered> {
    if p.format != "epub" && p.format != "html" {
        return None;
    }
    rendered(p).ok()?.0
}

/// One section as text, numbered as the reader numbers it, for placing highlights.
pub(crate) struct SectionText {
    pub texts: Vec<String>,
    pub heading: String,
    /// EPUB: the chapter's path as the package lists it, and its CFI.
    pub href: String,
    pub cfi: String,
    pub runs: Vec<cfipath::Run>,
}

pub(crate) fn section_text(path: &str, format: &str, section: i64) -> Option<SectionText> {
    let p = Params {
        path: path.into(),
        format: format.into(),
        section,
        runs: format == "epub",
        no_data: true,
        ..Params::default()
    };
    let (r, href, cfi, _) = rendered(&p).ok()?;
    let r = r.unwrap_or_default();
    Some(SectionText {
        texts: r.texts,
        heading: r.heading,
        href,
        cfi,
        runs: r.runs,
    })
}

/// An EPUB's reading order: each chapter's path as listed, and in the zip.
pub(crate) fn spine(path: &str) -> Result<Vec<(String, String)>, Error> {
    let e = Epub::open(path).map_err(unreadable)?;
    Ok(e.spine.into_iter().map(|s| (s.href, s.path)).collect())
}

/// An end position at the very end of a run belongs to that run.
fn within(at: i64, from: usize, len: usize, end: bool) -> bool {
    let (from, to) = (from as i64, (from + len) as i64);
    if end {
        at > from && at <= to
    } else {
        at >= from && at < to
    }
}

/// Between the reader's paragraph positions, CFIs and the chapter's body text.
impl SectionText {
    pub(crate) fn cfi_at(&self, para: i64, off: i64, end: bool) -> Option<Point> {
        let r = self
            .runs
            .iter()
            .find(|r| r.para == para && within(off, r.off, r.len, end))?;
        Some(Point {
            steps: r
                .path
                .iter()
                .map(|n| Step {
                    n: *n,
                    id: String::new(),
                })
                .collect(),
            offset: r.chunk + off as usize - r.off,
        })
    }

    pub(crate) fn position_of(&self, point: &Point, end: bool) -> Option<(i64, i64)> {
        let offset = point.offset as i64;
        let r = self.runs.iter().find(|r| {
            r.path.iter().eq(point.steps.iter().map(|s| &s.n))
                && within(offset, r.chunk, r.len, end)
        })?;
        Some((r.para, r.off as i64 + offset - r.chunk as i64))
    }

    pub(crate) fn raw_at(&self, para: i64, off: i64, end: bool) -> Option<i64> {
        let r = self
            .runs
            .iter()
            .find(|r| r.para == para && r.raw >= 0 && within(off, r.off, r.len, end))?;
        Some(r.raw + off - r.off as i64)
    }

    pub(crate) fn para_of_raw(&self, raw: i64, end: bool) -> Option<(i64, i64)> {
        let r = self
            .runs
            .iter()
            .find(|r| r.raw >= 0 && within(raw, r.raw as usize, r.len, end))?;
        Some((r.para, r.off as i64 + raw - r.raw))
    }
}

/// The CFI of the top of a paragraph: the chapter's own part, then the steps down to its first
/// text. Without a paragraph, or when the chapter cannot be read, the chapter's CFI alone.
fn epub_place(p: &Params) -> Res {
    let e = open(p)?;
    let i = spine_index(&e, p.section)?;
    let chapter = e.cfi(i + 1);
    let mut base = chapter.strip_suffix(')').unwrap_or(&chapter).to_string();
    let point = (p.para >= 1)
        .then(|| section_text(&p.path, "epub", p.section))
        .flatten()
        .and_then(|t| t.cfi_at(p.para, 0, false));
    if let Some(point) = point {
        for s in point.steps {
            base += &format!("/{}", s.n);
        }
        base += &format!(":{}", point.offset);
    }
    base.push(')');
    Ok(json!({"cfi": base}))
}

/// The section and paragraph a chapter number and a CFI name. A CFI that does not fit the
/// chapter still gives the chapter.
fn epub_target(p: &Params) -> Res {
    let mut cfi = None;
    if !p.cfi.is_empty() {
        match parse_cfi(&p.cfi) {
            Ok(r) => cfi = Some(r),
            Err(e) if p.spine.is_none() => {
                let message = format!("that is not a place in an EPUB: {e}");
                return Err(fail("bad_params", message));
            }
            Err(_) => {}
        }
    }
    let section = match (p.spine, &cfi) {
        (Some(spine), _) => spine.saturating_add(1),
        (None, Some(r)) if r.spine > 0 => r.spine as i64,
        _ => {
            let message = "give the chapter (spine) or a CFI that names it";
            return Err(fail("bad_params", message.into()));
        }
    };
    let chapters = open(p)?.spine.len() as i64;
    if section < 1 || section > chapters {
        let first = section.saturating_sub(1);
        let message = format!("the book has no chapter {first} (the first is 0)");
        return Err(fail("not_found", message));
    }
    let para = cfi
        .filter(|r| r.spine == 0 || r.spine as i64 == section)
        .and_then(|r| section_text(&p.path, "epub", section)?.position_of(&r.start, false))
        .map_or(0, |(para, _)| para);
    Ok(json!({"section": section, "para": para}))
}

/// The EPUB chapter a search locator names: its place in the reading order, checked against its
/// path.
fn locate(p: &Params) -> Res {
    let e = open(p)?;
    let count = e.spine.len() as i64;
    let mut section = p.section;
    if !p.href.is_empty()
        && (section < 1 || section > count || e.spine[section as usize - 1].href != p.href)
    {
        section = e
            .spine
            .iter()
            .rposition(|s| s.href == p.href)
            .map_or(0, |i| i as i64 + 1);
    }
    if section < 1 || section > count {
        let message = "the locator names no chapter of this book";
        return Err(fail("not_found", message.into()));
    }
    Ok(json!({"section": section}))
}

/// Part of a file's bytes, for the interface's PDF renderer.
fn file_chunk(p: &Params) -> Res {
    let mut f = std::fs::File::open(&p.path).map_err(unreadable)?;
    let size = f.metadata().map_err(unreadable)?.len();
    let offset = u64::try_from(p.offset)
        .ok()
        .filter(|o| *o <= size)
        .ok_or_else(|| {
            let message = format!("offset {} is outside the file ({size} bytes)", p.offset);
            fail("bad_params", message)
        })?;
    let length = u64::try_from(p.length)
        .ok()
        .filter(|n| (1..=MAX_CHUNK).contains(n))
        .unwrap_or(MAX_CHUNK);
    let mut data = Vec::new();
    f.seek(SeekFrom::Start(offset)).map_err(unreadable)?;
    f.take(length).read_to_end(&mut data).map_err(unreadable)?;
    let eof = offset + data.len() as u64 >= size;
    Ok(json!({"size": size, "offset": offset, "data": crate::store::base64(&data), "eof": eof}))
}

/// A one-section document's headings, as its table of contents.
fn headings(p: &Params) -> Res {
    let sections = extract::sections(Path::new(&p.path), &p.format).map_err(unreadable)?;
    let out: Vec<Json> = sections
        .iter()
        .flat_map(|s| s.blocks.iter().enumerate())
        .filter(|(_, b)| b.heading)
        .map(|(i, b)| {
            json!({"title": b.text, "section": 1, "anchor": format!("bp-{}", i + 1), "level": 1})
        })
        .collect();
    Ok(json!(out))
}

/// The characters of text in a book, for a licence that limits by percentage.
fn length(p: &Params) -> Res {
    let sections = extract::sections(Path::new(&p.path), &p.format).map_err(unreadable)?;
    let chars: usize = sections
        .iter()
        .flat_map(|s| &s.blocks)
        .map(|b| b.text.chars().count())
        .sum();
    Ok(json!({"chars": chars}))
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

#[derive(Default, Deserialize)]
#[serde(default)]
struct Contents {
    toc: Vec<bible::TocEntry>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Numbers {
    marks: Vec<sanitize::Mark>,
    from: i64,
    to: i64,
    verse: i64,
}

pub fn run(name: &str, p: Json) -> Res {
    match name {
        "reader.bible_map" => {
            let p: Contents = params(p)?;
            let (entries, unmapped) = bible::map(&p.toc);
            return Ok(json!({"entries": entries, "unmapped": unmapped}));
        }
        "reader.pick_verse" => {
            let p: Numbers = params(p)?;
            let marks = bible::accepted(&p.marks, p.from, p.to);
            return Ok(json!(marks.into_iter().find(|m| m.n == p.verse)));
        }
        _ => {}
    }
    let p: Params = params(p)?;
    match name {
        // Where a verse starts, if the text shows it.
        "reader.verse_at" => {
            Ok(json!(with_verses(&p).as_ref().and_then(|r| {
                bible::verse_at(r, &p.entries, p.index, p.first)
            })))
        }
        "reader.verse_text" => {
            let Some(r) = with_verses(&p) else {
                return Ok(json!({"why": "format"}));
            };
            Ok(
                match bible::text(&r, &p.entries, p.index, p.first, p.last) {
                    Ok(text) => json!({"text": text}),
                    Err(why) => json!({"why": why}),
                },
            )
        }
        // The verses a selection falls in: its start and its end.
        "reader.place_verses" => {
            let Some(r) = with_verses(&p) else {
                return Ok(Json::Null);
            };
            let of =
                |para, place, end| bible::verse_of(&r, &p.entries, p.section, para, place, end);
            let Some(start) = of(p.para, p.place, false) else {
                return Ok(Json::Null);
            };
            let end = of(p.end_para, p.end_place, true).filter(|end| *end >= start);
            Ok(json!({"start": start, "end": end.unwrap_or(start)}))
        }
        "reader.outline" => outline(&p),
        "reader.section" => section(&p),
        "reader.narration" => narration(&p),
        "reader.audio" => audio(&p),
        "reader.epub_place" => epub_place(&p),
        "reader.epub_target" => epub_target(&p),
        "reader.locate" => locate(&p),
        "reader.file" => file_chunk(&p),
        "reader.headings" => headings(&p),
        "reader.length" => length(&p),
        "reader.refs" => references(&p),
        _ => Err(format!("core: no command {name}").into()),
    }
}
