//! The installed Bibles and reference works: a folder of module files, and reading passages from
//! them. The Go app registers the commands (internal/bible/commands.go); the rest of the core
//! calls these.
use super::module::{self, Meta, Opened};
use super::numbering;
use crate::licence::Licence;
use crate::verse::{self, Range};
use serde::Serialize;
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

/// Every verse of a module, as (first, last, text), with when the module was made.
pub fn verses(dir: &str, id: &str) -> Result<(i64, Vec<(i64, i64, String)>), Failure> {
    let m = get(dir, id)?;
    let all = module::read(m.handle, 0, i64::from(i32::MAX))?;
    let all = all.into_iter().map(|v| (v.id, v.end, v.text)).collect();
    Ok((m.meta.created_at, all))
}
