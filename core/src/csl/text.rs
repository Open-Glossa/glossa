//! text-case, numbers and page ranges.
use super::chars::{contains_any, is_letter, is_lower, is_upper, to_lower, to_upper, upper};
use super::locale::{Locale, Term};
use super::rich::Rich;
use regex::Regex;
use std::sync::LazyLock;

// ---- text-case ----

const STOP_WORDS: [&str; 30] = [
    "a", "an", "and", "as", "at", "but", "by", "down", "for", "from", "in", "into", "nor", "of",
    "off", "on", "onto", "or", "out", "over", "so", "the", "till", "to", "up", "via", "with",
    "yet", "a", "an",
];

struct CaseState {
    /// nothing has been written yet
    first: bool,
    after_colon: bool,
    /// words in the whole text, for knowing the last
    words: usize,
    seen: usize,
}

pub fn apply_case(n: &mut Rich, mode: &str, english: bool) {
    let mut st = CaseState {
        first: true,
        after_colon: false,
        words: count_words(n),
        seen: 0,
    };
    case_walk(n, mode, english, &mut st);
}

fn count_words(n: &Rich) -> usize {
    n.text.split_whitespace().count() + n.kids.iter().map(count_words).sum::<usize>()
}

fn case_walk(n: &mut Rich, mode: &str, english: bool, st: &mut CaseState) {
    if n.no_case || n.variant == "small-caps" || !n.valign.is_empty() {
        if !n.is_empty() {
            st.first = false;
            st.seen += count_words(n);
        }
        return;
    }
    if !n.text.is_empty() {
        n.text = case_string(&n.text, mode, english, st);
    }
    for k in &mut n.kids {
        case_walk(k, mode, english, st);
    }
}

pub fn upper_first(s: &str) -> String {
    for (i, r) in s.char_indices() {
        if is_letter(r) {
            return format!("{}{}{}", &s[..i], upper(r), &s[i + r.len_utf8()..]);
        }
        if super::chars::is_digit(r) {
            break;
        }
    }
    s.to_string()
}

fn has_letter(s: &str) -> bool {
    s.chars().any(is_letter)
}

fn is_all_upper(s: &str) -> bool {
    has_letter(s) && s.chars().filter(|&r| is_letter(r)).all(is_upper)
}

fn case_string(s: &str, mode: &str, english: bool, st: &mut CaseState) -> String {
    match mode {
        "lowercase" => to_lower(s),
        "uppercase" => to_upper(s),
        "capitalize-first" if st.first && has_letter(s) => {
            st.first = false;
            upper_first(s)
        }
        "capitalize-all" => map_words(s, |w, _| upper_first(w)),
        "title" if english => title_case(s, st),
        "sentence" => sentence_case(s, st),
        _ => s.to_string(),
    }
}

/// Applies f to each space-separated word, keeping the spaces.
fn map_words(s: &str, mut f: impl FnMut(&str, usize) -> String) -> String {
    let mut b = String::new();
    let mut idx = 0;
    let mut start = None;
    for (i, r) in s.char_indices() {
        if r.is_whitespace() {
            if let Some(from) = start.take() {
                b.push_str(&f(&s[from..i], idx));
                idx += 1;
            }
            b.push(r);
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(from) = start {
        b.push_str(&f(&s[from..], idx));
    }
    b
}

/// Capitalises one word (or one part of a hyphenated one) for title case.
fn title_word(w: &str, stop: bool) -> String {
    let Some(r) = w.chars().next() else {
        return String::new();
    };
    let rest = &w[r.len_utf8()..];
    if rest.chars().any(is_upper) {
        return w.to_string(); // UK, iPad, McDonald: already capitalised on purpose
    }
    let bare = to_lower(w.trim_matches(|c| ".,;:!?()[]\"'“”‘’".contains(c)));
    if stop && STOP_WORDS.contains(&bare.as_str()) {
        return to_lower(w);
    }
    if !is_lower(r) && is_letter(r) && rest != to_lower(rest) {
        return w.to_string();
    }
    upper_first(w)
}

fn title_case(s: &str, st: &mut CaseState) -> String {
    map_words(s, |w, idx| {
        let first = st.first && idx == 0;
        let after = st.after_colon;
        let last = st.words > 0 && st.seen + 1 == st.words;
        st.seen += 1;
        st.first = false;
        st.after_colon = w.ends_with([':', '.', '?', '!']);
        let mut parts = split_dashes(w);
        let n = parts.len();
        for (i, p) in parts.iter_mut().enumerate() {
            if p.is_empty() || (contains_any(p, "-–—/") && p.len() == 1) {
                continue;
            }
            let mut stop = if !(first || after) && i == 0 && !last {
                true
            } else if i == 0 {
                false
            } else {
                !(first && i == 0) && !after || i > 0
            };
            if last && i == n - 1 {
                stop = false;
            }
            *p = title_word(p, stop);
        }
        parts.concat()
    })
}

/// Splits a word at hyphens, dashes and slashes, keeping them as parts.
fn split_dashes(w: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (i, r) in w.char_indices() {
        if matches!(r, '-' | '–' | '—' | '/') {
            parts.push(w[start..i].to_string());
            parts.push(r.to_string());
            start = i + r.len_utf8();
        }
    }
    parts.push(w[start..].to_string());
    parts
}

fn sentence_case(s: &str, st: &mut CaseState) -> String {
    let s = if is_all_upper(s) {
        to_lower(s)
    } else {
        s.to_string()
    };
    if st.first && has_letter(&s) {
        st.first = false;
        return upper_first(&s);
    }
    s
}

pub fn strip_periods_node(n: &mut Rich) {
    n.text = n.text.replace('.', "");
    for k in &mut n.kids {
        strip_periods_node(k);
    }
}

// ---- numbers ----

static NUM_TOKEN: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z]?[0-9]+[A-Za-z]?$").ok());
static ROMAN: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^(?i:m{0,3}(cm|cd|d?c{0,3})(xc|xl|l?x{0,3})(ix|iv|v?i{0,3}))$").ok()
});

/// The CSL is-numeric test: a number, or a list or range of them, each optionally carrying one
/// letter before or after.
pub fn is_numeric(s: &str) -> bool {
    let parts: Vec<&str> = s
        .split([',', '&', '-', '–'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    !parts.is_empty()
        && parts
            .iter()
            .all(|p| NUM_TOKEN.as_ref().is_some_and(|r| r.is_match(p)))
}

fn roman_numeral(mut n: i64) -> String {
    if n <= 0 || n >= 4000 {
        return n.to_string();
    }
    let vals = [1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1];
    let syms = [
        "m", "cm", "d", "cd", "c", "xc", "l", "xl", "x", "ix", "v", "iv", "i",
    ];
    let mut b = String::new();
    for (v, s) in vals.iter().zip(syms) {
        while n >= *v {
            b.push_str(s);
            n -= v;
        }
    }
    b
}

pub fn two_digits(n: i64) -> String {
    if n < 10 {
        format!("0{n}")
    } else {
        n.to_string()
    }
}

/// The ordinal term for n following the CSL rules for ordinal-NN terms.
pub fn ordinal_suffix(l: &Locale, n: i64, gender: &str) -> String {
    let find = |v: i64, wanted: &str| -> Option<&str> {
        let name = format!("ordinal-{}", two_digits(v));
        let mut fallback: Option<&Term> = None;
        for t in l.terms.get(&name).map_or(&[][..], Vec::as_slice) {
            if t.form != "long" {
                continue;
            }
            let m = match t.matches.as_str() {
                "" => default_match(&name),
                m => m,
            };
            if m != wanted {
                continue;
            }
            if t.gender_form == gender && !gender.is_empty() {
                return Some(&t.single);
            }
            if t.gender_form.is_empty() && fallback.is_none() {
                fallback = Some(t);
            }
        }
        fallback.map(|t| t.single.as_str())
    };
    if (0..100).contains(&n)
        && let Some(s) = find(n, "whole-number")
    {
        return s.into();
    }
    if let Some(s) = find(n % 100, "last-two-digits").or_else(|| find(n % 10, "last-digit")) {
        return s.into();
    }
    l.terms
        .get("ordinal")
        .and_then(|ts| {
            ts.iter()
                .find(|t| t.form == "long" && t.gender_form.is_empty())
        })
        .map_or(String::new(), |t| t.single.clone())
}

fn default_match(name: &str) -> &'static str {
    if name.len() == "ordinal-00".len() && name.as_bytes()["ordinal-".len()] != b'0' {
        "last-two-digits"
    } else {
        "last-digit"
    }
}

fn long_ordinal(l: &Locale, n: i64, gender: &str) -> String {
    if (1..=10).contains(&n) {
        let name = format!("long-ordinal-{}", two_digits(n));
        let found = l.terms.get(&name).and_then(|ts| {
            ts.iter()
                .find(|t| t.form == "long" && (t.gender_form == gender || t.gender_form.is_empty()))
        });
        if let Some(t) = found {
            return t.single.clone();
        }
    }
    format!("{n}{}", ordinal_suffix(l, n, gender))
}

/// A numeric value (or list/range of numbers) in the requested form.
pub fn format_number(l: &Locale, s: &str, form: &str, gender: &str) -> String {
    if form.is_empty() || form == "numeric" || !is_numeric(s) {
        return normalise_numbers(s);
    }
    let mut b = String::new();
    let mut rest = s;
    while !rest.is_empty() {
        let Some(i) = rest.find(|r: char| r.is_ascii_digit()) else {
            b.push_str(rest);
            break;
        };
        b.push_str(&rest[..i]);
        rest = &rest[i..];
        let j = rest
            .find(|r: char| !r.is_ascii_digit())
            .unwrap_or(rest.len());
        let digits = &rest[..j];
        let n: i64 = digits.parse().unwrap_or(i64::MAX);
        match form {
            "ordinal" => {
                b.push_str(digits);
                b.push_str(&ordinal_suffix(l, n, gender));
            }
            "long-ordinal" => b.push_str(&long_ordinal(l, n, gender)),
            "roman" => b.push_str(&roman_numeral(n)),
            _ => b.push_str(digits),
        }
        rest = &rest[j..];
    }
    normalise_numbers(&b)
}

/// Tidies the separators in a numeric list: ranges get an en dash.
fn normalise_numbers(s: &str) -> String {
    if !is_numeric(s) || !contains_any(s, ",&-–") {
        return s.to_string();
    }
    let mut b = String::new();
    for r in s.chars() {
        match r {
            ',' => b.push_str(", "),
            '&' => b.push_str(" & "),
            '-' => b.push('–'),
            ' ' => {}
            _ => b.push(r),
        }
    }
    b.replace(" ,", ",").replace("  ", " ")
}

// ---- page ranges ----

pub fn is_roman(s: &str) -> bool {
    !s.is_empty() && ROMAN.as_ref().is_some_and(|r| r.is_match(s))
}

/// Applies page-range-format to a page value: lists are split at commas and ampersands, ranges at
/// hyphens. Without a format a hyphen between two numbers is still shown as an en dash.
pub fn format_pages(s: &str, format: &str, delim: &str) -> String {
    let mut b = String::new();
    for piece in s.split_inclusive([',', '&']) {
        let (piece, sep) = match piece.strip_suffix([',', '&']) {
            Some(p) => (p, &piece[p.len()..]),
            None => (piece, ""),
        };
        let core = piece.trim();
        let lead = if core.is_empty() {
            piece
        } else {
            &piece[..piece.len() - piece.trim_start().len()]
        };
        b.push_str(lead);
        b.push_str(&format_range(core, format, delim));
        b.push_str(&piece[lead.len() + core.len()..]);
        b.push_str(sep);
    }
    b
}

pub fn split_range(p: &str) -> Option<(&str, &str)> {
    let mut escaped = false;
    for (i, c) in p.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '-' || c == '–' {
            return Some((p[..i].trim(), p[i + c.len_utf8()..].trim()));
        }
    }
    None
}

/// A page number's prefix and the final run of digits.
fn split_trail(s: &str) -> (&str, &str) {
    let i = s.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    s.split_at(i)
}

fn format_range(p: &str, format: &str, delim: &str) -> String {
    let unescaped = || p.replace('\\', "");
    let Some((a, b)) = split_range(p) else {
        return unescaped();
    };
    if a.is_empty() || b.is_empty() {
        return unescaped();
    }
    let (pa, na) = split_trail(a);
    let (pb, nb) = split_trail(b);
    if !na.is_empty() && !nb.is_empty() && pa == pb {
        return format!("{pa}{}", shorten(na, nb, format, delim, pa));
    }
    if is_roman(a) && is_roman(b) {
        return format!("{a}{delim}{b}");
    }
    format!("{}-{}", a.replace('\\', ""), b.replace('\\', ""))
}

fn shorten(a: &str, b: &str, format: &str, delim: &str, prefix: &str) -> String {
    let orig = b;
    let b = if b.len() < a.len() {
        format!("{}{b}", &a[..a.len() - b.len()])
    } else {
        b.to_string()
    };
    let na: i64 = a.parse().unwrap_or(i64::MAX);
    let nb: i64 = b.parse().unwrap_or(i64::MAX);
    if format.is_empty() || nb < na || (a.len() != b.len() && b.len() < a.len()) {
        return format!("{a}{delim}{prefix}{orig}");
    }
    let tail = match format {
        "minimal" => minimal_tail(a, &b, 1),
        "minimal-two" => minimal_tail(a, &b, 2),
        "chicago" | "chicago-15" | "chicago-16" => chicago_tail(a, &b, na),
        _ => return format!("{a}{delim}{prefix}{b}"),
    };
    format!("{a}{delim}{tail}")
}

/// The digits of b from the first one that differs from a, and at least min.
fn minimal_tail<'a>(a: &str, b: &'a str, min: usize) -> &'a str {
    if a.len() != b.len() {
        return b;
    }
    let same = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let keep = (b.len() - same).max(min).min(b.len());
    &b[b.len() - keep..]
}

fn chicago_tail<'a>(a: &str, b: &'a str, na: i64) -> &'a str {
    if na < 100 || na % 100 == 0 {
        return b;
    }
    if na % 100 < 10 {
        return minimal_tail(a, b, 1);
    }
    let t = minimal_tail(a, b, 2);
    if t.len() > 2 && a.len() <= 4 {
        return b;
    }
    t
}
