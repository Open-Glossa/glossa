//! Search by meaning (ADR 0030): texts are turned into fingerprints with a small model that runs
//! on this device, and compared. The Go app (internal/meaning) registers the commands and joins
//! these results to what the library already links.

mod model;
mod prints;
mod tokenizer;

use crate::bible::library;
use model::{Bert, Static};
use prints::{Header, bytes, dot, quantize};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// The model the level chosen uses, from the folder the models are kept in.
#[derive(Deserialize)]
pub struct Models {
    pub dir: String,
    /// The static model's file and its SHA-256.
    pub file: String,
    pub sha256: String,
    /// The sharper model's file, when the level is "better".
    #[serde(default)]
    pub better: String,
}

impl Models {
    fn prints_dir(&self) -> PathBuf {
        let name = self.file.strip_suffix(".glsm").unwrap_or(&self.file);
        Path::new(&self.dir).join(name)
    }
}

struct VersePrint {
    id: i64,
    end: i64,
    vector: Vec<i8>,
}

#[derive(Clone)]
struct NotePrint {
    hash: [u8; 32],
    vector: Vec<i8>,
}

/// What is kept in memory for one folder of models.
#[derive(Default)]
struct Loaded {
    model: Option<(String, Static)>,
    bert: Option<(String, Bert)>,
    /// The sharper model's fingerprints of texts already checked again.
    checked: HashMap<[u8; 32], Vec<f32>>,
    /// By module: when it was made, and its fingerprints.
    verses: HashMap<String, (i64, Vec<VersePrint>)>,
    notes: Option<HashMap<String, NotePrint>>,
}

static LOADED: Mutex<Option<HashMap<String, Loaded>>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<HashMap<String, Loaded>>> {
    LOADED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Lets go of what is in memory, after the models in dir change.
pub fn forget(dir: &str) {
    if let Some(all) = lock().as_mut() {
        all.remove(dir);
    }
}

fn open(m: &Models, file: &str) -> Result<BufReader<File>, String> {
    let path = Path::new(&m.dir).join(file);
    File::open(&path)
        .map(BufReader::new)
        .map_err(|e| format!("meaning: {}: {e}", path.display()))
}

/// The loaded state for m, with its static model read.
fn with<T>(m: &Models, work: impl FnOnce(&mut Loaded) -> Result<T, String>) -> Result<T, String> {
    let mut all = lock();
    let loaded = all
        .get_or_insert_default()
        .entry(m.dir.clone())
        .or_default();
    if loaded
        .model
        .as_ref()
        .is_none_or(|(sha, _)| *sha != m.sha256)
    {
        *loaded = Loaded::default();
        loaded.model = Some((m.sha256.clone(), Static::read(open(m, &m.file)?)?));
    }
    work(loaded)
}

#[derive(Serialize)]
pub struct VerseHit {
    id: i64,
    /// The last verse when several are combined, or 0.
    end: i64,
    score: f64,
}

/// The top verses of a Bible nearest q. None is a query with no known word.
pub fn similar_verses(
    m: &Models,
    modules: &str,
    module: &str,
    q: &str,
    top: usize,
) -> Result<Option<Vec<VerseHit>>, String> {
    with(m, |loaded| {
        let Some((_, model)) = &loaded.model else {
            return Err("meaning: no model".into());
        };
        let Some(q) = model.embed(q).map(|v| quantize(&v)) else {
            return Ok(None);
        };
        if module.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let made = library::get(modules, module)
            .map_err(|e| e.message)?
            .meta
            .created_at;
        if loaded.verses.get(module).is_none_or(|(at, _)| *at != made) {
            let prints = verse_prints(m, model, modules, module, made)?;
            loaded.verses.insert(module.to_string(), (made, prints));
        }
        let mut hits: Vec<VerseHit> = loaded.verses[module]
            .1
            .iter()
            .map(|v| VerseHit {
                id: v.id,
                end: if v.end == v.id { 0 } else { v.end },
                score: dot(&q, &v.vector),
            })
            .collect();
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        hits.truncate(top);
        Ok(Some(hits))
    })
}

/// One Bible's fingerprints, read from their file or made and saved.
fn verse_prints(
    m: &Models,
    model: &Static,
    modules: &str,
    module: &str,
    made: i64,
) -> Result<Vec<VersePrint>, String> {
    let header = Header {
        model: m.sha256.clone(),
        created: made,
        dim: model.dim,
    };
    let path = m.prints_dir().join(format!("{module}.prints"));
    let read = prints::read(&path, &header, |r| {
        let id = i32::from_le_bytes(prints::array(r)?);
        let end = i32::from_le_bytes(prints::array(r)?);
        Ok(VersePrint {
            id: id.into(),
            end: end.into(),
            vector: prints::vector(r, model.dim)?,
        })
    })?;
    if let Some(all) = read {
        return Ok(all);
    }
    let (_, verses) = library::verses(modules, module).map_err(|e| e.message)?;
    let mut all = Vec::with_capacity(verses.len());
    let mut body = Vec::new();
    for (id, end, text) in verses {
        let Some(v) = model.embed(&text) else {
            continue;
        };
        let vector = quantize(&v);
        body.extend((id as i32).to_le_bytes());
        body.extend((end as i32).to_le_bytes());
        body.extend(bytes(&vector));
        all.push(VersePrint { id, end, vector });
    }
    prints::write(&path, &header, &body)?;
    Ok(all)
}

#[derive(Serialize)]
pub struct NoteHit {
    id: String,
    /// The note's title, or the start of its text.
    title: String,
    score: f64,
}

/// A note's title, or the start of its text when it has none.
fn label(title: &str, body: &str) -> String {
    if !title.trim().is_empty() {
        return title.to_string();
    }
    let body = body.split_whitespace().collect::<Vec<_>>().join(" ");
    match body.char_indices().nth(80) {
        Some((at, _)) => format!("{}…", &body[..at]),
        None => body,
    }
}

/// Every note scored against q. notes are (id, title, body); those new or changed since the last
/// search are fingerprinted, and the set is saved when it changed.
pub fn similar_notes(
    m: &Models,
    q: &str,
    notes: Vec<(String, String, String)>,
) -> Result<Vec<NoteHit>, String> {
    with(m, |loaded| {
        let Some((_, model)) = &loaded.model else {
            return Err("meaning: no model".into());
        };
        let Some(q) = model.embed(q).map(|v| quantize(&v)) else {
            return Ok(Vec::new());
        };
        let header = Header {
            model: m.sha256.clone(),
            created: 0,
            dim: model.dim,
        };
        let path = m.prints_dir().join("notes.prints");
        if loaded.notes.is_none() {
            let read = prints::read(&path, &header, |r| {
                let n = u16::from_le_bytes(prints::array(r)?);
                let mut id = vec![0; n.into()];
                r.read_exact(&mut id)?;
                let hash = prints::array(r)?;
                let vector = prints::vector(r, model.dim)?;
                let id = String::from_utf8_lossy(&id).into_owned();
                Ok((id, NotePrint { hash, vector }))
            })?;
            loaded.notes = Some(read.unwrap_or_default().into_iter().collect());
        }
        let old = loaded.notes.take().unwrap_or_default();
        let mut next = HashMap::new();
        let mut changed = false;
        let mut hits = Vec::new();
        let mut seen = HashSet::new();
        for (id, title, body) in notes {
            if !seen.insert(id.clone()) {
                continue;
            }
            let text = format!("{title}\n{body}");
            let hash: [u8; 32] = Sha256::digest(text.as_bytes()).into();
            let print = match old.get(&id) {
                Some(p) if p.hash == hash => p.clone(),
                _ => {
                    changed = true;
                    let Some(v) = model.embed(&text) else {
                        continue;
                    };
                    NotePrint {
                        hash,
                        vector: quantize(&v),
                    }
                }
            };
            hits.push(NoteHit {
                id: id.clone(),
                title: label(&title, &body),
                score: dot(&q, &print.vector),
            });
            next.insert(id, print);
        }
        if changed || next.len() != old.len() {
            let mut body = Vec::new();
            for (id, p) in &next {
                body.extend((id.len() as u16).to_le_bytes());
                body.extend(id.as_bytes());
                body.extend(p.hash);
                body.extend(bytes(&p.vector));
            }
            prints::write(&path, &header, &body)?;
        }
        loaded.notes = Some(next);
        Ok(hits)
    })
}

/// How near each text is to q by the sharper model; None for an empty text.
pub fn recheck(m: &Models, q: &str, texts: &[String]) -> Result<Vec<Option<f64>>, String> {
    with(m, |loaded| {
        if loaded
            .bert
            .as_ref()
            .is_none_or(|(file, _)| *file != m.better)
        {
            loaded.bert = Some((m.better.clone(), Bert::read(open(m, &m.better)?)?));
        }
        let Some((_, bert)) = &loaded.bert else {
            return Err("meaning: no model".into());
        };
        let q = bert.embed(q);
        let checked = &mut loaded.checked;
        Ok(texts
            .iter()
            .map(|text| {
                if text.trim().is_empty() {
                    return None;
                }
                let key: [u8; 32] = Sha256::digest(text.as_bytes()).into();
                if checked.len() > 5000 {
                    // shortcut: forget all at once; an LRU if searches repeat a lot
                    checked.clear();
                }
                let v = checked.entry(key).or_insert_with(|| bert.embed(text));
                Some(f64::from(model::similarity(&q, v)))
            })
            .collect())
    })
}
