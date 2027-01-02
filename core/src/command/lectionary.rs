//! Hidden commands for internal/lectionary: what is taken from a plugin's answers about its
//! lectionaries and their readings. A plugin's answer is not trusted.

use super::{Call, Failure, Spec, hidden, params};
use serde::{Deserialize, Deserializer};
use serde_json::{Value as Json, json};

pub const COMMANDS: &[Spec] = &[
    hidden("core.lectionary.sources", sources),
    hidden("core.lectionary.days", days),
];

// Limits on what one plugin may send.
const MAX_SOURCES: usize = 200;
const MAX_DAYS: usize = 1600; // more than a year of a daily office with three services
const MAX_PER_DAY: usize = 40;
const MAX_TEXT: usize = 160;

/// A null is read as nothing said.
fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// One line of at most MAX_TEXT characters.
fn clip(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match s.char_indices().nth(MAX_TEXT) {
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
struct Show {
    #[serde(deserialize_with = "nullable")]
    plans: bool,
    #[serde(deserialize_with = "nullable")]
    reader: bool,
    #[serde(deserialize_with = "nullable")]
    sermons: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Listed {
    #[serde(deserialize_with = "nullable")]
    sources: Vec<Option<Offered>>,
    #[serde(deserialize_with = "nullable")]
    problem: String,
    #[serde(deserialize_with = "nullable")]
    show: Show,
}

#[derive(Deserialize)]
struct SourcesParams {
    reply: Json,
}

/// The lectionaries a plugin offers, where it wants them shown, and any problem it reports.
fn sources(_: &Call, p: Json) -> Result<Json, Failure> {
    let SourcesParams { reply } = params(p)?;
    let listed: Option<Listed> = params(reply)?;
    let listed = listed.unwrap_or_default();
    let found: Vec<Json> = listed
        .sources
        .into_iter()
        .take(MAX_SOURCES)
        .flatten()
        .filter(|s| !s.id.is_empty() && !s.name.is_empty())
        .map(|s| json!({"id": s.id, "name": clip(&s.name)}))
        .collect();
    Ok(json!({
        "sources": found,
        "problem": listed.problem,
        "plans": listed.show.plans,
        "reader": listed.show.reader,
        "sermons": listed.show.sermons,
    }))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SentDay {
    #[serde(deserialize_with = "nullable")]
    date: String,
    #[serde(deserialize_with = "nullable")]
    name: String,
    #[serde(deserialize_with = "nullable")]
    readings: Vec<Option<String>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Sent {
    #[serde(deserialize_with = "nullable")]
    days: Vec<Option<SentDay>>,
}

#[derive(Deserialize)]
struct DaysParams {
    reply: Json,
    from: String,
    to: String,
}

/// The days of a plugin's answer that were asked for, each with its readings and the verses they
/// name. A day with no name or nothing to read is left out.
fn days(_: &Call, p: Json) -> Result<Json, Failure> {
    let DaysParams { reply, from, to } = params(p)?;
    let sent: Option<Sent> = params(reply)?;
    let days: Vec<Json> = sent
        .unwrap_or_default()
        .days
        .into_iter()
        .flatten()
        .filter(|d| d.date >= from && d.date <= to && !d.name.is_empty() && !d.readings.is_empty())
        .take(MAX_DAYS)
        .map(|d| {
            let readings: Vec<Json> = d
                .readings
                .into_iter()
                .take(MAX_PER_DAY)
                .map(|text| {
                    let text = clip(&text.unwrap_or_default());
                    let passages: Vec<Json> = crate::lectionary::passages(&text)
                        .into_iter()
                        .map(|r| json!({"start": r.start, "end": r.end}))
                        .collect();
                    json!({"text": text, "passages": passages})
                })
                .collect();
            json!({"date": d.date, "name": clip(&d.name), "readings": readings})
        })
        .collect();
    Ok(Json::Array(days))
}
