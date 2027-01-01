//! sync.password.strength.

use super::{Call, Failure, Spec, params};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::collections::HashSet;

/// The shortest sync password accepted, in characters (MinPasswordLength in internal/sync).
const MIN_LENGTH: usize = 10;

pub const COMMANDS: &[Spec] = &[Spec::new(
    "sync.password.strength",
    "Rate a sync password: whether it is long enough, and a hint for choosing a better one. Sends nothing anywhere.",
    schema,
    result,
    strength,
)];

fn schema() -> Json {
    json!({"type": "object", "properties": {"password": {"type": "string",
        "description": "The password you are thinking of. It is not stored or sent."}},
        "required": ["password"]})
}

fn result() -> Json {
    json!({"type": "object", "properties": {
        "score": {"type": "integer", "description": "0 (too short) to 4 (strong)"},
        "ok": {"type": "boolean", "description": "Long enough to use"},
        "hint": {"type": "string"},
        "min_length": {"type": "integer"}}})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    password: String,
}

fn strength(_: &Call, p: Json) -> Result<Json, Failure> {
    let Params { password } = params(p)?;
    let (score, hint) = rate(&password);
    Ok(
        json!({"score": score, "ok": password.chars().count() >= MIN_LENGTH, "hint": hint,
        "min_length": MIN_LENGTH}),
    )
}

/// A rough guide for the person choosing, not a guarantee: length matters most.
fn rate(password: &str) -> (u8, String) {
    let n = password.chars().count();
    if n < MIN_LENGTH {
        let hint = format!("Too short: use at least {MIN_LENGTH} characters.");
        return (0, hint);
    }
    // Lower case, capitals, digits and anything else.
    let classes = [r"\p{Ll}", r"\p{Lu}", r"\p{Nd}", r"[^\p{Ll}\p{Lu}\p{Nd}]"]
        .iter()
        .filter(|class| Regex::new(class).is_ok_and(|re| re.is_match(password)))
        .count();
    let mut score = if n >= 20 || (n >= 16 && classes >= 3) {
        4
    } else if n >= 14 || (n >= 12 && classes >= 3) {
        3
    } else if n >= 12 || classes >= 3 {
        2
    } else {
        1
    };
    if password.chars().collect::<HashSet<_>>().len() < n / 3 {
        score = score.min(1); // mostly repeated characters
    }
    let hint = match score {
        1 => "Weak: a longer password, or a few random words, is much stronger.",
        2 => "Fair: longer is better. A phrase of several words works well.",
        3 => "Good.",
        _ => "Strong.",
    };
    (score, hint.into())
}
