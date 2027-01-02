//! Searching and counting the tagged words of a Bible's verses, for bible.grammar, bible.repeats
//! and bible.spread.
use super::builder::{norm_strong, strip_tags};
use super::module;
use super::morph::{self, Parsing};
use super::numbering;
use regex::Regex;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

/// A <w> element read from a verse's markup.
struct Word {
    attrs: HashMap<String, String>,
    text: String,
}

impl Word {
    fn attr(&self, name: &str) -> &str {
        self.attrs.get(name).map_or("", String::as_str)
    }
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

static WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<w(?: ([^>]*))?>(.*?)</w>").unwrap());
static ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"([a-z]+)="([^"]*)""#).unwrap());
/// The parts of a verse's markup that hold no words of the text: footnotes, cross-references and
/// headings.
static NOTES: LazyLock<[(&str, Regex); 3]> = LazyLock::new(|| {
    [("<f", "f"), ("<x", "x"), ("<h", "h")].map(|(open, t)| {
        let re = Regex::new(&format!(r"(?s)<{t}(?: [^>]*)?>.*?</{t}>")).unwrap();
        (open, re)
    })
});

/// The <w> words of a verse's markup, in order, leaving out those in notes and headings.
fn words_of(markup: &str) -> Vec<Word> {
    let mut markup = std::borrow::Cow::Borrowed(markup);
    for (open, re) in NOTES.iter() {
        if markup.contains(open) {
            markup = re.replace_all(&markup, "").into_owned().into();
        }
    }
    WORD.captures_iter(&markup)
        .map(|m| Word {
            text: unescape(&strip_tags(&m[2])).trim().to_string(),
            attrs: ATTR
                .captures_iter(m.get(1).map_or("", |x| x.as_str()))
                .map(|a| (a[1].to_string(), unescape(&a[2])))
                .collect(),
        })
        .collect()
}

/// Drops a letter suffix: H1254A becomes H1254.
fn base_strong(s: &str) -> &str {
    let t = s.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let number = t
        .strip_prefix(['H', 'G'])
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if number { t } else { s }
}

/// The base number of a value such as "strong:H07225a"; "" for other values.
fn base(s: &str) -> String {
    norm_strong(s).map_or(String::new(), |n| base_strong(&n).to_string())
}

static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{Mn}$").unwrap());

/// A lookup key: lower case, without accents or vowel points.
pub(super) fn fold(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .nfd()
        // Only non-spacing marks, as the Go side folds the words it searches for.
        .filter(|c| !MARK.is_match(c.encode_utf8(&mut [0; 4])))
        .nfc()
        .collect()
}

/// What one word must be.
#[derive(Deserialize)]
pub struct Query {
    /// Folded; "" when the word was given by number or not at all.
    lemma: String,
    /// Base Strong's numbers that are the word.
    strongs: HashSet<String>,
    want: Parsing,
    /// Where this word is, counted from the one before; unused on the first.
    #[serde(rename = "where")]
    place: String,
}

impl Query {
    fn word(&self) -> bool {
        !self.lemma.is_empty() || !self.strongs.is_empty()
    }

    fn same_word(&self, w: &Word, folded: &mut HashMap<String, String>) -> bool {
        if !self.lemma.is_empty() {
            let l = w.attr("l");
            let f = folded.entry(l.to_string()).or_insert_with(|| fold(l));
            if *f == self.lemma {
                return true;
            }
        }
        // Each of a tagged English word's numbers, and each part of a Hebrew word.
        w.attr("s")
            .split_whitespace()
            .chain(w.attr("p").split('/'))
            .any(|n| self.strongs.contains(&base(n)))
    }

    /// Where in a word the query fits: nowhere, the whole word (-1), or each part of it that does.
    fn parts(&self, w: &Word, folded: &mut HashMap<String, String>) -> Vec<i64> {
        if self.word() && !self.same_word(w, folded) {
            return Vec::new();
        }
        if self.want != Parsing::default() {
            return morph::parse(w.attr("m"))
                .iter()
                .enumerate()
                .filter(|(_, p)| p.fits(&self.want))
                .map(|(i, _)| i as i64)
                .collect();
        }
        // A number can be one part's: the article's, in a word that is the article and a noun.
        let out: Vec<i64> = w
            .attr("p")
            .split('/')
            .enumerate()
            .filter(|(_, n)| self.strongs.contains(&base(n)))
            .map(|(i, _)| i as i64)
            .collect();
        if out.is_empty() { vec![-1] } else { out }
    }
}

/// One place a word of the phrase can be: a word of the verse and, in a Hebrew word with prefixes
/// or suffixes, which part of it (-1 for the whole word).
#[derive(Clone, Copy)]
struct At {
    word: usize,
    part: i64,
}

/// Whether at may be the next word of a phrase, after those placed. Two words of a phrase share a
/// word of the text only when they are different parts of it.
fn follows(place: &str, at: At, placed: &[At]) -> bool {
    if placed
        .iter()
        .any(|p| p.word == at.word && (p.part < 0 || at.part < 0 || p.part == at.part))
    {
        return false;
    }
    let Some(prev) = placed.last() else {
        return true;
    };
    let later = at.word > prev.word || at.word == prev.word && at.part > prev.part;
    match place {
        "next" => later && at.word - prev.word <= 1,
        "near" => later && at.word - prev.word <= 5,
        "after" => later,
        _ => true,
    }
}

fn rest(t: usize, queries: &[Query], places: &[Vec<At>], placed: &mut Vec<At>) -> bool {
    if t == places.len() {
        return true;
    }
    for &at in &places[t] {
        if !follows(&queries[t].place, at, placed) {
            continue;
        }
        placed.push(at);
        if rest(t + 1, queries, places, placed) {
            return true;
        }
        placed.pop();
    }
    false
}

/// The words of a verse that make up the phrase, and how many times it is there.
fn find(
    queries: &[Query],
    words: &[Word],
    folded: &mut HashMap<String, String>,
) -> (Vec<bool>, i64) {
    let mut places = Vec::new();
    for q in queries {
        let mut at = Vec::new();
        for (i, w) in words.iter().enumerate() {
            at.extend(
                q.parts(w, folded)
                    .into_iter()
                    .map(|part| At { word: i, part }),
            );
        }
        if at.is_empty() {
            return (Vec::new(), 0);
        }
        places.push(at);
    }
    let (mut used, mut count) = (vec![false; words.len()], 0);
    let (mut placed, mut last) = (Vec::new(), None);
    for &at in places.first().into_iter().flatten() {
        if last == Some(at.word) {
            continue;
        }
        placed.clear();
        placed.push(at);
        if !rest(1, queries, &places, &mut placed) {
            continue;
        }
        last = Some(at.word);
        count += 1;
        for p in &placed {
            used[p.word] = true;
        }
    }
    (used, count)
}

/// Wraps the marked words of a verse in <mark></mark>, finding each word in the text in order. A
/// word the text does not have (one only the SBL edition has) is passed over.
fn mark(text: &str, words: &[Word], marked: &[bool]) -> String {
    let mut out = String::new();
    let (mut done, mut from) = (0, 0);
    for (w, &m) in words.iter().zip(marked) {
        let Some(at) = text[from..].find(&w.text).filter(|_| !w.text.is_empty()) else {
            continue;
        };
        let start = from + at;
        from = start + w.text.len();
        if m {
            out.push_str(&text[done..start]);
            out.push_str("<mark>");
            out.push_str(&w.text);
            out.push_str("</mark>");
            done = from;
        }
    }
    out.push_str(&text[done..]);
    out
}

#[derive(Serialize)]
pub struct GrammarWord {
    word: String,
    lemma: String,
    strong: String,
    morph: String,
    parsing: String,
    gloss: String,
}

#[derive(Serialize)]
pub struct GrammarHit {
    id: i64,
    #[serde(rename = "ref")]
    reference: String,
    text: String,
    snippet: String,
    words: Vec<GrammarWord>,
}

#[derive(Serialize, Default)]
pub struct Grammar {
    words: i64,
    verses: i64,
    /// Matching words by book number.
    books: BTreeMap<i64, i64>,
    hits: Vec<GrammarHit>,
}

/// Calls f with each verse overlapping start to end: its number, text and markup.
fn each_verse(
    handle: u64,
    start: i64,
    end: i64,
    mut f: impl FnMut(i64, &str, &str),
) -> Result<(), String> {
    module::get(handle)?.with(|c| {
        let fail = |e: rusqlite::Error| e.to_string();
        let mut s = c
            .prepare_cached(
                "SELECT id, text, markup FROM verses WHERE id <= ? AND end_id >= ? ORDER BY id",
            )
            .map_err(fail)?;
        let mut rows = s.query(params![end, start]).map_err(fail)?;
        while let Some(r) = rows.next().map_err(fail)? {
            let text = r.get_ref(1).map_err(fail)?.as_str();
            let markup = r.get_ref(2).map_err(fail)?.as_str();
            f(
                r.get(0).map_err(fail)?,
                text.map_err(|e| e.to_string())?,
                markup.map_err(|e| e.to_string())?,
            );
        }
        Ok(())
    })
}

/// The verses with the phrase, keeping up to limit of them; every match is counted.
pub fn grammar(
    handle: u64,
    queries: &[Query],
    start: i64,
    end: i64,
    limit: usize,
) -> Result<Grammar, String> {
    let mut out = Grammar::default();
    // Lemmas already folded: a text repeats them thousands of times.
    let mut folded = HashMap::new();
    each_verse(handle, start, end, |id, text, markup| {
        let words = words_of(markup);
        let (marked, count) = find(queries, &words, &mut folded);
        if count == 0 {
            return;
        }
        out.words += count;
        out.verses += 1;
        *out.books.entry(id / 1_000_000).or_default() += count;
        if out.hits.len() >= limit {
            return;
        }
        let found = words
            .iter()
            .zip(&marked)
            .filter(|(_, m)| **m)
            .map(|(w, _)| GrammarWord {
                word: w.text.clone(),
                lemma: w.attr("l").into(),
                strong: w.attr("s").into(),
                morph: w.attr("m").into(),
                parsing: morph::parse(w.attr("m"))
                    .iter()
                    .map(Parsing::said)
                    .collect::<Vec<_>>()
                    .join(" + "),
                gloss: w.attr("g").into(),
            })
            .collect();
        out.hits.push(GrammarHit {
            id,
            reference: numbering::format(id),
            text: text.into(),
            snippet: mark(text, &words, &marked),
            words: found,
        });
    })?;
    Ok(out)
}

/// The word itself within a tagged original word: a Hebrew word's prefixes and suffixes are set
/// aside.
#[derive(Serialize, Clone, Default)]
pub struct Lexeme {
    strong: String,
    lemma: String,
    translit: String,
    gloss: String,
    /// A noun, verb, adjective or adverb: a word that says something.
    content: bool,
}

fn lexeme(w: &Word) -> Lexeme {
    let strong = base(w.attr("s").split_whitespace().next().unwrap_or(""));
    let at = w
        .attr("p")
        .split('/')
        .position(|p| base(p) == strong)
        .unwrap_or(0);
    let part = |s: &str| s.split('/').nth(at).unwrap_or(s).trim().to_string();
    let mut content = false;
    let parts = morph::parse(w.attr("m"));
    // The verb "to be" comes back in nearly every passage and says nothing about its shape.
    if !parts.is_empty() && !strong.is_empty() && strong != "G1510" && strong != "H1961" {
        let pos = &parts[at.min(parts.len() - 1)].pos;
        content = matches!(pos.as_str(), "noun" | "verb" | "adjective" | "adverb");
    }
    Lexeme {
        lemma: w.attr("l").into(),
        translit: part(w.attr("t")).replace('.', ""),
        gloss: part(w.attr("g"))
            .trim_matches([' ', ',', '.', ';', ':', '!', '?', '·'])
            .into(),
        strong,
        content,
    }
}

/// A word of a verse as bible.repeats shows it.
#[derive(Serialize)]
pub struct Tagged {
    text: String,
    /// The gloss as the word carries it.
    gloss: String,
    lexeme: Lexeme,
}

/// The words of each verse of a passage.
#[derive(Serialize)]
pub struct Verse {
    id: i64,
    text: String,
    words: Vec<Tagged>,
}

pub fn lexemes(handle: u64, start: i64, end: i64) -> Result<Vec<Verse>, String> {
    let mut out = Vec::new();
    each_verse(handle, start, end, |id, text, markup| {
        out.push(Verse {
            id,
            text: text.into(),
            words: words_of(markup)
                .into_iter()
                .map(|w| Tagged {
                    lexeme: lexeme(&w),
                    gloss: w.attr("g").into(),
                    text: w.text,
                })
                .collect(),
        })
    })?;
    Ok(out)
}

/// How many times each of the words is used in each of the books.
pub fn count(
    handle: u64,
    books: &[i64],
    strongs: &HashSet<String>,
) -> Result<HashMap<String, i64>, String> {
    let mut out = HashMap::new();
    for &b in books {
        each_verse(handle, b * 1_000_000, b * 1_000_000 + 999_999, |_, _, m| {
            for w in words_of(m) {
                let strong = lexeme(&w).strong;
                if strongs.contains(&strong) {
                    *out.entry(strong).or_default() += 1;
                }
            }
        })?;
    }
    Ok(out)
}

/// A word that shares another's verses more often than chance would have it.
#[derive(Serialize)]
pub struct Companion {
    strong: String,
    lemma: String,
    translit: String,
    /// The English most often given to it where it stands.
    gloss: String,
    together: i64,
    verses: i64,
    #[serde(skip)]
    score: f64,
}

#[derive(Serialize, Default)]
pub struct Spread {
    lemma: String,
    count: i64,
    verses: i64,
    /// Times the word is used, and all the words, by book number.
    books: BTreeMap<i64, (i64, i64)>,
    companions: Vec<Companion>,
}

const MAX_COMPANIONS: usize = 12;

/// The numbers an original word answers to: its own and, for a Hebrew word, each part's.
fn answers(w: &Word, strong: &str) -> bool {
    std::iter::once(w.attr("s"))
        .chain(w.attr("p").split('/'))
        .any(|n| base(n) == strong)
}

pub fn spread(handle: u64, strong: &str, start: i64, end: i64) -> Result<Spread, String> {
    let mut out = Spread::default();
    let mut verses = 0i64;
    // Verses each content word is in, and of those, the ones with the word asked for.
    let mut within: HashMap<String, i64> = HashMap::new();
    let mut together: HashMap<String, i64> = HashMap::new();
    let mut info: HashMap<String, Lexeme> = HashMap::new();
    let mut english: HashMap<String, HashMap<String, i64>> = HashMap::new();
    each_verse(handle, start, end, |id, _, markup| {
        let words = words_of(markup);
        verses += 1;
        let mut found = 0;
        let mut here: Vec<Lexeme> = Vec::new();
        for w in &words {
            let l = lexeme(w);
            // A number can be a prefix's or an article's, so every part of the word is looked at.
            if answers(w, strong) {
                found += 1;
                if l.strong == strong {
                    out.lemma = l.lemma.clone();
                }
            }
            if l.content && l.strong != strong && !here.iter().any(|x| x.strong == l.strong) {
                if !l.gloss.is_empty() && !l.gloss.contains(['<', '[']) {
                    let said = english.entry(l.strong.clone()).or_default();
                    *said.entry(l.gloss.to_lowercase()).or_default() += 1;
                }
                here.push(l);
            }
        }
        let book = out.books.entry(id / 1_000_000).or_default();
        book.0 += found;
        book.1 += words.len() as i64;
        out.count += found;
        if found > 0 {
            out.verses += 1;
        }
        for l in here {
            *within.entry(l.strong.clone()).or_default() += 1;
            if found > 0 {
                *together.entry(l.strong.clone()).or_default() += 1;
            }
            info.insert(l.strong.clone(), l);
        }
    })?;
    for (s, &both) in &together {
        let expected = out.verses as f64 * within[s] as f64 / verses as f64;
        if both < 2 || both as f64 <= expected {
            continue;
        }
        let l = &info[s];
        let gloss = english.get(s).and_then(|said| {
            said.iter()
                .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        });
        out.companions.push(Companion {
            strong: s.clone(),
            lemma: l.lemma.clone(),
            translit: l.translit.clone(),
            gloss: gloss.map_or(String::new(), |g| g.0.clone()),
            together: both,
            verses: within[s],
            score: both as f64 * (both as f64 / expected).ln() - (both as f64 - expected),
        });
    }
    out.companions.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.strong.cmp(&b.strong))
    });
    out.companions.truncate(MAX_COMPANIONS);
    Ok(out)
}

/// One original-language word behind an English word.
#[derive(Serialize)]
pub struct Original {
    strong: String,
    text: String,
    translit: String,
    lemma: String,
    morph: String,
    gloss: String,
    /// 1-based position of the word in the original verse.
    order: usize,
}

/// A word of a verse, with the original words its Strong's numbers match.
#[derive(Serialize)]
pub struct Matched {
    attrs: HashMap<String, String>,
    originals: Vec<Original>,
}

#[derive(Deserialize)]
pub struct Pair {
    markup: String,
    /// The same verse in the original language, when its words are to be matched.
    original: Option<String>,
}

/// The numbers an original word answers to, each once.
fn keys(w: &Word) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in std::iter::once(w.attr("s")).chain(w.attr("p").split('/')) {
        let n = base(n);
        if !n.is_empty() && !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// Pairs each English word's numbers with original words: the nth use of a number in the English
/// verse goes with the nth use in the original. Each word's originals are in the original's order.
fn pair(english: Vec<Word>, original: &[Word]) -> Vec<Matched> {
    let mut queues: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, w) in original.iter().enumerate() {
        for k in keys(w) {
            queues.entry(k).or_default().push(i);
        }
    }
    let mut used: HashMap<String, usize> = HashMap::new();
    english
        .into_iter()
        .map(|e| {
            let mut picked = BTreeMap::new();
            for k in e.attr("s").split_whitespace().map(base) {
                if k.is_empty() {
                    continue;
                }
                let nth = used.entry(k.clone()).or_default();
                let i = queues.get(&k).and_then(|q| q.get(*nth)).copied();
                *nth += 1;
                if let Some(i) = i {
                    picked.entry(i).or_insert(k);
                }
            }
            let originals = picked
                .into_iter()
                .map(|(i, strong)| {
                    let o = &original[i];
                    Original {
                        strong,
                        text: o.text.clone(),
                        translit: o.attr("t").into(),
                        lemma: o.attr("l").into(),
                        morph: o.attr("m").into(),
                        gloss: o.attr("g").into(),
                        order: i + 1,
                    }
                })
                .collect();
            Matched {
                attrs: e.attrs,
                originals,
            }
        })
        .collect()
}

/// The words of each verse's markup, matched with the original's where one is given.
pub fn words(verses: &[Pair]) -> Vec<Vec<Matched>> {
    verses
        .iter()
        .map(|v| {
            let original = v.original.as_deref().map(words_of).unwrap_or_default();
            pair(words_of(&v.markup), &original)
        })
        .collect()
}

/// How many words of the verses carry each Strong's number; a Hebrew word counts for its own
/// number and for each of its parts'.
pub fn strong_counts(handle: u64, start: i64, end: i64) -> Result<HashMap<String, i64>, String> {
    let mut out = HashMap::new();
    each_verse(handle, start, end, |_, _, markup| {
        for w in words_of(markup) {
            let numbers: HashSet<String> = w
                .attr("s")
                .split_whitespace()
                .chain(w.attr("p").split('/'))
                .map(base)
                .filter(|n| !n.is_empty())
                .collect();
            for n in numbers {
                *out.entry(n).or_default() += 1;
            }
        }
    })?;
    Ok(out)
}

static TAGGED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)<w s="([^"]*)"[^>]*>(.*?)</w>"#).unwrap());

/// A verse that has a Strong's number, and how each word tagged with it reads.
#[derive(Serialize)]
pub struct Rendered {
    pub(super) id: i64,
    pub(super) texts: Vec<String>,
}

/// The verses tagged with number, or with it and a letter suffix.
pub fn renderings(
    handle: u64,
    number: &str,
    start: i64,
    end: i64,
) -> Result<Vec<Rendered>, String> {
    module::get(handle)?.with(|c| {
        let fail = |e: rusqlite::Error| e.to_string();
        let mut s = c
            .prepare_cached(
                "SELECT DISTINCT v.id, v.markup FROM strongs s JOIN verses v ON v.id = s.verse_id
                 WHERE (s.number = ?1 OR s.number >= ?2 AND s.number < ?3) AND v.id <= ?4 AND v.end_id >= ?5
                 ORDER BY v.id",
            )
            .map_err(fail)?;
        let (low, high) = (format!("{number}A"), format!("{number}["));
        let rows = s
            .query_map(params![number, low, high, end, start], |r| {
                let markup: String = r.get(1)?;
                let texts = TAGGED
                    .captures_iter(&markup)
                    .filter(|m| {
                        m[1].split_whitespace()
                            .any(|n| n == number || base_strong(n) == number)
                    })
                    .map(|m| unescape(&strip_tags(&m[2])).trim().to_lowercase())
                    .collect();
                Ok(Rendered { id: r.get(0)?, texts })
            })
            .map_err(fail)?;
        rows.collect::<Result<_, _>>().map_err(fail)
    })
}
