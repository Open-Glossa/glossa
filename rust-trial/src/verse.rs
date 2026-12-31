//! Verse IDs (BBCCCVVV) and reference parsing, as internal/verse.
use crate::books::{BOOKS, Book};
use std::collections::HashMap;
use std::sync::LazyLock;

pub const END_OF_CHAPTER: i64 = 999;

#[derive(Clone, Copy)]
pub struct Range { pub start: i64, pub end: i64 }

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
    let f: String = s.chars().filter(|c| !matches!(c, ' ' | '.' | '_')).map(|c| c.to_ascii_lowercase()).collect();
    let low = s.to_ascii_lowercase();
    for (p, d) in [("iii", "3"), ("ii", "2"), ("iv", "4"), ("i", "1"), ("first", "1"), ("second", "2"), ("third", "3"), ("fourth", "4")] {
        if f.len() > p.len() && f.starts_with(p) && low.starts_with(p) && matches!(low.as_bytes().get(p.len()), Some(b' ' | b'.')) {
            return format!("{d}{}", &f[p.len()..]);
        }
    }
    f
}

pub fn lookup(name: &str) -> Option<&'static Book> { BY_NAME.get(&fold(name)).copied() }

fn make(b: &Book, c: i64, v: i64) -> Option<i64> {
    (c >= 1 && c <= b.chapters && (0..=END_OF_CHAPTER).contains(&v)).then(|| b.number * 1_000_000 + c * 1000 + v)
}

fn chapter_verse(b: &Book, s: &str) -> Option<(i64, i64)> {
    match s.split_once(':') {
        Some((c, v)) => Some((c.parse().ok()?, v.parse().ok()?)),
        None if b.chapters == 1 => Some((1, s.parse().ok()?)),
        None => Some((s.parse().ok()?, 0)),
    }
}

pub fn parse_numbers(b: &Book, nums: &str) -> Option<Range> {
    let (first, last) = match nums.split_once('-') { Some((a, z)) => (a, Some(z)), None => (nums, None) };
    let (sc, sv) = chapter_verse(b, first)?;
    let has_verse = first.contains(':') || b.chapters == 1;
    let mut r = if has_verse {
        let s = make(b, sc, sv)?;
        Range { start: s, end: s }
    } else {
        Range { start: make(b, sc, 1)?, end: make(b, sc, END_OF_CHAPTER)? }
    };
    let Some(last) = last else { return Some(r) };
    let (ec, ev) = if last.contains(':') { chapter_verse(b, last)? }
        else if has_verse { (sc, last.parse().ok()?) }
        else { (last.parse().ok()?, END_OF_CHAPTER) };
    r.end = make(b, ec, ev)?;
    (r.end >= r.start).then_some(r)
}

/// "Rom 8:28", "Romans 8:28-30", "Rom 8". (The OSIS form is left out of the trial.)
pub fn parse(s: &str) -> Option<Range> {
    let s = s.trim().replace('–', "-");
    let i = s.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, ':' | '-' | ' ')).len();
    let (name, nums) = (s[..i].trim(), s[i..].replace(' ', ""));
    parse_numbers(lookup(name)?, &nums)
}

pub fn format(r: Range) -> String {
    let b = &BOOKS[(r.start / 1_000_000 - 1) as usize];
    let (sc, sv, ec, ev) = (r.start / 1000 % 1000, r.start % 1000, r.end / 1000 % 1000, r.end % 1000);
    if sv <= 1 && ev == END_OF_CHAPTER {
        if sc == ec { format!("{} {sc}", b.name) } else { format!("{} {sc}-{ec}", b.name) }
    } else if r.start == r.end { format!("{} {sc}:{sv}", b.name) }
    else if sc == ec { format!("{} {sc}:{sv}-{ev}", b.name) }
    else { format!("{} {sc}:{sv}-{ec}:{ev}", b.name) }
}
