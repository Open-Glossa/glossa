//! The verses an appointed reading names (internal/lectionary).

use crate::verse::{self, Range};
use regex::Regex;
use std::sync::LazyLock;

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("pattern")
}

// Optional verses, in brackets: straight after the book's name, or among its verses.
static OPTIONAL_FIRST: LazyLock<Regex> =
    LazyLock::new(|| regex(r"([A-Za-z]\.?) *(?:\([^)]*\)|\[[^\]]*\])"));
static OPTIONAL: LazyLock<Regex> = LazyLock::new(|| regex(r"\([^)]*\)|\[[^\]]*\]"));
static HALF_VERSE: LazyLock<Regex> = LazyLock::new(|| regex(r"([0-9])[abc]"));
static AFTER_COLON: LazyLock<Regex> = LazyLock::new(|| regex(r":[ ,]+"));
// The book name a reading starts with, such as "1 Corinthians" or "Song of Songs".
static BOOK_NAME: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^((?:[1-3] )?[A-Za-z][A-Za-z ]*?)\.? +([0-9].*)$"));

/// The verses a reading names, such as "Psalm 80 or 80:1-7" or "Isaiah 1:1-9, 16-20". It takes
/// the first choice and leaves out verses in brackets. A reading it cannot follow gives nothing.
pub fn passages(text: &str) -> Vec<Range> {
    let text = text.replace(['–', '—'], "-");
    let text = text.split(" or ").next().unwrap_or_default();
    let text = OPTIONAL_FIRST.replace_all(text, "${1} ");
    let text = OPTIONAL.replace_all(&text, ",");
    let text = AFTER_COLON.replace_all(&text, ":");
    let mut out = Vec::new();
    let (mut book, mut chapter) = (String::new(), String::new());
    for part in text.split([',', ';']).filter(|p| !p.is_empty()) {
        let mut part = part.trim().to_string();
        if let Some(m) = BOOK_NAME.captures(&part) {
            book = m[1].to_string();
            chapter.clear();
            part = m[2].to_string();
        } else if book.is_empty() {
            return Vec::new();
        }
        // "16-20" after "1:1-9" means verses of the same chapter.
        if !part.split('-').next().unwrap_or_default().contains(':') && !chapter.is_empty() {
            part = format!("{chapter}:{part}");
        }
        // Half verses ("5a") are attached whole.
        let part = HALF_VERSE.replace_all(&part, "${1}");
        let Some(r) = verse::parse(&format!("{book} {part}")) else {
            return Vec::new();
        };
        if let Some((c, _)) = part.split_once(':') {
            let (first, last) = (r.start / 1000 % 1000, r.end / 1000 % 1000);
            chapter = if last != first {
                last.to_string()
            } else {
                c.to_string()
            };
        }
        out.push(r);
    }
    out
}
