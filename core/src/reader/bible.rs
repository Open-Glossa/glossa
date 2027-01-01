//! A book read like a Bible: which of its contents entries are chapters, and where verses start and
//! end in its text. Places are a paragraph number and a count of UTF-16 units of text after that
//! paragraph's marker, as highlights count them.

use super::sanitize::{Mark, Rendered};
use crate::verse::{self, END_OF_CHAPTER};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// One place in a book that holds a chapter of the Bible. Chapter 0 is the start of a book.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Entry {
    book: i64,
    chapter: i64,
    section: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    anchor: String,
    title: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct TocEntry {
    title: String,
    section: i64,
    anchor: String,
}

static CHAPTER_WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:chapter|chap\.?|ch\.?|psalm|ps\.?|psalms)?[\t\n\x0c\r ]*([0-9]{1,3})(?-u:\b)",
    )
    .expect("pattern")
});
static BOOK_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:the[\t\n\x0c\r ]+)?(?:book|gospel|epistle|letter)[\t\n\x0c\r ]+(?:of|according to)[\t\n\x0c\r ]+(?:st\.?[\t\n\x0c\r ]+|saint[\t\n\x0c\r ]+)?")
        .expect("pattern")
});

fn book_of(id: i64) -> i64 {
    id / 1_000_000
}

fn chapter_of(id: i64) -> i64 {
    id / 1000 % 1000
}

/// A contents entry as a chapter ("Psalm 84", "Genesis 1"), a book ("The Book of Psalms"), or,
/// under a book, a bare chapter ("84", "Chapter 3").
fn map_title(title: &str, current: i64) -> Option<(i64, i64)> {
    let t = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(r) = verse::parse(&t) {
        if chapter_of(r.start) > 0 && book_of(r.start) == book_of(r.end) {
            return Some((book_of(r.start), chapter_of(r.start)));
        }
    }
    let bare = BOOK_PREFIX.replace(&t, "");
    for name in [t.as_str(), &bare] {
        if let Some(b) = verse::lookup(name.trim_end_matches(['.', ':'])) {
            return Some((b.number, 0));
        }
    }
    if current > 0 {
        let n: i64 = CHAPTER_WORD.captures(&t)?[1].parse().ok()?;
        if n > 0 && n <= 150 {
            return Some((current, n));
        }
    }
    None
}

/// A book's contents read in order. A bare chapter number belongs to the book named before it.
pub fn map(toc: &[TocEntry]) -> (Vec<Entry>, Vec<&str>) {
    let (mut entries, mut unmapped, mut current) = (Vec::new(), Vec::new(), 0);
    for e in toc {
        let Some((book, chapter)) = map_title(&e.title, current) else {
            unmapped.push(e.title.as_str());
            continue;
        };
        current = book;
        entries.push(Entry {
            book,
            chapter,
            section: e.section,
            anchor: e.anchor.clone(),
            title: e.title.clone(),
        });
    }
    (entries, unmapped)
}

/// The marks in paragraphs [from, to) that are accepted as verse numbers: a run of rising numbers
/// starting at 1 or 2, so footnote numbers and stray digits are passed over. A `to` of 0 is the
/// end of the section.
pub fn accepted(marks: &[Mark], from: i64, to: i64) -> Vec<&Mark> {
    let mut out = Vec::new();
    let mut last = 0;
    for m in marks {
        if m.para < from || to > 0 && m.para >= to {
            continue;
        }
        let near = last == 0 && m.n <= 2 || last > 0 && m.n <= last + 3;
        if m.n > last && (m.strong || near) {
            last = m.n;
            out.push(m);
        }
    }
    out
}

/// The paragraphs [from, to) that entry i covers in its section, if they can be told: they cannot
/// when another chapter shares the section without an anchor that is found.
fn bounds(r: &Rendered, entries: &[Entry], i: usize) -> Option<(i64, i64)> {
    let e = entries.get(i)?;
    let para = |anchor: &str| r.ids.get(anchor).copied().unwrap_or(0);
    let (mut from, mut to) = (0, 0);
    if !e.anchor.is_empty() {
        from = para(&e.anchor);
        if from == 0 {
            return None;
        }
    }
    for (j, o) in entries.iter().enumerate() {
        let start_of_own_book = o.chapter == 0 && o.book == e.book && o.anchor.is_empty();
        if j == i || o.section != e.section || start_of_own_book {
            continue;
        }
        let p = para(&o.anchor);
        if o.anchor.is_empty() || p == 0 {
            return None;
        }
        if p > from && (to == 0 || p < to) {
            to = p;
        }
    }
    Some((from, to))
}

/// Where verse v of entry i starts.
pub fn verse_at<'a>(r: &'a Rendered, entries: &[Entry], i: usize, v: i64) -> Option<&'a Mark> {
    let (from, to) = bounds(r, entries, i)?;
    accepted(&r.marks, from, to).into_iter().find(|m| m.n == v)
}

/// The text from (p1, o1) up to, not including, (p2, o2), without the verse numbers.
fn between(texts: &[String], from: (i64, usize), to: (i64, usize), numbers: &[&Mark]) -> String {
    let mut parts = Vec::new();
    for p in from.0..=to.0 {
        let Some(text) = usize::try_from(p - 1).ok().and_then(|i| texts.get(i)) else {
            continue;
        };
        let units: Vec<u16> = text.encode_utf16().collect();
        let lo = if p == from.0 {
            from.1.min(units.len())
        } else {
            0
        };
        let hi = if p == to.0 {
            to.1.min(units.len())
        } else {
            units.len()
        };
        if lo >= hi {
            continue;
        }
        let mut seg = units[lo..hi].to_vec();
        for m in numbers {
            if m.para == p && m.offset >= lo && m.offset + m.skip <= hi {
                seg[m.offset - lo..m.offset - lo + m.skip].fill(u16::from(b' '));
            }
        }
        parts.push(String::from_utf16_lossy(&seg));
    }
    let joined = parts.join(" ");
    joined.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The words of verses `first` to `last` of entry i, or why they cannot be told: "unclear" (the
/// chapter's place), "numbers" (no verse numbers to go by) or "text" (nothing there).
pub fn text(
    r: &Rendered,
    entries: &[Entry],
    i: usize,
    first: i64,
    last: i64,
) -> Result<String, &'static str> {
    let (from, to) = bounds(r, entries, i).ok_or("unclear")?;
    let marks = accepted(&r.marks, from, to);
    let mut start: Option<&Mark> = None;
    let mut end = (if to > 0 { to } else { r.paras + 1 }, 0);
    for m in &marks {
        if start.is_none() && m.n >= first {
            start = Some(m);
        }
        if m.n > last && last != END_OF_CHAPTER {
            end = (m.para, m.offset);
            break;
        }
    }
    let start = start
        .filter(|m| first <= 1 || m.n == first)
        .ok_or("numbers")?;
    let text = between(
        &r.texts,
        (start.para, start.offset + start.skip),
        end,
        &marks,
    );
    if text.is_empty() {
        return Err("text");
    }
    Ok(text)
}

/// The verse a position falls in. A position in a chapter with no readable verse numbers gives the
/// chapter's first verse, or, as an end, its last.
pub fn verse_of(
    r: &Rendered,
    entries: &[Entry],
    section: i64,
    para: i64,
    offset: usize,
    end: bool,
) -> Option<i64> {
    let i = entries.iter().enumerate().rev().find_map(|(i, e)| {
        if e.chapter == 0 || e.section > section {
            return None;
        }
        if e.section == section && !e.anchor.is_empty() {
            let p = r.ids.get(&e.anchor).copied().unwrap_or(0);
            if p == 0 || p > para {
                return None;
            }
        }
        Some(i)
    })?;
    let e = &entries[i];
    let (mut v, mut numbered) = (0, false);
    if e.section == section {
        if let Some((from, to)) = bounds(r, entries, i) {
            for m in accepted(&r.marks, from, to) {
                numbered = true;
                if m.para < para || m.para == para && m.offset <= offset {
                    v = m.n;
                }
            }
        }
    }
    if v == 0 {
        v = if end && !numbered { END_OF_CHAPTER } else { 1 };
    }
    Some(e.book * 1_000_000 + e.chapter * 1000 + v)
}
