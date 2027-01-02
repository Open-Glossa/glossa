//! Language tags and their English names, from the table languagesgen writes (languages.tsv).
use std::collections::HashMap;
use std::sync::LazyLock;

struct Code {
    tag: &'static str,
    base: &'static str,
    iso3: &'static str,
    name: &'static str,
}

static CODES: LazyLock<HashMap<&str, Code>> = LazyLock::new(|| {
    include_str!("languages.tsv")
        .lines()
        .filter_map(|line| {
            let mut f = line.split('\t');
            let code = f.next()?;
            let (tag, base) = (f.next()?, f.next()?);
            let (iso3, name) = (f.next()?, f.next()?);
            Some((
                code,
                Code {
                    tag,
                    base,
                    iso3,
                    name,
                },
            ))
        })
        .collect()
});

/// A BCP 47 tag in its usual form ("eng-us" is "en-US"), with its first subtag's row. None when
/// it is not a tag of a known language.
fn parse(code: &str) -> Option<(String, &'static Code)> {
    let mut parts = code.split(['-', '_']);
    let row = CODES.get(parts.next()?.to_ascii_lowercase().as_str())?;
    let mut tag = row.tag.to_string();
    let mut extension = false;
    for p in parts {
        if p.is_empty() || p.len() > 8 || !p.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        let alpha = p.bytes().all(|b| b.is_ascii_alphabetic());
        let lower = p.to_ascii_lowercase();
        let part = if extension {
            lower
        } else if p.len() == 1 {
            extension = true;
            lower
        } else if p.len() == 4 && alpha {
            lower[..1].to_ascii_uppercase() + &lower[1..]
        } else if p.len() == 2 && alpha || p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit()) {
            lower.to_ascii_uppercase()
        } else if p.len() >= 5 || p.len() == 4 && p.as_bytes()[0].is_ascii_digit() {
            lower
        } else {
            return None;
        };
        // A code can stand for a tag that already has the script or region.
        if !tag.split('-').any(|have| have == part) {
            tag.push('-');
            tag.push_str(&part);
        }
    }
    Some((tag, row))
}

/// The tag for a language code ("eng" becomes "en") and its name in English: `name` when the
/// source gave one.
pub fn describe(code: &str, name: &str) -> (String, String) {
    let given = name.trim();
    let Some((tag, row)) = parse(code.trim()) else {
        let name = if given.is_empty() {
            "Unknown language"
        } else {
            given
        };
        return ("und".into(), name.into());
    };
    let name = [given, row.name, &tag]
        .into_iter()
        .find(|n| !n.is_empty())
        .unwrap_or_default()
        .to_string();
    (tag, name)
}

/// A tag's base language in the two-letter form where there is one, and its three-letter code.
pub fn base(tag: &str) -> Option<(&'static str, &'static str)> {
    parse(tag)
        .map(|(_, row)| (row.base, row.iso3))
        .filter(|(base, _)| !base.is_empty())
}
