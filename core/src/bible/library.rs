//! The installed Bibles and reference works: a folder of module files, and reading passages from
//! them. The Go app registers the commands (internal/bible/commands.go); the rest of the core
//! calls these.
use super::module::{self, Meta, Opened};
use super::{builder, numbering, speakers};
use crate::fuzzy;
use crate::licence::Licence;
use crate::verse::{self, Range};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Why a passage could not be read. code is the command's error code, or "" for a fault.
#[derive(Serialize, Debug)]
pub struct Failure {
    pub code: &'static str,
    pub message: String,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Failure { code: "", message }
    }
}

fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    let plain = |c: &u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    b.len() <= 64
        && b.first().is_some_and(plain)
        && b.iter().all(|c| plain(c) || matches!(c, b'_' | b'-'))
}

fn path(dir: &str, id: &str) -> PathBuf {
    Path::new(dir).join(format!("{id}.db"))
}

/// Opens an installed module.
pub fn get(dir: &str, id: &str) -> Result<Opened, Failure> {
    let path = path(dir, id);
    if !valid_id(id) || !path.is_file() {
        return Err(Failure {
            code: "not_found",
            message: format!("no Bible module {id:?}"),
        });
    }
    Ok(module::open(path.to_string_lossy().into_owned())
        .map_err(|e| format!("bible: {id}.db: {e}"))?)
}

/// Every installed module, by ID. Files that cannot be read are left out. kind is bible,
/// commentary, crossref, dictionary, lexicon or all.
pub fn list(dir: &str, kind: &str) -> Result<Vec<Meta>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("open {dir}: {e}")),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".db")) else {
            continue;
        };
        if let Ok(m) = get(dir, id)
            && (kind == "all" || m.meta.kind == kind)
        {
            out.push(m.meta);
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// A reference, or a bare book name as the whole book, or a run of whole books ("Rom–Gal").
pub fn parse_ref(s: &str) -> Result<Range, Failure> {
    let why = match verse::read_ref(s) {
        Ok(r) => return Ok(r),
        Err(why) => why,
    };
    let whole = |first: &str, last: &str| {
        let (a, b) = (verse::lookup(first.trim())?, verse::lookup(last.trim())?);
        (a.number <= b.number).then(|| Range {
            start: a.number * 1_000_000,
            end: b.number * 1_000_000 + 999_999,
        })
    };
    whole(s, s)
        .or_else(|| {
            let dashed = s.replace('–', "-");
            let (first, last) = dashed.split_once('-')?;
            whole(first, last)
        })
        .ok_or(Failure {
            code: "bad_params",
            message: why,
        })
}

#[derive(Serialize)]
pub struct ReadVerse {
    id: i64,
    /// The last verse when several are combined.
    #[serde(skip_serializing_if = "is_zero")]
    end: i64,
    #[serde(rename = "ref")]
    reference: String,
    /// The verse in the requested numbering, for lining up parallel columns.
    #[serde(skip_serializing_if = "is_zero")]
    base_id: i64,
    text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    markup: String,
}

fn is_zero(v: &i64) -> bool {
    *v == 0
}

#[derive(Serialize)]
pub struct Passage {
    module: String,
    /// The passage in this module's numbering.
    #[serde(rename = "ref")]
    reference: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    attribution: String,
    verses: Vec<ReadVerse>,
}

/// A passage and the reference as it was asked for.
#[derive(Serialize)]
pub struct Read {
    asked: String,
    passage: Passage,
}

/// Reads a passage from a module. With no base the reference is in the module's own numbering;
/// with one (english or hebrew) it is in that, and each verse says which verse of it it is.
pub fn read(
    dir: &str,
    id: &str,
    reference: &str,
    base: &str,
    markup: bool,
) -> Result<Read, Failure> {
    // A bad reference is reported before a missing module when columns are being lined up.
    let asked = (!base.is_empty())
        .then(|| parse_ref(reference))
        .transpose()?;
    let m = get(dir, id)?;
    let mut range = match asked {
        Some(r) => r,
        None => parse_ref(reference)?,
    };
    let name = numbering::format_range(range.start, range.end);
    let map = |ids: &[i64], from_base: bool| {
        module::map(m.handle, ids, base, &m.meta.versification, from_base)
    };
    if !base.is_empty() {
        let ends = map(&[range.start, range.end], true)?;
        range = Range {
            start: ends[0],
            end: ends[1],
        };
    }
    let verses = module::read(m.handle, range.start, range.end)?;
    let base_ids = match base.is_empty() {
        true => Vec::new(),
        false => map(&verses.iter().map(|v| v.id).collect::<Vec<_>>(), false)?,
    };
    let licence: &Licence = &m.meta.licence;
    let passage = Passage {
        module: m.meta.id.clone(),
        reference: numbering::format_range(range.start, range.end),
        attribution: licence.attribution_line(),
        verses: verses
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                let end = if v.end == v.id { 0 } else { v.end };
                ReadVerse {
                    id: v.id,
                    end,
                    reference: if end == 0 {
                        numbering::format(v.id)
                    } else {
                        numbering::format_range(v.id, end)
                    },
                    base_id: base_ids.get(i).copied().unwrap_or_default(),
                    text: v.text,
                    markup: if markup { v.markup } else { String::new() },
                }
            })
            .collect(),
    };
    Ok(Read {
        asked: name,
        passage,
    })
}

/// What to look for: the parameters of bible.search.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Query {
    pub query: String,
    /// all (default), any, phrase or fts.
    pub mode: String,
    /// A Strong's number, looked for instead of words.
    pub strong: String,
    /// The modules to search; every installed Bible when empty.
    pub modules: Vec<String>,
    /// Only verses in this reference.
    pub r#ref: String,
    /// The numbering of ref: english (default) or hebrew.
    pub versification: String,
    pub limit: i64,
    /// Only the words as typed, not their other forms and near spellings.
    pub exact: bool,
    /// Only verses where this person speaks.
    pub speaker: String,
}

#[derive(Serialize)]
pub struct Found {
    module: String,
    id: i64,
    #[serde(skip_serializing_if = "is_zero")]
    end: i64,
    #[serde(rename = "ref")]
    reference: String,
    text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    snippet: String,
    score: f64,
    /// Translations differ on whether these are the speaker's words.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    maybe: bool,
}

/// A Bible that could not be searched while others could.
#[derive(Serialize)]
pub struct Skipped {
    module: String,
    message: String,
}

#[derive(Serialize)]
pub struct Search {
    hits: Vec<Found>,
    skipped: Vec<Skipped>,
}

fn bad_params(message: impl Into<String>) -> Failure {
    Failure {
        code: "bad_params",
        message: message.into(),
    }
}

/// Searches one or more Bibles, best matches first. A Bible that cannot be searched is left out
/// of a search of several; a search that fails everywhere fails.
pub fn search(dir: &str, q: &Query) -> Result<Search, Failure> {
    let blank = q.query.trim().is_empty() && q.strong.is_empty();
    if blank && q.speaker.trim().is_empty() {
        return Err(bad_params(
            "bible.search: query, strong or speaker is required",
        ));
    }
    let who = match q.speaker.trim() {
        "" => None,
        _ => Some(speakers::lookup(&q.speaker).map_err(bad_params)?),
    };
    let limit = if q.limit <= 0 { 50 } else { q.limit };
    let range = match q.r#ref.as_str() {
        "" => None,
        r => Some(parse_ref(r)?),
    };
    let ids = if q.modules.is_empty() {
        list(dir, "bible")?.into_iter().map(|m| m.id).collect()
    } else {
        q.modules.clone()
    };
    let (mut hits, mut skipped) = (Vec::new(), Vec::new());
    let (mut searched, mut failed) = (0, None);
    for id in &ids {
        match search_module(dir, id, q, who, range, limit) {
            Ok(found) => {
                searched += 1;
                hits.extend(found);
            }
            Err(failure) if ids.len() > 1 => {
                skipped.push(Skipped {
                    module: id.clone(),
                    message: failure.message.clone(),
                });
                failed = Some(failure);
            }
            Err(failure) => return Err(failure),
        }
    }
    if searched == 0
        && let Some(failure) = failed
    {
        return Err(failure);
    }
    // Everything someone said comes in Bible order, anything searched for best first.
    hits.sort_by(|a: &Found, b: &Found| {
        a.maybe.cmp(&b.maybe).then_with(|| {
            if blank {
                a.id.cmp(&b.id)
            } else {
                b.score.total_cmp(&a.score)
            }
        })
    });
    hits.truncate(usize::try_from(limit).unwrap_or_default());
    Ok(Search { hits, skipped })
}

fn search_module(
    dir: &str,
    id: &str,
    q: &Query,
    who: Option<&str>,
    range: Option<Range>,
    limit: i64,
) -> Result<Vec<Found>, Failure> {
    let m = get(dir, id)?;
    let versification = &m.meta.versification;
    let (start, end) = match range {
        None => (0, 999_999_999),
        Some(r) => {
            let base = match q.versification.as_str() {
                "" => "english".to_string(),
                v => v.to_lowercase(),
            };
            let ends = module::map(m.handle, &[r.start, r.end], &base, versification, true)?;
            (ends[0], ends[1])
        }
    };
    // The speaker is picked out of every match.
    let most = if who.is_some() { 1_000_000 } else { limit };
    let hits =
        matches(&m, q, start, end, most).map_err(|e| bad_params(format!("bible.search: {e}")))?;
    let found = hits.into_iter().map(|h| Found {
        module: m.meta.id.clone(),
        id: h.id,
        end: h.end,
        reference: h.reference,
        text: h.text,
        snippet: h.snippet,
        score: h.score,
        maybe: false,
    });
    let Some(who) = who else {
        return Ok(found.collect());
    };
    let found: Vec<Found> = found.collect();
    // Who speaks is listed by the english numbering.
    let ids: Vec<i64> = found
        .iter()
        .flat_map(|h| [h.id, if h.end == 0 { h.id } else { h.end }])
        .collect();
    let english = module::map(m.handle, &ids, "english", versification, false)?;
    let spans: Vec<(i64, i64)> = english
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[a, b]| (a, b))
        .collect();
    let said = speakers::says(who, &spans);
    // Words that may be theirs come after those that are.
    let (mut kept, mut maybe) = (Vec::new(), Vec::new());
    for (mut h, (says, certain)) in found.into_iter().zip(said) {
        if !says {
            continue;
        }
        h.maybe = !certain;
        if certain {
            kept.push(h);
        } else {
            maybe.push(h);
        }
    }
    kept.append(&mut maybe);
    kept.truncate(usize::try_from(limit).unwrap_or_default());
    Ok(kept)
}

fn matches(
    m: &Opened,
    q: &Query,
    start: i64,
    end: i64,
    limit: i64,
) -> Result<Vec<module::Hit>, String> {
    if q.strong.is_empty() && q.query.trim().is_empty() {
        let verses = module::read(m.handle, start, end)?;
        return Ok(verses
            .into_iter()
            .map(|v| {
                let end = if v.end == v.id { 0 } else { v.end };
                module::Hit {
                    id: v.id,
                    end,
                    reference: if end == 0 {
                        numbering::format(v.id)
                    } else {
                        numbering::format_range(v.id, end)
                    },
                    text: v.text,
                    snippet: String::new(),
                    score: 0.0,
                }
            })
            .collect());
    }
    if !q.strong.is_empty() {
        let number = builder::norm_strong(&q.strong).ok_or("strong must look like H7225 or G26")?;
        return module::search_strong(m.handle, &number, start, end, limit);
    }
    let words = if q.exact {
        fuzzy::exact(&q.query, &q.mode)
    } else {
        module::matching(m.handle, &q.query, &q.mode)?
    };
    module::search(m.handle, &words, start, end, limit)
}

/// Every verse of a module, as (first, last, text), with when the module was made.
pub fn verses(dir: &str, id: &str) -> Result<(i64, Vec<(i64, i64, String)>), Failure> {
    let m = get(dir, id)?;
    let all = module::read(m.handle, 0, i64::from(i32::MAX))?;
    let all = all.into_iter().map(|v| (v.id, v.end, v.text)).collect();
    Ok((m.meta.created_at, all))
}
