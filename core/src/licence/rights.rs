//! Reading the licence a rights statement names, such as an EPUB's dc:rights or an OSIS <rights>.

use super::{BY_DEFAULT, CREATIVE_COMMONS, FROM_FILE, Licence, PERSONAL_PURCHASE, PUBLIC_DOMAIN};
use regex::{Captures, Regex};
use std::sync::LazyLock;

// (?-u:\b) keeps word boundaries ASCII ones, as the app has always matched them.
static URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)creativecommons\.org/(?:licenses|publicdomain)/([a-z-]+)(?:/([0-9]\.[0-9]))?")
        .expect("pattern")
});
static NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?-u:\b)CC[- ]?(0|BY(?:[- ](?:SA|NC|ND))*)(?:[- ]v?([0-9]\.[0-9]))?(?-u:\b)")
        .expect("pattern")
});
static WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)creative commons(?: licen[cs]e)?[:\t\n\x0c\r ]+(0|zero|BY(?:[- ](?:SA|NC|ND))*)(?:[- ]v?([0-9]\.[0-9]))?(?-u:\b)")
        .expect("pattern")
});

/// An SPDX ID such as CC-BY-SA-4.0 or CC0-1.0.
fn cc_id(m: &Captures) -> String {
    let kind = m[1].replace(' ', "-").to_uppercase();
    if kind == "0" || kind == "ZERO" {
        return "CC0-1.0".into();
    }
    match m.get(2) {
        Some(version) => format!("CC-{kind}-{}", version.as_str()),
        None => format!("CC-{kind}"),
    }
}

/// The licence a rights statement names, if it names one.
pub fn from_rights(rights: &str) -> Option<Licence> {
    let low = rights.to_lowercase();
    let (kind_of, spdx) = if rights.is_empty() {
        return None;
    } else if let Some(m) = URL.captures(rights) {
        match m[1].eq_ignore_ascii_case("mark") {
            true => (PUBLIC_DOMAIN, String::new()),
            false => (CREATIVE_COMMONS, cc_id(&m)),
        }
    } else if let Some(m) = NAME.captures(rights).or_else(|| WORDS.captures(rights)) {
        (CREATIVE_COMMONS, cc_id(&m))
    } else if low.contains("public domain") && !low.contains("not in the public domain") {
        (PUBLIC_DOMAIN, String::new())
    } else if low.contains("creative commons") {
        (CREATIVE_COMMONS, String::new())
    } else {
        return None;
    };
    let mut l = super::defaults(kind_of, &spdx).ok()?;
    l.origin = FROM_FILE.into();
    Some(l.with_ai_words(rights))
}

/// The licence of an item that states none: a personal copy with the usual limits.
pub fn default() -> Licence {
    let mut l = super::defaults(PERSONAL_PURCHASE, "").expect("a known type");
    l.origin = BY_DEFAULT.into();
    l
}

/// The licence a rights statement names, or the default.
pub fn detect(rights: &str) -> Licence {
    from_rights(rights).unwrap_or_else(|| default().with_ai_words(rights))
}
