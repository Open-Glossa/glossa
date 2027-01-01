//! Bible references as internal/verse writes and reads them, with its error messages.
use crate::books::{BOOKS, Book};
use crate::verse::{self, END_OF_CHAPTER, Range};

pub fn book(number: i64) -> Option<&'static Book> {
    BOOKS.iter().find(|b| b.number == number)
}

pub fn make(b: &Book, chapter: i64, v: i64) -> Result<i64, String> {
    if chapter < 1 || chapter > b.chapters {
        return Err(format!("verse: {} has no chapter {chapter}", b.name));
    }
    if !(0..=END_OF_CHAPTER).contains(&v) {
        return Err(format!("verse: verse {v} out of range"));
    }
    Ok(b.number * 1_000_000 + chapter * 1000 + v)
}

pub fn parts(id: i64) -> (i64, i64, i64) {
    (id / 1_000_000, id / 1000 % 1000, id % 1000)
}

/// "Romans 8:28".
pub fn name(id: i64) -> String {
    let (b, c, v) = parts(id);
    match book(b) {
        Some(b) => format!("{} {c}:{v}", b.name),
        None => id.to_string(),
    }
}

/// "Rom.8.28".
pub fn osis(id: i64) -> String {
    let (b, c, v) = parts(id);
    format!("{}.{c}.{v}", book(b).map_or("", |b| b.osis))
}

/// "Romans 8:28", "Romans 8:28-30", "Romans 8", "Romans 8:28-9:2".
pub fn display(r: Range) -> String {
    let (start, sc, sv) = parts(r.start);
    let (end, ec, ev) = parts(r.end);
    let Some(b) = book(start) else {
        return format!("{}-{}", r.start, r.end);
    };
    if end != start {
        format!("{}-{}", name(r.start), name(r.end))
    } else if sv <= 1 && ev == END_OF_CHAPTER && sc == ec {
        format!("{} {sc}", b.name)
    } else if sv <= 1 && ev == END_OF_CHAPTER {
        format!("{} {sc}-{ec}", b.name)
    } else if r.start == r.end {
        name(r.start)
    } else if sc == ec {
        format!("{} {sc}:{sv}-{ev}", b.name)
    } else {
        format!("{} {sc}:{sv}-{ec}:{ev}", b.name)
    }
}

fn number(s: &str, what: &str) -> Result<i64, String> {
    s.parse().map_err(|_| format!("verse: bad {what} {s:?}"))
}

fn chapter_verse(b: &Book, s: &str) -> Result<(i64, i64), String> {
    let (c, v) = match s.split_once(':') {
        Some((c, v)) => (c, Some(v)),
        None => (s, None),
    };
    let c = number(c, "chapter")?;
    match v {
        Some(v) => Ok((c, number(v, "verse")?)),
        None if b.chapters == 1 => Ok((1, c)),
        None => Ok((c, 0)),
    }
}

fn numbers(b: &Book, nums: &str) -> Result<Range, String> {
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
    let Some(last) = last else { return Ok(r) };
    let bad = || format!("verse: bad range end {last:?}");
    let (ec, ev) = if last.contains(':') {
        chapter_verse(b, last).map_err(|_| bad())?
    } else if has_verse {
        (sc, last.parse().map_err(|_| bad())?)
    } else {
        (last.parse().map_err(|_| bad())?, END_OF_CHAPTER)
    };
    r.end = make(b, ec, ev)?;
    if r.end < r.start {
        return Err("verse: range ends before it starts".into());
    }
    Ok(r)
}

fn one_osis(s: &str) -> Result<i64, String> {
    let bad = || format!("verse: bad OSIS reference {s:?}");
    let p: Vec<&str> = s.split('.').collect();
    let [name, c, v] = p[..] else {
        return Err(bad());
    };
    let b = verse::lookup(name).ok_or_else(|| format!("verse: unknown book {name:?}"))?;
    let c = c.parse().map_err(|_| bad())?;
    let v = v.parse().map_err(|_| bad())?;
    make(b, c, v)
}

/// "Rom 8:28", "Romans 8:28-30", "Rom 8", "Ps 23-24", "Jude 5" or "Rom.8.28".
pub fn parse(reference: &str) -> Result<Range, String> {
    let s = reference.trim().replace('–', "-");
    if s.matches('.').count() >= 2 && !s.contains([' ', ':']) {
        let (a, z) = match s.split_once('-') {
            Some((a, z)) => (a, Some(z)),
            None => (s.as_str(), None),
        };
        let start = one_osis(a)?;
        let end = match z {
            Some(z) => one_osis(z)?,
            None => start,
        };
        if end < start {
            return Err("verse: range ends before it starts".into());
        }
        return Ok(Range { start, end });
    }
    let i = s
        .trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, ':' | '-' | ' '))
        .len();
    let (name, nums) = (s[..i].trim(), s[i..].replace(' ', ""));
    if name.is_empty() || nums.is_empty() {
        return Err(format!("verse: cannot read {s:?}"));
    }
    let b = verse::lookup(name).ok_or_else(|| format!("verse: unknown book {name:?}"))?;
    numbers(b, &nums)
}
