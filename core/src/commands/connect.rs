//! What the library keeps for connections and their syncs (internal/connect), and the line a sync ends with.

use super::plugins::{set_setting, setting};
use super::tx::Tx;
use super::{Res, params, stored};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

const SWITCH: &str = "connect.";
const ON_OPEN: &str = "connect.sync_on_open.";
const LAST: &str = "connect.sync_last.";

#[derive(Deserialize)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
struct Switch {
    id: String,
    on: bool,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Enabled {
    enabled: bool,
}

#[derive(Serialize, Deserialize)]
struct On {
    on: bool,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct At {
    at: i64,
}

/// What one sync did, as counts.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    name: String,
    checked: i64,
    updated_there: i64,
    updated_here: i64,
    conflicts: i64,
}

fn summary(o: &Outcome) -> String {
    let checked = o
        .checked
        .max(o.updated_there + o.updated_here + o.conflicts);
    let mut parts = Vec::new();
    if o.updated_there > 0 {
        parts.push(format!("{} updated there", o.updated_there));
    }
    if o.updated_here > 0 {
        parts.push(format!("{} updated here", o.updated_here));
    }
    if o.conflicts > 0 {
        let verb = if o.conflicts > 1 { "need" } else { "needs" };
        parts.push(format!("{} {verb} you", o.conflicts));
    }
    let what = if parts.is_empty() {
        "nothing had changed".to_string()
    } else {
        parts.join(", ")
    };
    format!("Synced {checked} with {}: {what}", o.name)
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        // Whether a connection is on. The answer is null for a saved value that cannot be read.
        "connect.switch.get" => {
            let Id { id } = params(p)?;
            let Some(raw) = setting(tx, &format!("{SWITCH}{id}"))? else {
                return Ok(false.into());
            };
            Ok(serde_json::from_str::<Enabled>(&raw).map_or(Json::Null, |v| v.enabled.into()))
        }
        "connect.switch.set" => {
            let Switch { id, on } = params(p)?;
            set_setting(
                tx,
                &format!("{SWITCH}{id}"),
                &stored(&Enabled { enabled: on })?,
            )?;
            Ok(Json::Null)
        }
        // The switch "Sync when OpenGlossa opens", or null when the person has not chosen.
        "connect.on_open.get" => {
            let Id { id } = params(p)?;
            let raw = setting(tx, &format!("{ON_OPEN}{id}"))?;
            Ok(raw
                .and_then(|r| serde_json::from_str::<On>(&r).ok())
                .map_or(Json::Null, |v| v.on.into()))
        }
        "connect.on_open.set" => {
            let Switch { id, on } = params(p)?;
            set_setting(tx, &format!("{ON_OPEN}{id}"), &stored(&On { on })?)?;
            Ok(Json::Null)
        }
        // When the last sync finished, in Unix milliseconds, or 0.
        "connect.last.get" => {
            let Id { id } = params(p)?;
            let raw = setting(tx, &format!("{LAST}{id}"))?.unwrap_or_default();
            Ok(serde_json::from_str::<At>(&raw)
                .unwrap_or_default()
                .at
                .into())
        }
        "connect.last.set" => {
            let Id { id } = params(p)?;
            let at = At { at: tx.ctx.now };
            set_setting(tx, &format!("{LAST}{id}"), &stored(&at)?)?;
            Ok(Json::Null)
        }
        "connect.summary" => Ok(json!(summary(&params(p)?))),
        _ => Err(format!("core: no command {name}").into()),
    }
}
