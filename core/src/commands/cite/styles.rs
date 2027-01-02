//! Downloading citation styles from the Citation Style Language project's repository (ADR 0014,
//! docs/privacy.md): the switch, the list of style names, what is saved and its licence note.
//!
//! Searching and downloading are tasks (core/src/task), which internal/cite starts only when the
//! switch is on.

use super::{put_setting, setting};
use crate::commands::tx::Tx;
use crate::commands::{Error, Res, bad_params, not_found, params};
use crate::csl::style_meta;
use crate::task::{Fault, Host, Task};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_STYLE: usize = 2 << 20;
const MAX_LIST: usize = 8 << 20;
const LIST_MAX_AGE: Duration = Duration::from_secs(60 * 60);

/// Under connect. so the switch stays on this device.
const SWITCH: &str = "connect.csl-styles";

#[derive(Default, Deserialize, Serialize)]
struct Switch {
    #[serde(default)]
    enabled: bool,
}

#[derive(Clone, Deserialize, Serialize)]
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

/// Adds the style names in GitHub's answer for one folder of the repository, and gives the name of
/// the dependent styles' folder if it is in it.
fn parse_list(body: &[u8], dependent: bool, names: &mut Vec<Name>) -> Res<String> {
    let tree: Tree = serde_json::from_slice(body)
        .map_err(|_| failed("The list of styles could not be read."))?;
    let mut sha = String::new();
    for e in tree.tree {
        if !dependent && e.kind == "tree" && e.path == "dependent" {
            sha = e.sha;
        } else if e.kind == "blob"
            && let Some(id) = e.path.strip_suffix(".csl")
            && is_id(id)
        {
            names.push(Name {
                id: id.to_string(),
                dependent,
            });
        }
    }
    Ok(sha)
}

#[derive(Deserialize)]
struct Find {
    list_url: String,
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
fn find(p: &Find, names: &[Name]) -> Res {
    let words = super::words(&p.query.replace('-', " "));
    if words.is_empty() {
        return Err(bad_params("type some words of the style's name"));
    }
    let limit = if p.limit <= 0 || p.limit > 200 {
        40
    } else {
        p.limit as usize
    };
    let mut hits: Vec<&Name> = names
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

/// A style's file in the repository.
fn locate(names: &[Name], id: &str) -> Res<String> {
    if !is_id(id) {
        return Err(not_an_id(id));
    }
    let Some(n) = names.iter().find(|n| n.id == id) else {
        return Err(not_found(format!(
            "There is no style {id:?} in the styles repository."
        )));
    };
    let folder = if n.dependent { "dependent/" } else { "" };
    Ok(format!("{folder}{id}.csl"))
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

/// A style file as it was fetched.
struct Fetched {
    id: String,
    from: String,
    body: String,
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
fn save(p: &Fetched, here: &Here, today: &str) -> Res {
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
        if !here.has(parent) {
            return Ok(json!({"need_parent": parent}));
        }
    }
    std::fs::create_dir_all(&here.dir).map_err(|e| failed(e.to_string()))?;
    write_atomic(&here.file(&p.id, ".csl"), p.body.as_bytes())?;
    let note = licence_note(&p.id, &info(&p.body), &p.from, today);
    write_atomic(&here.file(&p.id, ".licence.txt"), note.as_bytes())?;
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

fn fault(e: Error) -> Fault {
    Fault::new(e.code, e.message)
}

/// One of the repository's pages, at most limit bytes of it.
async fn get(host: &Host, url: String, limit: usize) -> Result<Vec<u8>, Fault> {
    let headers = [
        ("User-Agent", "Glossa"),
        ("Accept", "application/vnd.github+json, text/plain, */*"),
    ];
    let headers = headers.map(|(k, v)| (k.to_string(), v.to_string()));
    let got = host.fetch_at_most(url, headers.into(), limit).await?;
    let (code, message) = match got.status {
        200 if got.body.len() <= limit => return Ok(got.body),
        200 => (
            "failed",
            "The answer was larger than expected, so it was not used.".to_string(),
        ),
        404 => (
            "not_found",
            "That style is not in the styles repository.".to_string(),
        ),
        403 | 429 => (
            "unavailable",
            "The styles site is asking for a pause (too many requests). Try again in a while."
                .to_string(),
        ),
        status => (
            "unavailable",
            format!("The styles site answered with an error ({status}). Try again later."),
        ),
    };
    Err(Fault::new(code, message))
}

/// The list last read, from where and when.
static NAMES: Mutex<Option<(String, Instant, Vec<Name>)>> = Mutex::new(None);

/// Every style's name, read again after an hour.
async fn names(host: &Host, list_url: &str) -> Result<Vec<Name>, Fault> {
    if let Some((url, at, names)) = &*NAMES.lock().unwrap_or_else(|e| e.into_inner())
        && url == list_url
        && at.elapsed() < LIST_MAX_AGE
    {
        return Ok(names.clone());
    }
    let mut out = Vec::new();
    let root = get(host, format!("{list_url}master"), MAX_LIST).await?;
    let dependent = parse_list(&root, false, &mut out).map_err(fault)?;
    if !dependent.is_empty() {
        let body = get(host, format!("{list_url}{dependent}"), MAX_LIST).await?;
        parse_list(&body, true, &mut out).map_err(fault)?;
    }
    *NAMES.lock().unwrap_or_else(|e| e.into_inner()) =
        Some((list_url.to_string(), Instant::now(), out.clone()));
    Ok(out)
}

#[derive(Deserialize)]
struct Download {
    list_url: String,
    raw_url: String,
    id: String,
    today: String,
    #[serde(flatten)]
    here: Here,
}

/// Fetches a style and saves it, fetching and saving first the style it follows when that one is
/// not here.
async fn download(host: &Host, p: Download) -> Result<Json, Fault> {
    let names = names(host, &p.list_url).await?;
    let mut path = locate(&names, &p.id).map_err(fault)?;
    let mut id = p.id.clone();
    // The styles fetched and not yet saved: each follows the one after it.
    let mut waiting: Vec<Fetched> = Vec::new();
    loop {
        if waiting.len() > 2 {
            let why = format!("The style {id:?} follows too many other styles.");
            return Err(Fault::new("failed", why));
        }
        let from = format!("{}{path}", p.raw_url);
        let body = get(host, from.clone(), MAX_STYLE).await?;
        let body = String::from_utf8(body).map_err(|_| {
            let why =
                "That file is not a usable style (it is not UTF-8 text), so it was not saved.";
            Fault::new("failed", why)
        })?;
        waiting.push(Fetched { id, from, body });
        loop {
            let Some(last) = waiting.last() else {
                return Err(Fault::new("failed", "Nothing was downloaded."));
            };
            let saved = save(last, &p.here, &p.today).map_err(fault)?;
            if let Some(parent) = saved["need_parent"].as_str() {
                id = parent.to_string();
                path = format!("{parent}.csl");
                break;
            }
            waiting.pop();
            if waiting.is_empty() {
                return Ok(saved);
            }
        }
    }
}

fn result(v: Json) -> Result<Vec<u8>, Fault> {
    serde_json::to_vec(&v).map_err(|e| Fault::new("io", e.to_string()))
}

/// The task called work, or None if it is not one of these or params do not fit it.
pub fn task(work: &str, params: Json) -> Option<Task> {
    Some(match work {
        "cite_styles_search" => {
            let p: Find = serde_json::from_value(params).ok()?;
            Task::new(async move |host| {
                let names = names(&host, &p.list_url).await?;
                result(find(&p, &names).map_err(fault)?)
            })
        }
        "cite_styles_download" => {
            let p: Download = serde_json::from_value(params).ok()?;
            Task::new(async move |host| result(download(&host, p).await?))
        }
        _ => return None,
    })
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
        "cite.styles.remove" => remove(params(p)?),
        _ => Err(Error::from(format!("core: no command {name}"))),
    }
}
