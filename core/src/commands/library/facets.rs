//! A book's type and tradition (the facet.* commands). They are item facets named "type" and
//! "tradition", one value each. A value set automatically has origin metadata (or bisac) and
//! carries its reason; a value the user chose has origin user, always wins and is never changed by a
//! scan or by facet.suggest.

use super::classify::{BOOK_TYPES, Details, Suggestion, classify};
use super::{BATCH, authors_of, existing_items, marks, strings};
use crate::commands::tx::{Tx, nullable, row, string, text};
use crate::commands::{Res, bad_params, not_found, params, stored};
use crate::store::{Row, Val};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::{HashMap, HashSet};

const TYPE: &str = "type";
const TRADITION: &str = "tradition";
const TRADITIONS_KEY: &str = "facets.traditions";
const MAX_EXAMPLES: usize = 20;

/// The starting list of traditions. The user can add and remove names.
const DEFAULT_TRADITIONS: &[&str] = &[
    "Anglican",
    "Baptist",
    "Catholic",
    "Eastern Orthodox",
    "Evangelical",
    "Jewish",
    "Lutheran",
    "Methodist",
    "Pentecostal",
    "Presbyterian",
    "Reformed",
];

/// A facet value an item has now.
struct Current {
    value: String,
    origin: String,
}

fn user_chose(current: &[Current]) -> bool {
    current.iter().any(|c| c.origin == "user")
}

fn current_facets(tx: &Tx, facet: &str, ids: &[String]) -> Res<HashMap<String, Vec<Current>>> {
    let mut out: HashMap<String, Vec<Current>> = HashMap::new();
    for batch in ids.chunks(BATCH) {
        let (marks, mut args) = marks(batch);
        args.insert(0, text(facet));
        let sql = format!(
            "SELECT item_id, value, origin FROM item_facets WHERE facet = ? AND item_id IN ({marks})"
        );
        for r in tx.query(&sql, &args)? {
            out.entry(string(&r, "item_id")).or_default().push(Current {
                value: string(&r, "value"),
                origin: string(&r, "origin"),
            });
        }
    }
    Ok(out)
}

fn facet_key(item: &str, facet: &str, value: &str) -> Row {
    row([
        ("item_id", text(item)),
        ("facet", text(facet)),
        ("value", text(value)),
    ])
}

/// Makes value the item's only value of a facet. Automatic values go in with a reason and
/// confidence; the user's have none.
fn put(
    tx: &mut Tx,
    item: &str,
    facet: &str,
    current: &[Current],
    value: &str,
    origin: &str,
    reason: &str,
    confidence: f64,
) -> Res<()> {
    let mut have = false;
    for c in current {
        if c.value == value {
            have = true;
        } else {
            tx.delete("item_facets", &facet_key(item, facet, &c.value))?;
        }
    }
    let confidence = if origin == "user" {
        Val::Null
    } else {
        Val::Real(confidence)
    };
    let mut fields = row([
        ("origin", text(origin)),
        ("reason", nullable(reason)),
        ("confidence", confidence),
    ]);
    let key = facet_key(item, facet, value);
    if have {
        return tx.update("item_facets", &key, &fields);
    }
    fields.0.extend(key.0);
    tx.create("item_facets", &fields)
}

/// What the classifier and the rules know about a book.
#[derive(Default)]
struct Info {
    details: Details,
    publisher: String,
    authors: Vec<String>,
    folder_labels: Vec<String>,
    /// Folder paths of the item's files, lowercase.
    paths: Vec<String>,
}

fn load_info(tx: &Tx, ids: &[String]) -> Res<HashMap<String, Info>> {
    let mut out: HashMap<String, Info> = HashMap::new();
    let (marks, args) = marks(ids);
    let sql = format!(
        "SELECT id, kind, title, subtitle, series, publisher FROM items WHERE id IN ({marks})"
    );
    for r in tx.query(&sql, &args)? {
        let info = Info {
            details: Details {
                kind: string(&r, "kind"),
                title: string(&r, "title"),
                subtitle: string(&r, "subtitle"),
                series: string(&r, "series"),
                ..Details::default()
            },
            publisher: string(&r, "publisher"),
            ..Info::default()
        };
        out.insert(string(&r, "id"), info);
    }
    let sql = format!(
        "SELECT item_id, value FROM item_facets WHERE facet = 'subject' AND item_id IN ({marks})"
    );
    for r in tx.query(&sql, &args)? {
        if let Some(it) = out.get_mut(&string(&r, "item_id")) {
            it.details.subjects.push(string(&r, "value"));
        }
    }
    let sql = format!(
        "SELECT f.item_id, f.rel_path, lf.label FROM files f
		JOIN library_folders lf ON lf.id = f.folder_id WHERE f.deleted_at IS NULL AND f.item_id IN ({marks})"
    );
    for r in tx.query(&sql, &args)? {
        if let Some(it) = out.get_mut(&string(&r, "item_id")) {
            if let Some((dir, _)) = string(&r, "rel_path").rsplit_once('/') {
                it.details.folders.extend(dir.split('/').map(String::from));
                it.paths.push(dir.to_lowercase());
            }
            it.folder_labels.push(string(&r, "label").to_lowercase());
        }
    }
    for (id, authors) in authors_of(tx, ids)? {
        if let Some(it) = out.get_mut(&id) {
            it.authors = authors;
        }
    }
    Ok(out)
}

/// A rule of the user's that says which tradition books belong to.
#[derive(Serialize)]
struct TraditionRule {
    id: String,
    facet: String,
    field: String,
    text: String,
    value: String,
    created_at: i64,
}

impl TraditionRule {
    fn matches(&self, it: &Info) -> bool {
        let wanted = self.text.to_lowercase();
        let has = |v: &String| v.to_lowercase().contains(&wanted);
        match self.field.as_str() {
            "author" => it.authors.iter().any(has),
            "publisher" => has(&it.publisher),
            "series" => has(&it.details.series),
            "folder" => it.paths.iter().any(has) || it.folder_labels.iter().any(has),
            _ => false,
        }
    }

    fn reason(&self) -> String {
        if self.field == "folder" {
            format!("it is in a folder matching your rule \"{}\"", self.text)
        } else {
            format!("its {} matches your rule \"{}\"", self.field, self.text)
        }
    }
}

fn load_rules(tx: &Tx) -> Res<Vec<TraditionRule>> {
    let sql = "SELECT id, facet, match_field, match_text, value, created_at FROM facet_rules ORDER BY created_at, id";
    let rows = tx.query(sql, &[])?;
    Ok(rows
        .iter()
        .map(|r| TraditionRule {
            id: string(r, "id"),
            facet: string(r, "facet"),
            field: string(r, "match_field"),
            text: string(r, "match_text"),
            value: string(r, "value"),
            created_at: crate::commands::tx::int(r, "created_at"),
        })
        .collect())
}

/// What an automatic pass did.
#[derive(Default, Serialize)]
struct Applied {
    typed: usize,
    traditions: usize,
    unsure: usize,
    kept_yours: usize,
    examples: Vec<Json>,
}

/// Sets types and traditions for the items automatically. Values the user chose are never touched.
/// Without refresh an item that already has an automatic value keeps it.
fn auto(tx: &mut Tx, ids: &[String], refresh: bool, dry: bool) -> Res<Applied> {
    let mut out = Applied::default();
    let rules = load_rules(tx)?;
    for batch in ids.chunks(BATCH) {
        let info = load_info(tx, batch)?;
        let types = current_facets(tx, TYPE, batch)?;
        let traditions = current_facets(tx, TRADITION, batch)?;
        for id in batch {
            let Some(it) = info.get(id) else { continue };
            let kind = types.get(id).map_or(&[][..], Vec::as_slice);
            let tradition = traditions.get(id).map_or(&[][..], Vec::as_slice);
            if user_chose(kind) || user_chose(tradition) {
                out.kept_yours += 1;
            }
            if !user_chose(kind) && (refresh || kind.is_empty()) {
                match classify(&it.details) {
                    Some(s) => {
                        out.typed += 1;
                        if out.examples.len() < MAX_EXAMPLES {
                            out.examples.push(json!({
                                "item_id": id, "title": it.details.title, "facet": TYPE,
                                "value": s.value, "confidence": s.confidence, "reason": s.reason,
                            }));
                        }
                        if !dry {
                            put_suggestion(tx, id, TYPE, kind, &s)?;
                        }
                    }
                    None => out.unsure += 1,
                }
            }
            if user_chose(tradition) {
                continue;
            }
            if let Some(rule) = rules.iter().find(|r| r.matches(it)) {
                if refresh || tradition.first().is_none_or(|c| c.value != rule.value) {
                    out.traditions += 1;
                    if !dry {
                        put(
                            tx,
                            id,
                            TRADITION,
                            tradition,
                            &rule.value,
                            "metadata",
                            &rule.reason(),
                            1.0,
                        )?;
                    }
                }
            } else if refresh && !dry {
                for c in tradition.iter().filter(|c| c.origin != "user") {
                    tx.delete("item_facets", &facet_key(id, TRADITION, &c.value))?;
                }
            }
        }
    }
    Ok(out)
}

fn put_suggestion(
    tx: &mut Tx,
    item: &str,
    facet: &str,
    current: &[Current],
    s: &Suggestion,
) -> Res<()> {
    put(
        tx,
        item,
        facet,
        current,
        &s.value,
        s.origin,
        &s.reason,
        s.confidence,
    )
}

fn traditions(tx: &Tx) -> Res<Vec<String>> {
    let sql = "SELECT value_json FROM settings WHERE key = ?";
    if let Some(r) = tx.first(sql, &[text(TRADITIONS_KEY)])? {
        if let Ok(list) = serde_json::from_str::<Option<Vec<String>>>(&string(&r, "value_json")) {
            return Ok(list.unwrap_or_default());
        }
    }
    Ok(DEFAULT_TRADITIONS.iter().map(|t| t.to_string()).collect())
}

fn save_traditions(tx: &mut Tx, mut list: Vec<String>) -> Res<()> {
    list.sort_by_key(|t| t.to_lowercase());
    let value = text(&stored(&list)?);
    let key = row([("key", text(TRADITIONS_KEY))]);
    if tx.get("settings", &key)?.is_none() {
        let mut new = key;
        new.0.push(("value_json".into(), value));
        tx.create("settings", &new)
    } else {
        tx.update("settings", &key, &row([("value_json", value)]))
    }
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Adds name to the list unless it is there in any capitals, and says whether it did.
fn add_tradition(list: &mut Vec<String>, name: &str) -> bool {
    let new = !list.iter().any(|t| same_name(t, name));
    if new {
        list.push(name.into());
    }
    new
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct TraditionsParams {
    action: String,
    name: String,
}

fn edit_traditions(tx: &mut Tx, p: TraditionsParams) -> Res {
    let mut list = traditions(tx)?;
    let name = p.name.trim();
    match p.action.as_str() {
        "" | "list" => return Ok(json!({"traditions": list})),
        "add" | "remove" if name.is_empty() => {
            return Err(bad_params("give the name of the tradition"));
        }
        "add" => {
            add_tradition(&mut list, name);
        }
        "remove" => {
            let before = list.len();
            list.retain(|t| !same_name(t, name));
            if list.len() == before {
                return Err(not_found(format!(
                    "{name:?} is not on your list of traditions"
                )));
            }
        }
        _ => return Err(bad_params("action must be list, add or remove")),
    }
    save_traditions(tx, list.clone())?;
    Ok(json!({"traditions": list}))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SuggestParams {
    item_ids: Option<Vec<String>>,
    folder_id: String,
    redo: bool,
    preview: bool,
}

fn suggest(tx: &mut Tx, p: SuggestParams) -> Res {
    let mut ids = p.item_ids.unwrap_or_default();
    if ids.is_empty() {
        let mut sql = "SELECT i.id FROM items i WHERE i.deleted_at IS NULL".to_string();
        let mut args = Vec::new();
        if !p.folder_id.is_empty() {
            sql += " AND EXISTS (SELECT 1 FROM files f WHERE f.item_id = i.id AND f.folder_id = ? AND f.deleted_at IS NULL)";
            args.push(text(&p.folder_id));
        }
        sql += " ORDER BY i.id";
        ids = strings(tx, &sql, "id", &args)?;
    }
    Ok(serde_json::to_value(auto(tx, &ids, p.redo, p.preview)?)?)
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SetParams {
    item_ids: Option<Vec<String>>,
    #[serde(rename = "type")]
    kind: Option<String>,
    tradition: Option<String>,
}

fn set(tx: &mut Tx, p: SetParams) -> Res {
    if p.kind.is_none() && p.tradition.is_none() {
        return Err(bad_params("give a type, a tradition or both"));
    }
    if let Some(kind) = p.kind.as_deref() {
        if !kind.is_empty() && !BOOK_TYPES.contains(&kind.trim()) {
            return Err(bad_params(format!(
                "{kind:?} is not a type; the types are {}",
                BOOK_TYPES.join(", ")
            )));
        }
    }
    let ids = existing_items(tx, &p.item_ids.unwrap_or_default())?;
    let mut back = Vec::new(); // items sent back to automatic
    for (facet, value) in [(TYPE, &p.kind), (TRADITION, &p.tradition)] {
        let Some(value) = value else { continue };
        let value = value.trim();
        let current = current_facets(tx, facet, &ids)?;
        for id in &ids {
            let current = current.get(id).map_or(&[][..], Vec::as_slice);
            if value.is_empty() {
                for c in current {
                    tx.delete("item_facets", &facet_key(id, facet, &c.value))?;
                }
                back.push(id.clone());
            } else {
                put(tx, id, facet, current, value, "user", "", 0.0)?;
            }
        }
        if facet == TRADITION && !value.is_empty() && !ids.is_empty() {
            let mut list = traditions(tx)?;
            if add_tradition(&mut list, value) {
                save_traditions(tx, list)?;
            }
        }
    }
    let mut seen = HashSet::new();
    back.retain(|id| seen.insert(id.clone()));
    if !back.is_empty() {
        auto(tx, &back, true, false)?;
    }
    Ok(json!({"updated": ids.len()}))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RulesParams {
    action: String,
    id: String,
    field: String,
    text: String,
    value: String,
}

fn edit_rules(tx: &mut Tx, p: RulesParams) -> Res {
    match p.action.as_str() {
        "" | "list" => {
            let rules = load_rules(tx)?;
            return Ok(json!({"rules": rules, "applied": 0, "summary": "These are your rules."}));
        }
        "add" => add_rule(tx, &p)?,
        "remove" => {
            if p.id.is_empty() {
                return Err(bad_params("give the id of the rule to remove"));
            }
            let key = row([("id", text(&p.id))]);
            if tx.get("facet_rules", &key)?.is_none() {
                return Err(not_found(format!("no rule {}", p.id)));
            }
            tx.delete("facet_rules", &key)?;
        }
        "apply" => {}
        _ => return Err(bad_params("action must be list, add, remove or apply")),
    }
    let ids = strings(
        tx,
        "SELECT id FROM items WHERE deleted_at IS NULL ORDER BY id",
        "id",
        &[],
    )?;
    // Redoing is what lets a removed or edited rule take its tags back; your own choices stay.
    let applied = auto(tx, &ids, true, false)?.traditions;
    let books = if applied == 1 { "book" } else { "books" };
    Ok(json!({
        "rules": load_rules(tx)?,
        "applied": applied,
        "summary": format!("Rules applied: {applied} {books} now follow them."),
    }))
}

fn add_rule(tx: &mut Tx, p: &RulesParams) -> Res<()> {
    let (words, value) = (p.text.trim(), p.value.trim());
    let known = ["author", "publisher", "series", "folder"].contains(&p.field.as_str());
    if words.is_empty() || value.is_empty() || !known {
        return Err(bad_params(
            "a rule needs a field (author, publisher, series or folder), words to look for and a tradition",
        ));
    }
    let mut list = traditions(tx)?;
    if add_tradition(&mut list, value) {
        save_traditions(tx, list)?;
    }
    let id = tx.new_id()?;
    let created = Val::Int(tx.ctx.now);
    tx.create(
        "facet_rules",
        &row([
            ("id", text(&id)),
            ("facet", text(TRADITION)),
            ("match_field", text(&p.field)),
            ("match_text", text(words)),
            ("value", text(value)),
            ("created_at", created),
        ]),
    )
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct AutoParams {
    ids: Vec<String>,
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "facet.vocabulary" => Ok(json!({"types": BOOK_TYPES, "traditions": traditions(tx)?})),
        "facet.traditions" => edit_traditions(tx, params(p)?),
        "facet.suggest" => suggest(tx, params(p)?),
        "facet.set" => set(tx, params(p)?),
        "facet.rules" => edit_rules(tx, params(p)?),
        // What a scan does with the books it added; not a command of the app's own.
        "facet.auto" => {
            let p: AutoParams = params(p)?;
            Ok(serde_json::to_value(auto(tx, &p.ids, false, false)?)?)
        }
        _ => Err(format!("core: no command {name}").into()),
    }
}
