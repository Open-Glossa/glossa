//! In the Markdown a document is saved as, a citation is Pandoc-like, in square brackets:
//!
//! ```text
//! [@lib:01HX...]                      the source alone
//! [@lib:01HX..., p. 12]               with a locator (p., pp., ch., sec., v., para., fig., n., vol., col., l., art.)
//! [see @lib:01HX..., p. 12, for more] with words before and after
//! [-@lib:01HX...]                     without the author
//! [@bible:nrsv, Rom 8:28-30]          a Bible version: the passage is the locator
//! ```
//!
//! In the words before and after, a backslash, [ and ] are escaped with a backslash, and so is @
//! in the words before. A "[...]" followed by "(" is an ordinary link and is never read as a
//! citation. The editor (frontend/src/editor/markdown.ts) reads and writes the same form.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// One citation of one source, as it is written in a document.
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Cite {
    pub key: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub locator: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    pub suppress_author: bool,
    /// The footnote it is in, when the document has footnotes of its own.
    pub note: i64,
}

impl Cite {
    pub fn is_bible(&self) -> bool {
        self.key.starts_with("bible:")
    }
}

static CITE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^\[(?:((?:[^\[\]\\@]|\\.)+?) )?(-?)@",
        r"((?:lib|bible|zotero|manual):[A-Za-z0-9_.:-]*[A-Za-z0-9_])",
        r"(?:, ((?:[^\[\]\\]|\\.)*))?\]"
    ))
    .unwrap()
});

static LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(p|pp|ch|chap|sec|v|vv|para|fig|n|nn|vol|col|l|ll|art|§|¶)\.? (.+)$").unwrap()
});

fn label_of(token: &str) -> &'static str {
    match token {
        "p" | "pp" => "page",
        "ch" | "chap" => "chapter",
        "sec" | "§" => "section",
        "v" | "vv" => "verse",
        "para" | "¶" => "paragraph",
        "fig" => "figure",
        "n" | "nn" => "note",
        "vol" => "volume",
        "col" => "column",
        "l" | "ll" => "line",
        "art" => "article",
        _ => "",
    }
}

fn token_of(label: &str) -> &'static str {
    match label {
        "chapter" => "ch.",
        "section" => "sec.",
        "verse" => "v.",
        "paragraph" => "para.",
        "figure" => "fig.",
        "note" => "n.",
        "volume" => "vol.",
        "column" => "col.",
        "line" => "l.",
        "article" => "art.",
        _ => "p.",
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(chars.next().unwrap_or(c)),
            c => out.push(c),
        }
    }
    out
}

fn escape(s: &str, at: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '[' | ']') || (at && c == '@') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

pub fn normal_space(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Reads a citation at the start of s, and says how many bytes it took.
pub fn parse(s: &str) -> Option<(Cite, usize)> {
    let m = CITE.captures(s)?;
    let len = m[0].len();
    if s[len..].starts_with('(') {
        return None;
    }
    let group = |i: usize| unescape(m.get(i).map_or("", |g| g.as_str()));
    let mut c = Cite {
        key: m[3].to_string(),
        prefix: group(1),
        suppress_author: &m[2] == "-",
        ..Cite::default()
    };
    let tail = group(4);
    if tail.is_empty() {
        return Some((c, len));
    }
    let (first, rest) = tail.split_once(", ").unwrap_or((&tail, ""));
    if c.is_bible() {
        (c.locator, c.suffix) = (first.into(), rest.into());
    } else if let Some(l) = LABEL.captures(first) {
        c.label = label_of(&l[1]).into();
        (c.locator, c.suffix) = (l[2].into(), rest.into());
    } else {
        c.suffix = tail.clone();
    }
    Some((c, len))
}

/// Writes a citation as parse reads it.
pub fn format(c: &Cite) -> String {
    let mut out = String::from("[");
    if !c.prefix.is_empty() {
        out.push_str(&escape(&c.prefix, true));
        out.push(' ');
    }
    if c.suppress_author {
        out.push('-');
    }
    out.push('@');
    out.push_str(&c.key);
    let locator = normal_space(&c.locator).replace(", ", ",");
    if !locator.is_empty() {
        out.push_str(", ");
        if !c.is_bible() {
            let mut token = token_of(&c.label);
            if token == "p." && locator.contains(['-', '–', ',', '&']) {
                token = "pp.";
            }
            out.push_str(token);
            out.push(' ');
        }
        out.push_str(&escape(&locator, false));
    }
    if !c.suffix.is_empty() {
        out.push_str(", ");
        out.push_str(&escape(&c.suffix, false));
    }
    out.push(']');
    out
}

/// The citations in a Markdown text, in order.
pub fn extract(md: &str) -> Vec<Cite> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = md[from..].find('[') {
        let at = from + i;
        match parse(&md[at..]) {
            Some((c, len)) => {
                out.push(c);
                from = at + len;
            }
            None => from = at + 1,
        }
    }
    out
}
