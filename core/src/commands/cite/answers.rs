//! What a plugin that offers sources answers (the cite handler in docs/glossa.d.ts), read and
//! checked. Every item goes through sanitize before it is kept or drawn: fields OpenGlossa does
//! not know are dropped, text is cut to a sensible length, and an item that is too big, has no id
//! or no known-looking type is refused. internal/cite asks the plugin and hands the answer here.

use crate::commands::{Error, Res, params, stored};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json, json};

/// The most one item's JSON may be.
const MAX_ITEM: usize = 64 << 10;
/// Limits on a title, a publisher or a name, and on an abstract or a note.
const MAX_SHORT: usize = 2000;
const MAX_LONG: usize = 20000;
/// Names in one list.
const MAX_NAMES: usize = 200;
/// The most sources one answer may carry.
const MAX_PAGE: usize = 100;

const UNREADABLE: &str = "it answered in a way OpenGlossa could not read";

/// A person (family and given) or an organisation (literal).
#[derive(Default, Serialize)]
struct Name {
    #[serde(skip_serializing_if = "String::is_empty")]
    family: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    given: String,
    #[serde(rename = "dropping-particle", skip_serializing_if = "String::is_empty")]
    dropping: String,
    #[serde(
        rename = "non-dropping-particle",
        skip_serializing_if = "String::is_empty"
    )]
    non_dropping: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    suffix: String,
    #[serde(rename = "comma-suffix", skip_serializing_if = "std::ops::Not::not")]
    comma_suffix: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    literal: String,
}

/// A date as year, month and day with perhaps an end, or as free text.
#[derive(Default, Serialize)]
struct Date {
    #[serde(rename = "date-parts", skip_serializing_if = "Vec::is_empty")]
    parts: Vec<Vec<i64>>,
    #[serde(skip_serializing_if = "String::is_empty")]
    literal: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    circa: bool,
}

/// The item's field called name, whatever its case; null is the same as absent.
fn field<'a>(m: &'a Map<String, Json>, name: &str) -> Option<&'a Json> {
    m.get(name)
        .or_else(|| {
            m.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v)
        })
        .filter(|v| !v.is_null())
}

fn clip(s: &str, max: usize) -> String {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn wrong(name: &str) -> String {
    format!("csljson: {name} is not what it should be")
}

fn string(m: &Map<String, Json>, name: &str, max: usize) -> Result<String, String> {
    match field(m, name) {
        None => Ok(String::new()),
        Some(Json::String(s)) => Ok(clip(s, max)),
        Some(_) => Err(wrong(name)),
    }
}

/// A CSL "standard" or "number" variable, which may be text or a number.
fn text_or_number(m: &Map<String, Json>, name: &str) -> Result<String, String> {
    match field(m, name) {
        Some(Json::Number(n)) => Ok(clip(&n.to_string(), MAX_SHORT)),
        _ => string(m, name, MAX_SHORT),
    }
}

fn names(m: &Map<String, Json>, role: &str) -> Result<Vec<Name>, String> {
    let list = match field(m, role) {
        None => return Ok(Vec::new()),
        Some(Json::Array(list)) => list,
        Some(_) => return Err(wrong(role)),
    };
    let mut out = Vec::new();
    for n in list {
        let empty = Map::new();
        let n = match n {
            Json::Object(n) => n,
            Json::Null => &empty,
            _ => return Err(wrong(role)),
        };
        let name = Name {
            family: string(n, "family", MAX_SHORT)?,
            given: string(n, "given", MAX_SHORT)?,
            dropping: string(n, "dropping-particle", MAX_SHORT)?,
            non_dropping: string(n, "non-dropping-particle", MAX_SHORT)?,
            suffix: string(n, "suffix", MAX_SHORT)?,
            comma_suffix: match field(n, "comma-suffix") {
                None => false,
                Some(Json::Bool(b)) => *b,
                Some(_) => return Err(wrong("comma-suffix")),
            },
            literal: string(n, "literal", MAX_SHORT)?,
        };
        if out.len() < MAX_NAMES {
            out.push(name);
        }
    }
    Ok(out)
}

/// A part of a date: 2020 and "2020" alike, and 0 for what cannot be used.
fn part(v: &Json) -> i64 {
    v.as_i64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0)
}

fn date(m: &Map<String, Json>, name: &str) -> Result<Option<Date>, String> {
    let d = match field(m, name) {
        None => return Ok(None),
        Some(Json::Object(d)) => d,
        Some(_) => return Err(wrong(name)),
    };
    let mut literal = string(d, "literal", MAX_SHORT)?;
    if literal.is_empty() {
        literal = string(d, "raw", MAX_SHORT)?;
    } else {
        string(d, "raw", MAX_SHORT)?;
    }
    let circa = match field(d, "circa") {
        Some(Json::Bool(b)) => *b,
        Some(Json::Number(n)) => n.to_string() == "1",
        Some(Json::String(s)) => s == "true" || s == "1",
        _ => false,
    };
    // Year, then month and day when known; a second date ends a range.
    let mut dates = Vec::new();
    match field(d, "date-parts") {
        None => {}
        Some(Json::Array(list)) => {
            for p in list {
                let p = match p {
                    Json::Array(p) => p.as_slice(),
                    Json::Null => &[],
                    _ => return Err(wrong("date-parts")),
                };
                let at = |i: usize| p.get(i).map_or(0, part);
                dates.push((at(0), at(1), at(2)));
            }
        }
        Some(_) => return Err(wrong("date-parts")),
    }
    let mut out = Date {
        circa,
        ..Date::default()
    };
    for &(year, month, day) in dates.iter().take(2) {
        if year == 0 {
            break;
        }
        let mut p = vec![year];
        if month != 0 {
            p.push(month);
            if day != 0 {
                p.push(day);
            }
        }
        out.parts.push(p);
    }
    // Parts win over text.
    if out.parts.is_empty() {
        out.literal = literal;
    }
    Ok(Some(out))
}

const TEXTS: [&str; 6] = [
    "title",
    "title-short",
    "container-title",
    "container-title-short",
    "collection-title",
    "publisher",
];
const NUMBERS: [&str; 8] = [
    "edition",
    "volume",
    "issue",
    "number",
    "collection-number",
    "number-of-volumes",
    "page",
    "section",
];
const MORE_TEXTS: [&str; 14] = [
    "DOI",
    "ISBN",
    "ISSN",
    "URL",
    "abstract",
    "note",
    "language",
    "genre",
    "medium",
    "source",
    "archive",
    "archive_location",
    "event-title",
    "authority",
];
const ROLES: [&str; 7] = [
    "author",
    "editor",
    "translator",
    "collection-editor",
    "container-author",
    "director",
    "interviewer",
];
const DATES: [&str; 5] = [
    "issued",
    "accessed",
    "submitted",
    "event-date",
    "original-date",
];

fn member<T: Serialize>(out: &mut Vec<String>, name: &str, v: &T) -> Result<(), String> {
    let v = stored(v).map_err(|e| e.message)?;
    out.push(format!("{}:{v}", json!(name)));
    Ok(())
}

/// One item from outside as the CSL-JSON text that is kept, under the id given, and its title.
/// The members are in the order kept copies have always been written in, so that one that has not
/// changed is not written again.
fn sanitize(raw: &Json, id: &str) -> Result<(String, String), String> {
    if raw.to_string().len() > MAX_ITEM {
        return Err(format!(
            "csljson: the item is bigger than {} KB",
            MAX_ITEM >> 10
        ));
    }
    let Json::Object(m) = raw else {
        return Err("csljson: the item is not an object".into());
    };
    let kind = string(m, "type", MAX_SHORT)?;
    let plain = |w: &str| !w.is_empty() && w.bytes().all(|c| c.is_ascii_lowercase());
    if string(m, "id", MAX_SHORT)?.is_empty() || kind.len() > 40 || !kind.split('-').all(plain) {
        return Err("csljson: the item has no id or no usable type".into());
    }
    let mut out = Vec::new();
    member(&mut out, "id", &id)?;
    member(&mut out, "type", &kind)?;
    let title = string(m, "title", MAX_SHORT)?.trim().to_string();
    for name in TEXTS {
        let v = match name {
            "title" => title.clone(),
            _ => string(m, name, MAX_SHORT)?,
        };
        if !v.is_empty() {
            member(&mut out, name, &v)?;
        }
    }
    for name in NUMBERS {
        let v = text_or_number(m, name)?;
        if !v.is_empty() {
            member(&mut out, name, &v)?;
        }
    }
    for name in MORE_TEXTS {
        let max = match name {
            "abstract" | "note" => MAX_LONG,
            _ => MAX_SHORT,
        };
        let v = string(m, name, max)?;
        if !v.is_empty() {
            member(&mut out, name, &v)?;
        }
    }
    for role in ROLES {
        let v = names(m, role)?;
        if !v.is_empty() {
            member(&mut out, role, &v)?;
        }
    }
    for name in DATES {
        if let Some(v) = date(m, name)? {
            member(&mut out, name, &v)?;
        }
    }
    Ok((format!("{{{}}}", out.join(",")), title))
}

/// A source's key as the plugin gives it.
fn is_key(key: &str) -> bool {
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let b = key.as_bytes();
    b.len() <= 64
        && b.first().is_some_and(|&c| word(c))
        && b.last().is_some_and(|&c| word(c))
        && b.iter().all(|&c| word(c) || c == b'.' || c == b'-')
}

/// What the plugin said about one source, checked.
fn entry(prefix: &str, key: &str, csl: &Json) -> Result<Json, String> {
    if !is_key(key) {
        return Err("it sent a source with a key OpenGlossa cannot use".into());
    }
    let (csl, title) = sanitize(csl, &format!("{prefix}:{key}"))?;
    Ok(json!({"key": key, "title": title, "csl": csl}))
}

#[derive(Default, Deserialize)]
struct Wire {
    key: Option<String>,
    #[serde(default)]
    csl: Json,
}

/// The parts of an answer, whichever the question was.
#[derive(Default, Deserialize)]
struct Answer {
    items: Option<Vec<Option<Wire>>>,
    total: Option<i64>,
    #[serde(rename = "nextStart")]
    next_start: Option<i64>,
    version: Option<i64>,
    via: Option<String>,
    #[serde(rename = "notModified")]
    not_modified: Option<bool>,
    #[serde(default)]
    csl: Json,
}

#[derive(Deserialize)]
struct Asked {
    prefix: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    raw: Json,
}

/// The first max sources of an answer that pass the check; the others are left out.
fn entries(prefix: &str, items: Option<Vec<Option<Wire>>>, max: usize) -> Vec<Json> {
    items
        .into_iter()
        .flatten()
        .take(max)
        .flatten()
        .filter_map(|w| entry(prefix, &w.key.unwrap_or_default(), &w.csl).ok())
        .collect()
}

fn one_line(s: &str, max: usize) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    words.join(" ").chars().take(max).collect()
}

pub fn run(name: &str, p: Json) -> Res {
    let p: Asked = params(p)?;
    let a: Answer = serde_json::from_value::<Option<Answer>>(p.raw)
        .map_err(|_| Error::from(UNREADABLE.to_string()))?
        .unwrap_or_default();
    let via = one_line(a.via.as_deref().unwrap_or_default(), 80);
    let version = a.version.unwrap_or(0);
    match name {
        "cite.answer.items" => Ok(json!({
            "entries": entries(&p.prefix, a.items, MAX_PAGE),
            "total": a.total.unwrap_or(-1),
            "next_start": a.next_start.unwrap_or(0),
            "version": version,
            "via": via,
        })),
        "cite.answer.item" => {
            let entry = entry(&p.prefix, &p.key, &a.csl).map_err(Error::from)?;
            Ok(json!({"entry": entry, "version": version}))
        }
        "cite.answer.changed" => Ok(json!({
            "not_modified": a.not_modified.unwrap_or(false),
            "entries": entries(&p.prefix, a.items, usize::MAX),
            "version": version,
            "via": via,
        })),
        _ => Err(Error::from(format!("core: no command {name}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(raw: Json) -> Result<Json, String> {
        sanitize(&raw, "zotero:x").map(|(text, _)| serde_json::from_str(&text).unwrap())
    }

    #[test]
    fn an_item_is_cut_down_to_what_is_known() {
        let big = "é".repeat(3000);
        let it = item(
            json!({"id": "x", "type": "book", "title": big, "abstract": big,
            "script": "<b>", "volume": 3, "doi": "10.1/x",
            "author": [{"family": "Moo", "extra": "y"}],
            "issued": {"date-parts": [["1996"], [1997, 6]]},
            "accessed": {"literal": "Spring 1999"}}),
        )
        .unwrap();
        assert_eq!(it["title"].as_str().unwrap().len(), MAX_SHORT);
        assert_eq!(it["abstract"].as_str().unwrap().len(), 6000);
        assert_eq!(it["id"], "zotero:x");
        assert_eq!(it["volume"], "3");
        assert_eq!(it["DOI"], "10.1/x");
        assert_eq!(it["author"], json!([{"family": "Moo"}]));
        assert_eq!(it["issued"], json!({"date-parts": [[1996], [1997, 6]]}));
        assert_eq!(it["accessed"], json!({"literal": "Spring 1999"}));
        assert!(it.get("script").is_none());
    }

    #[test]
    fn a_kept_copy_is_spelled_as_before() {
        let raw = json!({"id": "1", "type": "book", "title": " A <B> ", "page": 4,
            "author": [{"given": "J", "family": "Roe"}], "issued": {"date-parts": [[2001]]}});
        let (text, title) = sanitize(&raw, "zotero:x").unwrap();
        assert_eq!(title, "A <B>");
        assert_eq!(
            text,
            "{\"id\":\"zotero:x\",\"type\":\"book\",\"title\":\"A \\u003cB\\u003e\",\"page\":\"4\",\
             \"author\":[{\"family\":\"Roe\",\"given\":\"J\"}],\"issued\":{\"date-parts\":[[2001]]}}"
        );
    }

    #[test]
    fn bad_items_are_refused() {
        let many: Vec<Json> = (0..300).map(|_| json!({"family": "F"})).collect();
        let it = item(json!({"id": "x", "type": "book", "author": many})).unwrap();
        assert_eq!(it["author"].as_array().unwrap().len(), MAX_NAMES);
        for bad in [
            json!({"id": "", "type": "book"}),
            json!({"id": "x", "type": "<b>"}),
            json!({"id": "x"}),
            json!({"id": 1, "type": "book"}),
            json!({"id": "x", "type": "book", "title": 4}),
            json!([1]),
            json!({"id": "x", "type": "book", "title": "a".repeat(MAX_ITEM)}),
        ] {
            assert!(item(bad).is_err());
        }
        assert!(is_key("AB.C-1") && !is_key("-a") && !is_key("a/b") && !is_key(""));
    }
}
