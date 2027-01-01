//! Verse IDs as text, as internal/verse (the parts crate::verse does not have).
use crate::books::{BOOKS, Book};

pub fn book(number: i64) -> Option<&'static Book> {
    BOOKS.iter().find(|b| b.number == number)
}

/// Verse 0 is allowed, for a chapter heading or superscription.
pub fn make(book_number: i64, chapter: i64, verse: i64) -> Result<i64, String> {
    let b = book(book_number).ok_or_else(|| format!("verse: no book {book_number}"))?;
    if chapter < 1 || chapter > b.chapters {
        return Err(format!("verse: {} has no chapter {chapter}", b.name));
    }
    if !(0..=crate::verse::END_OF_CHAPTER).contains(&verse) {
        return Err(format!("verse: verse {verse} out of range"));
    }
    Ok(book_number * 1_000_000 + chapter * 1000 + verse)
}

/// "Romans 8:28"
pub fn format(id: i64) -> String {
    match book(id / 1_000_000) {
        Some(b) => format!("{} {}:{}", b.name, id / 1000 % 1000, id % 1000),
        None => id.to_string(),
    }
}

pub const HEBREW: &str = "hebrew";

/// (book, chapter, from, to, hebrew chapter, hebrew verse): English verses chapter:from..to are
/// those Hebrew verses onward, as englishToHebrew in internal/verse.
#[rustfmt::skip]
const SHIFTS: [(i64, i64, i64, i64, i64, i64); 65] = [
    (1, 31, 55, 55, 32, 1),
    (1, 32, 1, 32, 32, 2),
    (2, 8, 1, 4, 7, 26),
    (2, 8, 5, 32, 8, 1),
    (2, 22, 1, 1, 21, 37),
    (2, 22, 2, 31, 22, 1),
    (3, 6, 1, 7, 5, 20),
    (3, 6, 8, 30, 6, 1),
    (4, 16, 36, 50, 17, 1),
    (4, 17, 1, 13, 17, 16),
    (5, 29, 1, 1, 28, 69),
    (5, 29, 2, 29, 29, 1),
    (10, 18, 33, 33, 19, 1),
    (10, 19, 1, 43, 19, 2),
    (11, 4, 21, 34, 5, 1),
    (11, 5, 1, 18, 5, 15),
    (13, 6, 1, 15, 5, 27),
    (13, 6, 16, 81, 6, 1),
    (16, 4, 1, 6, 3, 33),
    (16, 4, 7, 23, 4, 1),
    (18, 41, 1, 8, 40, 25),
    (18, 41, 9, 34, 41, 1),
    (21, 5, 1, 1, 4, 17),
    (21, 5, 2, 20, 5, 1),
    (22, 6, 13, 13, 7, 1),
    (22, 7, 1, 13, 7, 2),
    (23, 9, 1, 1, 8, 23),
    (23, 9, 2, 21, 9, 1),
    (26, 20, 45, 49, 21, 1),
    (26, 21, 1, 32, 21, 6),
    (27, 4, 1, 3, 3, 31),
    (27, 4, 4, 37, 4, 1),
    (27, 5, 31, 31, 6, 1),
    (27, 6, 1, 28, 6, 2),
    (28, 11, 12, 12, 12, 1),
    (28, 12, 1, 14, 12, 2),
    (28, 13, 16, 16, 14, 1),
    (28, 14, 1, 9, 14, 2),
    (29, 2, 28, 32, 3, 1),
    (29, 3, 1, 21, 4, 1),
    (32, 1, 17, 17, 2, 1),
    (32, 2, 1, 10, 2, 2),
    (33, 5, 1, 1, 4, 14),
    (33, 5, 2, 15, 5, 1),
    (38, 1, 18, 21, 2, 1),
    (38, 2, 1, 13, 2, 5),
    (39, 4, 1, 6, 3, 19),
    (5, 12, 32, 32, 13, 1),
    (5, 13, 1, 18, 13, 2),
    (5, 22, 30, 30, 23, 1),
    (5, 23, 1, 25, 23, 2),
    (9, 23, 29, 29, 24, 1),
    (9, 24, 1, 22, 24, 2),
    (12, 11, 21, 21, 12, 1),
    (12, 12, 1, 21, 12, 2),
    (14, 1, 18, 18, 2, 1),
    (14, 2, 1, 18, 2, 2),
    (14, 14, 1, 1, 13, 23),
    (14, 14, 2, 15, 14, 1),
    (24, 9, 1, 1, 8, 23),
    (24, 9, 2, 26, 9, 1),
    (28, 1, 10, 11, 2, 1),
    (28, 2, 1, 23, 2, 3),
    (34, 1, 15, 15, 2, 1),
    (34, 2, 1, 13, 2, 2),
];

/// Maps a verse between the english and hebrew numberings; None for other systems.
pub fn convert(verse: i64, from: &str, to: &str) -> Option<i64> {
    let reverse = match (from, to) {
        _ if from == to => return Some(verse),
        ("english", HEBREW) => false,
        (HEBREW, "english") => true,
        _ => return None,
    };
    let (b, c, v) = (verse / 1_000_000, verse / 1000 % 1000, verse % 1000);
    for &(book, chapter, first, last, to_chapter, to_first) in &SHIFTS {
        let mut a = (chapter, first);
        let mut z = (to_chapter, to_first);
        if reverse {
            std::mem::swap(&mut a, &mut z);
        }
        if book == b && c == a.0 && v >= a.1 && v <= a.1 + (last - first) {
            return Some(b * 1_000_000 + z.0 * 1000 + z.1 + (v - a.1));
        }
    }
    Some(verse)
}

/// "Gen.1.1"
pub fn osis(id: i64) -> String {
    let name = book(id / 1_000_000).map_or("", |b| b.osis);
    format!("{name}.{}.{}", id / 1000 % 1000, id % 1000)
}

/// "Romans 8:28-30", "Romans 8", "Romans 8:28-9:2", as verse.Range.String.
pub fn format_range(start: i64, end: i64) -> String {
    let Some(b) = book(start / 1_000_000) else {
        return format!("{start}-{end}");
    };
    let (sc, sv) = (start / 1000 % 1000, start % 1000);
    let (ec, ev) = (end / 1000 % 1000, end % 1000);
    let whole = sv <= 1 && ev == crate::verse::END_OF_CHAPTER;
    if end / 1_000_000 != start / 1_000_000 {
        format!("{}-{}", format(start), format(end))
    } else if whole && sc == ec {
        format!("{} {sc}", b.name)
    } else if whole {
        format!("{} {sc}-{ec}", b.name)
    } else if start == end {
        format(start)
    } else if sc == ec {
        format!("{} {sc}:{sv}-{ev}", b.name)
    } else {
        format!("{} {sc}:{sv}-{ec}:{ev}", b.name)
    }
}

/// The first verse of a reference, as verse.Parse reads it.
pub fn parse_start(r: &str) -> Option<i64> {
    let r = r.trim().replace('–', "-");
    if r.matches('.').count() < 2 || r.contains([' ', ':']) {
        return crate::verse::parse(&r).map(|r| r.start);
    }
    let one = |s: &str| {
        let p: Vec<&str> = s.split('.').collect();
        let [name, c, v] = p[..] else { return None };
        let b = crate::verse::lookup(name)?;
        make(b.number, c.parse().ok()?, v.parse().ok()?).ok()
    };
    match r.split_once('-') {
        Some((a, z)) => {
            let (a, z) = (one(a)?, one(z)?);
            (z >= a).then_some(a)
        }
        None => one(&r),
    }
}
