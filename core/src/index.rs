//! Per-folder FTS5 search indexes (ADR 0006), format 2: passage text is stored compressed and FTS5
//! reads it through the passages_text view.
use crate::extract::{Passage, Res};
use crate::{fuzzy, refs, verse};
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const DICT: &[u8] = include_bytes!("dict_v1.txt");

fn pack(loc: &str, text: &str, c: &mut Compress) -> Vec<u8> {
    let s = format!("{loc}\n{text}");
    c.reset();
    c.set_dictionary(DICT).unwrap();
    let mut out = Vec::with_capacity(s.len() + 64);
    out.push(1);
    let done = c.compress_vec(s.as_bytes(), &mut out, FlushCompress::Finish);
    if !matches!(done, Ok(Status::StreamEnd)) || out.len() >= s.len() + 1 {
        out = vec![0];
        out.extend_from_slice(s.as_bytes());
    }
    out
}

fn unpack(b: &[u8]) -> Option<(String, String)> {
    let raw = match b.first()? {
        0 => b[1..].to_vec(),
        1 => {
            let mut d = Decompress::new(false);
            d.set_dictionary(DICT).ok()?;
            let mut out = Vec::with_capacity(b.len() * 4 + 256);
            loop {
                let used = d.total_in() as usize;
                match d
                    .decompress_vec(&b[1 + used..], &mut out, FlushDecompress::Finish)
                    .ok()?
                {
                    Status::StreamEnd => break,
                    _ => out.reserve(out.capacity()),
                }
            }
            out
        }
        _ => return None,
    };
    let s = String::from_utf8(raw).ok()?;
    let (l, t) = s.split_once('\n')?;
    Some((l.to_string(), t.to_string()))
}

fn fail(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
fn json_list(ids: &[String]) -> String {
    serde_json::to_string(ids).unwrap_or_default()
}

fn connect(path: &Path) -> Res<Connection> {
    let c = Connection::open(path).map_err(fail)?;
    c.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;",
    )
    .map_err(fail)?;
    // The index's passages_text view calls xg_unpack.
    c.create_scalar_function(
        "xg_unpack",
        1,
        FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_INNOCUOUS,
        |ctx| {
            Ok(ctx
                .get_raw(0)
                .as_blob_or_null()?
                .and_then(unpack)
                .map(|x| x.1))
        },
    )
    .map_err(fail)?;
    c.set_prepared_statement_cache_capacity(32);
    Ok(c)
}

pub struct Index {
    path: PathBuf,
    write: Mutex<(Connection, Compress)>,
    readers: Mutex<Vec<Connection>>,
}

/// The index file format. A file of another format is deleted and built again: it is only a cache.
const FORMAT: i64 = 2;

/// The file a passage list came from: a live files row in library.db.
#[derive(Deserialize)]
pub struct File {
    id: String,
    item_id: String,
    rel_path: String,
    sha256: String,
    size: i64,
    error: Option<String>,
}

impl Index {
    pub fn open(path: &Path, folder: &str) -> Res<Index> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(fail)?
        }
        let mut c = connect(path)?;
        let version = |c: &Connection| {
            c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .map_err(fail)
        };
        let v = version(&c)?;
        if v != 0 && v != FORMAT {
            drop(c);
            for suffix in ["", "-wal", "-shm"] {
                let mut name = path.as_os_str().to_owned();
                name.push(suffix);
                match std::fs::remove_file(&name) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(fail(e)),
                    _ => {}
                }
            }
            c = connect(path)?;
        }
        if version(&c)? == 0 {
            let tx = c.transaction().map_err(fail)?;
            tx.execute_batch(include_str!("index_schema.sql"))
                .map_err(fail)?;
            tx.execute_batch(include_str!("vocab_schema.sql"))
                .map_err(fail)?;
            tx.execute(
                "INSERT INTO state (key, value) VALUES ('folder_id', ?)",
                [folder],
            )
            .map_err(fail)?;
            tx.execute_batch(&format!("PRAGMA user_version = {FORMAT}"))
                .map_err(fail)?;
            tx.commit().map_err(fail)?;
        } else {
            c.execute_batch(include_str!("vocab_schema.sql"))
                .map_err(fail)?;
        }
        Ok(Index {
            path: path.to_path_buf(),
            write: Mutex::new((c, Compress::new(Compression::best(), false))),
            readers: Mutex::new(vec![]),
        })
    }

    /// Runs f on a read connection, so searches go on while a book is being written.
    fn read<T>(&self, f: impl FnOnce(&Connection) -> Res<T>) -> Res<T> {
        let pooled = self.readers.lock().map_err(fail)?.pop();
        let c = match pooled {
            Some(c) => c,
            None => {
                let c = connect(&self.path)?;
                c.execute_batch("PRAGMA query_only=1").map_err(fail)?;
                c
            }
        };
        let out = f(&c);
        let mut pool = self.readers.lock().map_err(fail)?;
        if pool.len() < 4 {
            pool.push(c)
        }
        out
    }

    fn write<T>(&self, f: impl FnOnce(&mut Connection, &mut Compress) -> Res<T>) -> Res<T> {
        // A panic mid-write rolled its transaction back, so the connection is still sound.
        let mut w = self.write.lock().unwrap_or_else(|p| p.into_inner());
        let (c, z) = &mut *w;
        f(c, z)
    }

    /// Replaces a file's passages and references in one transaction, so a book becomes searchable
    /// whole or not at all.
    fn put(&self, f: &File, ps: &[Passage]) -> Res<()> {
        self.write(|c, z| {
            let tx = c.transaction().map_err(fail)?;
            drop_file(&tx, &f.id)?;
            let first: i64 = tx.query_row("SELECT COALESCE(MAX(id), 0) + 1 FROM passages", [], |r| r.get(0)).map_err(fail)?;
            let bytes: usize = ps.iter().map(|p| p.text.len()).sum();
            tx.prepare_cached("INSERT INTO indexed (file_id, item_id, rel_path, sha256, size_bytes, passages, first_id, text_bytes, error, indexed_at) VALUES (?,?,?,?,?,?,?,?,?,?)")
                .and_then(|mut s| s.execute(params![f.id, f.item_id, f.rel_path, f.sha256, f.size, ps.len() as i64, first, bytes as i64, f.error, now()])).map_err(fail)?;
            let num = tx.last_insert_rowid();
            {
                let mut ins = tx.prepare_cached("INSERT INTO passages (id, file, heading, body_z) VALUES (?,?,?,?)").map_err(fail)?;
                let mut fts = tx.prepare_cached("INSERT INTO passages_fts (rowid, heading, text) VALUES (?,?,?)").map_err(fail)?;
                let mut rf = tx.prepare_cached("INSERT OR IGNORE INTO refs (verse_start, verse_end, passage_id) VALUES (?,?,?)").map_err(fail)?;
                for (i, p) in ps.iter().enumerate() {
                    let id = first + i as i64;
                    let loc = serde_json::to_string(&p.loc).map_err(fail)?;
                    ins.execute(params![id, num, p.heading, pack(&loc, &p.text, z)]).map_err(fail)?;
                    fts.execute(params![id, p.heading, p.text]).map_err(fail)?;
                    for c in refs::find(&p.text) { rf.execute(params![c.range.start, c.range.end, id]).map_err(fail)?; }
                }
            }
            tx.commit().map_err(fail)
        })
    }

    fn state(&self, key: &str) -> Res<String> {
        self.read(|c| {
            Ok(
                c.query_row("SELECT value FROM state WHERE key = ?", [key], |r| r.get(0))
                    .optional()
                    .map_err(fail)?
                    .unwrap_or_default(),
            )
        })
    }

    fn set_state(&self, values: &HashMap<String, String>) -> Res<()> {
        self.write(|c, _| {
            let tx = c.transaction().map_err(fail)?;
            for (k, v) in values {
                tx.execute(
                    "INSERT OR REPLACE INTO state (key, value) VALUES (?, ?)",
                    [k, v],
                )
                .map_err(fail)?;
            }
            tx.commit().map_err(fail)
        })
    }

    /// Rebuilds the word list from the full-text index, which is slow on a big one, so it is done
    /// after an indexing run, not on each search.
    fn fill_vocab(&self) -> Res<()> {
        self.write(|c, _| {
            let tx = c.transaction().map_err(fail)?;
            tx.execute_batch("DELETE FROM vocab; INSERT INTO vocab SELECT term FROM passages_vocab; INSERT OR REPLACE INTO state (key, value) VALUES ('vocab', 'filled')").map_err(fail)?;
            tx.commit().map_err(fail)
        })
    }

    fn indexed(&self) -> Res<Json> {
        self.read(|c| {
            let mut q = c.prepare("SELECT file_id, sha256, size_bytes, COALESCE(error, '') FROM indexed").map_err(fail)?;
            let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, json!({"sha": r.get::<_, String>(1)?, "size": r.get::<_, i64>(2)?, "err": r.get::<_, String>(3)?}))))
                .map_err(fail)?.collect::<Result<serde_json::Map<_, _>, _>>().map_err(fail)?;
            Ok(Json::Object(rows))
        })
    }

    pub fn call(&self, req: &Json, passages: &[Passage]) -> Res<Json> {
        let arg = |k: &str| req[k].clone();
        let items: Option<Vec<String>> = serde_json::from_value(arg("items")).map_err(fail)?;
        let n = req["n"].as_u64().unwrap_or(0) as usize;
        Ok(match req["op"].as_str().unwrap_or("") {
            "put" => {
                self.put(
                    &serde_json::from_value(arg("file")).map_err(fail)?,
                    passages,
                )?;
                Json::Null
            }
            "remove" => {
                let id = req["id"].as_str().unwrap_or("");
                self.write(|c, _| {
                    let tx = c.transaction().map_err(fail)?;
                    drop_file(&tx, id)?;
                    tx.commit().map_err(fail)
                })?;
                Json::Null
            }
            "indexed" => self.indexed()?,
            "passages" => self
                .read(|c| {
                    c.query_row("SELECT COALESCE(SUM(passages), 0) FROM indexed", [], |r| {
                        r.get::<_, i64>(0)
                    })
                    .map_err(fail)
                })?
                .into(),
            "state" => self.state(req["key"].as_str().unwrap_or(""))?.into(),
            "set_state" => {
                self.set_state(&serde_json::from_value(arg("values")).map_err(fail)?)?;
                Json::Null
            }
            "fill_vocab" => {
                self.fill_vocab()?;
                Json::Null
            }
            // Gives the write-ahead log's space back after a run.
            "checkpoint" => {
                self.write(|c, _| {
                    c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
                        .map_err(fail)
                })?;
                Json::Null
            }
            "search" => {
                let (query, mode) = (
                    req["query"].as_str().unwrap_or(""),
                    req["mode"].as_str().unwrap_or(""),
                );
                let m = if req["exact"].as_bool().unwrap_or(false) {
                    fuzzy::exact(query, mode)
                } else {
                    // An index made before the word list existed gets its list on its first search.
                    if mode != "phrase" && mode != "fts" && self.state("vocab")?.is_empty() {
                        self.fill_vocab()?
                    }
                    self.read(|c| fuzzy::matching(c, query, mode))?
                };
                let slices = req["slice_rows"].as_i64().unwrap_or(2500);
                let ranges = req["item_ranges"].as_u64().unwrap_or(256) as usize;
                json!(search_index(self, &m, items.as_deref(), n, slices, ranges)?)
            }
            "refs" => {
                let range = verse::Range {
                    start: req["start"].as_i64().unwrap_or(0),
                    end: req["end"].as_i64().unwrap_or(0),
                };
                json!(refs_index(self, range, items.as_deref(), n)?)
            }
            other => return Err(format!("unknown operation {other}")),
        })
    }
}

fn drop_file(c: &Connection, id: &str) -> Res<()> {
    let found = c
        .query_row(
            "SELECT first_id, passages FROM indexed WHERE file_id = ?",
            [id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .optional()
        .map_err(fail)?;
    let Some((first, n)) = found else {
        return Ok(());
    };
    for q in [
        "INSERT INTO passages_fts (passages_fts, rowid, heading, text) SELECT 'delete', id, heading, xg_unpack(body_z) FROM passages WHERE id BETWEEN ? AND ?",
        "DELETE FROM refs WHERE passage_id BETWEEN ? AND ?",
        "DELETE FROM passages WHERE id BETWEEN ? AND ?",
    ] {
        c.execute(q, params![first, first + n - 1]).map_err(fail)?;
    }
    c.execute("DELETE FROM indexed WHERE file_id = ?", [id])
        .map_err(fail)?;
    Ok(())
}

/// A hit as read from one index; the Go side adds the book's catalogue details.
#[derive(Serialize)]
struct Hit {
    passage_id: i64,
    item_id: String,
    file_id: String,
    heading: String,
    locator: String,
    snippet: String,
    text: String,
    score: f64,
    width: i64,
    start: i64,
    end: i64,
}

const SLICES: i64 = 8;
const ITEM_FILTER: &str =
    " AND p.file IN (SELECT num FROM indexed WHERE item_id IN (SELECT value FROM json_each(?5)))";

fn ranges(
    c: &Connection,
    items: Option<&[String]>,
    item_ranges: usize,
) -> rusqlite::Result<(Vec<(i64, i64)>, bool)> {
    if let Some(items) = items {
        let mut q = c.prepare_cached("SELECT first_id, first_id + passages - 1 FROM indexed WHERE passages > 0 AND item_id IN (SELECT value FROM json_each(?)) ORDER BY first_id LIMIT ?")?;
        let rs: Vec<(i64, i64)> = q
            .query_map(params![json_list(items), item_ranges as i64 + 1], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<Result<_, _>>()?;
        if rs.len() <= item_ranges {
            return Ok((rs, false));
        }
    }
    let top: i64 = c.query_row("SELECT COALESCE(MAX(id), 0) FROM passages", [], |r| {
        r.get(0)
    })?;
    let step = (top + SLICES - 1) / SLICES;
    let mut rs = vec![];
    let mut lo = 1;
    while lo <= top {
        rs.push((lo, (lo + step - 1).min(top)));
        lo += step
    }
    Ok((rs, items.is_some()))
}

/// Ranks in slices on four connections, then builds snippets only for the passages kept.
fn search_index(
    ix: &Index,
    m: &str,
    items: Option<&[String]>,
    n: usize,
    slice_rows: i64,
    item_ranges: usize,
) -> Res<Vec<Hit>> {
    let (rs, filtered) = ix.read(|c| ranges(c, items, item_ranges).map_err(fail))?;
    if rs.is_empty() {
        return Ok(vec![]);
    }
    let q = if filtered {
        format!(
            "SELECT passages_fts.rowid, bm25(passages_fts, 2.0, 1.0) FROM passages_fts JOIN passages p ON p.id = passages_fts.rowid WHERE passages_fts MATCH ?1 AND passages_fts.rowid BETWEEN ?2 AND ?3{ITEM_FILTER} LIMIT ?4"
        )
    } else {
        "SELECT rowid, bm25(passages_fts, 2.0, 1.0) FROM passages_fts WHERE passages_fts MATCH ?1 AND rowid BETWEEN ?2 AND ?3 LIMIT ?4".into()
    };
    let per = (n as i64).max(SLICES * slice_rows / rs.len() as i64);
    let next = AtomicUsize::new(0);
    let list = items.map(json_list);
    let found: Vec<Res<Vec<(i64, f64)>>> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..rs.len().min(4))
            .map(|_| {
                s.spawn(|| {
                    ix.read(|c| {
                        (|| -> rusqlite::Result<_> {
                            let mut st = c.prepare_cached(&q)?;
                            let mut out = vec![];
                            while let Some(&(lo, hi)) = rs.get(next.fetch_add(1, Ordering::Relaxed))
                            {
                                let mut args =
                                    vec![Value::Text(m.into()), lo.into(), hi.into(), per.into()];
                                if filtered {
                                    args.push(list.clone().unwrap().into())
                                }
                                for r in st.query_map(params_from_iter(args), |r| {
                                    Ok((r.get(0)?, r.get(1)?))
                                })? {
                                    out.push(r?)
                                }
                            }
                            Ok(out)
                        })()
                        .map_err(fail)
                    })
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut all = vec![];
    for f in found {
        all.extend(f?)
    }
    all.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    all.truncate(n);
    ix.read(|c| (|| -> rusqlite::Result<_> {
        let mut snip = c.prepare_cached("SELECT i.item_id, i.file_id, p.heading, p.body_z, snippet(passages_fts, 1, '<mark>', '</mark>', '…', 24) FROM passages_fts JOIN passages p ON p.id = passages_fts.rowid JOIN indexed i ON i.num = p.file WHERE passages_fts MATCH ? AND passages_fts.rowid = ?")?;
        let mut out = vec![];
        for (id, rank) in all {
            let h = snip.query_row(params![m, id], |r| {
                let z: Vec<u8> = r.get(3)?;
                Ok(Hit { passage_id: id, item_id: r.get(0)?, file_id: r.get(1)?, heading: r.get(2)?, locator: unpack(&z).map(|x| x.0).unwrap_or_default(), snippet: r.get(4)?, text: String::new(), score: -rank, width: 0, start: 0, end: 0 })
            }).optional()?;
            out.extend(h);
        }
        Ok(out)
    })().map_err(fail))
}

fn refs_index(ix: &Index, r: verse::Range, items: Option<&[String]>, n: usize) -> Res<Vec<Hit>> {
    let mut top = "SELECT x.passage_id, MIN(x.verse_end - x.verse_start) AS width, x.verse_start, x.verse_end FROM refs x WHERE x.verse_start BETWEEN ? AND ? AND x.verse_end >= ?".to_string();
    let mut args: Vec<Value> = vec![
        (r.start / 1_000_000 * 1_000_000).into(),
        r.end.into(),
        r.start.into(),
    ];
    if let Some(items) = items {
        top += &format!(
            " AND x.passage_id IN (SELECT id FROM passages p WHERE 1{})",
            ITEM_FILTER.replace("?5", "?")
        );
        args.push(json_list(items).into());
    }
    top += " GROUP BY x.passage_id ORDER BY width, x.passage_id LIMIT ?";
    args.push((n as i64).into());
    ix.read(|c| (|| -> rusqlite::Result<_> {
        let mut q = c.prepare(&format!("SELECT p.id, i.item_id, i.file_id, p.heading, p.body_z, t.width, t.verse_start, t.verse_end FROM ({top}) t JOIN passages p ON p.id = t.passage_id JOIN indexed i ON i.num = p.file ORDER BY t.width, p.id"))?;
        let rows = q.query_map(params_from_iter(args), |row| {
            let z: Vec<u8> = row.get(4)?;
            let (loc, text) = unpack(&z).unwrap_or_default();
            Ok(Hit { passage_id: row.get(0)?, item_id: row.get(1)?, file_id: row.get(2)?, heading: row.get(3)?, locator: loc, snippet: String::new(), text, score: 0.0, width: row.get(5)?, start: row.get(6)?, end: row.get(7)? })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    })().map_err(fail))
}
