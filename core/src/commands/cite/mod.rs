//! The cite.* commands' work on the library: the style chosen for a document, sources found by
//! words or by key, entries typed in by hand and the copies kept of a plugin's sources, and
//! (styles.rs) the styles downloaded from the CSL project.
//!
//! internal/cite still hands in what Go holds: the installed Bibles (bible.modules) and what the
//! plugins that offer sources answered.

mod answers;
mod styles;

pub(crate) use styles::task as style_task;

use super::library;
use super::tx::{Tx, nullable, row, string, text};
use super::{Error, Res, bad_params, not_found, params, stored};
use crate::csl::{Book, Manual, find_style};
use crate::store::Val;
use serde::Deserialize;
use serde_json::{Map, Value as Json, json};
use std::collections::HashSet;

/// Prefixes the core uses for its own sources; a plugin's sources cannot have them.
const CORE_PREFIXES: [&str; 3] = ["lib", "bible", "manual"];

#[derive(Default, Deserialize)]
#[serde(default)]
struct Bible {
    id: String,
    kind: String,
    name: String,
    abbreviation: String,
}

/// One source a plugin listed, after internal/cite checked it.
#[derive(Deserialize)]
struct Live {
    key: String,
    item: Json,
}

#[derive(Deserialize)]
struct Plugin {
    prefix: String,
    #[serde(default)]
    entries: Vec<Live>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Find {
    query: String,
    limit: i64,
    bibles: Vec<Bible>,
    /// The plugins that are on, in the order they are listed.
    plugins: Vec<Plugin>,
    /// No library is open, so only the Bibles and the plugins are searched.
    no_library: bool,
}

fn words(q: &str) -> Vec<String> {
    q.to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

fn matches(words: &[String], hay: &[&str]) -> bool {
    let hay = hay.join(" ").to_lowercase();
    words.iter().all(|w| hay.contains(w.as_str()))
}

fn word<'a>(v: &'a Json, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

/// The authors of a CSL item, or its editors when it has none, as a list shows them.
fn authors_of(item: &Json) -> String {
    let list = |role: &str| item[role].as_array().filter(|a| !a.is_empty());
    let names: Vec<&str> = list("author")
        .or_else(|| list("editor"))
        .into_iter()
        .flatten()
        .map(|n| match word(n, "literal") {
            "" => word(n, "family"),
            literal => literal,
        })
        .filter(|n| !n.is_empty())
        .collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => one.to_string(),
        [one, two] => format!("{one} and {two}"),
        [first, ..] => format!("{first} et al."),
    }
}

/// The year of a CSL item's issue date, or 0.
fn year_of(item: &Json) -> i64 {
    let part = &item["issued"]["date-parts"][0][0];
    part.as_i64()
        .or_else(|| part.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0)
}

fn detail(authors: &str, year: i64) -> String {
    let year = if year > 0 {
        year.to_string()
    } else {
        String::new()
    };
    let parts = [authors, year.as_str()];
    let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
    parts.join(" · ")
}

fn detail_of(item: &Json) -> String {
    detail(&authors_of(item), year_of(item))
}

fn source(key: &str, kind: &str, title: &str, detail: &str) -> Map<String, Json> {
    let mut out = Map::new();
    out.insert("key".into(), key.into());
    out.insert("kind".into(), kind.into());
    out.insert("title".into(), title.into());
    if !detail.is_empty() {
        out.insert("detail".into(), detail.into());
    }
    out
}

/// A key's kind of source, or "" when it is not a source key.
fn kind_of(key: &str) -> &'static str {
    match key.split_once(':').map_or("", |(prefix, _)| prefix) {
        "lib" => "library",
        "bible" => "bible",
        "zotero" => "zotero",
        "manual" => "manual",
        _ => "",
    }
}

struct Kept {
    key: String,
    title: String,
    item: Json,
}

/// The kept copies and typed entries of one prefix, by title.
fn kept(tx: &Tx, prefix: &str) -> Res<Vec<Kept>> {
    let sql = "SELECT id, title, csl_json FROM cite_items WHERE connection = ? ORDER BY title COLLATE NOCASE";
    Ok(tx
        .query(sql, &[text(prefix)])?
        .iter()
        .filter_map(|r| {
            let item: Json = serde_json::from_str(&string(r, "csl_json")).ok()?;
            item.is_object().then(|| Kept {
                key: string(r, "id"),
                title: string(r, "title"),
                item,
            })
        })
        .collect())
}

fn find_bibles(bibles: &[Bible], words: &[String], out: &mut Vec<Json>) {
    for m in bibles {
        if !m.kind.is_empty() && m.kind != "bible" {
            continue;
        }
        if !matches(words, &[&m.name, &m.abbreviation, &m.id, "bible"]) {
            continue;
        }
        let title = if m.name.is_empty() {
            &m.abbreviation
        } else {
            &m.name
        };
        let detail = if m.abbreviation.is_empty() {
            "Bible version".to_string()
        } else {
            format!("{} · Bible version", m.abbreviation)
        };
        let key = format!("bible:{}", m.id);
        out.push(source(&key, "bible", title, &detail).into());
    }
}

/// Library books by words in their title, then by their author.
fn find_books(tx: &mut Tx, query: &str, limit: usize, out: &mut Vec<Json>) {
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for by in ["text", "author"] {
        if query.is_empty() && !found.is_empty() {
            break;
        }
        let Ok(page) = library::items(tx, json!({by: query, "limit": limit})) else {
            break;
        };
        for it in page["items"].as_array().into_iter().flatten() {
            let id = word(it, "id");
            if word(it, "kind") == "bible" || !seen.insert(id.to_string()) {
                continue;
            }
            let authors: Vec<&str> = it["authors"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Json::as_str)
                .collect();
            let detail = detail(&authors.join(" and "), it["year"].as_i64().unwrap_or(0));
            let key = format!("lib:{id}");
            found.push(source(&key, "library", word(it, "title"), &detail).into());
        }
        if query.is_empty() {
            break;
        }
    }
    found.truncate(limit);
    out.extend(found);
}

/// Whose kept copies are listed: Zotero's always (documents cite it, and its copies stay when it
/// is off), each plugin that is on, and any other plugin a copy was kept from.
fn kept_prefixes(tx: Option<&Tx>, plugins: &[Plugin]) -> Vec<String> {
    let mut out = vec!["zotero".to_string()];
    let mut add = |id: String| {
        if !out.contains(&id) && !CORE_PREFIXES.contains(&id.as_str()) {
            out.push(id);
        }
    };
    plugins.iter().for_each(|p| add(p.prefix.clone()));
    let sql = "SELECT DISTINCT connection FROM cite_items ORDER BY connection";
    if let Some(rows) = tx.and_then(|tx| tx.query(sql, &[]).ok()) {
        rows.iter().for_each(|r| add(string(r, "connection")));
    }
    out
}

/// A plugin's sources: the kept copies that match, then what the plugin listed that is not among
/// them, so a source cited before can be cited again with its plugin off.
fn find_plugins(tx: Option<&Tx>, plugins: &[Plugin], words: &[String], out: &mut Vec<Json>) {
    for prefix in kept_prefixes(tx, plugins) {
        let (mut all, mut shown) = (HashSet::new(), HashSet::new());
        let add = |key: &str, title: &str, detail: &str, is_kept: bool| {
            let mut s = source(key, kind_of(key), title, detail);
            if is_kept {
                s.insert("kept".into(), true.into());
            }
            Json::Object(s)
        };
        for k in tx.and_then(|tx| kept(tx, &prefix).ok()).unwrap_or_default() {
            all.insert(k.key.clone());
            let year = year_of(&k.item).to_string();
            if matches(
                words,
                &[word(&k.item, "title"), &authors_of(&k.item), &year],
            ) {
                out.push(add(&k.key, &k.title, &detail_of(&k.item), true));
                shown.insert(k.key);
            }
        }
        let Some(plugin) = plugins.iter().find(|p| p.prefix == prefix) else {
            continue;
        };
        for e in &plugin.entries {
            let key = format!("{prefix}:{}", e.key);
            if !shown.contains(&key) {
                out.push(add(
                    &key,
                    word(&e.item, "title"),
                    &detail_of(&e.item),
                    all.contains(&key),
                ));
            }
        }
    }
}

fn find(tx: &mut Tx, p: Find) -> Res {
    let limit = if p.limit <= 0 || p.limit > 100 {
        30
    } else {
        p.limit as usize
    };
    let query = p.query.trim();
    let words = words(query);
    let mut out = Vec::new();
    find_bibles(&p.bibles, &words, &mut out);
    if !p.no_library {
        let typed = kept(tx, "manual").unwrap_or_default();
        let typed = typed
            .iter()
            .filter(|k| matches(&words, &[word(&k.item, "title"), &authors_of(&k.item)]));
        out.extend(
            typed
                .take(limit)
                .map(|k| Json::Object(source(&k.key, "manual", &k.title, &detail_of(&k.item)))),
        );
        find_books(tx, query, limit, &mut out);
    }
    let library = (!p.no_library).then_some(&*tx);
    find_plugins(library, &p.plugins, &words, &mut out);
    Ok(json!(out))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Resolve {
    keys: Vec<String>,
    bibles: Vec<Bible>,
    no_library: bool,
}

/// A library book's CSL-JSON from its catalogue details.
fn book(tx: &mut Tx, key: &str, id: &str) -> Res {
    let mut item = library::item(tx, json!({"id": id}))?;
    if let Some(fields) = item.as_object_mut() {
        fields.retain(|_, v| !v.is_null());
    }
    let book: Book = serde_json::from_value(item)?;
    Ok(book.csl(key))
}

/// What one key names: its CSL-JSON, a Bible's names, why it is gone, or that the plugin it came
/// from has to be asked.
fn one(tx: &mut Tx, key: &str, p: &Resolve) -> Json {
    let id = key.split_once(':').map_or("", |(_, id)| id);
    let gone = |why: &str| json!({"gone": why});
    match kind_of(key) {
        "bible" => match p.bibles.iter().rev().find(|m| m.id == id) {
            None => gone("this Bible is not installed"),
            Some(m) => {
                let abbr = if m.abbreviation.is_empty() {
                    m.id.to_uppercase()
                } else {
                    m.abbreviation.clone()
                };
                json!({"bible": {"abbreviation": abbr, "name": m.name}})
            }
        },
        "library" => match (!p.no_library).then(|| book(tx, key, id)) {
            Some(Ok(csl)) => json!({"csl": csl}),
            _ => gone("this book is no longer in the library"),
        },
        kind @ ("zotero" | "manual") => {
            if !p.no_library {
                let sql = "SELECT csl_json FROM cite_items WHERE id = ?";
                match tx.first(sql, &[text(key)]) {
                    Ok(Some(r)) => {
                        let raw = string(&r, "csl_json");
                        if let Ok(Json::Object(mut csl)) = serde_json::from_str(&raw) {
                            csl.insert("id".into(), key.into());
                            return json!({"csl": csl});
                        }
                    }
                    Ok(None) => {}
                    Err(e) => return gone(&e.message),
                }
            }
            if kind == "zotero" {
                json!({"ask": true})
            } else {
                gone("this entry is gone")
            }
        }
        _ => gone("unknown kind of source"),
    }
}

fn resolve(tx: &mut Tx, p: Resolve) -> Res {
    let mut out = Map::new();
    for key in &p.keys {
        if !out.contains_key(key) {
            out.insert(key.clone(), one(tx, key, &p));
        }
    }
    Ok(Json::Object(out))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Save {
    id: String,
    #[serde(flatten)]
    entry: Manual,
}

/// Makes or changes an entry typed in by hand and returns its source.
fn save_manual(tx: &mut Tx, p: Save) -> Res {
    let title = p.entry.title().trim().to_string();
    if title.is_empty() {
        return Err(bad_params("a source needs a title"));
    }
    if !p.id.is_empty() && kind_of(&p.id) != "manual" {
        return Err(bad_params("only manual entries can be changed here"));
    }
    let is_new = p.id.is_empty();
    let key = if is_new {
        format!("manual:{}", tx.new_id()?)
    } else {
        p.id.clone()
    };
    let csl = p.entry.csl(&key);
    let raw = stored(&csl)?;
    let at = row([("id", text(&key))]);
    let mut fields = row([
        ("csl_json", text(raw)),
        ("title", text(&title)),
        ("cached_at", Val::Int(tx.ctx.now)),
    ]);
    if is_new {
        fields.set("id", text(&key));
        fields.set("connection", text("manual"));
        fields.set("item_key", text(key.trim_start_matches("manual:")));
        tx.create("cite_items", &fields)?;
    } else {
        if tx.get("cite_items", &at)?.is_none() {
            return Err(not_found(format!("no manual entry {key}")));
        }
        tx.update("cite_items", &at, &fields)?;
    }
    Ok(Json::Object(source(
        &key,
        "manual",
        &title,
        &detail_of(&csl),
    )))
}

fn manual_list(tx: &mut Tx) -> Res {
    let mut entries = kept(tx, "manual")?;
    entries.sort_by_key(|k| k.title.to_lowercase());
    let out: Vec<Json> = entries
        .iter()
        .map(|k| Json::Object(source(&k.key, "manual", &k.title, &detail_of(&k.item))))
        .collect();
    Ok(json!(out))
}

/// A copy of a plugin's source to keep. Only internal/cite calls this, and only with an item it
/// has checked.
#[derive(Deserialize)]
struct Keep {
    prefix: String,
    key: String,
    csl: String,
    title: String,
    version: i64,
}

fn keep(tx: &mut Tx, p: Keep) -> Res {
    let id = format!("{}:{}", p.prefix, p.key);
    let at = row([("id", text(&id))]);
    let now = tx.ctx.now;
    let Some(had) = tx.get("cite_items", &at)? else {
        tx.create(
            "cite_items",
            &row([
                ("id", text(&id)),
                ("connection", text(p.prefix)),
                ("item_key", text(p.key)),
                ("csl_json", text(p.csl)),
                ("title", text(p.title)),
                ("library_version", Val::Int(p.version)),
                ("cached_at", Val::Int(now)),
            ]),
        )?;
        return Ok(json!({"changed": true}));
    };
    let changed = string(&had, "csl_json") != p.csl;
    let mut fields = row([("library_version", Val::Int(p.version))]);
    if changed {
        fields.set("csl_json", text(p.csl));
        fields.set("title", text(p.title));
        fields.set("cached_at", Val::Int(now));
    }
    tx.update("cite_items", &at, &fields)?;
    Ok(json!({"changed": changed}))
}

#[derive(Deserialize)]
struct Key {
    key: String,
}

#[derive(Deserialize)]
struct Prefix {
    prefix: String,
}

/// The kept copies of one plugin's sources, each with the library version it was taken at.
fn kept_versions(tx: &mut Tx, p: Prefix) -> Res {
    let sql = "SELECT item_key, csl_json, library_version FROM cite_items WHERE connection = ? ORDER BY title COLLATE NOCASE, item_key";
    let out: Vec<Json> = tx
        .query(sql, &[text(p.prefix)])?
        .iter()
        .filter_map(|r| {
            let csl: Json = serde_json::from_str(&string(r, "csl_json")).ok()?;
            let version = super::tx::int(r, "library_version");
            Some(json!({"key": string(r, "item_key"), "csl": csl, "version": version}))
        })
        .collect();
    Ok(json!(out))
}

fn setting(tx: &Tx, key: &str) -> Res<Option<String>> {
    let sql = "SELECT value_json FROM settings WHERE key = ?";
    Ok(tx
        .first(sql, &[text(key)])?
        .map(|r| string(&r, "value_json")))
}

fn put_setting(tx: &mut Tx, key: &str, value_json: String) -> Res<()> {
    let at = row([("key", text(key))]);
    if tx.get("settings", &at)?.is_some() {
        tx.update(
            "settings",
            &at,
            &row([("value_json", nullable(&value_json))]),
        )
    } else {
        let new = row([("key", text(key)), ("value_json", text(value_json))]);
        tx.create("settings", &new)
    }
}

/// The style for documents that do not choose one, and for a note or document that does.
const DEFAULT_KEY: &str = "cite.style";
const DOC_KEY: &str = "cite.doc_style.";
/// The style used when neither the document nor Settings names one.
const DEFAULT_STYLE: &str = "society-of-biblical-literature-fullnote-bibliography";

#[derive(Deserialize)]
struct Style {
    /// A note's or document's id; empty for the default.
    #[serde(default)]
    id: String,
    /// The folder of added and downloaded styles.
    dir: String,
    #[serde(default)]
    style: String,
    /// No library is open, so nothing has been chosen.
    #[serde(default)]
    no_library: bool,
}

/// The style id chosen under a settings key, or "" when none is.
fn chosen(tx: &Tx, key: &str) -> String {
    let raw = setting(tx, key).ok().flatten().unwrap_or_default();
    serde_json::from_str(&raw).unwrap_or_default()
}

/// Which style applies to a note or document: its own choice, else the default, else SBL. A
/// choice naming a style that has since been removed falls back too.
fn style(tx: &Tx, p: &Style) -> Res {
    let usable = |key: String| {
        if p.no_library {
            return None;
        }
        let id = chosen(tx, &key);
        find_style(&p.dir, &id).map(|s| (id, s.title))
    };
    let default = usable(DEFAULT_KEY.into()).or_else(|| {
        let title = find_style(&p.dir, DEFAULT_STYLE)?.title;
        Some((DEFAULT_STYLE.to_string(), title))
    });
    let (default, default_title) = default.unwrap_or_else(|| (DEFAULT_STYLE.into(), String::new()));
    let own = (!p.id.is_empty())
        .then(|| usable(format!("{DOC_KEY}{}", p.id)))
        .flatten();
    let is_own = own.is_some();
    let (id, title) = own.unwrap_or_else(|| (default.clone(), default_title));
    let mut out = json!({"style": id, "own": is_own, "default": default});
    if !title.is_empty() {
        out["title"] = title.into();
    }
    Ok(out)
}

/// Chooses a note's or document's style, or with no id the default; with an id and no style it
/// goes back to the default.
fn set_style(tx: &mut Tx, p: Style) -> Res {
    if !p.style.is_empty() && find_style(&p.dir, &p.style).is_none() {
        let why = format!("no citation style {:?} (see csl.styles)", p.style);
        return Err(not_found(why));
    }
    if p.id.is_empty() && p.style.is_empty() {
        return Err(bad_params("say which style to make the default"));
    }
    let key = if p.id.is_empty() {
        DEFAULT_KEY.to_string()
    } else if p.id.contains([' ', '/', '\\']) {
        return Err(bad_params("bad id"));
    } else {
        format!("{DOC_KEY}{}", p.id)
    };
    if !p.style.is_empty() {
        put_setting(tx, &key, stored(&p.style)?)?;
    } else if setting(tx, &key)?.is_some() {
        tx.delete("settings", &row([("key", text(key))]))?;
    }
    style(tx, &p)
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        // The style chosen under a settings key, or "" when none is.
        "cite.setting" => Ok(json!(chosen(tx, &params::<Key>(p)?.key))),
        "cite.style" => style(tx, &params(p)?),
        "cite.set_style" => set_style(tx, params(p)?),
        "cite.find" => find(tx, params(p)?),
        "cite.resolve" => resolve(tx, params(p)?),
        "cite.describe" => {
            let item: Json = params(p)?;
            Ok(json!({"title": word(&item, "title"), "detail": detail_of(&item)}))
        }
        "cite.manual.save" => save_manual(tx, params(p)?),
        "cite.manual.list" => manual_list(tx),
        "cite.keep" => keep(tx, params(p)?),
        "cite.has_kept" => {
            let sql = "SELECT 1 AS x FROM cite_items WHERE id = ?";
            Ok(json!(
                tx.first(sql, &[text(params::<Key>(p)?.key)])?.is_some()
            ))
        }
        "cite.kept_versions" => kept_versions(tx, params(p)?),
        _ if name.starts_with("cite.answer.") => answers::run(name, p),
        _ if name.starts_with("cite.styles.") => styles::run(tx, name, p),
        _ => Err(Error::from(format!("core: no command {name}"))),
    }
}
