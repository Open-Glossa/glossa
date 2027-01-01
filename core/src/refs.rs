//! Bible citations in text, as internal/search/refs.go.
use crate::verse::{self, Range};
use regex::Regex;
use std::sync::LazyLock;

pub struct Citation {
    pub range: Range,
    /// Where the reference, with any list that follows it, is in the text, in bytes.
    pub start: usize,
    pub end: usize,
}

// (?-u:\b) and [0-9] keep Go's ASCII meaning.
static REF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
    r"(?-u:\b)((?:[1-4]|I{1,3}|IV|First|Second|Third)[ \t\n]?)?",
    r"([A-Z][a-z]{1,15}(?:[ \t\n]+of[ \t\n]+[A-Z][a-z]+)?)\.?[ \t\n]?",
    r"([0-9]{1,3}:[0-9]{1,3}(?:[ \t\n]?[-–][ \t\n]?[0-9]{1,3}(?::[0-9]{1,3})?)?)",
    r"((?:[ \t\n]?[,;][ \t\n]?[0-9]{1,3}(?::[0-9]{1,3})?(?:[ \t\n]?[-–][ \t\n]?[0-9]{1,3}(?::[0-9]{1,3})?)?(?-u:\b))*)")).unwrap()
});
static MORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"([,;])[ \t\n]?([0-9]{1,3}(?::[0-9]{1,3})?(?:[ \t\n]?[-–][ \t\n]?[0-9]{1,3}(?::[0-9]{1,3})?)?)").unwrap()
});

pub fn find(text: &str) -> Vec<Citation> {
    let mut out = vec![];
    // Every citation has a colon between digits; most passages have none.
    if !text.contains(':') {
        return out;
    }
    for m in REF.captures_iter(text) {
        let whole = m.get(0).expect("the match itself");
        let (num, name) = (m.get(1).map_or("", |x| x.as_str()), &m[2]);
        let book = verse::lookup(format!("{num} {name}").trim()).or_else(|| {
            if num.is_empty() {
                verse::lookup(name.split_once(" of ")?.1.trim())
            } else {
                None
            }
        });
        let Some(book) = book else { continue };
        let Some(r) = verse::parse(&format!("{} {}", book.osis, m[3].replace(' ', ""))) else {
            continue;
        };
        out.push(Citation {
            range: r,
            start: whole.start(),
            end: whole.end(),
        });
        let mut chapter = r.end / 1000 % 1000;
        for mm in MORE.captures_iter(m.get(4).map_or("", |x| x.as_str())) {
            let mut nums = mm[2].replace(' ', "");
            if !nums.contains(':') && &mm[1] == "," {
                nums = format!("{chapter}:{nums}")
            }
            if let Some(r) = verse::parse(&format!("{} {nums}", book.osis)) {
                chapter = r.end / 1000 % 1000;
                out.push(Citation {
                    range: r,
                    start: whole.start(),
                    end: whole.end(),
                });
            }
        }
    }
    out
}
