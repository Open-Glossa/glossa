//! Reading and searching an installed module, one SQLite file per Bible (docs/modules.md). A module
//! is opened once and named by a handle after that; its connections only read.
use super::numbering;
use crate::fuzzy;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Params, Row, params};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

/// The module schema version, stored in PRAGMA user_version.
const FORMAT: i64 = 1;
/// Idle connections kept for a module, so that reads at the same time do not wait for each other.
const IDLE: usize = 4;

pub(super) struct Module {
    path: PathBuf,
    idle: Mutex<Vec<Connection>>,
}

static OPEN: LazyLock<Mutex<HashMap<u64, Arc<Module>>>> = LazyLock::new(Default::default);
static NEXT: AtomicU64 = AtomicU64::new(1);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn fail(e: rusqlite::Error) -> String {
    e.to_string()
}

impl Module {
    fn connect(&self) -> Result<Connection, String> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        #[cfg(not(target_os = "wasi"))]
        let c = Connection::open_with_flags(&self.path, flags).map_err(fail)?;
        #[cfg(target_os = "wasi")]
        let c = {
            crate::webvfs::register();
            Connection::open_with_flags_and_vfs(&self.path, flags, crate::webvfs::NAME)
                .map_err(fail)?
        };
        c.execute_batch("PRAGMA busy_timeout=5000;").map_err(fail)?;
        Ok(c)
    }

    /// Runs f on a connection, which goes back to the idle ones only if f succeeds.
    pub(super) fn with<T>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, String>,
    ) -> Result<T, String> {
        let idle = lock(&self.idle).pop();
        let c = match idle {
            Some(c) => c,
            None => self.connect()?,
        };
        let out = f(&c)?;
        let mut idle = lock(&self.idle);
        if idle.len() < IDLE {
            idle.push(c);
        }
        Ok(out)
    }
}

pub(super) fn get(handle: u64) -> Result<Arc<Module>, String> {
    lock(&OPEN)
        .get(&handle)
        .cloned()
        .ok_or_else(|| "bible: the module is closed".into())
}

fn rows<T>(
    c: &Connection,
    sql: &str,
    p: impl Params,
    f: impl FnMut(&Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>, String> {
    let mut s = c.prepare_cached(sql).map_err(fail)?;
    let rows = s.query_map(p, f).map_err(fail)?;
    rows.collect::<Result<_, _>>().map_err(fail)
}

/// What a module says about itself.
#[derive(Serialize)]
pub struct Opened {
    handle: u64,
    id: String,
    kind: String,
    name: String,
    abbreviation: String,
    language: String,
    versification: String,
    /// The licence as stored, in JSON.
    licence: String,
    source: String,
    version: String,
    books: String,
    verse_count: i64,
    created_at: i64,
    /// Numberings with rows in the module's versification map.
    systems: Vec<String>,
    /// Whether any word carries a Strong's number.
    strongs: bool,
}

pub fn open(path: String) -> Result<Opened, String> {
    let module = Module {
        path: path.into(),
        idle: Mutex::new(Vec::new()),
    };
    let handle = NEXT.fetch_add(1, Ordering::Relaxed);
    let opened = module.with(|c| {
        let v: i64 = c
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(fail)?;
        if v != FORMAT {
            return Err(format!("module format {v}, want {FORMAT}"));
        }
        let systems = rows(
            c,
            "SELECT DISTINCT system FROM versification_map",
            [],
            |r| r.get(0),
        )?;
        let strongs = c
            .query_row("SELECT 1 FROM strongs LIMIT 1", [], |_| Ok(()))
            .optional()
            .map_err(fail)?
            .is_some();
        c.query_row(
            "SELECT id, kind, name, abbreviation, language, versification, licence, source,
             version, books, verse_count, created_at FROM module",
            [],
            |r| {
                Ok(Opened {
                    handle,
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    name: r.get(2)?,
                    abbreviation: r.get(3)?,
                    language: r.get(4)?,
                    versification: r.get(5)?,
                    licence: r.get(6)?,
                    source: r.get(7)?,
                    version: r.get(8)?,
                    books: r.get(9)?,
                    verse_count: r.get(10)?,
                    created_at: r.get(11)?,
                    systems,
                    strongs,
                })
            },
        )
        .map_err(fail)
    })?;
    lock(&OPEN).insert(handle, Arc::new(module));
    Ok(opened)
}

/// Closes the module's connections, so that its file can be replaced or deleted.
pub fn close(handle: u64) {
    lock(&OPEN).remove(&handle);
}

#[derive(Serialize)]
pub struct Verse {
    id: i64,
    end: i64,
    text: String,
    markup: String,
}

/// The verses overlapping start to end, in the module's numbering.
pub fn read(handle: u64, start: i64, end: i64) -> Result<Vec<Verse>, String> {
    get(handle)?.with(|c| {
        rows(
            c,
            "SELECT id, end_id, text, markup FROM verses WHERE id <= ? AND end_id >= ? ORDER BY id",
            params![end, start],
            |r| {
                Ok(Verse {
                    id: r.get(0)?,
                    end: r.get(1)?,
                    text: r.get(2)?,
                    markup: r.get(3)?,
                })
            },
        )
    })
}

/// Converts verses between the module's numbering and another: into the module's when from_other,
/// out of it otherwise. The module's own table comes first, then the built-in one.
pub fn map(
    handle: u64,
    ids: &[i64],
    other: &str,
    versification: &str,
    from_other: bool,
) -> Result<Vec<i64>, String> {
    let (from, to) = if from_other {
        (other, versification)
    } else {
        (versification, other)
    };
    let convert = |id| numbering::convert(id, from, to).unwrap_or(id);
    let sql = if from_other {
        "SELECT module_id FROM versification_map WHERE system = ? AND system_id = ? ORDER BY module_id LIMIT 1"
    } else {
        "SELECT system_id FROM versification_map WHERE system = ? AND module_id = ?"
    };
    get(handle)?.with(|c| {
        let mut s = c.prepare_cached(sql).map_err(fail)?;
        Ok(ids
            .iter()
            .map(|&id| {
                s.query_row(params![other, id], |r| r.get(0))
                    .unwrap_or_else(|_| convert(id))
            })
            .collect())
    })
}

/// The forgiving FTS5 query for the words typed in mode.
pub fn matching(handle: u64, q: &str, mode: &str) -> Result<String, String> {
    get(handle)?.with(|c| {
        // fts5vocab goes in the temp schema, which even a read-only connection may write.
        c.execute_batch(
            "CREATE VIRTUAL TABLE IF NOT EXISTS temp.vocab USING fts5vocab(main, verses_fts, row)",
        )
        .map_err(fail)?;
        fuzzy::matching(c, q, mode)
    })
}

#[derive(Serialize)]
pub struct Hit {
    id: i64,
    end: i64,
    #[serde(rename = "ref")]
    reference: String,
    text: String,
    snippet: String,
    score: f64,
}

fn hit(r: &Row) -> rusqlite::Result<Hit> {
    let (id, mut end): (i64, i64) = (r.get(0)?, r.get(1)?);
    if end == id {
        end = 0;
    }
    Ok(Hit {
        id,
        end,
        reference: if end == 0 {
            numbering::format(id)
        } else {
            numbering::format_range(id, end)
        },
        text: r.get(2)?,
        snippet: r.get(3)?,
        score: r.get(4)?,
    })
}

/// Runs an FTS5 query within start to end, best matches first.
pub fn search(
    handle: u64,
    query: &str,
    start: i64,
    end: i64,
    limit: i64,
) -> Result<Vec<Hit>, String> {
    get(handle)?.with(|c| {
        rows(
            c,
            "SELECT v.id, v.end_id, v.text,
             snippet(verses_fts, 0, '<mark>', '</mark>', '…', 16), -bm25(verses_fts)
             FROM verses_fts JOIN verses v ON v.id = verses_fts.rowid
             WHERE verses_fts MATCH ? AND v.id <= ? AND v.end_id >= ?
             ORDER BY bm25(verses_fts) LIMIT ?",
            params![query, end, start, limit],
            hit,
        )
    })
}

/// The verses within start to end tagged with a Strong's number.
pub fn search_strong(
    handle: u64,
    number: &str,
    start: i64,
    end: i64,
    limit: i64,
) -> Result<Vec<Hit>, String> {
    get(handle)?.with(|c| {
        rows(
            c,
            "SELECT v.id, v.end_id, v.text, '', 0.0 FROM strongs s JOIN verses v ON v.id = s.verse_id
             WHERE s.number = ? AND v.id <= ? AND v.end_id >= ? ORDER BY v.id LIMIT ?",
            params![number, end, start, limit],
            hit,
        )
    })
}

/// The length of the module's text in characters.
pub fn text_chars(handle: u64) -> Result<i64, String> {
    get(handle)?.with(|c| {
        c.query_row(
            "SELECT COALESCE(SUM(length(text)), 0) FROM verses",
            [],
            |r| r.get(0),
        )
        .map_err(fail)
    })
}
