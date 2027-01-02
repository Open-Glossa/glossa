//! The CSL-JSON of the sources OpenGlossa describes itself: a library book, from its catalogue
//! details, and an entry typed in by hand.

use super::markdown::normal_space;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};

/// A name as people type it: "Family, Given" or "Given Family". A name with no comma and one word,
/// or one that looks like an organisation, is kept whole.
pub fn name_of(s: &str) -> Value {
    let s = normal_space(s);
    if let Some((family, given)) = s.split_once(',') {
        return json!({"family": family.trim(), "given": given.trim()});
    }
    let parts: Vec<&str> = s.split(' ').filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 || s.contains(['&', '/']) {
        return json!({"literal": s});
    }
    let particle = |w: &str| {
        matches!(
            w.to_lowercase().as_str(),
            "van" | "von" | "de" | "der" | "den" | "du" | "la" | "le" | "di" | "da" | "del"
        )
    };
    let mut cut = parts.len() - 1;
    while cut > 1 && particle(parts[cut - 1]) {
        cut -= 1;
    }
    json!({"family": parts[cut..].join(" "), "given": parts[..cut].join(" ")})
}

fn null<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Person {
    name: String,
    role: String,
}

/// A library book as library.item describes it.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Book {
    title: String,
    subtitle: String,
    year: i64,
    publisher: String,
    series: String,
    series_no: String,
    isbn: String,
    language: String,
    #[serde(deserialize_with = "null")]
    people: Vec<Person>,
}

impl Book {
    pub fn csl(&self, key: &str) -> Value {
        let title = if self.subtitle.is_empty() {
            self.title.clone()
        } else {
            let stem = self.title.trim_end_matches([':', '.', ' ']);
            format!("{stem}: {}", self.subtitle)
        };
        let mut out = Map::new();
        out.insert("id".into(), key.into());
        out.insert("type".into(), "book".into());
        out.insert("title".into(), title.into());
        for role in ["author", "editor", "translator"] {
            let names: Vec<Value> = self
                .people
                .iter()
                .filter(|p| {
                    p.role.eq_ignore_ascii_case(role) || (role == "author" && p.role.is_empty())
                })
                .map(|p| name_of(&p.name))
                .collect();
            if !names.is_empty() {
                out.insert(role.into(), names.into());
            }
        }
        if self.year > 0 {
            out.insert("issued".into(), json!({"date-parts": [[self.year]]}));
        }
        for (k, v) in [
            ("publisher", &self.publisher),
            ("collection-title", &self.series),
            ("collection-number", &self.series_no),
            ("ISBN", &self.isbn),
            ("language", &self.language),
        ] {
            if !v.is_empty() {
                out.insert(k.into(), v.as_str().into());
            }
        }
        Value::Object(out)
    }
}

/// A source typed in by hand (cite.manual.save).
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Manual {
    #[serde(rename = "type")]
    kind: String,
    title: String,
    #[serde(deserialize_with = "null")]
    authors: Vec<String>,
    #[serde(deserialize_with = "null")]
    editors: Vec<String>,
    year: i64,
    publisher: String,
    place: String,
    container: String,
    volume: String,
    issue: String,
    pages: String,
    edition: String,
    url: String,
    doi: String,
}

impl Manual {
    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn csl(&self, key: &str) -> Value {
        let mut out = Map::new();
        out.insert("id".into(), key.into());
        let kind = match self.kind.as_str() {
            "" => "book",
            k => k,
        };
        out.insert("type".into(), kind.into());
        out.insert("title".into(), self.title.trim().into());
        for (role, typed) in [("author", &self.authors), ("editor", &self.editors)] {
            let names: Vec<Value> = typed
                .iter()
                .filter(|a| !a.trim().is_empty())
                .map(|a| name_of(a))
                .collect();
            if !names.is_empty() {
                out.insert(role.into(), names.into());
            }
        }
        if self.year > 0 {
            out.insert("issued".into(), json!({"date-parts": [[self.year]]}));
        }
        for (k, v) in [
            ("publisher", &self.publisher),
            ("publisher-place", &self.place),
            ("container-title", &self.container),
            ("volume", &self.volume),
            ("issue", &self.issue),
            ("page", &self.pages),
            ("edition", &self.edition),
            ("URL", &self.url),
            ("DOI", &self.doi),
        ] {
            if !v.trim().is_empty() {
                out.insert(k.into(), v.trim().into());
            }
        }
        Value::Object(out)
    }
}
