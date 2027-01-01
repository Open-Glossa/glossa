//! Looking words up in a dictionary or lexicon module: the entries table.
use super::module;
use super::study::fold;
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, Params, Row, params};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// One dictionary or lexicon entry.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Headword {
    pub(super) key: String,
    pub(super) strong: String,
    pub(super) lemma: String,
    pub(super) transliteration: String,
    pub(super) morphology: String,
    pub(super) gloss: String,
    pub(super) text: String,
    pub(super) markup: String,
}

const COLUMNS: &str =
    "SELECT key, strong, lemma, translit, morph, gloss, text, markup FROM entries";

fn headword(r: &Row) -> rusqlite::Result<Headword> {
    Ok(Headword {
        key: r.get(0)?,
        strong: r.get(1)?,
        lemma: r.get(2)?,
        transliteration: r.get(3)?,
        morphology: r.get(4)?,
        gloss: r.get(5)?,
        text: r.get(6)?,
        markup: r.get(7)?,
    })
}

fn fail(e: rusqlite::Error) -> String {
    e.to_string()
}

fn entries(c: &Connection, condition: &str, p: impl Params) -> Result<Vec<Headword>, String> {
    let mut s = c
        .prepare_cached(&format!("{COLUMNS} {condition}"))
        .map_err(fail)?;
    let rows = s.query_map(p, headword).map_err(fail)?;
    rows.collect::<Result<_, _>>().map_err(fail)
}

static SUFFIXED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([HG][0-9]+)[A-Za-z]*$").unwrap());

/// Drops a letter suffix: H1254A becomes H1254.
fn base(s: &str) -> &str {
    SUFFIXED
        .captures(s)
        .and_then(|m| m.get(1))
        .map_or(s, |m| m.as_str())
}

/// Replaces an entry that only points to another headword ("@LINK ὁ", as some SWORD lexicons key
/// their Strong's numbers) with that headword's entry, keeping the Strong's number.
fn follow(c: &Connection, h: &mut Headword) -> Result<(), String> {
    let Some(target) = h.text.trim().strip_prefix("@LINK") else {
        return Ok(());
    };
    let f = fold(target.trim());
    let found = c
        .query_row(
            &format!(
                "{COLUMNS} WHERE (lemma_fold = ?1 OR fold = ?1) AND text NOT LIKE '@LINK%' ORDER BY rowid LIMIT 1"
            ),
            [f],
            headword,
        )
        .optional()
        .map_err(fail)?;
    if let Some(mut to) = found {
        to.strong = std::mem::take(&mut h.strong);
        *h = to;
    }
    Ok(())
}

fn followed(c: &Connection, mut out: Vec<Headword>) -> Result<Vec<Headword>, String> {
    for h in &mut out {
        follow(c, h)?;
    }
    Ok(out)
}

/// Finds entries by Strong's number, or by a folded original-language word or headword. A number
/// with a letter suffix (H1254A) also finds the plain number's entries, and the other way round.
/// With prefix, headwords that begin with the word are found too.
pub fn lookup(
    handle: u64,
    strong: &str,
    word: &str,
    prefix: bool,
    limit: i64,
) -> Result<Vec<Headword>, String> {
    module::get(handle)?.with(|c| {
        let found = if !strong.is_empty() {
            let b = base(strong);
            entries(
                c,
                "WHERE strong = ?1 OR strong = ?2 OR (strong >= ?3 AND strong < ?4)
                 ORDER BY strong = ?1 DESC, rowid LIMIT ?5",
                params![strong, b, format!("{b}A"), format!("{b}["), limit],
            )?
        } else if prefix && !word.is_empty() {
            entries(
                c,
                "WHERE lemma_fold = ?1 OR (fold >= ?1 AND fold < ?2)
                 ORDER BY fold != ?1, substr(fold, ?3, 1) != ' ', length(fold), rowid LIMIT ?4",
                params![
                    word,
                    format!("{word}\u{10FFFF}"),
                    word.chars().count() as i64 + 1,
                    limit
                ],
            )?
        } else {
            entries(
                c,
                "WHERE lemma_fold = ?1 OR fold = ?1 ORDER BY rowid LIMIT ?2",
                params![word, limit],
            )?
        };
        followed(c, found)
    })
}

/// A text's letters and digits, without accents, breathing marks or punctuation.
fn latin(s: &str) -> String {
    fold(s)
        .split(|c: char| !(c.is_ascii_digit() || c.is_alphabetic() && is_latin(c)))
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

static LATIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{Latin}$").unwrap());

fn is_latin(c: char) -> bool {
    c.is_ascii_alphabetic() || !c.is_ascii() && LATIN.is_match(c.encode_utf8(&mut [0; 4]))
}

/// 0 when the gloss is the word ("love", "to love") or the word spells the transliteration, 1 when
/// the gloss starts with it, 2 when the gloss has it as a whole word.
fn nearness(q: &str, gloss: &str, translit: &str) -> Option<usize> {
    let bare = gloss.strip_prefix("to ").unwrap_or(gloss);
    if bare == q || translit == q {
        Some(0)
    } else if bare.starts_with(&format!("{q} ")) {
        Some(1)
    } else {
        format!(" {gloss} ")
            .contains(&format!(" {q} "))
            .then_some(2)
    }
}

/// A lexicon's words by what they mean in English, or by how they are spelled in Latin letters,
/// nearest first.
pub fn english(handle: u64, english: &str, limit: usize) -> Result<Vec<Headword>, String> {
    let q = latin(english);
    if q.is_empty() {
        return Ok(Vec::new());
    }
    module::get(handle)?.with(|c| {
        let mut found: [Vec<Headword>; 3] = Default::default();
        for h in entries(c, "WHERE strong != '' ORDER BY rowid", [])? {
            if let Some(n) = nearness(&q, &latin(&h.gloss), &latin(&h.transliteration)) {
                found[n].push(h);
            }
        }
        followed(c, found.into_iter().flatten().take(limit).collect())
    })
}

/// The Strong's numbers of the entries transliterated as word, ignoring accents, length marks and
/// syllable dots.
pub fn by_translit(handle: u64, word: &str) -> Result<Vec<String>, String> {
    let plain = |s: &str| -> String {
        fold(s)
            .chars()
            .filter(|&c| c.is_alphabetic() && is_latin(c))
            .collect()
    };
    let want = plain(word);
    module::get(handle)?.with(|c| {
        let mut s = c
            .prepare_cached(
                "SELECT strong, translit FROM entries WHERE strong != '' AND translit != ''",
            )
            .map_err(fail)?;
        let rows = s
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(fail)?;
        let mut out = Vec::new();
        for row in rows {
            let (strong, translit) = row.map_err(fail)?;
            if plain(&translit) == want {
                out.push(strong);
            }
        }
        Ok(out)
    })
}
