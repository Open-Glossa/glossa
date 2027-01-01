//! core.atlas.*, for internal/atlas, which downloads the tables and opens atlas.db.

use super::{Call, Failure, Spec, hidden, params};
use crate::atlas;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

pub const COMMANDS: &[Spec] = &[
    hidden("core.atlas.build", build),
    hidden("core.atlas.counts", counts),
    hidden("core.atlas.events", events),
    hidden("core.atlas.find", find),
    hidden("core.atlas.show", show),
];

/// The database Go opened for this call.
fn database(call: &Call) -> Result<Connection, Failure> {
    let db = call
        .db
        .ok_or_else(|| Failure::new("failed", "the atlas is not open"))?;
    // SAFETY: Go holds the connection for the length of the call; from_handle does not close it.
    unsafe { Connection::from_handle(db) }.map_err(|e| Failure::new("failed", e.to_string()))
}

fn reply<T: Serialize>(r: Result<T, atlas::Error>) -> Result<Json, Failure> {
    match r {
        Ok(v) => Ok(json!(v)),
        Err(atlas::Error::NotFound) => Err(Failure::new("not_found", "not found")),
        Err(atlas::Error::Other(e)) => Err(Failure::new("failed", e)),
    }
}

#[derive(Deserialize)]
struct Build {
    dir: String,
}

fn build(call: &Call, p: Json) -> Result<Json, Failure> {
    let Build { dir } = params(p)?;
    reply(atlas::build(&database(call)?, &dir))
}

fn counts(call: &Call, _: Json) -> Result<Json, Failure> {
    reply(atlas::counts(&database(call)?))
}

fn events(call: &Call, p: Json) -> Result<Json, Failure> {
    reply(atlas::events(&database(call)?, &params(p)?))
}

fn find(call: &Call, p: Json) -> Result<Json, Failure> {
    reply(atlas::find(&database(call)?, &params(p)?))
}

#[derive(Deserialize)]
struct Show {
    id: String,
}

fn show(call: &Call, p: Json) -> Result<Json, Failure> {
    let Show { id } = params(p)?;
    reply(atlas::show(&database(call)?, &id))
}
