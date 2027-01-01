//! Highlights going out and coming in as Readium Annotations (ADR 0018). The app passes in what
//! only it can read: a library item's details, a PDF's text, and a Bible's verses. An import is
//! first planned (what each annotation becomes) and then written in one step.

use super::highlights::{Anchor, Point, VerseLocator, Words};
use super::tx::{Tx, by_id, int, nullable, row, string, text};
use super::{Res, bad_params, params};
use crate::annotations::{self as ann, Doc, Found, Mark, Place, Quote};
use crate::licence::Licence;
use crate::reader::{self, SectionText};
use crate::store::Val;
use crate::verse;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, HashMap, HashSet};

const INK: &str = "ink";
const CHARS_PER_PAGE: i64 = 2000;
const END: i64 = verse::END_OF_CHAPTER;

// Reading the library ----------------------------------------------------------------------------

/// A live highlight as read for exchange.
struct Row {
    id: String,
    style: String,
    created: i64,
    /// A book highlight's place.
    anchor: Option<Anchor>,
    /// A Bible highlight on exact words.
    words: Option<VerseLocator>,
    verses: Option<(i64, i64)>,
}

/// The highlights (not ink) of one book, or of the Bible verses when item_id is empty.
fn highlight_rows(tx: &Tx, item_id: &str) -> Res<Vec<Row>> {
    let mut q = "SELECT h.id, h.style, h.created_at, a.locator_json, a.verse_start, a.verse_end
        FROM highlights h JOIN anchors a ON a.id = h.anchor_id
        WHERE h.deleted_at IS NULL AND h.style <> ?"
        .to_string();
    let mut args = vec![text(INK)];
    if item_id.is_empty() {
        q += " AND a.item_id IS NULL AND a.verse_start IS NOT NULL ORDER BY a.verse_start,
            json_extract(a.locator_json, '$.range.start.offset'), h.created_at, h.id";
    } else {
        q += " AND a.item_id = ? ORDER BY json_extract(a.locator_json, '$.section'),
            json_extract(a.locator_json, '$.page'), json_extract(a.locator_json, '$.para'),
            json_extract(a.locator_json, '$.offset'), h.created_at, h.id";
        args.push(text(item_id));
    }
    let rows = tx.query(&q, &args)?;
    Ok(rows
        .iter()
        .map(|r| {
            let loc = string(r, "locator_json");
            let has = |c| !matches!(r.value(c), Val::Null);
            Row {
                id: string(r, "id"),
                style: string(r, "style"),
                created: int(r, "created_at"),
                anchor: (!item_id.is_empty())
                    .then(|| serde_json::from_str(&loc).ok())
                    .flatten(),
                words: item_id
                    .is_empty()
                    .then(|| serde_json::from_str::<VerseLocator>(&loc).ok())
                    .flatten()
                    .filter(|v| !v.range.is_empty()),
                verses: (has("verse_start") && has("verse_end"))
                    .then(|| (int(r, "verse_start"), int(r, "verse_end"))),
            }
        })
        .collect())
}

/// What highlight_extras keeps for a highlight.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
struct Extra {
    annotation_id: String,
    note: String,
    tags: Vec<String>,
    original: String,
}

fn extras(tx: &Tx, item_id: &str) -> Res<HashMap<String, Extra>> {
    let mut q = "SELECT x.highlight_id, x.annotation_id, x.note_md, x.tags_json, x.extra_json
        FROM highlight_extras x JOIN highlights h ON h.id = x.highlight_id
        JOIN anchors a ON a.id = h.anchor_id WHERE h.deleted_at IS NULL AND "
        .to_string();
    let mut args = Vec::new();
    if item_id.is_empty() {
        q += "a.item_id IS NULL";
    } else {
        q += "a.item_id = ?";
        args.push(text(item_id));
    }
    let rows = tx.query(&q, &args)?;
    Ok(rows
        .iter()
        .map(|r| {
            let original = string(r, "extra_json");
            let x = Extra {
                annotation_id: string(r, "annotation_id"),
                note: string(r, "note_md"),
                tags: serde_json::from_str(&string(r, "tags_json")).unwrap_or_default(),
                original: if original == "{}" {
                    String::new()
                } else {
                    original
                },
            };
            (string(r, "highlight_id"), x)
        })
        .collect())
}

/// The notes at one place in a book, and their tags. A note belongs to a highlight when it sits
/// at the same place.
#[derive(Default)]
struct PlaceNote {
    text: Vec<String>,
    tags: Vec<String>,
}

fn place_notes(tx: &Tx, item_id: &str) -> Res<HashMap<(i64, i64, i64), PlaceNote>> {
    let rows = tx.query(
        "SELECT n.id, n.body_md, a.locator_json FROM notes n JOIN anchors a ON a.id = n.anchor_id
        WHERE n.deleted_at IS NULL AND a.item_id = ? AND a.locator_json IS NOT NULL
        ORDER BY n.created_at, n.id",
        &[text(item_id)],
    )?;
    let mut out: HashMap<(i64, i64, i64), PlaceNote> = HashMap::new();
    for r in &rows {
        let Ok(a) = serde_json::from_str::<Anchor>(&string(r, "locator_json")) else {
            continue;
        };
        if a.para < 1 {
            continue;
        }
        let note = out.entry((a.section, a.para, a.offset)).or_default();
        let body = string(r, "body_md");
        if !body.trim().is_empty() {
            note.text.push(body.trim().to_string());
        }
        let tags = tx.query(
            "SELECT tag FROM note_tags WHERE note_id = ? ORDER BY tag",
            &[text(string(r, "id"))],
        )?;
        note.tags.extend(tags.iter().map(|t| string(t, "tag")));
    }
    Ok(out)
}

// The book as text -------------------------------------------------------------------------------

#[derive(Default, Deserialize)]
#[serde(default)]
struct BookFile {
    path: String,
    format: String,
    rel_path: String,
}

struct Chapter {
    s: SectionText,
    doc: Doc,
}

/// A book's sections as text, each read once. A PDF's pages are read by the app.
struct Book {
    file: BookFile,
    spine: Vec<(String, String)>,
    chapters: BTreeMap<i64, Option<Chapter>>,
    pages: BTreeMap<i64, Doc>,
}

impl Book {
    fn open(file: BookFile, pdf_pages: BTreeMap<String, Vec<String>>) -> Res<Book> {
        let spine = if file.format == "epub" {
            reader::spine(&file.path)?
        } else {
            Vec::new()
        };
        let pages = pdf_pages
            .into_iter()
            .filter_map(|(n, paras)| Some((n.parse().ok()?, Doc::new(&paras))))
            .collect();
        Ok(Book {
            file,
            spine,
            chapters: BTreeMap::new(),
            pages,
        })
    }

    fn is_pdf(&self) -> bool {
        self.file.format == "pdf"
    }

    fn is_epub(&self) -> bool {
        self.file.format == "epub"
    }

    fn sections(&self) -> i64 {
        match self.file.format.as_str() {
            "epub" => self.spine.len() as i64,
            "pdf" => self.pages.len() as i64,
            _ => 1,
        }
    }

    fn chapter(&mut self, n: i64) -> Option<&Chapter> {
        if self.is_pdf() {
            return None;
        }
        let file = &self.file;
        self.chapters
            .entry(n)
            .or_insert_with(|| {
                reader::section_text(&file.path, &file.format, n).map(|s| Chapter {
                    doc: Doc::new(&s.texts),
                    s,
                })
            })
            .as_ref()
    }

    /// The chapter a selector's source names: its path in the package, a path ending the same
    /// way, or the path in the zip. 0 when it names none.
    fn section_of_source(&self, source: &str) -> i64 {
        if source.is_empty() {
            return 0;
        }
        let source = clean_path(source.split('#').next().unwrap_or_default());
        let lower = source.to_lowercase();
        let mut found = 0;
        for (i, (href, path)) in self.spine.iter().enumerate() {
            for p in [href, path] {
                let lp = p.to_lowercase();
                if lp == lower {
                    return i as i64 + 1;
                }
                let tail = |long: &str, short: &str| {
                    long.strip_suffix(short).is_some_and(|h| h.ends_with('/'))
                };
                if !lp.is_empty() && (tail(&lower, &lp) || tail(&lp, &lower)) && found == 0 {
                    found = i as i64 + 1;
                }
            }
        }
        found
    }
}

/// A path without "." and ".." parts, forward slashes and no leading slash.
fn clean_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    let mut out: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            p => out.push(p),
        }
    }
    out.join("/")
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

// A place in a chapter, between the reader's paragraphs, CFIs and the body text -------------------

/// An end position at the very end of a run belongs to that run.
fn within(at: i64, from: usize, len: usize, end: bool) -> bool {
    let (from, to) = (from as i64, (from + len) as i64);
    if end {
        at > from && at <= to
    } else {
        at >= from && at < to
    }
}

impl SectionText {
    fn cfi_at(&self, para: i64, off: i64, end: bool) -> Option<ann::Point> {
        let r = self
            .runs
            .iter()
            .find(|r| r.para == para && within(off, r.off, r.len, end))?;
        Some(ann::Point {
            steps: r
                .path
                .iter()
                .map(|n| ann::Step {
                    n: *n,
                    id: String::new(),
                })
                .collect(),
            offset: r.chunk + off as usize - r.off,
        })
    }

    fn position_of(&self, point: &ann::Point, end: bool) -> Option<(i64, i64)> {
        let offset = point.offset as i64;
        let r = self.runs.iter().find(|r| {
            r.path.iter().eq(point.steps.iter().map(|s| &s.n))
                && within(offset, r.chunk, r.len, end)
        })?;
        Some((r.para, r.off as i64 + offset - r.chunk as i64))
    }

    fn raw_at(&self, para: i64, off: i64, end: bool) -> Option<i64> {
        let r = self
            .runs
            .iter()
            .find(|r| r.para == para && r.raw >= 0 && within(off, r.off, r.len, end))?;
        Some(r.raw + off - r.off as i64)
    }

    fn para_of_raw(&self, raw: i64, end: bool) -> Option<(i64, i64)> {
        let r = self
            .runs
            .iter()
            .find(|r| r.raw >= 0 && within(raw, r.raw as usize, r.len, end))?;
        Some((r.para, r.off as i64 + raw - r.raw))
    }
}

/// The words a book anchor covers, as (paragraph, offset) pairs. None for PDF boxes and for an
/// anchor without an end.
fn span(a: &Anchor) -> Option<((i64, i64), (i64, i64))> {
    if a.page > 0 || a.para < 1 {
        return None;
    }
    let end_para = if a.end_para == 0 { a.para } else { a.end_para };
    let (start, end) = ((a.para, a.offset), (end_para, a.end_offset));
    (start < end).then_some((start, end))
}

fn range_of(doc: &Doc, from: (i64, i64), to: (i64, i64)) -> Option<(usize, usize)> {
    let a = doc.index(from.0 - 1, from.1)?;
    let b = doc.index(to.0 - 1, to.1)?;
    (a < b).then_some((a, b))
}

// Export -----------------------------------------------------------------------------------------

/// What a highlight has in common, whatever it is on.
fn mark_base(r: &Row, x: Option<&Extra>, note: Option<&PlaceNote>) -> Mark {
    let (colour, look) = ann::split_style(&r.style);
    let x = x.cloned().unwrap_or_default();
    let mut m = Mark {
        id: r.id.clone(),
        annotation_id: x.annotation_id,
        created: r.created,
        colour,
        look,
        note: x.note,
        tags: x.tags,
        original: x.original,
        ..Mark::default()
    };
    if let Some(n) = note {
        if m.note.is_empty() {
            m.note = n.text.join("\n\n");
        }
        let mut seen = HashSet::new();
        m.tags = m
            .tags
            .iter()
            .chain(&n.tags)
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty() && seen.insert(t.clone()))
            .collect();
    }
    m
}

fn mark_pdf(book: &Book, a: &Anchor, m: &mut Mark) {
    m.page = a.page.to_string();
    if a.page >= 1 {
        m.page_index = Some(a.page - 1);
    }
    m.source = format!("{}#page={}", file_name(&book.file.rel_path), m.page);
    m.quote.exact = a.text.trim().to_string();
    m.boxes = a
        .rects
        .iter()
        .map(|r| ann::PageBox::fractions(*r))
        .collect();
    if let Some(doc) = book.pages.get(&a.page) {
        let hits = doc.find_all(&Quote {
            exact: m.quote.exact.clone(),
            ..Quote::default()
        });
        if let [hit] = &hits[..] {
            m.quote = doc.quote_at(hit.a, hit.b);
        }
    }
}

/// Fills what a book highlight says about its place and words.
fn mark_passage(book: &mut Book, a: &Anchor, m: &mut Mark) {
    if book.is_pdf() {
        return mark_pdf(book, a, m);
    }
    m.source = file_name(&book.file.rel_path).to_string();
    m.quote.exact = a.text.clone();
    let epub = book.is_epub();
    let Some(ch) = book.chapter(a.section) else {
        return;
    };
    if !ch.s.href.is_empty() {
        m.source = ch.s.href.clone();
    }
    m.heading = ch.s.heading.trim().to_string();
    let Some((start, end)) = span(a) else { return };
    let Some((i1, i2)) = range_of(&ch.doc, start, end) else {
        return;
    };
    m.quote = ch.doc.quote_at(i1, i2);
    m.progression = Some(i1 as f64 / ch.doc.len().max(1) as f64);
    if !epub {
        return;
    }
    let raw = (
        ch.s.raw_at(start.0, start.1, false),
        ch.s.raw_at(end.0, end.1, true),
    );
    if let (Some(r1), Some(r2)) = raw {
        if r2 > r1 {
            m.chapter = Some(ann::ChapterRef {
                spine: a.section - 1,
                start: r1,
                end: r2,
            });
        }
    }
    let cfi = (
        ch.s.cfi_at(start.0, start.1, false),
        ch.s.cfi_at(end.0, end.1, true),
    );
    if let (Some(start), Some(end)) = cfi {
        m.cfi = Some(ann::CfiRange {
            spine: 0,
            start,
            end,
        });
    }
}

fn pages(chars: i64) -> i64 {
    (chars + CHARS_PER_PAGE - 1) / CHARS_PER_PAGE
}

/// A safe file name for a set: its title, then ".annotation".
fn set_file_name(title: &str) -> String {
    let safe: String = title
        .chars()
        .map(|c| {
            if c < ' ' || "<>:\"/\\|?*".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let mut name = safe.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut cut = name.len().min(80);
    while !name.is_char_boundary(cut) {
        cut -= 1;
    }
    name.truncate(cut);
    let name = name.trim();
    let name = if name.is_empty() { "highlights" } else { name };
    format!("{name}{}", ann::EXTENSION)
}

/// The file for a set of marks. When the licence does not let this much text into it, only the
/// places go out.
fn write_set(
    tx: &Tx,
    about: ann::About,
    mut marks: Vec<Mark>,
    licence: &Licence,
    total_pages: i64,
    version: &str,
) -> Res {
    let chars: usize = marks
        .iter()
        .map(|m| {
            let q = &m.quote;
            q.exact.chars().count() + q.prefix.chars().count() + q.suffix.chars().count()
        })
        .sum();
    let left_out = chars > 0 && !licence.may_export(pages(chars as i64), total_pages).allowed;
    if left_out {
        for m in &mut marks {
            m.quote = Quote::default();
        }
    }
    let items: Vec<_> = marks.iter().map(ann::to_annotation).collect();
    let (count, title) = (items.len(), about.title.clone());
    let set = ann::new_set(about, items, version, tx.ctx.now);
    let mut out = json!({"count": count, "title": title, "file_name": set_file_name(&title),
        "data": serde_json::to_string_pretty(&set)?});
    if left_out {
        out["quotes_left_out"] = json!(true);
    }
    Ok(out)
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Person {
    name: String,
    role: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Item {
    id: String,
    title: String,
    subtitle: String,
    publisher: String,
    isbn: String,
    year: i64,
    people: Vec<Person>,
}

/// The digits (and a final X) of an ISBN-10 or ISBN-13; empty when it is neither.
fn clean_isbn(s: &str) -> String {
    let s = s.trim().to_lowercase();
    let s = s.strip_prefix("urn:").unwrap_or(&s);
    let s = s.strip_prefix("isbn:").unwrap_or(s);
    let out: String = s
        .chars()
        .map(|c| c.to_ascii_uppercase())
        .filter(|c| c.is_ascii_digit() || *c == 'X')
        .collect();
    if matches!(out.len(), 10 | 13) {
        out
    } else {
        String::new()
    }
}

/// An ISBN as ISBN-13 digits, so that the two forms of one book agree.
fn isbn13(s: &str) -> String {
    let c = clean_isbn(s);
    if c.len() != 10 {
        return c;
    }
    let core = format!("978{}", &c[..9]);
    let sum: u32 = core
        .bytes()
        .enumerate()
        .map(|(i, d)| u32::from(d - b'0') * if i % 2 == 1 { 3 } else { 1 })
        .sum();
    format!("{core}{}", (10 - sum % 10) % 10)
}

fn about_book(item: &Item, format: &str) -> ann::About {
    let media = match format {
        "epub" => "application/epub+zip",
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "html" => "text/html",
        "md" => "text/markdown",
        "txt" => "text/plain",
        _ => "",
    };
    let mut title = item.title.clone();
    if !item.subtitle.is_empty() {
        title = format!("{title}: {}", item.subtitle);
    }
    let isbn = clean_isbn(&item.isbn);
    ann::About {
        identifier: Some(isbn)
            .filter(|i| !i.is_empty())
            .map(|i| format!("urn:isbn:{i}"))
            .into_iter()
            .collect(),
        title,
        format: media.into(),
        publisher: item.publisher.clone(),
        creator: item
            .people
            .iter()
            .filter(|p| p.role == "author")
            .map(|p| p.name.clone())
            .collect(),
        date: if item.year > 0 {
            item.year.to_string()
        } else {
            String::new()
        },
        ..ann::About::default()
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ExportBook {
    item: Item,
    file: BookFile,
    licence: Licence,
    /// The book's length, for a licence that limits by percentage.
    total_pages: i64,
    pdf_pages: BTreeMap<String, Vec<String>>,
    version: String,
}

fn export_book(tx: &Tx, p: ExportBook) -> Res {
    let id = p.item.id.clone();
    let rows = highlight_rows(tx, &id)?;
    let extra = extras(tx, &id)?;
    let notes = place_notes(tx, &id)?;
    let about = about_book(&p.item, &p.file.format);
    let mut book = Book::open(p.file, p.pdf_pages)?;
    let mut marks = Vec::new();
    for r in &rows {
        let Some(a) = &r.anchor else { continue };
        let note = (a.para > 0)
            .then(|| notes.get(&(a.section, a.para, a.offset)))
            .flatten();
        let mut m = mark_base(r, extra.get(&r.id), note);
        mark_passage(&mut book, a, &mut m);
        marks.push(m);
    }
    write_set(tx, about, marks, &p.licence, p.total_pages, &p.version)
}

// Bibles -----------------------------------------------------------------------------------------

#[derive(Default, Deserialize)]
#[serde(default)]
struct Module {
    id: String,
    abbreviation: String,
    name: String,
    licence: Licence,
    verse_count: i64,
}

/// Verse texts by verse ID, as the app read them from the Bible.
type Texts = BTreeMap<String, String>;

fn by_verse(texts: Texts) -> BTreeMap<i64, String> {
    texts
        .into_iter()
        .filter_map(|(id, t)| Some((id.parse().ok()?, t)))
        .collect()
}

/// The verses to read for a highlight: its own, and one either side for the words around it.
fn around((start, end): (i64, i64)) -> (i64, i64) {
    let from = if start % 1000 > 1 { start - 1 } else { start };
    let to = if end % 1000 != END { end + 1 } else { end };
    (from, to)
}

fn bible_needs(tx: &Tx) -> Res {
    let rows = highlight_rows(tx, "")?;
    let ranges: Vec<(i64, i64)> = rows.iter().filter_map(|r| r.verses.map(around)).collect();
    Ok(json!({"ranges": ranges}))
}

/// Some verses joined, with where each starts and ends.
struct Span {
    text: Vec<char>,
    starts: BTreeMap<i64, i64>,
    ends: BTreeMap<i64, i64>,
}

impl Span {
    fn new(texts: &BTreeMap<i64, String>, (from, to): (i64, i64)) -> Span {
        let mut s = Span {
            text: Vec::new(),
            starts: BTreeMap::new(),
            ends: BTreeMap::new(),
        };
        if from > to {
            return s;
        }
        for (i, (id, t)) in texts.range(from..=to).enumerate() {
            if i > 0 {
                s.text.push(' ');
            }
            s.starts.insert(*id, s.text.len() as i64);
            s.text.extend(t.chars());
            s.ends.insert(*id, s.text.len() as i64);
        }
        s
    }

    fn cut(&self, a: i64, b: i64) -> String {
        let (a, b) = (a.max(0), b.min(self.text.len() as i64));
        if a >= b {
            return String::new();
        }
        self.text[a as usize..b as usize].iter().collect()
    }

    fn quote(&self, a: i64, b: i64) -> Quote {
        let around = ann::CONTEXT_CHARS as i64;
        Quote {
            prefix: self.cut(a - around, a),
            exact: self.cut(a, b),
            suffix: self.cut(b, b + around),
        }
    }
}

/// A verse as highlight.list reads it, a chapter's end as verse 999.
fn osis_verse(id: i64) -> String {
    let (book, chapter, v) = (id / 1_000_000, id / 1000 % 1000, id % 1000);
    let code = crate::books::BOOKS.iter().find(|b| b.number == book);
    format!("{}.{chapter}.{v}", code.map_or("", |b| b.osis))
}

/// A verse for a VerseSelector. The end of a chapter is the chapter ("Isa.64").
fn osis(id: i64) -> String {
    let full = osis_verse(id);
    match full.strip_suffix(".999") {
        Some(chapter) => chapter.into(),
        None => full,
    }
}

/// Reads what osis writes: Isa.64.3, or Isa.64 for a whole chapter.
fn parse_osis(s: &str, end: bool) -> Option<i64> {
    let parts: Vec<&str> = s.trim().split('.').collect();
    let (book, chapter, v) = match parts[..] {
        [b, c] => (b, c, if end { END } else { 1 }),
        [b, c, v] => (b, c, v.parse().ok()?),
        _ => return None,
    };
    verse::make(verse::lookup(book)?, chapter.parse().ok()?, v)
}

fn mark_bible(r: &Row, module: &Module, texts: &BTreeMap<i64, String>, m: &mut Mark) {
    let Some((start, end)) = r.verses else { return };
    let (book, chapter) = (start / 1_000_000, start / 1000 % 1000);
    let code = crate::books::BOOKS
        .iter()
        .find(|b| b.number == book)
        .map_or("", |b| b.osis);
    m.source = format!("{code}.{chapter}");
    let mut vr = ann::VerseRef {
        start: osis(start),
        end: osis(end),
        versification: "KJV".into(),
        offsets: None,
    };
    let span = Span::new(texts, around((start, end)));
    let mut last = end;
    if end % 1000 == END {
        last = span
            .ends
            .keys()
            .copied()
            .filter(|id| id / 1000 == start / 1000 && *id > start)
            .max()
            .unwrap_or(start);
    }
    match &r.words {
        Some(v) if v.module.to_lowercase() == module.id.to_lowercase() => {
            // Exact words: the offsets count in this Bible's text, so they go in the file.
            let (a, b) = (v.range.start.offset, v.range.end.offset);
            vr.offsets = Some((a, b));
            m.quote = Quote {
                exact: v.quote.trim().to_string(),
                ..Quote::default()
            };
            let from = span.starts.get(&v.range.start.verse);
            let to = span.starts.get(&v.range.end.verse);
            if let (Some(sa), Some(sb)) = (from, to) {
                let q = span.quote(sa + a, sb + b);
                if m.quote.exact.is_empty() {
                    m.quote.exact = q.exact;
                }
                (m.quote.prefix, m.quote.suffix) = (q.prefix, q.suffix);
            }
        }
        // Words made in another Bible: the verses are the place.
        Some(v) => m.quote.exact = v.quote.trim().to_string(),
        None => {
            if let (Some(a), Some(b)) = (span.starts.get(&start), span.ends.get(&last)) {
                m.quote = span.quote(*a, *b);
            }
        }
    }
    m.verse = Some(vr);
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ExportBible {
    module: Module,
    texts: Texts,
    version: String,
}

fn export_bible(tx: &Tx, p: ExportBible) -> Res {
    let rows = highlight_rows(tx, "")?;
    let extra = extras(tx, "")?;
    let texts = by_verse(p.texts);
    let mut marks = Vec::new();
    for r in rows.iter().filter(|r| r.verses.is_some()) {
        let mut m = mark_base(r, extra.get(&r.id), None);
        mark_bible(r, &p.module, &texts, &mut m);
        marks.push(m);
    }
    let id = if p.module.abbreviation.is_empty() {
        &p.module.id
    } else {
        &p.module.abbreviation
    };
    let about = ann::About {
        identifier: vec![id.clone()],
        title: p.module.name.clone(),
        ..ann::About::default()
    };
    let total = p.module.verse_count * 100 / CHARS_PER_PAGE;
    write_set(tx, about, marks, &p.module.licence, total, &p.version)
}

// Import: what a file holds ----------------------------------------------------------------------

#[derive(Default, Deserialize)]
#[serde(default)]
struct Data {
    data: String,
}

fn parse_file(data: &str) -> Res<ann::Set> {
    ann::parse_any(data).map_err(bad_params)
}

/// The page a PDF annotation is on: from a glossa:PageSelector, "#page=N" in the source, the
/// page in meta, or a number at the end of the source.
fn page_of(p: &Place) -> i64 {
    if let Some(i) = p.page_index {
        return i + 1;
    }
    let digits = |s: &str| -> Option<i64> {
        let n = s.bytes().take_while(u8::is_ascii_digit).count();
        s[..n].parse().ok()
    };
    let lower = p.source.to_ascii_lowercase();
    if let Some(n) = lower
        .match_indices("page=")
        .find_map(|(i, _)| digits(&lower[i + 5..]))
    {
        return n;
    }
    if let Some(n) = p.page.trim().parse().ok().filter(|n| *n > 0) {
        return n;
    }
    let s = p.source.strip_suffix('/').unwrap_or(&p.source);
    let from = s.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    s[from..].parse().unwrap_or(0)
}

/// The verses of a selector in a numbering other than English, which the app converts.
fn hebrew(v: &ann::VerseRef) -> Option<bool> {
    match v.versification.trim().to_lowercase().as_str() {
        "" | "kjv" | "english" | "eng" | "nrsv" | "nrsvue" | "web" | "esv" | "niv" => Some(false),
        "hebrew" | "mt" | "leningrad" | "heb" => Some(true),
        _ => None,
    }
}

fn selector_range(v: &ann::VerseRef) -> Option<(i64, i64, bool)> {
    let heb = hebrew(v)?;
    let (start, end) = (parse_osis(&v.start, false)?, parse_osis(&v.end, true)?);
    (end >= start).then_some((start, end, heb))
}

/// The chapter a source names, for a file without verse selectors.
fn chapter_of(source: &str) -> Option<(i64, i64)> {
    let first = parse_osis(source, false).or_else(|| Some(verse::parse(source)?.start))?;
    let chapter = first / 1000 * 1000;
    Some((chapter + 1, chapter + END))
}

/// What a file is about and holds, and what the app has to read before it can be planned.
fn read_file(p: Data) -> Res {
    let set = parse_file(&p.data)?;
    let places: Vec<Place> = set.items.iter().map(ann::read).collect();
    let bible = set
        .items
        .iter()
        .flat_map(|a| &a.target.selector)
        .any(|s| s.get("type").and_then(Json::as_str) == Some(ann::VERSE));
    let mut chapters = Vec::new();
    let mut conversions = Vec::new();
    let mut point_pages = Vec::new();
    for pl in &places {
        if bible {
            match &pl.verse {
                Some(v) => {
                    if let Some((a, b, true)) = selector_range(v) {
                        conversions.push((a, b));
                    }
                }
                None if pl.has_quote => chapters.extend(chapter_of(&pl.source)),
                None => {}
            }
        } else if pl.boxes.iter().chain(&pl.page_boxes).any(|b| !b.percent) {
            point_pages.push(page_of(pl));
        }
    }
    chapters.sort_unstable();
    chapters.dedup();
    point_pages.sort_unstable();
    point_pages.dedup();
    Ok(json!({
        "title": set.title,
        "count": set.items.len(),
        "kind": if bible { "bible" } else { "book" },
        "about": {"title": set.about.title, "authors": set.about.creator,
            "identifier": set.about.identifier},
        "chapters": chapters,
        "conversions": conversions,
        "point_pages": point_pages,
    }))
}

// Import: planning -------------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
struct New {
    item_id: String,
    style: String,
    created: i64,
    extra: Option<Extra>,
    /// A book highlight's place.
    anchor: Option<Anchor>,
    /// A Bible highlight's verses, and its exact words.
    verses: Option<(i64, i64)>,
    words: Option<VerseLocator>,
    /// The verses a Bible-type book's highlight falls in, which the app fills in.
    linked: Option<(i64, i64)>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Unplaced {
    item_id: String,
    source: String,
    text: String,
    reason: String,
    raw: String,
}

#[derive(Serialize, Default)]
struct Plan {
    added: i64,
    already_there: i64,
    not_highlights: i64,
    unplaced: i64,
    examples: Vec<Json>,
    news: Vec<New>,
    rows: Vec<Unplaced>,
    /// Annotation ids already there, placed or not.
    #[serde(skip)]
    have: HashSet<String>,
}

impl Plan {
    fn new(tx: &Tx, item_id: &str) -> Res<Plan> {
        let mut have: HashSet<String> = extras(tx, item_id)?
            .into_values()
            .map(|x| x.annotation_id)
            .collect();
        let mut q = "SELECT COALESCE(json_extract(annotation_json, '$.id'), '') AS id
            FROM unplaced_highlights WHERE item_id "
            .to_string();
        let mut args = Vec::new();
        if item_id.is_empty() {
            q += "IS NULL";
        } else {
            q += "= ?";
            args.push(text(item_id));
        }
        have.extend(tx.query(&q, &args)?.iter().map(|r| string(r, "id")));
        Ok(Plan {
            have,
            ..Plan::default()
        })
    }

    /// Counts the annotations that need no placing.
    fn skip(&mut self, pl: &Place) -> bool {
        if pl.bookmark {
            self.not_highlights += 1;
            return true;
        }
        if !pl.id.is_empty() && !self.have.insert(pl.id.clone()) {
            self.already_there += 1;
            return true;
        }
        false
    }

    fn not_placed(&mut self, item_id: &str, pl: Place, reason: &str) {
        self.unplaced += 1;
        if self.examples.len() < 5 {
            let words = pl
                .quote
                .exact
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let mut short: String = words.chars().take(160).collect();
            if short.len() < words.len() {
                short.push('…');
            }
            self.examples.push(json!({"text": short, "reason": reason}));
        }
        self.rows.push(Unplaced {
            item_id: item_id.into(),
            source: pl.source,
            text: pl.quote.exact.trim().into(),
            reason: reason.into(),
            raw: pl.original,
        });
    }
}

fn new_of(tx: &Tx, item_id: &str, pl: &Place) -> New {
    New {
        item_id: item_id.into(),
        style: ann::style_name(pl.colour, pl.look),
        created: pl.created.unwrap_or(tx.ctx.now),
        extra: Some(Extra {
            annotation_id: pl.id.clone(),
            note: pl.note.clone(),
            tags: pl.tags.clone(),
            original: pl.original.clone(),
        }),
        ..New::default()
    }
}

/// Where an annotation lands in a book.
enum Landed {
    /// Characters a..b of a section.
    Text { section: i64, a: usize, b: usize },
    Page {
        page: i64,
        rects: Vec<[f64; 4]>,
        text: String,
    },
}

fn cfi_place(ch: &Chapter, r: &ann::CfiRange) -> Option<(usize, usize)> {
    let from = ch.s.position_of(&r.start, false)?;
    let to = ch.s.position_of(&r.end, true)?;
    range_of(&ch.doc, from, to)
}

fn raw_place(ch: &Chapter, c: ann::ChapterRef) -> Option<(usize, usize)> {
    let from = ch.s.para_of_raw(c.start, false)?;
    let to = ch.s.para_of_raw(c.end, true)?;
    range_of(&ch.doc, from, to)
}

/// A page's size in points, for boxes that are not percentages.
type Sizes = BTreeMap<String, (f64, f64)>;

fn place_pdf(book: &Book, pl: &Place, sizes: &Sizes) -> Result<Landed, &'static str> {
    let page = page_of(pl);
    if page < 1 || page > book.sections() {
        return Err("The page it is on is not in this book.");
    }
    let boxes = if pl.boxes.is_empty() {
        &pl.page_boxes
    } else {
        &pl.boxes
    };
    if boxes.is_empty() {
        return Err("It has no place on the page, and a PDF cannot be searched for words to mark.");
    }
    let (w, h) = sizes.get(&page.to_string()).copied().unwrap_or_default();
    let mut rects = Vec::new();
    for b in boxes {
        let f = b
            .fractions_of(w, h)
            .ok_or("Its place on the page is in units OpenGlossa cannot read.")?;
        if f.iter().any(|v| !(0.0..=1.01).contains(v)) {
            return Err("Its place on the page is outside the page.");
        }
        rects.push(f);
    }
    Ok(Landed::Page {
        page,
        rects,
        text: pl.quote.exact.trim().into(),
    })
}

/// The place of an annotation in a book: the most exact selector first (the CFI, the boxes on
/// the page), then the quote with the words around it. An error says in plain words why not.
fn place(book: &mut Book, pl: &Place, sizes: &Sizes) -> Result<Landed, &'static str> {
    if book.is_pdf() {
        return place_pdf(book, pl, sizes);
    }
    let (epub, count) = (book.is_epub(), book.sections());
    let chapter = pl.chapter.filter(|c| epub && c.spine < count);
    let mut sec = match &pl.cfi {
        Some(c) if c.spine > 0 && c.spine as i64 <= count => c.spine as i64,
        _ => 0,
    };
    if sec == 0 {
        sec = match chapter {
            Some(c) => c.spine + 1,
            None => book.section_of_source(&pl.source),
        };
    }
    if !epub && count == 1 {
        sec = 1;
    }
    let agrees = |ch: &Chapter, (a, b): (usize, usize)| {
        !pl.has_quote || ann::squash(&ch.doc.slice(a, b)) == ann::squash(&pl.quote.exact)
    };
    // 1. The CFI, when the words it points at are the words the file quotes.
    if let Some(cfi) = pl.cfi.as_ref().filter(|_| epub && sec > 0) {
        if let Some(ch) = book.chapter(sec) {
            if let Some((a, b)) = cfi_place(ch, cfi).filter(|at| agrees(ch, *at)) {
                return Ok(Landed::Text { section: sec, a, b });
            }
        }
    }
    // 1b. The chapter and the offsets in its text, on the same condition.
    if let Some(c) = chapter {
        let section = c.spine + 1;
        if let Some(ch) = book.chapter(section) {
            if let Some((a, b)) = raw_place(ch, c).filter(|at| agrees(ch, *at)) {
                return Ok(Landed::Text { section, a, b });
            }
        }
    }
    if !pl.has_quote {
        return Err("Its place in the book could not be read, and it has no words to look for.");
    }
    // 2. The quote: in the chapter the file names, else anywhere in the book.
    let mut found: Vec<(i64, ann::Hit)> = Vec::new();
    let mut gather = |book: &mut Book, n: i64| {
        if let Some(ch) = book.chapter(n) {
            found.extend(ch.doc.find_all(&pl.quote).into_iter().map(|h| (n, h)));
        }
        !found.is_empty()
    };
    if !(sec > 0 && gather(book, sec)) {
        for n in (1..=count).filter(|n| *n != sec) {
            gather(book, n);
        }
    }
    let scores: Vec<usize> = found.iter().map(|(_, h)| h.score).collect();
    match ann::choose(&scores) {
        Found::At(i) => {
            let (section, hit) = &found[i];
            Ok(Landed::Text {
                section: *section,
                a: hit.a,
                b: hit.b,
            })
        }
        Found::Ambiguous => Err(
            "The words appear more than once in this book, and the words around them do not say which.",
        ),
        Found::No => Err("These words are not in this book."),
    }
}

/// Whether a box on a page is mostly inside the boxes already there.
fn covered_box(r: &[f64; 4], others: &[[f64; 4]]) -> bool {
    let area = r[2] * r[3];
    area <= 0.0
        || others.iter().any(|o| {
            let w = (r[0] + r[2]).min(o[0] + o[2]) - r[0].max(o[0]);
            let h = (r[1] + r[3]).min(o[1] + o[3]) - r[1].max(o[1]);
            w > 0.0 && h > 0.0 && w * h >= 0.6 * area
        })
}

#[derive(Default)]
struct Covered {
    /// Character ranges already highlighted, by section, and boxes by page.
    text: HashMap<i64, Vec<(usize, usize)>>,
    boxes: HashMap<i64, Vec<[f64; 4]>>,
}

/// The highlights one placed annotation adds: the parts of its words that no highlight there
/// already marks. Nothing already in the book is changed or taken away.
fn new_passages(book: &mut Book, base: New, at: Landed, covered: &mut Covered) -> Vec<New> {
    let (section, a, b) = match at {
        Landed::Page { page, rects, text } => {
            let there = covered.boxes.entry(page).or_default();
            if rects.iter().all(|r| covered_box(r, there)) {
                return Vec::new();
            }
            there.extend(&rects);
            let anchor = Anchor {
                section: page,
                page,
                rects,
                text,
                ..Anchor::default()
            };
            return vec![New {
                anchor: Some(anchor),
                ..base
            }];
        }
        Landed::Text { section, a, b } => (section, a, b),
    };
    let there = covered.text.entry(section).or_default();
    let mut pieces = vec![(a, b)];
    for &(from, to) in there.iter() {
        let mut next = Vec::new();
        for (a, b) in pieces {
            if to <= a || b <= from {
                next.push((a, b));
                continue;
            }
            if a < from {
                next.push((a, from));
            }
            if to < b {
                next.push((to, b));
            }
        }
        pieces = next;
    }
    let Some(ch) = book.chapter(section) else {
        return Vec::new();
    };
    let space = |i: usize| ch.doc.at(i).is_some_and(char::is_whitespace);
    let mut out: Vec<New> = Vec::new();
    for (mut a, mut b) in pieces {
        while a < b && space(a) {
            a += 1;
        }
        while b > a && space(b - 1) {
            b -= 1;
        }
        if a >= b {
            continue;
        }
        let ((p1, o1), (p2, o2)) = (ch.doc.pos(a), ch.doc.pos(b));
        let mut n = base.clone();
        if !out.is_empty() {
            n.extra = None; // the first piece carries the note, the tags and the file's id
        }
        n.anchor = Some(Anchor {
            section,
            cfi: ch.s.cfi.clone(),
            para: p1 as i64 + 1,
            offset: o1 as i64,
            end_para: p2 as i64 + 1,
            end_offset: o2 as i64,
            text: ch
                .doc
                .slice(a, b)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
            ..Anchor::default()
        });
        out.push(n);
        there.push((a, b));
    }
    out
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PlanBook {
    data: String,
    item_id: String,
    file: BookFile,
    pdf_pages: BTreeMap<String, Vec<String>>,
    page_sizes: Sizes,
}

fn plan_book(tx: &Tx, p: PlanBook) -> Res {
    let set = parse_file(&p.data)?;
    let mut plan = Plan::new(tx, &p.item_id)?;
    let mut book = Book::open(p.file, p.pdf_pages)?;
    // What the book already marks, so that a new highlight never takes words from one.
    let mut covered = Covered::default();
    for r in highlight_rows(tx, &p.item_id)? {
        let Some(a) = r.anchor else { continue };
        if book.is_pdf() {
            covered.boxes.entry(a.page).or_default().extend(&a.rects);
        } else if let Some((start, end)) = span(&a) {
            if let Some(at) = book
                .chapter(a.section)
                .and_then(|ch| range_of(&ch.doc, start, end))
            {
                covered.text.entry(a.section).or_default().push(at);
            }
        }
    }
    for item in &set.items {
        let pl = ann::read(item);
        if plan.skip(&pl) {
            continue;
        }
        match place(&mut book, &pl, &p.page_sizes) {
            Err(reason) => plan.not_placed(&p.item_id, pl, reason),
            Ok(at) => {
                let made = new_passages(&mut book, new_of(tx, &p.item_id, &pl), at, &mut covered);
                if made.is_empty() {
                    plan.already_there += 1;
                } else {
                    plan.added += 1;
                    plan.news.extend(made);
                }
            }
        }
    }
    Ok(serde_json::to_value(plan)?)
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PlanBible {
    data: String,
    /// The Bible whose words exact highlights are read in, when one is chosen.
    module: Option<Module>,
    texts: Texts,
    /// Hebrew ranges as "start-end", in English numbering; one that cannot be converted is
    /// left out.
    converted: HashMap<String, (i64, i64)>,
}

/// The verses of an annotation: its glossa:VerseSelector first; without one (a file from another
/// app), the quote is looked for in the chapter the source names, in the Bible given.
fn bible_range(
    pl: &Place,
    p: &PlanBible,
    texts: &BTreeMap<i64, String>,
) -> Result<(i64, i64), &'static str> {
    if let Some(v) = &pl.verse {
        let (start, end, heb) =
            selector_range(v).ok_or("Its verses are written in a way OpenGlossa cannot read.")?;
        if !heb {
            return Ok((start, end));
        }
        return p
            .converted
            .get(&format!("{start}-{end}"))
            .copied()
            .ok_or("Its verses use a numbering OpenGlossa cannot change to its own.");
    }
    if !pl.has_quote || p.module.is_none() {
        return Err("It has no verses, and there is no Bible chosen to look for its words in.");
    }
    let (first, last) = chapter_of(&pl.source).ok_or("It does not say which chapter it is in.")?;
    let (ids, paras): (Vec<i64>, Vec<&String>) =
        texts.range(first..=last).map(|(i, t)| (*i, t)).unzip();
    if ids.is_empty() {
        return Err("The chapter it is in is not in the Bible chosen.");
    }
    let doc = Doc::new(&paras);
    let hits = doc.find_all(&pl.quote);
    let scores: Vec<usize> = hits.iter().map(|h| h.score).collect();
    match ann::choose(&scores) {
        Found::At(i) => {
            let (a, b) = (hits[i].a, hits[i].b);
            let (first, _) = doc.pos(a);
            let (last, _) = doc.pos(b.saturating_sub(1).max(a));
            Ok((ids[first], ids[last]))
        }
        Found::Ambiguous => Err(
            "The words appear more than once in the chapter, and the words around them do not say which.",
        ),
        Found::No => Err("These words are not in that chapter of the Bible chosen."),
    }
}

/// The Bible highlights that share a verse with these.
fn there(tx: &mut Tx, (start, end): (i64, i64)) -> Res<Vec<Json>> {
    let q = json!({"on": "verses", "ref": format!("{}-{}", osis_verse(start), osis_verse(end)),
        "limit": 1 << 30});
    match super::highlights::run(tx, "highlight.list", q)? {
        Json::Array(list) => Ok(list),
        _ => Ok(Vec::new()),
    }
}

fn plan_bible(tx: &mut Tx, p: PlanBible) -> Res {
    let set = parse_file(&p.data)?;
    let mut plan = Plan::new(tx, "")?;
    let texts = by_verse(p.texts.clone());
    let about = set.about.identifier.first().map_or("", String::as_str);
    let module = p.module.as_ref().map_or("", |m| m.id.as_str());
    // Exact words go in only when the file's Bible is the one chosen: the offsets count in it.
    let exact = p.module.as_ref().is_some_and(|m| {
        let about = about.to_lowercase();
        !about.is_empty()
            && (about == m.id.to_lowercase() || about == m.abbreviation.to_lowercase())
    });
    let mut whole: HashSet<(i64, i64)> = HashSet::new();
    let mut ranged: Vec<Words> = Vec::new();
    for item in &set.items {
        let pl = ann::read(item);
        if plan.skip(&pl) {
            continue;
        }
        let r = match bible_range(&pl, &p, &texts) {
            Ok(r) => r,
            Err(why) => {
                plan.not_placed("", pl, why);
                continue;
            }
        };
        let words = pl
            .verse
            .as_ref()
            .and_then(|v| v.offsets)
            .filter(|_| exact && r.1 % 1000 != END)
            .map(|(a, b)| Words {
                start: Point {
                    verse: r.0,
                    offset: a,
                },
                end: Point {
                    verse: r.1,
                    offset: b,
                },
            })
            .filter(|w| {
                !w.is_empty() && r.0 / 1_000_000 == r.1 / 1_000_000 && pl.quote.exact.len() <= 20000
            });
        let existing = there(tx, r)?;
        let dup = match words {
            Some(w) => {
                existing.iter().any(|h| {
                    h["module"] == module
                        && serde_json::from_value::<Words>(h["range"].clone())
                            .is_ok_and(|o| !o.is_empty() && o.overlaps(&w))
                }) || ranged.iter().any(|o| o.overlaps(&w))
            }
            None => {
                whole.contains(&r)
                    || existing.iter().any(|h| {
                        h["range"].is_null() && h["verse_start"] == r.0 && h["verse_end"] == r.1
                    })
            }
        };
        if dup {
            plan.already_there += 1;
            continue;
        }
        let mut n = new_of(tx, "", &pl);
        n.verses = Some(r);
        match words {
            Some(w) => {
                ranged.push(w);
                n.words = Some(VerseLocator {
                    range: w,
                    module: module.into(),
                    quote: pl.quote.exact.trim().into(),
                    ..VerseLocator::default()
                });
            }
            None => {
                whole.insert(r);
            }
        }
        plan.added += 1;
        plan.news.push(n);
    }
    Ok(serde_json::to_value(plan)?)
}

// Import: writing, and the books remembered ------------------------------------------------------

#[derive(Default, Deserialize)]
#[serde(default)]
struct About {
    title: String,
    authors: Vec<String>,
    identifier: Vec<String>,
}

/// The ways a file's book is remembered: each ISBN, and the title with the authors.
fn match_keys(a: &About) -> Vec<String> {
    let mut keys: Vec<String> = a
        .identifier
        .iter()
        .map(|id| isbn13(id))
        .filter(|n| !n.is_empty())
        .map(|n| format!("isbn:{n}"))
        .collect();
    let title = a.title.to_lowercase();
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if !title.is_empty() {
        keys.push(format!(
            "title:{title}|{}",
            a.authors.join(";").to_lowercase()
        ));
    }
    keys
}

/// The library books a file may be about, best first: ones confirmed before, then one with the
/// same ISBN.
fn remembered(tx: &Tx, about: About) -> Res {
    let keys = match_keys(&about);
    let mut out = Vec::new();
    for k in &keys {
        let found = tx.first(
            "SELECT m.item_id FROM annotation_matches m JOIN items i ON i.id = m.item_id
            WHERE m.match_key = ? AND i.deleted_at IS NULL",
            &[text(k)],
        )?;
        if let Some(r) = found {
            out.push(json!({"item_id": string(&r, "item_id"), "how": "remembered"}));
        }
    }
    let want: HashSet<&str> = keys
        .iter()
        .filter_map(|k| k.strip_prefix("isbn:"))
        .collect();
    if !want.is_empty() {
        let rows = tx.query(
            "SELECT id, isbn FROM items
            WHERE deleted_at IS NULL AND isbn IS NOT NULL AND isbn <> ''",
            &[],
        )?;
        if let Some(r) = rows
            .iter()
            .find(|r| want.contains(isbn13(&string(r, "isbn")).as_str()))
        {
            out.push(json!({"item_id": string(r, "id"), "how": "isbn"}));
        }
    }
    Ok(json!(out))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Write {
    news: Vec<New>,
    rows: Vec<Unplaced>,
    /// Remember that a file about this is the book item_id.
    about: Option<About>,
    item_id: String,
}

fn add(tx: &mut Tx, n: New) -> Res<()> {
    let anchor = tx.new_id()?;
    let mut a = row([("id", text(&anchor))]);
    let verses = |a: &mut crate::store::Row, (start, end): (i64, i64)| {
        a.set("verse_start", Val::Int(start));
        a.set("verse_end", Val::Int(end));
        a.set("versification", text("english"));
    };
    match (n.verses, &n.anchor) {
        (Some(v), _) => {
            verses(&mut a, v);
            if let Some(w) = &n.words {
                a.set("locator_json", text(super::stored(w)?));
            }
        }
        (None, place) => {
            a.set("item_id", text(&n.item_id));
            a.set("locator_json", text(super::stored(place)?));
            if let Some(v) = n.linked {
                verses(&mut a, v);
            }
        }
    }
    tx.create("anchors", &a)?;
    let id = tx.new_id()?;
    let highlight = row([
        ("id", text(&id)),
        ("anchor_id", text(&anchor)),
        ("style", text(&n.style)),
        ("created_at", Val::Int(n.created)),
    ]);
    tx.create("highlights", &highlight)?;
    if let Some(x) = n.extra {
        let original = if x.original.is_empty() {
            "{}"
        } else {
            &x.original
        };
        let extra = row([
            ("highlight_id", text(&id)),
            ("annotation_id", text(&x.annotation_id)),
            ("note_md", text(&x.note)),
            ("tags_json", text(super::stored(&x.tags)?)),
            ("extra_json", text(original)),
            ("updated_at", Val::Int(tx.ctx.now)),
        ]);
        tx.create("highlight_extras", &extra)?;
    }
    Ok(())
}

fn write(tx: &mut Tx, p: Write) -> Res {
    for n in p.news {
        add(tx, n)?;
    }
    for u in p.rows {
        let mut new = row([
            ("id", text(tx.new_id()?)),
            ("source", text(u.source)),
            ("text", text(u.text)),
            ("annotation_json", text(u.raw)),
            ("reason", text(u.reason)),
            ("created_at", Val::Int(tx.ctx.now)),
        ]);
        if !u.item_id.is_empty() {
            new.set("item_id", nullable(&u.item_id));
        }
        tx.create("unplaced_highlights", &new)?;
    }
    if let Some(about) = p.about {
        for k in match_keys(&about) {
            let key = row([("match_key", text(&k))]);
            let fields = [
                ("item_id", text(&p.item_id)),
                ("confirmed_at", Val::Int(tx.ctx.now)),
            ];
            match tx.get("annotation_matches", &key)? {
                Some(cur) if string(&cur, "item_id") == p.item_id => {}
                Some(_) => tx.update("annotation_matches", &key, &row(fields))?,
                None => {
                    let mut new = row(fields);
                    new.set("match_key", text(k));
                    tx.create("annotation_matches", &new)?;
                }
            }
        }
    }
    Ok(Json::Null)
}

// Couldn't place ---------------------------------------------------------------------------------

#[derive(Default, Deserialize)]
#[serde(default)]
struct ListUnplaced {
    item_id: String,
    bible: bool,
}

fn unplaced(tx: &Tx, p: ListUnplaced) -> Res {
    let mut q = "SELECT u.id, u.item_id, i.title, u.text,
        json_extract(u.annotation_json, '$.body.value') AS note, u.reason, u.created_at
        FROM unplaced_highlights u LEFT JOIN items i ON i.id = u.item_id"
        .to_string();
    let mut args = Vec::new();
    if !p.item_id.is_empty() {
        q += " WHERE u.item_id = ?";
        args.push(text(p.item_id));
    } else if p.bible {
        q += " WHERE u.item_id IS NULL";
    }
    q += " ORDER BY u.created_at, u.id";
    let rows = tx.query(&q, &args)?;
    let out: Vec<Json> = rows
        .iter()
        .map(|r| {
            let mut u = json!({"id": string(r, "id"), "text": string(r, "text"),
                "reason": string(r, "reason"), "created_at": int(r, "created_at")});
            for (field, column) in [
                ("item_id", "item_id"),
                ("item_title", "title"),
                ("note", "note"),
            ] {
                let v = string(r, column);
                if !v.is_empty() {
                    u[field] = json!(v);
                }
            }
            u
        })
        .collect();
    Ok(json!(out))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Id {
    id: String,
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "exchange.export_book" => export_book(tx, params(p)?),
        "exchange.bible_needs" => bible_needs(tx),
        "exchange.export_bible" => export_bible(tx, params(p)?),
        "exchange.read" => read_file(params(p)?),
        "exchange.remembered" => remembered(tx, params(p)?),
        "exchange.plan_book" => plan_book(tx, params(p)?),
        "exchange.plan_bible" => plan_bible(tx, params(p)?),
        "exchange.write" => write(tx, params(p)?),
        "exchange.unplaced" => unplaced(tx, params(p)?),
        // The person's own list; the file it came from is untouched.
        "exchange.unplaced_remove" => {
            let p: Id = params(p)?;
            tx.delete("unplaced_highlights", &by_id(&p.id))?;
            Ok(Json::Null)
        }
        _ => Err(format!("core: no command {name}").into()),
    }
}
