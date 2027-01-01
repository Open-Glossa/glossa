//! Making a module file: one SQLite file per Bible or dataset (docs/modules.md).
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
    id: String,
    kind: String,
    name: String,
    abbreviation: String,
    language: String,
    versification: String,
    /// The licence in JSON.
    licence: String,
    source: String,
    version: String,
    /// The OSIS IDs of the books present, with spaces between.
    books: String,
    verse_count: i64,
    created_at: i64,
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
    system: String,
    module: i64,
    system_id: i64,
}

#[derive(Deserialize)]
pub struct Module {
    meta: Meta,
    verses: Vec<Verse>,
    maps: Option<Vec<Mapping>>,
    headwords: Option<Vec<Headword>>,
}

fn fail(e: rusqlite::Error) -> String {
    e.to_string()
}

/// Fills a new module file at path.
pub fn write(path: &str, module: &Module) -> Result<(), String> {
    #[cfg(not(target_os = "wasi"))]
    let mut c = Connection::open(path).map_err(fail)?;
    #[cfg(target_os = "wasi")]
    let mut c = {
        crate::webvfs::register();
        Connection::open_with_flags_and_vfs(path, Default::default(), crate::webvfs::NAME)
            .map_err(fail)?
    };
    c.execute_batch(SCHEMA).map_err(fail)?;
    let tx = c.transaction().map_err(fail)?;
    fill(&tx, module).map_err(fail)?;
    tx.commit().map_err(fail)?;
    c.close().map_err(|(_, e)| fail(e))
}

fn fill(c: &Connection, module: &Module) -> rusqlite::Result<()> {
    let m = &module.meta;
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
    let mut verses = c.prepare("INSERT INTO verses VALUES (?,?,?,?)")?;
    let mut strongs = c.prepare("INSERT OR IGNORE INTO strongs VALUES (?,?)")?;
    for v in &module.verses {
        verses.execute(params![v.id, v.end, v.text, v.markup])?;
        for n in v.strongs.iter().flatten() {
            strongs.execute(params![n, v.id])?;
        }
    }
    let mut maps = c.prepare("INSERT OR REPLACE INTO versification_map VALUES (?,?,?)")?;
    for m in module.maps.iter().flatten() {
        maps.execute(params![m.system, m.module, m.system_id])?;
    }
    let mut entries = c.prepare("INSERT INTO entries VALUES (?,?,?,?,?,?,?,?,?,?)")?;
    for h in module.headwords.iter().flatten() {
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
    c.execute_batch(&format!(
        "INSERT INTO verses_fts(rowid, text) SELECT id, text FROM verses;
         INSERT INTO verses_fts(verses_fts) VALUES('optimize');
         PRAGMA user_version = {FORMAT};"
    ))
}
