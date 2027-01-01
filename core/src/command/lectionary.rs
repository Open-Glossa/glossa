//! core.lectionary.passages, for internal/lectionary.

use super::{Call, Failure, Spec, hidden, params};
use serde::Deserialize;
use serde_json::{Value as Json, json};

pub const COMMANDS: &[Spec] = &[hidden("core.lectionary.passages", passages)];

#[derive(Deserialize)]
struct Params {
    text: String,
}

fn passages(_: &Call, p: Json) -> Result<Json, Failure> {
    let Params { text } = params(p)?;
    Ok(crate::lectionary::passages(&text)
        .into_iter()
        .map(|r| json!({"start": r.start, "end": r.end}))
        .collect())
}
