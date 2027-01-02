//! Forgiving FTS5 queries, as internal/fuzzy.
use crate::extract::Res;
use rusqlite::{Connection, params};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const MAX_FORMS: usize = 24;
const MAX_SPELLING: usize = 4;
const SCAN_ROWS: usize = 50000;

pub fn words(q: &str) -> Vec<&str> {
    q.split(|c: char| !c.is_alphanumeric() && !is_combining_mark(c))
        .filter(|w| !w.is_empty())
        .collect()
}
fn quote(w: &str) -> String {
    format!("\"{}\"", w.replace('"', ""))
}
fn join(w: Vec<String>, mode: &str) -> String {
    w.join(if mode == "any" { " OR " } else { " AND " })
}

pub fn exact(q: &str, mode: &str) -> String {
    match mode {
        "fts" => q.to_string(),
        "phrase" => format!(
            "\"{}\"",
            q.replace('"', "")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        ),
        _ => join(words(q).into_iter().map(quote).collect(), mode),
    }
}

pub fn matching(c: &Connection, q: &str, mode: &str) -> Res<String> {
    matching_by(&mut |p, n| terms(c, p, n), q, mode)
}

/// matching for an index whose words are read another way.
pub fn matching_by<E>(
    terms: &mut dyn FnMut(&str, usize) -> Result<Vec<String>, E>,
    q: &str,
    mode: &str,
) -> Result<String, E> {
    if mode == "phrase" || mode == "fts" {
        return Ok(exact(q, mode));
    }
    let mut out = vec![];
    for w in words(q) {
        let t: Vec<String> = expand(terms, w)?.iter().map(|t| quote(t)).collect();
        out.push(format!("({})", t.join(" OR ")));
    }
    Ok(join(out, mode))
}

fn terms(c: &Connection, p: &str, n: usize) -> Res<Vec<String>> {
    let mut s = c
        .prepare_cached("SELECT term FROM vocab WHERE term >= ? AND term < ? LIMIT ?")
        .map_err(|e| e.to_string())?;
    let rows = s
        .query_map(params![p, format!("{p}\u{10FFFF}"), n as i64], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

fn prefix(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// The index words w stands for; terms(p, n) lists up to n of the index's words beginning with p.
pub fn expand<E>(
    terms: &mut dyn FnMut(&str, usize) -> Result<Vec<String>, E>,
    w: &str,
) -> Result<Vec<String>, E> {
    let folded: String = w.nfd().filter(|c| !is_combining_mark(*c)).nfc().collect();
    let w = folded
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    if w.is_empty() {
        return Ok(vec![w]);
    }
    let st = stem(&w);
    let mut out = vec![w.clone()];
    let mut known = false;
    for t in terms(&prefix(&st, st.chars().count()), MAX_FORMS * 8)? {
        if t == w {
            known = true
        } else if stem(&t) == st && out.len() < MAX_FORMS && !out.contains(&t) {
            out.push(t)
        }
    }
    let n = w.chars().count();
    if known || out.len() > 1 || n < 3 {
        return Ok(out);
    }
    for t in terms(&w, MAX_FORMS)? {
        if !out.contains(&t) {
            out.push(t)
        }
    }
    if out.len() > 1 || n < 4 {
        return Ok(out);
    }
    let (mut best, mut limit) = (vec![], if n >= 8 { 2 } else { 1 });
    for t in terms(&prefix(&w, 1), SCAN_ROWS)? {
        let d = distance(&w, &t, limit);
        if d > limit {
            continue;
        }
        if d < limit {
            best.clear();
            limit = d
        }
        best.push(t);
    }
    for t in best.into_iter().take(MAX_SPELLING) {
        if !out.contains(&t) {
            out.push(t)
        }
    }
    Ok(out)
}

fn stem(w: &str) -> String {
    let mut r: Vec<char> = w.chars().collect();
    for s in [
        "ings", "ing", "eth", "est", "edst", "ed", "es", "ers", "er", "s",
    ] {
        if s == "s" && (w.ends_with("ss") || w.ends_with("us") || w.ends_with("is")) {
            continue;
        }
        if r.len() as isize - s.len() as isize >= 3 && w.ends_with(s) {
            r.truncate(r.len() - s.len());
            break;
        }
    }
    if r.len() >= 4 && r[r.len() - 1] == 'e' {
        r.pop();
    }
    let n = r.len();
    if n >= 4 && r[n - 1] == r[n - 2] && !"aeiouls".contains(r[n - 1]) {
        r.pop();
    }
    r.into_iter().collect()
}

fn distance(a: &str, b: &str, limit: usize) -> usize {
    let (x, y): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if x.len().abs_diff(y.len()) > limit {
        return limit + 1;
    }
    let mut prev2 = vec![0; y.len() + 1];
    let mut prev: Vec<usize> = (0..=y.len()).collect();
    let mut cur = vec![0; y.len() + 1];
    for i in 1..=x.len() {
        cur[0] = i;
        let mut low = i;
        for j in 1..=y.len() {
            let cost = (x[i - 1] != y[j - 1]) as usize;
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && x[i - 1] == y[j - 2] && x[i - 2] == y[j - 1] {
                cur[j] = cur[j].min(prev2[j - 2] + 1)
            }
            low = low.min(cur[j]);
        }
        if low > limit {
            return limit + 1;
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[y.len()].min(limit + 1)
}
