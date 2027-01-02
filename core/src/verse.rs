//! Verse IDs (BBCCCVVV) and reference parsing, as internal/verse.
use crate::books::{BOOKS, Book};
use std::collections::HashMap;
use std::sync::LazyLock;

pub const END_OF_CHAPTER: i64 = 999;

#[derive(Clone, Copy)]
pub struct Range {
    pub start: i64,
    pub end: i64,
}

static BY_NAME: LazyLock<HashMap<String, &'static Book>> = LazyLock::new(|| {
    let mut m = HashMap::new();
    for b in BOOKS {
        for n in [b.osis, b.name].iter().chain(b.aliases) {
            m.insert(fold(n), b);
        }
    }
    m
});

fn fold(s: &str) -> String {
    let f: String = s
        .chars()
        .filter(|c| !matches!(c, ' ' | '.' | '_'))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let low = s.to_ascii_lowercase();
    for (p, d) in [
        ("iii", "3"),
        ("ii", "2"),
        ("iv", "4"),
        ("i", "1"),
        ("first", "1"),
        ("second", "2"),
        ("third", "3"),
        ("fourth", "4"),
    ] {
        if f.len() > p.len()
            && f.starts_with(p)
            && low.starts_with(p)
            && matches!(low.as_bytes().get(p.len()), Some(b' ' | b'.'))
        {
            return format!("{d}{}", &f[p.len()..]);
        }
    }
    f
}

pub fn lookup(name: &str) -> Option<&'static Book> {
    BY_NAME.get(&fold(name)).copied()
}

pub fn make(b: &Book, c: i64, v: i64) -> Option<i64> {
    (c >= 1 && c <= b.chapters && (0..=END_OF_CHAPTER).contains(&v))
        .then(|| b.number * 1_000_000 + c * 1000 + v)
}

fn chapter_verse(b: &Book, s: &str) -> Option<(i64, i64)> {
    match s.split_once(':') {
        Some((c, v)) => Some((c.parse().ok()?, v.parse().ok()?)),
        None if b.chapters == 1 => Some((1, s.parse().ok()?)),
        None => Some((s.parse().ok()?, 0)),
    }
}

pub fn parse_numbers(b: &Book, nums: &str) -> Option<Range> {
    let (first, last) = match nums.split_once('-') {
        Some((a, z)) => (a, Some(z)),
        None => (nums, None),
    };
    let (sc, sv) = chapter_verse(b, first)?;
    let has_verse = first.contains(':') || b.chapters == 1;
    let mut r = if has_verse {
        let s = make(b, sc, sv)?;
        Range { start: s, end: s }
    } else {
        Range {
            start: make(b, sc, 1)?,
            end: make(b, sc, END_OF_CHAPTER)?,
        }
    };
    let Some(last) = last else { return Some(r) };
    let (ec, ev) = if last.contains(':') {
        chapter_verse(b, last)?
    } else if has_verse {
        (sc, last.parse().ok()?)
    } else {
        (last.parse().ok()?, END_OF_CHAPTER)
    };
    r.end = make(b, ec, ev)?;
    (r.end >= r.start).then_some(r)
}

/// "Rom 8:28", "Romans 8:28-30", "Rom 8".
pub fn parse(s: &str) -> Option<Range> {
    let s = s.trim().replace('–', "-");
    let i = s
        .trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, ':' | '-' | ' '))
        .len();
    let (name, nums) = (s[..i].trim(), s[i..].replace(' ', ""));
    parse_numbers(lookup(name)?, &nums)
}
/// A reference as verse.Parse reads it ("Rom 8:28", "Rom 8:28-9:2", "Ps 23-24", "Jude 5",
/// "Rom.8.28"), saying what is wrong when it cannot be read.
pub fn read_ref(s: &str) -> Result<Range, String> {
    let s = s.trim().replace('–', "-");
    if s.matches('.').count() >= 2 && !s.contains([' ', ':']) {
        return read_osis(&s);
    }
    let i = s
        .trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, ':' | '-' | ' '))
        .len();
    let (name, nums) = (s[..i].trim(), s[i..].replace(' ', ""));
    if name.is_empty() || nums.is_empty() {
        return Err(format!("verse: cannot read {s:?}"));
    }
    let b = lookup(name).ok_or_else(|| format!("verse: unknown book {name:?}"))?;
    read_numbers(b, &nums)
}

fn number(s: &str, what: &str) -> Result<i64, String> {
    s.parse().map_err(|_| format!("verse: bad {what} {s:?}"))
}

fn checked(b: &Book, c: i64, v: i64) -> Result<i64, String> {
    if c < 1 || c > b.chapters {
        return Err(format!("verse: {} has no chapter {c}", b.name));
    }
    make(b, c, v).ok_or_else(|| format!("verse: verse {v} out of range"))
}

fn read_chapter_verse(b: &Book, s: &str) -> Result<(i64, i64), String> {
    Ok(match s.split_once(':') {
        Some((c, v)) => (number(c, "chapter")?, number(v, "verse")?),
        None if b.chapters == 1 => (1, number(s, "chapter")?),
        None => (number(s, "chapter")?, 0),
    })
}

fn read_numbers(b: &Book, nums: &str) -> Result<Range, String> {
    let (first, last) = match nums.split_once('-') {
        Some((a, z)) => (a, Some(z)),
        None => (nums, None),
    };
    let (sc, sv) = read_chapter_verse(b, first)?;
    let has_verse = first.contains(':') || b.chapters == 1;
    let mut r = if has_verse {
        let start = checked(b, sc, sv)?;
        Range { start, end: start }
    } else {
        Range {
            start: checked(b, sc, 1)?,
            end: checked(b, sc, END_OF_CHAPTER)?,
        }
    };
    let Some(last) = last else { return Ok(r) };
    let bad = || format!("verse: bad range end {last:?}");
    let (ec, ev) = if last.contains(':') {
        read_chapter_verse(b, last).map_err(|_| bad())?
    } else if has_verse {
        (sc, last.parse().map_err(|_| bad())?)
    } else {
        (last.parse().map_err(|_| bad())?, END_OF_CHAPTER)
    };
    r.end = checked(b, ec, ev)?;
    if r.end < r.start {
        return Err("verse: range ends before it starts".into());
    }
    Ok(r)
}

fn read_osis(s: &str) -> Result<Range, String> {
    let one = |s: &str| {
        let bad = || format!("verse: bad OSIS reference {s:?}");
        let p: Vec<&str> = s.split('.').collect();
        let [name, c, v] = p[..] else {
            return Err(bad());
        };
        let b = lookup(name).ok_or_else(|| format!("verse: unknown book {name:?}"))?;
        let (c, v) = (c.parse().map_err(|_| bad())?, v.parse().map_err(|_| bad())?);
        checked(b, c, v)
    };
    let (first, last) = match s.split_once('-') {
        Some((a, z)) => (a, Some(z)),
        None => (s, None),
    };
    let start = one(first)?;
    let end = last.map_or(Ok(start), one)?;
    if end < start {
        return Err("verse: range ends before it starts".into());
    }
    Ok(Range { start, end })
}
