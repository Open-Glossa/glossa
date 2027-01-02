//! Hidden commands for internal/audio: which chapter is so many on from another, and what is taken
//! from a plugin's answers about its recordings. A plugin's answer is not trusted.

use super::{Call, Failure, Spec, hidden, params};
use crate::books::BOOKS;
use serde::{Deserialize, Deserializer};
use serde_json::{Value as Json, json};

pub const COMMANDS: &[Spec] = &[
    hidden("core.audio.step", step),
    hidden("core.audio.sources", sources),
    hidden("core.audio.chapter", chapter_reply),
];

// Limits on what one plugin may list.
const MAX_SOURCES: usize = 500;
const MAX_SOURCE_ID: usize = 100;
const MAX_NAME: usize = 120;
const MAX_CREDIT: usize = 600;

/// A null is read as nothing said.
fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// One line of at most max characters.
fn clip(s: &str, max: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match s.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &s[..end]),
        None => s,
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Offered {
    #[serde(deserialize_with = "nullable")]
    id: String,
    #[serde(deserialize_with = "nullable")]
    name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Listed {
    #[serde(deserialize_with = "nullable")]
    sources: Vec<Option<Offered>>,
    #[serde(deserialize_with = "nullable")]
    problem: String,
}

#[derive(Deserialize)]
struct SourcesParams {
    reply: Json,
}

/// The recordings a plugin lists, and what it said when it could not list them.
fn sources(_: &Call, p: Json) -> Result<Json, Failure> {
    let SourcesParams { reply } = params(p)?;
    let listed: Option<Listed> = params(reply)?;
    let listed = listed.unwrap_or_default();
    let found: Vec<Json> = listed
        .sources
        .into_iter()
        .take(MAX_SOURCES)
        .flatten()
        .filter(|s| !s.id.is_empty() && s.id.len() <= MAX_SOURCE_ID && !s.name.is_empty())
        .map(|s| json!({"id": s.id, "name": clip(&s.name, MAX_NAME)}))
        .collect();
    let problem = match listed.problem.as_str() {
        "" => String::new(),
        said => clip(said, MAX_CREDIT),
    };
    Ok(json!({"sources": found, "problem": problem}))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Recording {
    #[serde(deserialize_with = "nullable")]
    url: String,
    #[serde(deserialize_with = "nullable")]
    attribution: String,
}

#[derive(Deserialize)]
struct ChapterParams {
    reply: Json,
    #[serde(default, deserialize_with = "nullable")]
    hosts: Vec<String>,
}

/// The address a plugin gave for one chapter, checked. url is empty when it gave none, and refused
/// says why an address it gave is not one to play.
fn chapter_reply(_: &Call, p: Json) -> Result<Json, Failure> {
    let ChapterParams { reply, hosts } = params(p)?;
    let found: Option<Recording> = params(reply)?;
    let found = found.unwrap_or_default();
    if found.url.is_empty() {
        return Ok(json!({"url": ""}));
    }
    if let Err(refused) = check_address(&found.url, &hosts) {
        return Ok(json!({"url": found.url, "refused": refused}));
    }
    Ok(json!({"url": found.url, "attribution": clip(&found.attribution, MAX_CREDIT)}))
}

/// Allows only https, with no user name or port, on a host the plugin declared. It is stricter than
/// a URL parser: the host must be written as a plain name, so that the player, whatever it makes of
/// an odd address, can reach no other.
fn check_address(address: &str, hosts: &[String]) -> Result<(), String> {
    let plain = || "the recording's address is not a plain https address".to_string();
    if address.chars().any(|c| c.is_ascii_control()) {
        return Err(plain());
    }
    let (scheme, rest) = address.split_once("://").ok_or_else(plain)?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if !scheme.eq_ignore_ascii_case("https")
        || host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
    {
        return Err(plain());
    }
    let host = host.to_ascii_lowercase();
    let declared = hosts.iter().any(|allowed| match allowed.strip_prefix('*') {
        Some(suffix) => host.ends_with(suffix),
        None => host == *allowed,
    });
    if declared {
        Ok(())
    } else {
        Err(format!(
            "the recording is on {host}, which the plugin did not say it would use"
        ))
    }
}

#[derive(Deserialize)]
struct Params {
    book: i64,
    chapter: i64,
    step: i64,
}

/// A book's chapter count in English numbering (Book.chapters is the most in any numbering).
fn chapters(book: i64) -> i64 {
    let b = &BOOKS[book as usize - 1];
    match b.osis {
        "Ps" => 150,
        "Esth" => 10,
        "Dan" => 12,
        "Joel" => 3,
        "Mal" => 4,
        _ => b.chapters,
    }
}

/// Steps through the 66 books in order; the ends stay where they are.
fn step(_: &Call, p: Json) -> Result<Json, Failure> {
    let Params {
        mut book,
        mut chapter,
        step,
    } = params(p)?;
    if !(1..=66).contains(&book) {
        return Err(Failure::new("not_found", "there is no such recording"));
    }
    for _ in 0..step.max(0) {
        if chapter < chapters(book) {
            chapter += 1;
        } else if book < 66 {
            (book, chapter) = (book + 1, 1);
        } else {
            break;
        }
    }
    for _ in step.min(0)..0 {
        if chapter > 1 {
            chapter -= 1;
        } else if book > 1 {
            book -= 1;
            chapter = chapters(book);
        } else {
            break;
        }
    }
    if chapter > chapters(book) {
        let name = BOOKS[book as usize - 1].name;
        return Err(Failure::new(
            "not_found",
            format!("there is no recording of {name} {chapter}"),
        ));
    }
    Ok(json!({"book": book, "chapter": chapter}))
}
