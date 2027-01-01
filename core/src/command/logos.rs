//! core.logos.*, for internal/logosimport, which copies the Logos data and writes what is read.

use super::{Call, Failure, Spec, hidden, params};
use crate::logos;
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::collections::HashMap;

pub const COMMANDS: &[Spec] = &[
    hidden("core.logos.read", read),
    hidden("core.logos.books", books),
    // The steps of reading, for their tests.
    hidden("core.logos.text", text),
    hidden("core.logos.ref", reference),
    hidden("core.logos.style", style),
    hidden("core.logos.rights", rights),
];

fn failed(e: String) -> Failure {
    Failure::new("failed", e)
}

#[derive(Deserialize)]
struct Files {
    files: HashMap<String, String>,
}

fn read(_: &Call, p: Json) -> Result<Json, Failure> {
    let Files { files } = params(p)?;
    Ok(json!(logos::read(&files).map_err(failed)?))
}

#[derive(Deserialize)]
struct Catalogue {
    path: String,
}

fn books(_: &Call, p: Json) -> Result<Json, Failure> {
    let Catalogue { path } = params(p)?;
    let db = logos::open(&path).map_err(failed)?;
    Ok(json!(logos::books::read(&db).map_err(failed)?))
}

#[derive(Deserialize)]
struct Text {
    text: String,
}

fn text(_: &Call, p: Json) -> Result<Json, Failure> {
    let Text { text } = params(p)?;
    Ok(json!({"markdown": logos::richtext::to_markdown(&text),
        "plain": logos::richtext::plain_text(&text)}))
}

fn reference(_: &Call, p: Json) -> Result<Json, Failure> {
    let Text { text } = params(p)?;
    let r = logos::refs::parse(&text).map_err(failed)?;
    Ok(json!({"start": r.start, "end": r.end}))
}

#[derive(Deserialize)]
struct Style {
    style: String,
    colour: String,
}

fn style(_: &Call, p: Json) -> Result<Json, Failure> {
    let Style { style, colour } = params(p)?;
    let (style, exact) = logos::map_style(&style, &colour);
    Ok(json!({"style": style, "exact": exact}))
}

#[derive(Deserialize)]
struct Rights {
    rights: String,
    published: String,
}

fn rights(_: &Call, p: Json) -> Result<Json, Failure> {
    let Rights { rights, published } = params(p)?;
    let (public_domain, basis) = logos::books::classify_rights(&rights, &published);
    Ok(json!({"public_domain": public_domain, "basis": basis}))
}
