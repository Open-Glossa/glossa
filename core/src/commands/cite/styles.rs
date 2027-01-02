//! Downloading citation styles from the Citation Style Language project's repository (ADR 0014,
//! docs/privacy.md): the switch, the list of style names, what is saved and its licence note.
//!
//! Nothing here uses the network. internal/cite fetches the addresses this asks for, because the
//! web version's core has no network of its own.

use super::{put_setting, setting};
use crate::commands::tx::Tx;
use crate::commands::{Error, Res, bad_params, not_found, params};
use crate::csl::style_meta;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::path::{Path, PathBuf};

/// Under connect. so the switch stays on this device.
const SWITCH: &str = "connect.csl-styles";

#[derive(Default, Deserialize, Serialize)]
struct Switch {
    #[serde(default)]
    enabled: bool,
}

#[derive(Deserialize, Serialize)]
struct Name {
    id: String,
    #[serde(default)]
    dependent: bool,
}

/// A style's id: lower-case letters, digits and hyphens, so it is also a safe file name.
fn is_id(id: &str) -> bool {
    let plain = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    let b = id.as_bytes();
    b.len() <= 121
        && b.first().is_some_and(|&c| plain(c))
        && b.iter().all(|&c| plain(c) || c == b'-')
}

fn not_an_id(id: &str) -> Error {
    bad_params(format!("{id:?} is not a style id"))
}

fn failed(message: impl Into<String>) -> Error {
    Error {
        code: "failed",
        message: message.into(),
    }
}

/// Where the styles that are already here are: the ids that come with OpenGlossa, and the folder
/// of downloaded ones.
#[derive(Deserialize)]
struct Here {
    dir: String,
    #[serde(default)]
    bundled: Vec<String>,
}

impl Here {
    fn file(&self, id: &str, suffix: &str) -> PathBuf {
        Path::new(&self.dir).join(format!("{id}{suffix}"))
    }

    fn has(&self, id: &str) -> bool {
        self.bundled.iter().any(|b| b == id) || self.file(id, ".csl").exists()
    }
}

#[derive(Deserialize)]
struct Tree {
    #[serde(default)]
    tree: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(default)]
    path: String,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    sha: String,
}

#[derive(Deserialize)]
struct Listing {
    /// GitHub's answer for one folder of the repository.
    body: String,
    /// It is the folder of dependent styles.
    dependent: bool,
}

/// The style names in one listing, and the name of the dependent styles' folder if it has one.
fn parse_list(p: Listing) -> Res {
    let tree: Tree = serde_json::from_str(&p.body)
        .map_err(|_| failed("The list of styles could not be read."))?;
    let mut sha = String::new();
    let mut names = Vec::new();
    for e in tree.tree {
        if !p.dependent && e.kind == "tree" && e.path == "dependent" {
            sha = e.sha;
        } else if e.kind == "blob"
            && let Some(id) = e.path.strip_suffix(".csl")
            && is_id(id)
        {
            names.push(Name {
                id: id.to_string(),
                dependent: p.dependent,
            });
        }
    }
    Ok(json!({"names": names, "dependent_sha": sha}))
}

#[derive(Deserialize)]
struct Find {
    names: Vec<Name>,
    query: String,
    #[serde(default)]
    limit: i64,
    #[serde(flatten)]
    here: Here,
}

fn pretty(id: &str) -> String {
    let mut s = id.replace('-', " ");
    if let Some(first) = s.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    s
}

/// The styles whose names have every word: independent first, then shorter, then by letter.
fn find(p: Find) -> Res {
    let words = super::words(&p.query.replace('-', " "));
    if words.is_empty() {
        return Err(bad_params("type some words of the style's name"));
    }
    let limit = if p.limit <= 0 || p.limit > 200 {
        40
    } else {
        p.limit as usize
    };
    let mut hits: Vec<&Name> = p
        .names
        .iter()
        .filter(|n| super::matches(&words, &[&n.id.replace('-', " ")]))
        .collect();
    hits.sort_by_key(|n| (n.dependent, n.id.len(), &n.id));
    let styles: Vec<Json> = hits
        .iter()
        .take(limit)
        .map(|n| {
            json!({"id": n.id, "name": pretty(&n.id), "dependent": n.dependent,
                "have": p.here.has(&n.id)})
        })
        .collect();
    Ok(json!({"styles": styles, "total": hits.len()}))
}

#[derive(Deserialize)]
struct Locate {
    names: Vec<Name>,
    id: String,
}

/// A style's file in the repository.
fn locate(p: Locate) -> Res {
    if !is_id(&p.id) {
        return Err(not_an_id(&p.id));
    }
    let Some(n) = p.names.iter().find(|n| n.id == p.id) else {
        let id = &p.id;
        return Err(not_found(format!(
            "There is no style {id:?} in the styles repository."
        )));
    };
    let folder = if n.dependent { "dependent/" } else { "" };
    Ok(json!(format!("{folder}{}.csl", p.id)))
}

/// The parts of a style's <info> its licence note repeats.
#[derive(Default)]
struct Info {
    title: String,
    licence: String,
    rights: String,
    names: Vec<String>,
}

fn info(xml: &str) -> Info {
    let mut out = Info::default();
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let Ok(doc) =
        roxmltree::Document::parse_with_options(xml.trim_start_matches('\u{feff}'), options)
    else {
        return out;
    };
    let direct = |n: roxmltree::Node| -> String {
        n.children()
            .filter(|c| c.is_text())
            .filter_map(|c| c.text())
            .collect()
    };
    let mut contributors = Vec::new();
    let info = doc
        .root_element()
        .children()
        .filter(|n| n.tag_name().name() == "info")
        .flat_map(|n| n.children())
        .filter(|n| n.is_element());
    for n in info {
        let name = || {
            n.children()
                .find(|c| c.tag_name().name() == "name")
                .map_or_else(String::new, |c| direct(c).trim().to_string())
        };
        match n.tag_name().name() {
            "title" => out.title = direct(n).trim().to_string(),
            "rights" => {
                out.licence = n
                    .attribute("license")
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                out.rights = direct(n).split_whitespace().collect::<Vec<_>>().join(" ");
            }
            "author" => out.names.push(name()),
            "contributor" => contributors.push(name()),
            _ => {}
        }
    }
    out.names.append(&mut contributors);
    out
}

fn licence_note(id: &str, info: &Info, from: &str, today: &str) -> String {
    let licence = match info.licence.as_str() {
        "" => "not stated in the file",
        l => l,
    };
    let mut out = format!(
        "Citation style: {} ({id})\nDownloaded from: {from} on {today}\nLicence: {licence}\n",
        info.title
    );
    if !info.rights.is_empty() {
        out += &format!("Rights: {}\n", info.rights);
    }
    if !info.names.is_empty() {
        out += &format!("Authors: {}\n", info.names.join(", "));
    }
    out + "The style file next to this note is unchanged from the Citation Style Language project's repository, https://github.com/citation-style-language/styles.\n"
}

#[derive(Deserialize)]
struct Save {
    id: String,
    /// The style file as it was fetched, and from where, on what day.
    body: String,
    from: String,
    today: String,
    #[serde(flatten)]
    here: Here,
}

fn write_atomic(path: &Path, data: &[u8]) -> Res<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, data).map_err(|e| failed(e.to_string()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        failed(e.to_string())
    })
}

/// Saves a fetched style and its licence note, unless it follows a style that has to be fetched
/// and saved first.
fn save(p: Save) -> Res {
    if !is_id(&p.id) {
        return Err(not_an_id(&p.id));
    }
    let style = style_meta(&p.body).map_err(|e| {
        failed(format!(
            "That file is not a usable style ({e}), so it was not saved."
        ))
    })?;
    let mut parent = "";
    if style.dependent {
        parent = style.parent_link.rsplit('/').next().unwrap_or_default();
        if !is_id(parent) {
            return Err(failed(format!(
                "The style {:?} names a parent style that cannot be fetched.",
                p.id
            )));
        }
        if !p.here.has(parent) {
            return Ok(json!({"need_parent": parent}));
        }
    }
    std::fs::create_dir_all(&p.here.dir).map_err(|e| failed(e.to_string()))?;
    write_atomic(&p.here.file(&p.id, ".csl"), p.body.as_bytes())?;
    let note = licence_note(&p.id, &info(&p.body), &p.from, &p.today);
    write_atomic(&p.here.file(&p.id, ".licence.txt"), note.as_bytes())?;
    Ok(json!({"title": style.title, "class": style.class, "parent": parent, "licence": note}))
}

#[derive(Deserialize)]
struct Remove {
    id: String,
    #[serde(flatten)]
    here: Here,
}

fn remove(p: Remove) -> Res {
    if !is_id(&p.id) {
        return Err(not_an_id(&p.id));
    }
    if p.here.bundled.contains(&p.id) {
        return Err(bad_params(
            "The styles that come with OpenGlossa cannot be removed.",
        ));
    }
    std::fs::remove_file(p.here.file(&p.id, ".csl")).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            not_found(format!("No downloaded style {:?}.", p.id))
        } else {
            failed(e.to_string())
        }
    })?;
    let _ = std::fs::remove_file(p.here.file(&p.id, ".licence.txt"));
    Ok(json!({}))
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "cite.styles.online" => {
            let raw = setting(tx, SWITCH)?.unwrap_or_default();
            let on: Switch = serde_json::from_str(&raw).unwrap_or_default();
            Ok(json!(on.enabled))
        }
        "cite.styles.enable" | "cite.styles.disable" => {
            let enabled = name == "cite.styles.enable";
            put_setting(tx, SWITCH, crate::commands::stored(&Switch { enabled })?)?;
            Ok(Json::Null)
        }
        "cite.styles.parse_list" => parse_list(params(p)?),
        "cite.styles.find" => find(params(p)?),
        "cite.styles.locate" => locate(params(p)?),
        "cite.styles.save" => save(params(p)?),
        "cite.styles.remove" => remove(params(p)?),
        _ => Err(Error::from(format!("core: no command {name}"))),
    }
}
