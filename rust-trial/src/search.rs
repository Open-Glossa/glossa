//! Per-folder FTS5 indexes in the Go app's format (index version 2), as internal/search.
use crate::extract::{self, Locator, Passage};
use crate::library::{self, Folder};
use crate::store::Store;
use crate::util::*;
use crate::{fuzzy, refs, verse};
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use serde::Serialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};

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
                match d.decompress_vec(&b[1 + used..], &mut out, FlushDecompress::Finish).ok()? {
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

fn connect(path: &PathBuf) -> Res<Connection> {
    let c = Connection::open(path)?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;")?;
    // The index's passages_text view calls xg_unpack.
    c.create_scalar_function("xg_unpack", 1, FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_INNOCUOUS, |ctx| {
        Ok(ctx.get_raw(0).as_blob_or_null()?.and_then(unpack).map(|x| x.1))
    })?;
    c.set_prepared_statement_cache_capacity(32);
    Ok(c)
}

pub struct Index { path: PathBuf, write: Mutex<Connection>, readers: Mutex<Vec<Connection>> }

impl Index {
    fn open(path: PathBuf) -> Res<Index> {
        std::fs::create_dir_all(path.parent().unwrap())?;
        let c = connect(&path)?;
        let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if v == 0 {
            c.execute_batch(&format!("BEGIN; {} {} PRAGMA user_version = 2; COMMIT;", include_str!("index_schema.sql"), include_str!("vocab_schema.sql")))?;
        } else if v != 2 {
            return Err(Error::new("internal", "index of another format"));
        }
        Ok(Index { path, write: Mutex::new(c), readers: Mutex::new(vec![]) })
    }

    /// Runs f on a read connection, so searches go on while a book is being written.
    fn read<T>(&self, f: impl FnOnce(&Connection) -> Res<T>) -> Res<T> {
        let pooled = self.readers.lock().unwrap().pop();
        let c = match pooled { Some(c) => c, None => connect(&self.path)? };
        let out = f(&c);
        let mut pool = self.readers.lock().unwrap();
        if pool.len() < 4 { pool.push(c) }
        out
    }

    fn put(&self, f: &LibFile, ps: &[Passage], err: Option<&str>, z: &mut Compress) -> Res<()> {
        let mut c = self.write.lock().unwrap();
        let tx = c.transaction()?;
        drop_file(&tx, &f.id)?;
        let first: i64 = tx.query_row("SELECT COALESCE(MAX(id), 0) + 1 FROM passages", [], |r| r.get(0))?;
        let bytes: usize = ps.iter().map(|p| p.text.len()).sum();
        tx.prepare_cached("INSERT INTO indexed (file_id, item_id, rel_path, sha256, size_bytes, passages, first_id, text_bytes, error, indexed_at) VALUES (?,?,?,?,?,?,?,?,?,?)")?
            .execute(params![f.id, f.item, f.rel, f.sha, f.size, ps.len() as i64, first, bytes as i64, err, now()])?;
        let num = tx.last_insert_rowid();
        {
            let mut ins = tx.prepare_cached("INSERT INTO passages (id, file, heading, body_z) VALUES (?,?,?,?)")?;
            let mut fts = tx.prepare_cached("INSERT INTO passages_fts (rowid, heading, text) VALUES (?,?,?)")?;
            let mut rf = tx.prepare_cached("INSERT OR IGNORE INTO refs (verse_start, verse_end, passage_id) VALUES (?,?,?)")?;
            for (i, p) in ps.iter().enumerate() {
                let id = first + i as i64;
                ins.execute(params![id, num, p.heading, pack(&serde_json::to_string(&p.loc)?, &p.text, z)])?;
                fts.execute(params![id, p.heading, p.text])?;
                for c in refs::find(&p.text) { rf.execute(params![c.range.start, c.range.end, id])?; }
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn state(&self, key: &str) -> String {
        self.read(|c| Ok(c.query_row("SELECT value FROM state WHERE key = ?", [key], |r| r.get(0)).optional()?)).ok().flatten().unwrap_or_default()
    }
    fn set_state(&self, key: &str, value: &str) -> Res<()> {
        self.write.lock().unwrap().execute("INSERT OR REPLACE INTO state VALUES (?, ?)", [key, value])?;
        Ok(())
    }
    fn fill_vocab(&self) -> Res<()> {
        self.write.lock().unwrap().execute_batch("BEGIN; DELETE FROM vocab; INSERT INTO vocab SELECT term FROM passages_vocab; INSERT OR REPLACE INTO state VALUES ('vocab', 'filled'); COMMIT;")?;
        Ok(())
    }
}

fn drop_file(c: &Connection, id: &str) -> Res<()> {
    let Some((first, n)) = c.query_row("SELECT first_id, passages FROM indexed WHERE file_id = ?", [id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).optional()? else { return Ok(()) };
    for q in ["INSERT INTO passages_fts (passages_fts, rowid, heading, text) SELECT 'delete', id, heading, xg_unpack(body_z) FROM passages WHERE id BETWEEN ? AND ?",
        "DELETE FROM refs WHERE passage_id BETWEEN ? AND ?", "DELETE FROM passages WHERE id BETWEEN ? AND ?"] {
        c.execute(q, params![first, first + n - 1])?;
    }
    c.execute("DELETE FROM indexed WHERE file_id = ?", [id])?;
    Ok(())
}

struct LibFile { id: String, item: String, rel: String, format: String, sha: String, size: i64 }

fn lib_files(s: &Store, folder: &str) -> Res<Vec<LibFile>> {
    let c = s.conn();
    let mut q = c.prepare_cached("SELECT id, item_id, rel_path, format, COALESCE(sha256,''), COALESCE(size_bytes,0) FROM files WHERE folder_id = ? AND deleted_at IS NULL ORDER BY rel_path")?;
    let rows = q.query_map([folder], |r| Ok(LibFile { id: r.get(0)?, item: r.get(1)?, rel: r.get(2)?, format: r.get(3)?, sha: r.get(4)?, size: r.get(5)? }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn known(ix: &Index) -> Res<HashMap<String, (String, i64, bool)>> {
    ix.read(|c| {
        let mut q = c.prepare("SELECT file_id, sha256, size_bytes, error IS NOT NULL FROM indexed")?;
        Ok(q.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?.collect::<Result<_, _>>()?)
    })
}

#[derive(Serialize, Clone, Default)]
pub struct Progress { job_id: String, folder_id: String, running: bool, files: usize, to_index: usize, indexed: usize,
    failed: usize, unchanged: usize, removed: usize, state: String, #[serde(skip_serializing_if = "String::is_empty")] error: String,
    started_at: i64, ended_at: i64 }

pub struct Search {
    dir: PathBuf,
    indexes: Mutex<HashMap<String, Arc<Index>>>,
    jobs: Mutex<HashMap<String, Arc<Mutex<Progress>>>>,
}

impl Search {
    pub fn new(data: &std::path::Path) -> Search { Search { dir: data.join("index"), indexes: Default::default(), jobs: Default::default() } }

    fn index(&self, folder: &str, create: bool) -> Res<Option<Arc<Index>>> {
        if folder.is_empty() || !folder.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return Err(Error::new("bad_params", "bad folder ID"));
        }
        let mut m = self.indexes.lock().unwrap();
        if let Some(ix) = m.get(folder) { return Ok(Some(ix.clone())) }
        let path = self.dir.join(format!("{folder}.db"));
        if !create && !path.exists() { return Ok(None) }
        let ix = Arc::new(Index::open(path)?);
        m.insert(folder.into(), ix.clone());
        Ok(Some(ix))
    }

    fn running(&self, folder: &str) -> bool { self.jobs.lock().unwrap().get(folder).is_some_and(|j| j.lock().unwrap().running) }

    pub fn start(self: &Arc<Self>, s: &Arc<Store>, folder: Option<&str>, wait: bool) -> Res<serde_json::Value> {
        let mut jobs = vec![];
        let mut handles = vec![];
        for f in library::folders(s)?.into_iter().filter(|f| folder.is_none_or(|id| id.is_empty() || id == f.id)) {
            if !f.online { jobs.push(Arc::new(Mutex::new(Progress { folder_id: f.id, state: "skipped".into(), ..Default::default() }))); continue }
            let mut all = self.jobs.lock().unwrap();
            if let Some(j) = all.get(&f.id) { if j.lock().unwrap().running { jobs.push(j.clone()); continue } }
            let j = Arc::new(Mutex::new(Progress { job_id: new_id(), folder_id: f.id.clone(), running: true, state: "running".into(), started_at: now(), ..Default::default() }));
            all.insert(f.id.clone(), j.clone());
            jobs.push(j.clone());
            let (me, s) = (self.clone(), s.clone());
            handles.push(std::thread::spawn(move || {
                let res = me.run(&s, &j, &f);
                let mut p = j.lock().unwrap();
                (p.running, p.ended_at) = (false, now());
                match res { Ok(()) => p.state = "complete".into(), Err(e) => (p.state, p.error) = ("failed".into(), e.message) }
                if let Ok(Some(ix)) = me.index(&f.id, false) { let _ = ix.set_state("status", &p.state); }
            }));
        }
        if wait { for h in handles { let _ = h.join(); } }
        Ok(json!({"jobs": jobs.iter().map(|j| j.lock().unwrap().clone()).collect::<Vec<_>>()}))
    }

    fn run(&self, s: &Store, j: &Mutex<Progress>, f: &Folder) -> Res<()> {
        let ix = self.index(&f.id, true)?.unwrap();
        let files = lib_files(s, &f.id)?;
        let known = known(&ix)?;
        ix.set_state("status", "running")?;
        let live: HashSet<&String> = files.iter().map(|x| &x.id).collect();
        for id in known.keys().filter(|id| !live.contains(id)) {
            let mut c = ix.write.lock().unwrap();
            let tx = c.transaction()?;
            drop_file(&tx, id)?;
            tx.commit()?;
        }
        let todo: Vec<&LibFile> = files.iter().filter(|x| !known.get(&x.id).is_some_and(|k| k.0 == x.sha && k.1 == x.size)).collect();
        { let mut p = j.lock().unwrap(); (p.files, p.to_index, p.unchanged) = (files.len(), todo.len(), files.len() - todo.len()); }
        // Four readers, one writer, and at most a few books waiting in between.
        let next = AtomicUsize::new(0);
        let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(4);
        std::thread::scope(|scope| -> Res<()> {
            let (tx, rx) = sync_channel(0);
            for _ in 0..workers {
                let (tx, next, todo) = (tx.clone(), &next, &todo);
                scope.spawn(move || {
                    while let Some(lf) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let ps = extract::read_book(&PathBuf::from(&f.path).join(&lf.rel), &lf.format);
                        if tx.send((*lf, ps)).is_err() { return }
                    }
                });
            }
            drop(tx);
            let mut z = Compress::new(Compression::best(), false);
            for (lf, ps) in rx {
                let (ps, err) = match ps { Ok(p) => (p, None), Err(e) => (vec![], Some(e.message)) };
                ix.put(lf, &ps, err.as_deref(), &mut z)?;
                let mut p = j.lock().unwrap();
                p.indexed += 1;
                if err.is_some() { p.failed += 1 }
            }
            Ok(())
        })?;
        let p = j.lock().unwrap().indexed;
        if p > 0 { ix.fill_vocab()? }
        ix.write.lock().unwrap().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    pub fn status(&self, s: &Store) -> Res<serde_json::Value> {
        let mut out = vec![];
        for f in library::folders(s)? {
            let files = lib_files(s, &f.id)?;
            let (mut indexed, mut failed, mut passages, mut state, mut last) = (0, 0, 0i64, "none".to_string(), String::new());
            if let Some(ix) = self.index(&f.id, false)? {
                let k = known(&ix)?;
                for x in &files {
                    if let Some(e) = k.get(&x.id).filter(|e| e.0 == x.sha && e.1 == x.size) { indexed += 1; failed += e.2 as usize }
                }
                passages = ix.read(|c| Ok(c.query_row("SELECT COALESCE(SUM(passages), 0) FROM indexed", [], |r| r.get(0))?))?;
                (state, last) = (ix.state("status"), ix.state("last_error"));
                if state == "running" && !self.running(&f.id) { state = "interrupted".into() }
                if state.is_empty() { state = "none".into() }
            }
            let job = self.jobs.lock().unwrap().get(&f.id).map(|j| j.lock().unwrap().clone());
            let running = self.running(&f.id);
            if running { state = "running".into() }
            out.push(json!({"folder_id": f.id, "label": f.label, "online": f.online, "files": files.len(), "indexed": indexed,
                "failed": failed, "passages": passages, "running": running, "state": state, "last_error": last, "job": job}));
        }
        Ok(json!(out))
    }
}

struct Hit { folder: String, online: bool, id: i64, item: String, file: String, heading: String, loc: String, snippet: String, score: f64, width: i64, cites: String }

const SLICES: i64 = 8;
const SLICE_ROWS: i64 = 2500;
const ITEM_RANGES: usize = 256;
const ITEM_FILTER: &str = " AND p.file IN (SELECT num FROM indexed WHERE item_id IN (SELECT value FROM json_each(?5)))";

fn ranges(c: &Connection, items: Option<&[String]>) -> Res<(Vec<(i64, i64)>, bool)> {
    if let Some(items) = items {
        let mut q = c.prepare_cached("SELECT first_id, first_id + passages - 1 FROM indexed WHERE passages > 0 AND item_id IN (SELECT value FROM json_each(?)) ORDER BY first_id LIMIT ?")?;
        let rs: Vec<(i64, i64)> = q.query_map(params![json_list(items), ITEM_RANGES as i64 + 1], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        if rs.len() <= ITEM_RANGES { return Ok((rs, false)) }
    }
    let top: i64 = c.query_row("SELECT COALESCE(MAX(id), 0) FROM passages", [], |r| r.get(0))?;
    let step = (top + SLICES - 1) / SLICES;
    let mut rs = vec![];
    let mut lo = 1;
    while lo <= top { rs.push((lo, (lo + step - 1).min(top))); lo += step }
    Ok((rs, items.is_some()))
}

/// Ranks in slices on four connections, then builds snippets only for the passages kept.
fn search_index(ix: &Index, m: &str, items: Option<&[String]>, n: usize) -> Res<Vec<Hit>> {
    let (rs, filtered) = ix.read(|c| ranges(c, items))?;
    if rs.is_empty() { return Ok(vec![]) }
    let q = if filtered {
        format!("SELECT passages_fts.rowid, bm25(passages_fts, 2.0, 1.0) FROM passages_fts JOIN passages p ON p.id = passages_fts.rowid WHERE passages_fts MATCH ?1 AND passages_fts.rowid BETWEEN ?2 AND ?3{ITEM_FILTER} LIMIT ?4")
    } else {
        "SELECT rowid, bm25(passages_fts, 2.0, 1.0) FROM passages_fts WHERE passages_fts MATCH ?1 AND rowid BETWEEN ?2 AND ?3 LIMIT ?4".into()
    };
    let per = (n as i64).max(SLICES * SLICE_ROWS / rs.len() as i64);
    let next = AtomicUsize::new(0);
    let list = items.map(json_list);
    let found: Vec<Res<Vec<(i64, f64)>>> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..rs.len().min(4)).map(|_| s.spawn(|| ix.read(|c| {
            let mut st = c.prepare_cached(&q)?;
            let mut out = vec![];
            while let Some(&(lo, hi)) = rs.get(next.fetch_add(1, Ordering::Relaxed)) {
                let mut args = vec![Value::Text(m.into()), lo.into(), hi.into(), per.into()];
                if filtered { args.push(list.clone().unwrap().into()) }
                for r in st.query_map(params_from_iter(args), |r| Ok((r.get(0)?, r.get(1)?)))? { out.push(r?) }
            }
            Ok(out)
        }))).collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut all = vec![];
    for f in found { all.extend(f?) }
    all.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    all.truncate(n);
    ix.read(|c| {
        let mut snip = c.prepare_cached("SELECT i.item_id, i.file_id, p.heading, p.body_z, snippet(passages_fts, 1, '<mark>', '</mark>', '…', 24) FROM passages_fts JOIN passages p ON p.id = passages_fts.rowid JOIN indexed i ON i.num = p.file WHERE passages_fts MATCH ? AND passages_fts.rowid = ?")?;
        let mut out = vec![];
        for (id, rank) in all {
            let h = snip.query_row(params![m, id], |r| {
                let z: Vec<u8> = r.get(3)?;
                Ok(Hit { folder: String::new(), online: false, id, item: r.get(0)?, file: r.get(1)?, heading: r.get(2)?, loc: unpack(&z).map(|x| x.0).unwrap_or_default(), snippet: r.get(4)?, score: -rank, width: 0, cites: String::new() })
            }).optional()?;
            out.extend(h);
        }
        Ok(out)
    })
}

fn cite_snippet(text: &str, r: verse::Range) -> String {
    let Some(c) = refs::find(text).into_iter().find(|c| c.range.start <= r.end && r.start <= c.range.end) else { return text.into() };
    let from = text.floor_char_boundary(c.start.saturating_sub(120));
    let to = text.ceil_char_boundary((c.end + 120).min(text.len()));
    format!("{}{}<mark>{}</mark>{}{}", if from > 0 { "…" } else { "" }, &text[from..c.start], &text[c.start..c.end], &text[c.end..to], if to < text.len() { "…" } else { "" })
}

fn refs_index(ix: &Index, r: verse::Range, items: Option<&[String]>, n: usize) -> Res<Vec<Hit>> {
    let mut top = "SELECT x.passage_id, MIN(x.verse_end - x.verse_start) AS width, x.verse_start, x.verse_end FROM refs x WHERE x.verse_start BETWEEN ? AND ? AND x.verse_end >= ?".to_string();
    let mut args: Vec<Value> = vec![(r.start / 1_000_000 * 1_000_000).into(), r.end.into(), r.start.into()];
    if let Some(items) = items {
        top += &format!(" AND x.passage_id IN (SELECT id FROM passages p WHERE 1{})", ITEM_FILTER.replace("?5", "?"));
        args.push(json_list(items).into());
    }
    top += " GROUP BY x.passage_id ORDER BY width, x.passage_id LIMIT ?";
    args.push((n as i64).into());
    ix.read(|c| {
        let mut q = c.prepare(&format!("SELECT p.id, i.item_id, i.file_id, p.heading, p.body_z, t.width, t.verse_start, t.verse_end FROM ({top}) t JOIN passages p ON p.id = t.passage_id JOIN indexed i ON i.num = p.file ORDER BY t.width, p.id"))?;
        let rows = q.query_map(params_from_iter(args), |row| {
            let z: Vec<u8> = row.get(4)?;
            let (loc, text) = unpack(&z).unwrap_or_default();
            Ok(Hit { folder: String::new(), online: false, id: row.get(0)?, item: row.get(1)?, file: row.get(2)?, heading: row.get(3)?, loc, snippet: cite_snippet(&text, r), score: 0.0, width: row.get(5)?,
                cites: verse::format(verse::Range { start: row.get(6)?, end: row.get(7)? }) })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    })
}

fn filter_items(s: &Store, p: &serde_json::Value) -> Res<Option<Vec<String>>> {
    let ids: Vec<String> = p["item_ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    let (kind, author) = (p["kind"].as_str().unwrap_or(""), p["author"].as_str().unwrap_or(""));
    if p["collection_id"].as_str().is_some_and(|c| !c.is_empty()) { return Err(Error::new("unavailable", "the Rust trial cannot search within a collection")) }
    if ids.is_empty() && kind.is_empty() && author.is_empty() { return Ok(None) }
    let mut q = "SELECT i.id FROM items i WHERE i.deleted_at IS NULL".to_string();
    let mut args = vec![];
    if !ids.is_empty() { q += " AND i.id IN (SELECT value FROM json_each(?))"; args.push(json_list(&ids)) }
    if !kind.is_empty() { q += " AND i.kind = ?"; args.push(kind.into()) }
    if !author.is_empty() {
        q += " AND EXISTS (SELECT 1 FROM item_people ip JOIN people pe ON pe.id = ip.person_id WHERE ip.item_id = i.id AND pe.name LIKE ? ESCAPE '\\')";
        args.push(format!("%{}%", author.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")));
    }
    let c = s.conn();
    let mut st = c.prepare(&q)?;
    Ok(Some(st.query_map(params_from_iter(args), |r| r.get(0))?.collect::<Result<_, _>>()?))
}

impl Search {
    /// search.query (refs false) and search.refs (true): every folder at once, merged, one page.
    pub fn query(&self, s: &Store, p: &serde_json::Value, by_ref: bool) -> Res<serde_json::Value> {
        let query = p["query"].as_str().unwrap_or("");
        let mode = p["mode"].as_str().unwrap_or("");
        let exact = p["exact"].as_bool().unwrap_or(false);
        let range = if by_ref { Some(verse::parse(p["ref"].as_str().unwrap_or("")).ok_or_else(|| Error::new("bad_params", "search.refs: cannot read the reference"))?) } else { None };
        let plain = fuzzy::exact(query, mode);
        if !by_ref && plain.trim_matches(['"', ' ']).is_empty() { return Err(Error::new("bad_params", "search.query: query has no words")) }
        let limit = p["limit"].as_i64().filter(|n| *n > 0).unwrap_or(20).min(200) as usize;
        let offset = p["offset"].as_i64().unwrap_or(0).max(0) as usize;
        if offset + limit > 1000 { return Err(Error::new("bad_params", "cannot page past 1000 hits; narrow the search")) }
        let wanted: Vec<&str> = p["folder_ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
        let folders: Vec<Folder> = library::folders(s)?.into_iter().filter(|f| wanted.is_empty() || wanted.contains(&f.id.as_str())).collect();
        let items = filter_items(s, p)?;
        if items.as_ref().is_some_and(|i| i.is_empty()) { return Ok(json!({"hits": [], "more": false, "incomplete": []})) }
        let n = offset + limit + 1;
        let results: Vec<(String, bool, Res<Vec<Hit>>)> = std::thread::scope(|sc| {
            let hs: Vec<_> = folders.iter().map(|f| {
                let (items, plain) = (items.as_deref(), plain.as_str());
                sc.spawn(move || {
                    let ix = self.index(&f.id, false);
                    let missing = !matches!(ix, Ok(Some(_))) || self.running(&f.id);
                    let hits = ix.and_then(|ix| {
                        let Some(ix) = ix else { return Ok(vec![]) };
                        let mut hits = match range {
                            Some(r) => refs_index(&ix, r, items, n)?,
                            None => {
                                let m = if exact { plain.to_string() } else {
                                    if mode != "phrase" && mode != "fts" && ix.state("vocab").is_empty() { ix.fill_vocab()? }
                                    ix.read(|c| fuzzy::matching(c, query, mode))?
                                };
                                search_index(&ix, &m, items, n)?
                            }
                        };
                        for h in &mut hits { h.folder = f.id.clone(); h.online = f.online }
                        Ok(hits)
                    });
                    (f.id.clone(), missing, hits)
                })
            }).collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let (mut hits, mut incomplete) = (vec![], vec![]);
        for (id, missing, r) in results {
            if missing { incomplete.push(id) }
            hits.extend(r?);
        }
        incomplete.sort();
        if by_ref { hits.sort_by(|a, b| a.width.cmp(&b.width).then(a.id.cmp(&b.id)).then(a.folder.cmp(&b.folder))) }
        else { hits.sort_by(|a, b| b.score.total_cmp(&a.score)) }
        let more = hits.len() > offset + limit;
        hits.truncate(offset + limit);
        let page: Vec<Hit> = hits.into_iter().skip(offset).collect();
        Ok(json!({"hits": enrich(s, page)?, "more": more, "incomplete": incomplete}))
    }
}

/// Adds catalogue details from library.db; hits on books that have left the library are dropped.
fn enrich(s: &Store, hits: Vec<Hit>) -> Res<Vec<serde_json::Value>> {
    let c = s.conn();
    let mut item = c.prepare_cached("SELECT title, kind FROM items WHERE id = ? AND deleted_at IS NULL")?;
    let mut authors = c.prepare_cached("SELECT pe.name FROM item_people ip JOIN people pe ON pe.id = ip.person_id WHERE ip.role = 'author' AND ip.item_id = ? ORDER BY ip.position")?;
    let mut file = c.prepare_cached("SELECT rel_path, format FROM files WHERE id = ?")?;
    let mut out = vec![];
    for h in hits {
        let Some((title, kind)) = item.query_row([&h.item], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).optional()? else { continue };
        let names: Vec<String> = authors.query_map([&h.item], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let (rel, format): (String, String) = file.query_row([&h.file], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.unwrap_or_default();
        let loc: Locator = serde_json::from_str(&h.loc).unwrap_or_default();
        let mut v = json!({"passage_id": h.id, "item_id": h.item, "title": title, "kind": kind, "authors": names, "file_id": h.file,
            "rel_path": rel, "format": format, "folder_id": h.folder, "online": h.online, "heading": h.heading, "locator": loc, "snippet": h.snippet});
        if h.score != 0.0 { v["score"] = json!(h.score) }
        if !h.cites.is_empty() { v["cites"] = json!(h.cites) }
        out.push(v);
    }
    Ok(out)
}
