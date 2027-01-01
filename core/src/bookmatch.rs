//! Matches a book, by its title, authors and abbreviation only, to items OpenGlossa already knows:
//! free texts in catalogues, or books in the library. From Logos and highlight import both use it.
//!
//! Only titles, authors and abbreviations from metadata are compared; nothing of a book's content
//! is read. A match is "certain" when the titles are the same once edition notes, small words and
//! accents are set aside, and "likely" when they are close or only the short name agrees.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

const CERTAIN: &str = "certain";
const LIKELY: &str = "likely";

/// One free text a catalogue offers, as much as matching needs (bookmatch.FreeItem).
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct FreeItem {
    #[serde(rename = "Source")]
    pub source: String,
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Abbreviation")]
    pub abbreviation: String,
    #[serde(rename = "About")]
    pub about: String,
    #[serde(rename = "Language")]
    pub language: String,
    /// bible, commentary, dictionary or book
    #[serde(rename = "Kind")]
    pub kind: String,
    #[serde(rename = "Installed")]
    pub installed: bool,
    /// The source's own record says the text is public domain.
    #[serde(rename = "PD")]
    pub pd: bool,
    #[serde(rename = "Size")]
    pub size: i64,
}

/// The part of a Logos book that matching uses (bookmatch.Book).
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Book {
    #[serde(rename = "Title")]
    pub title: String,
    #[serde(rename = "Abbreviation")]
    pub abbreviation: String,
    #[serde(rename = "Authors")]
    pub authors: String,
    #[serde(rename = "Type")]
    pub kind: String,
    /// Codes separated by commas.
    #[serde(rename = "Languages")]
    pub languages: String,
    #[serde(rename = "Published")]
    pub published: String,
    #[serde(rename = "Rights")]
    pub rights: String,
    #[serde(rename = "PublicDomain")]
    pub public_domain: bool,
}

/// A free copy for one book; item is its index in the items given.
#[derive(Serialize, Clone, Copy)]
pub struct Match {
    pub item: usize,
    pub confidence: &'static str,
    pub score: f64,
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("pattern")
}

/// "Vol. 2", "Volume III" and "Part 1": which volume a book is, not what it is called.
static VOLUME: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?-u:\b)(?:vol|volume|volumes|part|pt)(?-u:\b)\.?(?:(?-u:\s)*(?:[0-9]+|[ivxlc]+)(?-u:\b))?")
});
/// A four-digit year from 1000 to 2099.
static YEAR: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?-u:\b)(1[0-9]{3}|20[0-9]{2})(?-u:\b)"));
static LETTER_OR_DIGIT: LazyLock<Regex> = LazyLock::new(|| regex(r"^[\p{L}\p{Nd}]$"));
static LETTER: LazyLock<Regex> = LazyLock::new(|| regex(r"^\p{L}$"));
static MARK: LazyLock<Regex> = LazyLock::new(|| regex(r"^\p{Mn}$"));

fn is(class: &Regex, c: char) -> bool {
    class.is_match(c.encode_utf8(&mut [0; 4]))
}

fn letter_or_digit(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphanumeric()
    } else {
        is(&LETTER_OR_DIGIT, c)
    }
}

const STOP_WORDS: &[&str] = &[
    "the", "a", "an", "of", "and", "with", "in", "on", "for", "to", "by", "its",
];
/// Words that describe an edition or its markup, not the work.
const NOISE_WORDS: &[&str] = &[
    "strongs", "strong", "numbers", "number", "edition", "ed", "complete", "text", "morphology",
    "ebook", "annotated",
];

/// Any volume mark written the same way, "volume 2", so "Vol. 2", "Volume II" and "Part 2" agree.
fn canonical_volume(m: &str) -> String {
    let n = m
        .trim()
        .trim_start_matches(|c: char| c.is_ascii_lowercase())
        .trim_matches(['.', ' ']);
    let roman = [
        "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii",
    ];
    let n = match roman.iter().position(|r| *r == n) {
        Some(i) => (i + 1).to_string(),
        None => n.to_string(),
    };
    format!(" volume {n} ")
}

/// The title before a colon: "Institutes: Book 1" gives "Institutes".
fn main_title(s: &str) -> &str {
    match s.find(':') {
        Some(i) if i > 0 => &s[..i],
        _ => s,
    }
}

fn nfd(s: &str) -> String {
    s.nfd().collect()
}

/// A title's lower-case words without accents, possessives, punctuation, text in brackets, small
/// words and edition noise.
pub fn words(s: &str) -> Vec<String> {
    let lower = nfd(s).to_lowercase();
    let s = VOLUME.replace_all(&lower, |c: &regex::Captures| canonical_volume(&c[0]));
    let runes: Vec<char> = s.chars().collect();
    let mut b = String::new();
    let mut depth = 0;
    let mut i = 0;
    while i < runes.len() {
        let r = runes[i];
        match r {
            _ if !r.is_ascii() && is(&MARK, r) => {}
            '(' | '[' => {
                depth += 1;
                b.push(' ');
            }
            ')' | ']' => {
                if depth > 0 {
                    depth -= 1;
                }
                b.push(' ');
            }
            _ if depth > 0 => {}
            // "Easton's" and "Eastons" are the same word; "'s" is dropped.
            '\'' | '’' | '‘' | '`' => {
                if runes.get(i + 1) == Some(&'s')
                    && runes.get(i + 2).is_none_or(|c| !is(&LETTER, *c))
                {
                    i += 1;
                }
            }
            _ if letter_or_digit(r) => b.push(r),
            _ => b.push(' '),
        }
        i += 1;
    }
    b.split_whitespace()
        .filter(|w| !STOP_WORDS.contains(w) && !NOISE_WORDS.contains(w) && !is_year(w))
        .map(str::to_string)
        .collect()
}

/// Only the letters and digits, in lower case.
fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| letter_or_digit(*c))
        .collect()
}

/// fold after taking accents apart, for comparing short names.
fn plain(s: &str) -> String {
    fold(&nfd(s))
}

fn is_year(w: &str) -> bool {
    w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit()) && matches!(w.as_bytes()[0], b'1' | b'2')
}

/// ws without the words that are the author's surname.
fn without<'a>(ws: &'a [String], sur: &str) -> Vec<&'a String> {
    ws.iter().filter(|w| plain(w) != sur).collect()
}

fn set<'a>(ws: &'a [String]) -> HashSet<&'a str> {
    ws.iter().map(String::as_str).collect()
}

/// Which kinds of free text a Logos resource type could be matched with. Types that are not texts
/// (media, courseware, datasets, journals) match nothing.
fn kinds_for(kind: &str) -> &'static [&'static str] {
    let t = kind.to_lowercase();
    if t.starts_with("text.monograph.bible") || t == "lbx.reverse-interlinear" {
        &["bible"]
    } else if t.contains(".commentary") {
        &["commentary"]
    } else if t.contains(".lexicon") || t.contains(".dictionary") || t.contains(".encyclopedia") {
        &["dictionary"]
    } else if t.starts_with("text.monograph")
        && !t.contains("courseware")
        && !t.contains("study-guide")
    {
        &["book"]
    } else {
        &[]
    }
}

struct Indexed<'a> {
    item: &'a FreeItem,
    words: Vec<String>,
    /// The words before a colon in the title.
    main_words: Vec<String>,
    abbr: String,
    years: Vec<String>,
    id_abbr: String,
    /// The words of the name and of the author or description.
    about: HashSet<String>,
    lang: String,
    /// The item's About names an author (CCEL's, Gutenberg's and the library's do; the
    /// catalogues' often hold a description instead, so no clash is judged for them).
    has_author: bool,
}

fn base_language(tag: &str) -> String {
    let tag = tag.to_lowercase();
    match tag.as_str() {
        "grc" | "gre" => "el".into(),
        "hbo" => "he".into(),
        _ => tag.split('-').next().unwrap_or_default().into(),
    }
}

/// The family names of the authors, whichever way round they are written: "Barnes, Albert",
/// "C. H. Spurgeon" and "Augustine of Hippo" give "barnes", "spurgeon" and "augustine".
pub fn surnames(authors: &str) -> Vec<String> {
    let mut out = Vec::new();
    for a in authors.split(['\t', ';']).filter(|a| !a.is_empty()) {
        let a = a.trim();
        let lower;
        let last = match a.split_once(',') {
            Some((last, _)) => last,
            None => {
                lower = a.to_lowercase();
                let name = lower.split_once(" of ").map_or(a, |(before, _)| before);
                name.split_whitespace().last().unwrap_or(name)
            }
        };
        let p = plain(last);
        if p.len() >= 3 {
            out.push(p);
        }
    }
    out
}

fn years(s: &str) -> Vec<String> {
    YEAR.find_iter(s).map(|m| m.as_str().to_string()).collect()
}

/// The latest year the Logos record gives: its publication date, and the date in its copyright
/// note when that note claims a copyright. 0 when it gives none.
pub fn book_year(b: &Book) -> i64 {
    let mut all = years(&b.published);
    if !b.public_domain {
        all.extend(years(&b.rights));
    }
    all.iter().filter_map(|y| y.parse().ok()).max().unwrap_or(0)
}

/// The year after which a book that Logos does not call public domain is taken to be modern.
const MODERN_YEAR: i64 = 1930;

/// The first of the surnames that is among the words.
fn has_surname<'a>(words: &HashSet<String>, surs: &'a [String]) -> Option<&'a str> {
    surs.iter()
        .find(|x| {
            words.contains(*x) || x.split('-').any(|p| p.len() >= 3 && words.contains(p))
        })
        .map(String::as_str)
}

/// The order the sources are preferred in when the same work is in more than one: the library,
/// CCEL (its markup is best for theology), Project Gutenberg, then the Bible modules.
fn source_rank(source: &str) -> u8 {
    match source {
        "library" => 0,
        "ccel" => 1,
        "gutenberg" => 2,
        _ => 3,
    }
}

fn better(items: &[FreeItem], a: &Match, b: &Match) -> Ordering {
    let (x, y) = (&items[a.item], &items[b.item]);
    (a.confidence != CERTAIN)
        .cmp(&(b.confidence != CERTAIN))
        .then_with(|| b.score.total_cmp(&a.score))
        .then_with(|| format!("{}/{}", x.source, x.id).cmp(&format!("{}/{}", y.source, y.id)))
}

/// Matches of different sources: a certain match before a possible one, then the source order,
/// then the score.
fn preferred(items: &[FreeItem], a: &Match, b: &Match) -> Ordering {
    (a.confidence != CERTAIN)
        .cmp(&(b.confidence != CERTAIN))
        .then_with(|| {
            source_rank(&items[a.item].source).cmp(&source_rank(&items[b.item].source))
        })
        .then_with(|| better(items, a, b))
}

/// What is read once from a book before it is scored against items.
struct Wanted {
    words: Vec<String>,
    main_words: Vec<String>,
    abbr: String,
    surnames: Vec<String>,
    volume: bool,
    years: Vec<String>,
}

fn score(it: &Indexed, w: &Wanted) -> Option<(&'static str, f64)> {
    let (tw, ts, theirs) = (&w.words, set(&w.words), set(&it.words));
    let shared = ts.intersection(&theirs).count();
    let union = ts.len() + theirs.len() - shared;
    let subset = shared == ts.len() || shared == theirs.len();
    let jac = if union > 0 {
        shared as f64 / union as f64
    } else {
        0.0
    };
    let abbr_hit = !w.abbr.is_empty() && (it.abbr == w.abbr || it.id_abbr == w.abbr);
    let sur = has_surname(&it.about, &w.surnames);
    let sur_hit = sur.is_some();
    // Both sides name an author and they differ: the same words in the title are another book.
    if !w.surnames.is_empty() && it.has_author && !sur_hit {
        return None;
    }
    // With an author on the free side but none agreed, only a long, close title is worth showing.
    if it.has_author && !sur_hit && tw.len() < 3 {
        return None;
    }
    // A year in both titles that is not the same year means another edition.
    let year_hit = w.years.iter().any(|y| it.years.contains(y));
    let year_clash = !w.years.is_empty() && !it.years.is_empty() && !year_hit;
    let mut exact = !tw.is_empty() && (tw == &it.words || (tw.len() == it.words.len() && shared == tw.len()));
    // The same title once the subtitle after the colon is set aside.
    if !exact && w.main_words.len() >= 2 && w.main_words == it.main_words {
        exact = true;
    }
    // "Calvin's Institutes" and "Institutes" by Calvin are the same once the name is set aside.
    if !exact && let Some(sur) = sur {
        let (a, b) = (without(tw, sur), without(&it.words, sur));
        exact = a.len() >= 2 && a == b;
    }
    // Where the free side names an author, a certain match needs the author to agree too.
    let author_ok = !it.has_author || sur_hit;
    let fits = !w.volume && !year_clash;
    let mut score = jac;
    let confidence = if exact && (tw.len() >= 2 || sur_hit || abbr_hit) && fits && author_ok {
        CERTAIN
    } else if exact {
        LIKELY
    } else if abbr_hit && jac >= 0.5 && fits {
        score = jac + 0.5;
        CERTAIN
    } else if jac >= 0.75 || (subset && ts.len().min(theirs.len()) >= 2 && sur_hit) {
        LIKELY
    } else if abbr_hit && it.item.kind == "bible" {
        score = 0.1 + jac;
        LIKELY
    } else {
        return None;
    };
    if abbr_hit {
        score += 0.25;
    }
    if year_hit {
        score += 0.2;
    }
    if sur_hit {
        score += 0.1;
    }
    Some((confidence, score))
}

/// For each book that has one (by its index), the best free copy from each source, the
/// preferred first.
pub fn match_all(books: &[Book], items: &[FreeItem]) -> Vec<(usize, Vec<Match>)> {
    let indexed: Vec<Indexed> = items
        .iter()
        .map(|it| {
            let about = format!("{} {}", it.name, it.about);
            Indexed {
                item: it,
                words: words(&it.name),
                main_words: words(main_title(&it.name)),
                abbr: plain(&it.abbreviation),
                years: years(&it.name),
                id_abbr: plain(&it.id),
                about: words(&about).into_iter().collect(),
                lang: base_language(&it.language),
                has_author: matches!(it.source.as_str(), "ccel" | "gutenberg" | "library")
                    && !it.about.is_empty(),
            }
        })
        .collect();
    let mut by_word: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut by_abbr: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, e) in indexed.iter().enumerate() {
        for t in set(&e.words) {
            by_word.entry(t).or_default().push(i);
        }
        by_abbr.entry(&e.abbr).or_default().push(i);
        by_abbr.entry(&e.id_abbr).or_default().push(i);
    }

    let mut out = Vec::new();
    for (n, b) in books.iter().enumerate() {
        let kinds = kinds_for(&b.kind);
        if kinds.is_empty() || items.is_empty() {
            continue;
        }
        let w = Wanted {
            words: words(&b.title),
            main_words: words(main_title(&b.title)),
            abbr: plain(&b.abbreviation),
            surnames: surnames(&b.authors),
            volume: VOLUME.is_match(&b.title.to_lowercase()),
            years: years(&b.title),
        };
        let modern = !b.public_domain && book_year(b) > MODERN_YEAR;
        let langs: HashSet<String> = b
            .languages
            .split(',')
            .map(|l| base_language(l.trim()))
            .filter(|l| !l.is_empty())
            .collect();
        let mut candidates: HashSet<usize> = HashSet::new();
        for t in &w.words {
            candidates.extend(by_word.get(t.as_str()).into_iter().flatten());
        }
        if !w.abbr.is_empty() {
            candidates.extend(by_abbr.get(w.abbr.as_str()).into_iter().flatten());
        }
        let mut best: HashMap<&str, Match> = HashMap::new();
        for i in candidates {
            let it = &indexed[i];
            if it.item.kind != "any" && !kinds.contains(&it.item.kind.as_str()) {
                continue;
            }
            // A text in another language than the book's is another book.
            if !langs.is_empty() && !it.lang.is_empty() && !langs.contains(&it.lang) {
                continue;
            }
            let Some((confidence, score)) = score(it, &w) else {
                continue;
            };
            // A clearly modern work has a free copy only when the source itself says public domain
            // and the title and author agree. A book already in the library is never held back.
            if modern && it.item.source != "library" && !(it.item.pd && confidence == CERTAIN) {
                continue;
            }
            let m = Match {
                item: i,
                confidence,
                score,
            };
            best.entry(it.item.source.as_str())
                .and_modify(|cur| {
                    if better(items, &m, cur) == Ordering::Less {
                        *cur = m;
                    }
                })
                .or_insert(m);
        }
        if best.is_empty() {
            continue;
        }
        let mut matches: Vec<Match> = best.into_values().collect();
        matches.sort_by(|a, b| preferred(items, a, b));
        out.push((n, matches));
    }
    out
}
