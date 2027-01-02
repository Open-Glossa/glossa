//! Logos Bible references, and verse ranges written as internal/verse writes them.

use crate::books::{BOOKS, Book};
use crate::verse::{END_OF_CHAPTER, Range};
use regex::Regex;
use std::sync::LazyLock;

static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(bible(?:\+[0-9A-Za-z_-]+)?)\.([0-9]+)(?:\.([0-9]+))?(?:\.([0-9]+))?(?:-([0-9]+)(?:\.([0-9]+))?(?:\.([0-9]+))?)?$")
        .expect("pattern")
});

/// Whether a Logos reference is to a Bible ("bible.64.3.16", "bible+esv.64.3.16").
pub fn is_bible(reference: &str) -> bool {
    reference.starts_with("bible") && REFERENCE.is_match(reference)
}

/// Logos numbers the books 1-39 (Old Testament) and 61-87 (New Testament), with the
/// deuterocanonical books in between. OpenGlossa numbers them 1-66, then 67 onward.
fn book(logos: i64) -> Option<i64> {
    match logos {
        1..=39 => Some(logos),
        61..=87 => Some(logos - 21),
        40 => Some(67), // Tobit
        41 => Some(68), // Judith
        43 => Some(70), // Wisdom of Solomon
        44 => Some(71), // Sirach
        45 => Some(72), // Baruch
        50 => Some(77), // 1 Maccabees
        51 => Some(78), // 2 Maccabees
        _ => None,
    }
}

fn by_number(n: i64) -> Option<&'static Book> {
    BOOKS.get(usize::try_from(n).ok()?.checked_sub(1)?)
}

fn make(b: &Book, chapter: i64, verse: i64) -> Result<i64, String> {
    if chapter < 1 || chapter > b.chapters {
        return Err(format!("verse: {} has no chapter {chapter}", b.name));
    }
    if !(0..=END_OF_CHAPTER).contains(&verse) {
        return Err(format!("verse: verse {verse} out of range"));
    }
    Ok(b.number * 1_000_000 + chapter * 1000 + verse)
}

/// A Logos Bible reference as verses, in English numbering. A chapter alone means the whole
/// chapter and a book alone the whole book.
pub fn parse(reference: &str) -> Result<Range, String> {
    let m = REFERENCE
        .captures(reference.trim())
        .ok_or("not a Bible reference")?;
    let group = |i: usize| m.get(i).map(|g| g.as_str());
    let number = |i: usize| group(i).map(|s| s.parse().unwrap_or(i64::MAX));
    let logos = number(2).unwrap_or(0);
    let b = book(logos)
        .and_then(by_number)
        .ok_or_else(|| format!("book {} is not one OpenGlossa has", &m[2]))?;
    let (sc, sv) = (number(3).unwrap_or(1), number(4).unwrap_or(1));
    let start = make(b, sc, sv)?;
    // The end: chapters and verses given, or the end of what the start names.
    let (ec, ev) = if let Some(last) = number(5) {
        // A range, "-64.3.18", repeats the book number.
        if last != logos {
            return Err("a range across books".into());
        }
        (number(6).unwrap_or(sc), number(7).unwrap_or(END_OF_CHAPTER))
    } else if group(3).is_none() {
        (b.chapters, END_OF_CHAPTER)
    } else if group(4).is_none() {
        (sc, END_OF_CHAPTER)
    } else {
        (sc, sv)
    };
    let end = make(b, ec, ev)?;
    if end < start {
        return Err("a range that runs backwards".into());
    }
    Ok(Range { start, end })
}

/// The smallest range that holds both.
pub fn union(a: Range, b: Range) -> Range {
    Range {
        start: a.start.min(b.start),
        end: a.end.max(b.end),
    }
}

fn verse_name(id: i64) -> String {
    match by_number(id / 1_000_000) {
        Some(b) => format!("{} {}:{}", b.name, id / 1000 % 1000, id % 1000),
        None => id.to_string(),
    }
}

/// "Romans 8:28", "Romans 8:28-30", "Romans 8" or "Romans 8:28-9:2".
pub fn display(r: Range) -> String {
    let Some(b) = by_number(r.start / 1_000_000) else {
        return format!("{}-{}", r.start, r.end);
    };
    let (sc, sv) = (r.start / 1000 % 1000, r.start % 1000);
    let (ec, ev) = (r.end / 1000 % 1000, r.end % 1000);
    if r.end / 1_000_000 != r.start / 1_000_000 {
        format!("{}-{}", verse_name(r.start), verse_name(r.end))
    } else if sv <= 1 && ev == END_OF_CHAPTER && sc == ec {
        format!("{} {sc}", b.name)
    } else if sv <= 1 && ev == END_OF_CHAPTER {
        format!("{} {sc}-{ec}", b.name)
    } else if r.start == r.end {
        verse_name(r.start)
    } else if sc == ec {
        format!("{} {sc}:{sv}-{ev}", b.name)
    } else {
        format!("{} {sc}:{sv}-{ec}:{ev}", b.name)
    }
}

/// "Rom.8.28", or "Rom.8.28-Rom.8.30".
pub fn osis(r: Range) -> String {
    let one = |id: i64| {
        let name = by_number(id / 1_000_000).map_or("", |b| b.osis);
        format!("{name}.{}.{}", id / 1000 % 1000, id % 1000)
    };
    if r.end != r.start {
        format!("{}-{}", one(r.start), one(r.end))
    } else {
        one(r.start)
    }
}
