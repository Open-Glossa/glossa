//! The reading half of the From Logos import (internal/logosimport, ADR 0007, AGENTS.md). With
//! that package it is the only code that reads Logos data: the user's own data files and the
//! library catalogue's metadata, from a temporary copy Go makes. It never opens a Logos book and
//! never decrypts anything. Writing what was read into the library is still done in Go.

pub mod books;
mod documents;
mod notes;
pub mod refs;
pub mod richtext;
mod sermons;
pub mod source;

use crate::verse::Range;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OptionalExtension, Row};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

pub use notes::map_style;

pub const FROM_LOGOS_TAG: &str = "from-logos";

pub type Res<T> = Result<T, String>;

pub(crate) fn fail(e: rusqlite::Error) -> String {
    e.to_string()
}

// The names below are those of the Go types these are decoded into, which have no JSON tags.

#[derive(Serialize, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Folder {
    pub key: String,
    pub name: String,
}

#[derive(Serialize, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Item {
    pub kind: String,
    /// Stable Logos ID (with the kind), used to skip it next time.
    pub key: String,
    /// When it last changed in Logos, as Logos wrote it.
    pub changed: String,
    pub title: String,
    pub sample: String,
    pub folder: String,
    pub note: Option<Note>,
    pub highlight: Option<Highlight>,
    pub list: Option<List>,
    pub plan: Option<Plan>,
    /// Go writes the sermons; here only their folders matter.
    #[serde(skip_deserializing)]
    pub sermon: Option<sermons::Sermon>,
}

#[derive(Serialize, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Note {
    pub title: String,
    /// Markdown.
    pub body: String,
    #[serde(deserialize_with = "nullable")]
    pub tags: Vec<String>,
    pub verses: Option<Verses>,
    /// UTC milliseconds; 0 if unknown.
    pub created: i64,
    pub updated: i64,
}

/// A verse.Range, which has JSON tags.
#[derive(Serialize, Deserialize, Clone, Copy, Default)]
pub struct Verses {
    pub start: i64,
    pub end: i64,
}

impl From<Range> for Verses {
    fn from(r: Range) -> Verses {
        Verses {
            start: r.start,
            end: r.end,
        }
    }
}

#[derive(Serialize, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Highlight {
    pub range: Verses,
    pub style: String,
    pub original_style: String,
    pub created: i64,
}

#[derive(Serialize, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct List {
    /// verses or words
    pub kind: String,
    pub name: String,
    #[serde(deserialize_with = "nullable")]
    pub entries: Vec<ListEntry>,
    pub created: i64,
    pub updated: i64,
}

#[derive(Serialize, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ListEntry {
    pub verses: Option<Verses>,
    pub word: String,
    pub lemma: String,
    pub language: String,
    pub note: String,
}

#[derive(Serialize, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Plan {
    pub name: String,
    /// ISO date of the first day.
    pub start: String,
    /// Each day's Bible passages.
    #[serde(deserialize_with = "nullable")]
    pub days: Vec<Vec<String>>,
    /// 1-based days marked read.
    #[serde(deserialize_with = "nullable")]
    pub done: Vec<usize>,
    /// Each day's date in Logos.
    #[serde(deserialize_with = "nullable")]
    pub dates: Vec<String>,
}

#[derive(Serialize, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Unmapped {
    pub kind: String,
    pub key: String,
    pub title: String,
    pub reason: String,
}

/// Everything read from one Logos data folder.
#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct Found {
    #[serde(deserialize_with = "nullable")]
    pub folders: Vec<Folder>,
    #[serde(deserialize_with = "nullable")]
    pub items: Vec<Item>,
    #[serde(deserialize_with = "nullable")]
    pub unmapped: Vec<Unmapped>,
    /// Things worth telling the user that are not failures, with how often each applies.
    #[serde(deserialize_with = "nullable")]
    pub notes: BTreeMap<String, i64>,
}

/// A value Go wrote as null is the empty one.
pub fn nullable<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(
    d: D,
) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

impl Found {
    fn note(&mut self, s: impl Into<String>) {
        *self.notes.entry(s.into()).or_default() += 1;
    }

    fn skip(&mut self, kind: &'static str, key: &str, title: &str, reason: impl Into<String>) {
        self.unmapped.push(Unmapped {
            kind: kind.into(),
            key: key.into(),
            title: title.into(),
            reason: reason.into(),
        });
    }

    fn add_folder(&mut self, key: &str, name: &str) {
        if !self.folders.iter().any(|f| f.key == key) {
            self.folders.push(Folder {
                key: key.into(),
                name: name.into(),
            });
        }
    }
}

/// Opens one of the copied files. Nothing is written to it.
pub fn open(path: &str) -> Res<Connection> {
    #[cfg(not(target_os = "wasi"))]
    let c = Connection::open(Path::new(path));
    #[cfg(target_os = "wasi")]
    let c = {
        crate::webvfs::register();
        Connection::open_with_flags_and_vfs(
            Path::new(path),
            Default::default(),
            crate::webvfs::NAME,
        )
    };
    let c = c.map_err(fail)?;
    c.execute_batch("PRAGMA query_only = 1; PRAGMA busy_timeout = 3000;")
        .map_err(fail)?;
    Ok(c)
}

// Columns as Go's database/sql would convert them; a missing value reads as empty.

pub(crate) fn text(r: &Row, i: usize) -> rusqlite::Result<String> {
    Ok(match r.get_ref(i)? {
        ValueRef::Null => String::new(),
        ValueRef::Integer(n) => n.to_string(),
        ValueRef::Real(f) => f.to_string(),
        ValueRef::Text(b) | ValueRef::Blob(b) => String::from_utf8_lossy(b).into_owned(),
    })
}

pub(crate) fn bytes(r: &Row, i: usize) -> rusqlite::Result<Vec<u8>> {
    Ok(match r.get_ref(i)? {
        ValueRef::Text(b) | ValueRef::Blob(b) => b.to_vec(),
        _ => Vec::new(),
    })
}

pub(crate) fn int(r: &Row, i: usize) -> rusqlite::Result<i64> {
    Ok(match r.get_ref(i)? {
        ValueRef::Integer(n) => n,
        ValueRef::Real(f) => f as i64,
        ValueRef::Text(b) => {
            let s = String::from_utf8_lossy(b);
            if s.eq_ignore_ascii_case("true") {
                1
            } else {
                s.parse().unwrap_or(0)
            }
        }
        _ => 0,
    })
}

/// Every row of a query, mapped.
pub(crate) fn rows<T>(
    c: &Connection,
    sql: &str,
    mut map: impl FnMut(&Row) -> rusqlite::Result<T>,
) -> Res<Vec<T>> {
    let mut statement = c.prepare(sql).map_err(fail)?;
    let found = statement
        .query_map([], |r| map(r))
        .and_then(Iterator::collect)
        .map_err(fail)?;
    Ok(found)
}

/// What the catalogue says about a resource: metadata only.
#[derive(Clone, Default)]
pub(crate) struct Resource {
    title: String,
    kind: String,
    found: bool,
}

impl Resource {
    /// A Bible, not a commentary on one.
    fn is_bible(&self) -> bool {
        self.kind.starts_with("text.monograph.bible") || self.kind == "lbx.reverse-interlinear"
    }
}

/// Looks resources up by ID. The catalogue may be missing; then nothing is found.
pub(crate) struct Catalog {
    db: Option<Connection>,
    cache: HashMap<String, Resource>,
}

impl Catalog {
    fn lookup(&mut self, id: &str) -> Resource {
        if let Some(r) = self.cache.get(id) {
            return r.clone();
        }
        let found = self.db.as_ref().filter(|_| !id.is_empty()).and_then(|db| {
            db.query_row(
                "SELECT COALESCE(NULLIF(UserTitle, ''), Title), Type FROM Records
			WHERE ResourceId = ?1 OR ResourceIdAsAlternate = ?1 LIMIT 1",
                [id],
                |r| {
                    Ok(Resource {
                        title: text(r, 0)?,
                        kind: text(r, 1)?,
                        found: true,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
        });
        let r = found.unwrap_or_default();
        self.cache.insert(id.into(), r.clone());
        r
    }

    /// The resource's title, or its ID when the catalogue does not have it.
    fn title(&mut self, id: &str) -> String {
        let r = self.lookup(id);
        if r.title.is_empty() {
            id.into()
        } else {
            r.title
        }
    }
}

/// Opens a Logos book. Metadata only: it points at the book, never at its content.
fn resource_link(id: &str) -> String {
    format!("https://ref.ly/logosres/{id}")
}

/// The first n characters of s, its spaces made single, with "…" if there were more.
fn first_words(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match s.char_indices().nth(n) {
        Some((end, _)) => format!("{}…", &s[..end]),
        None => s,
    }
}

/// Adds a tag as OpenGlossa keeps tags: lower case, single spaces, no commas, once, in order.
pub fn add_tag(tags: &mut Vec<String>, tag: &str) {
    let tag = tag.replace(',', " ");
    let tag = tag
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if !tag.is_empty() && !tags.contains(&tag) {
        tags.push(tag);
        tags.sort();
    }
}

/// A time as Logos writes it ("2024-02-16T11:22:49-05:00" or "...Z") in UTC milliseconds, or 0.
pub fn millis(s: &str) -> i64 {
    parse_time(s).unwrap_or(0)
}

fn parse_time(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let number = |from: usize, to: usize| -> Option<i64> {
        let digits = b.get(from..to)?;
        digits
            .iter()
            .all(u8::is_ascii_digit)
            .then(|| digits.iter().fold(0, |n, d| n * 10 + i64::from(d - b'0')))
    };
    let is = |i: usize, c: u8| b.get(i) == Some(&c);
    if !(is(4, b'-') && is(7, b'-')) {
        return None;
    }
    let (y, m, d) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let last = match m {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if d < 1 || d > last {
        return None;
    }
    // Days from 1970-01-01, counting years from March.
    let year = if m <= 2 { y - 1 } else { y };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719468;
    if b.len() == 10 {
        return Some(days * 86_400_000);
    }
    if !(is(10, b'T') && is(13, b':') && is(16, b':')) {
        return None;
    }
    let (h, min, sec) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if h > 23 || min > 59 || sec > 59 {
        return None;
    }
    let mut at = 19;
    let mut ms = 0;
    if is(at, b'.') || is(at, b',') {
        let digits: Vec<u8> = b[at + 1..]
            .iter()
            .copied()
            .take_while(u8::is_ascii_digit)
            .collect();
        if digits.is_empty() {
            return None;
        }
        for i in 0..3 {
            ms = ms * 10 + digits.get(i).map_or(0, |d| i64::from(d - b'0'));
        }
        at += 1 + digits.len();
    }
    let offset = match b.get(at) {
        None => 0,
        Some(b'Z') if b.len() == at + 1 => 0,
        Some(sign @ (b'+' | b'-')) if b.len() == at + 6 && is(at + 3, b':') => {
            let minutes = number(at + 1, at + 3)? * 60 + number(at + 4, at + 6)?;
            if *sign == b'-' { -minutes } else { minutes }
        }
        _ => return None,
    };
    let seconds = days * 86_400 + h * 3600 + min * 60 + sec - offset * 60;
    Some(seconds * 1000 + ms)
}

/// Maps the copied files (by the names internal/logosimport gives them) to what OpenGlossa keeps.
/// It writes nothing.
pub fn read(files: &HashMap<String, String>) -> Res<Found> {
    let mut found = Found::default();
    let db = |name: &str| files.get(name).map(|p| open(p)).transpose();
    let mut catalog = Catalog {
        db: db("catalog").ok().flatten(),
        cache: HashMap::new(),
    };
    if let Some(c) = db("notes")? {
        notes::read(&c, &mut found, &mut catalog)?;
    }
    if let Some(c) = db("clippings")? {
        documents::clippings(&c, &mut found, &mut catalog)?;
    }
    if let Some(c) = db("passages")? {
        documents::passage_lists(&c, &mut found)?;
    }
    if let Some(c) = db("words")? {
        documents::word_lists(&c, &mut found)?;
    }
    if let Some(c) = db("prayers")? {
        documents::prayer_lists(&c, &mut found)?;
    }
    if let Some(c) = db("sermons")? {
        sermons::read(&c, &mut found)?;
    }
    if let Some(c) = db("plans")? {
        documents::plans(&c, &mut found, &mut catalog)?;
    }
    found.folders.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}
