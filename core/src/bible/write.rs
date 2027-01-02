//! Making a module file: one SQLite file per Bible or dataset (docs/modules.md).
use super::builder;
use super::dict::Headword;
use super::study::fold;
use rusqlite::{Connection, params};
use serde::Deserialize;

const SCHEMA: &str = include_str!("module_schema.sql");
/// The module schema version, stored in PRAGMA user_version.
pub const FORMAT: i64 = 1;

/// The module table's one row.
#[derive(Deserialize)]
pub struct Meta {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub abbreviation: String,
    pub language: String,
    pub versification: String,
    /// The licence in JSON.
    pub licence: String,
    pub source: String,
    pub version: String,
    /// The OSIS IDs of the books present, with spaces between.
    pub books: String,
    pub verse_count: i64,
    pub created_at: i64,
}

#[derive(Deserialize)]
pub struct Verse {
    id: i64,
    /// The last verse of a combined verse; left out otherwise.
    #[serde(default)]
    end: i64,
    text: String,
    #[serde(default)]
    markup: String,
    strongs: Option<Vec<String>>,
}

/// One row of a full versification table: this module's verse is the system's verse.
#[derive(Deserialize)]
pub struct Mapping {
    pub system: String,
    pub module: i64,
    pub system_id: i64,
}

/// One part of a module. A whole Bible sent at once takes more memory than a phone has to spare, so
/// the first part has the meta row, each has some of the rows, and the last one says so.
#[derive(Deserialize)]
pub struct Part {
    meta: Option<Meta>,
    verses: Option<Vec<Verse>>,
    maps: Option<Vec<Mapping>>,
    headwords: Option<Vec<Headword>>,
    #[serde(default)]
    last: bool,
}

fn fail(e: rusqlite::Error) -> String {
    e.to_string()
}

/// Opens a module file to change it.
pub fn open(path: &str) -> Result<Connection, String> {
    #[cfg(not(target_os = "wasi"))]
    let c = Connection::open(path).map_err(fail)?;
    #[cfg(target_os = "wasi")]
    let c = {
        crate::webvfs::register();
        Connection::open_with_flags_and_vfs(path, Default::default(), crate::webvfs::NAME)
            .map_err(fail)?
    };
    Ok(c)
}

/// Adds one part to the module file at path, making the file when the part has the meta row.
pub fn write(path: &str, part: &Part) -> Result<(), String> {
    let mut c = open(path)?;
    if part.meta.is_some() {
        c.execute_batch(SCHEMA).map_err(fail)?;
    }
    let tx = c.transaction().map_err(fail)?;
    fill(&tx, part).map_err(fail)?;
    tx.commit().map_err(fail)?;
    c.close().map_err(|(_, e)| fail(e))
}

/// Makes the module file at path from what an importer read, all at once.
pub fn create(
    path: &str,
    meta: Meta,
    verses: Vec<builder::Verse>,
    maps: Vec<Mapping>,
) -> Result<(), String> {
    let verses = verses
        .into_iter()
        .map(|v| Verse {
            id: v.id,
            end: v.end,
            text: v.text,
            markup: v.markup,
            strongs: Some(v.strongs),
        })
        .collect();
    let part = Part {
        meta: Some(meta),
        verses: Some(verses),
        maps: Some(maps),
        headwords: None,
        last: true,
    };
    write(path, &part)
}

fn insert_meta(c: &Connection, m: &Meta) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO module VALUES (?,?,?,?,?,?,?,?,?,?,?,?)",
        params![
            m.id,
            m.kind,
            m.name,
            m.abbreviation,
            m.language,
            m.versification,
            m.licence,
            m.source,
            m.version,
            m.books,
            m.verse_count,
            m.created_at
        ],
    )?;
    Ok(())
}

fn fill(c: &Connection, part: &Part) -> rusqlite::Result<()> {
    if let Some(m) = &part.meta {
        insert_meta(c, m)?;
    }
    let mut verses = c.prepare("INSERT INTO verses VALUES (?,?,?,?)")?;
    let mut strongs = c.prepare("INSERT OR IGNORE INTO strongs VALUES (?,?)")?;
    for v in part.verses.iter().flatten() {
        verses.execute(params![v.id, v.end, v.text, v.markup])?;
        for n in v.strongs.iter().flatten() {
            strongs.execute(params![n, v.id])?;
        }
    }
    let mut maps = c.prepare("INSERT OR REPLACE INTO versification_map VALUES (?,?,?)")?;
    for m in part.maps.iter().flatten() {
        maps.execute(params![m.system, m.module, m.system_id])?;
    }
    let mut entries = c.prepare("INSERT INTO entries VALUES (?,?,?,?,?,?,?,?,?,?)")?;
    for h in part.headwords.iter().flatten() {
        entries.execute(params![
            h.key,
            fold(&h.key),
            h.strong,
            h.lemma,
            fold(&h.lemma),
            h.transliteration,
            h.morphology,
            h.gloss,
            h.text,
            h.markup
        ])?;
    }
    if !part.last {
        return Ok(());
    }
    c.execute_batch(&format!(
        "INSERT INTO verses_fts(rowid, text) SELECT id, text FROM verses;
         INSERT INTO verses_fts(verses_fts) VALUES('optimize');
         PRAGMA user_version = {FORMAT};"
    ))
}
