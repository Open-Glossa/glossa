//! The Christian Classics Ethereal Library's title page, rights notes and addresses. Terms and
//! formats are in docs/sources/ccel.md.
use super::{Error, Work};
use html5gum::{Token, Tokenizer};
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

pub const BASE: &str = "https://ccel.org";
pub const INDEX: &str = "/index/title";
pub const MAX_INDEX: u64 = 16 << 20;

fn pattern(p: &str) -> Regex {
    Regex::new(p).expect("a fixed pattern")
}

static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"(?s)<p class="List2">(?-u:\s)*<a href="/ccel/([^"/]+)/([^"/]+)\.html">(.*?)</a>(.*?)</p>"#,
    )
});
static AUTHOR: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r#"(?s)<span class="authorName">(?-u:\s)*\(<a href="[^"]*">(.*?)</a>"#)
});
static TAG: LazyLock<Regex> = LazyLock::new(|| pattern(r"<[^>]*>"));
static RIGHTS: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?s)<DC\.Rights[^>]*>(.*?)</DC\.Rights>"));

/// The text of a piece of HTML: tags dropped, entities read, spaces single.
fn clean(html: &str) -> String {
    let bare = TAG.replace_all(html, " ").replace('<', "&lt;");
    let mut text = String::new();
    for token in Tokenizer::new(bare.as_str()).flatten() {
        if let Token::String(s) = token {
            text.push_str(&String::from_utf8_lossy(&s));
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Reads CCEL's "browse by title" page: one entry per book, the book's page
/// /ccel/<author>/<work>.html, its title, the author's name and a mark for classics. Entries that are
/// not single books (sections, translations of the site) are left out.
pub fn parse_index(page: &str) -> Vec<Work> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for m in ENTRY.captures_iter(page) {
        let (author, rest) = (&m[1], &m[4]);
        let id = format!("{author}/{}", &m[2]);
        let title = clean(&m[3]);
        if title.is_empty() || author == "bible" || !seen.insert(id.clone()) {
            continue;
        }
        out.push(Work {
            id,
            title,
            author: AUTHOR
                .captures(rest)
                .map_or(String::new(), |a| clean(&a[1])),
            language: String::new(),
            classic: rest.contains("(classic)"),
        });
    }
    out
}

pub fn kind_of(title: &str) -> &'static str {
    let t = title.to_lowercase();
    if t.contains("commentary") {
        "commentary"
    } else if ["dictionary", "encyclopedia", "lexicon"]
        .iter()
        .any(|w| t.contains(w))
    {
        "dictionary"
    } else {
        "book"
    }
}

/// The author and work of an id, both safe to put in an address.
pub fn split_id(id: &str) -> Option<(&str, &str)> {
    let good = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    };
    id.split_once('/').filter(|(a, w)| good(a) && good(w))
}

/// The folder CCEL files an author under; split_id has checked the name is ASCII.
fn initial(author: &str) -> String {
    author[..1].to_ascii_lowercase()
}

pub fn thml_url(base: &str, author: &str, work: &str) -> String {
    format!("{base}/ccel/{}/{author}/{work}.xml", initial(author))
}

/// Where CCEL keeps a book's EPUB.
pub fn epub_url(base: &str, author: &str, work: &str) -> String {
    format!(
        "{base}/ccel/{}/{author}/{work}/cache/{work}.epub",
        initial(author)
    )
}

/// The rights statement in the start of a ThML file, or nothing.
pub fn rights_in(thml: &str) -> String {
    RIGHTS
        .captures(thml)
        .map_or(String::new(), |m| clean(&m[1]))
}

pub fn require_public_domain(rights: &str) -> Result<(), Error> {
    let r = rights.to_lowercase();
    if r.contains("public domain")
        && !r.contains("not in the public domain")
        && !r.contains("not public domain")
    {
        return Ok(());
    }
    let why = if rights.is_empty() {
        "CCEL does not say this book is in the public domain".to_string()
    } else {
        format!("CCEL gives its rights as {rights:?}, not public domain")
    };
    Err(Error::coded(
        "not_public_domain",
        format!("{why}, so OpenGlossa will not download it."),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<ul><p class="List2"><a href="/ccel/calvin/institutes.html">Institutes of the Christian Religion
</a><span class="authorName">(<a href="/ccel/calvin">John Calvin</a>)</span><b>(classic)</b></p>
<p class="List2"><a href="/ccel/henry/mhc1.html">Matthew Henry&#039;s Commentary on the <i>Whole</i> Bible &amp; More
</a><span class="authorName">(<a href="/ccel/henry">Matthew Henry</a>)</span></p>
<p class="List2"><a href="/contrib/cn">Christian Classics Ethereal Library in Chinese</a></p>
<p class="List2"><a href="/ccel/bible/kjv.html">King James Version</a></p>
<p class="List2"><a href="/ccel/calvin/sermons/">Three Volumes of Sermons</a></p></ul>"#;

    #[test]
    fn index_lists_single_books() {
        let got = parse_index(PAGE);
        let ids: Vec<_> = got.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ids, ["calvin/institutes", "henry/mhc1"]);
        assert_eq!(got[0].title, "Institutes of the Christian Religion");
        assert_eq!(
            (got[0].author.as_str(), got[0].classic),
            ("John Calvin", true)
        );
        assert_eq!(
            got[1].title,
            "Matthew Henry's Commentary on the Whole Bible & More"
        );
        assert!(!got[1].classic);
        assert_eq!(kind_of(&got[1].title), "commentary");
        assert_eq!(kind_of(&got[0].title), "book");
        assert_eq!(kind_of("Easton's Bible Dictionary"), "dictionary");
    }

    #[test]
    fn only_public_domain_is_downloaded() {
        assert!(require_public_domain("Public Domain").is_ok());
        for rights in ["", "Copyright 1999.", "This is not in the public domain."] {
            assert!(require_public_domain(rights).is_err(), "{rights}");
        }
        assert!(split_id("calvin/institutes").is_some());
        for id in ["../etc", "a/b/c", "calvin", "é/x"] {
            assert!(split_id(id).is_none(), "{id}");
        }
    }
}
