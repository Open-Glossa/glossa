//! The user's saved lists of verses, words and excerpts (the list.* commands).

use super::reference::{display, osis};
use super::tx::{Tx, by_id, int, nullable, row, string, text};
use super::{Res, bad_params, not_found, params};
use crate::store::{Row, Val};
use crate::verse::Range;
use serde::Deserialize;
use serde_json::{Map, Value as Json, json};
use std::collections::{HashMap, HashSet};

const MAX_NAME: usize = 200;

#[derive(Deserialize)]
struct Id {
    id: String,
}

fn clean_name(s: &str) -> Res<String> {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.is_empty() || s.len() > MAX_NAME {
        return Err(bad_params(format!(
            "give the list a name of up to {MAX_NAME} characters"
        )));
    }
    Ok(s)
}

const LIST_SELECT: &str = "SELECT l.id, l.kind, l.name, l.created_at, l.updated_at,
	(SELECT COUNT(*) FROM list_entries e WHERE e.list_id = l.id) AS count FROM lists l WHERE l.deleted_at IS NULL";

fn list_json(r: &Row) -> Json {
    json!({"id": string(r, "id"), "kind": string(r, "kind"), "name": string(r, "name"),
        "count": int(r, "count"), "created_at": int(r, "created_at"), "updated_at": int(r, "updated_at")})
}

fn get_list(tx: &Tx, id: &str) -> Res {
    let found = tx.first(&format!("{LIST_SELECT} AND l.id = ?"), &[text(id)])?;
    found
        .map(|r| list_json(&r))
        .ok_or_else(|| not_found(format!("no list {id}")))
}

/// A list that has not been deleted.
fn live_list(tx: &mut Tx, id: &str) -> Res<Row> {
    let current = tx
        .get("lists", &by_id(id))?
        .ok_or_else(|| not_found(format!("no list {id}")))?;
    if current.value("deleted_at") != Val::Null {
        return Err(not_found(format!("list {id} is deleted")));
    }
    Ok(current)
}

/// Moves a list's updated_at forward.
fn touch(tx: &mut Tx, current: &Row) -> Res<()> {
    let mut t = tx.ctx.now;
    if let Val::Int(previous) = current.value("updated_at")
        && t <= previous
    {
        t = previous + 1;
    }
    let key = by_id(&string(current, "id"));
    tx.update("lists", &key, &row([("updated_at", Val::Int(t))]))
}

const ENTRY_SELECT: &str = "SELECT e.id, e.position, e.word, e.strong, e.lemma, e.language, e.note, e.attribution,
	a.verse_start, a.verse_end, a.item_id, a.locator_json, i.title
	FROM list_entries e LEFT JOIN anchors a ON a.id = e.anchor_id LEFT JOIN items i ON i.id = a.item_id";

fn entries(tx: &Tx, condition: &str, args: &[Val]) -> Res<Vec<Map<String, Json>>> {
    let sql = format!("{ENTRY_SELECT}{condition} ORDER BY e.position, e.id");
    let mut out = Vec::new();
    for r in tx.query(&sql, args)? {
        let mut e = Map::new();
        e.insert("id".into(), string(&r, "id").into());
        e.insert("position".into(), int(&r, "position").into());
        for c in [
            "word",
            "strong",
            "lemma",
            "language",
            "note",
            "attribution",
            "item_id",
            "title",
        ] {
            e.insert(c.into(), string(&r, c).into());
        }
        if let (Val::Int(start), Val::Int(end)) = (r.value("verse_start"), r.value("verse_end")) {
            let shown = display(Range { start, end });
            let mut refs = osis(start);
            if end != start {
                refs = format!("{refs}-{}", osis(end));
            }
            e.insert(
                "ref".into(),
                json!({"start": start, "end": end, "display": shown, "osis": refs}),
            );
        }
        if let Val::Text(locator) = r.value("locator_json")
            && let Ok(Json::Object(locator)) = serde_json::from_str(&locator)
        {
            if let Some(Json::String(t)) = locator.get("text") {
                e.insert("text".into(), t.clone().into());
            }
            e.insert("locator".into(), Json::Object(locator));
        }
        out.push(e);
    }
    Ok(out)
}

fn items(tx: &Tx, id: &str) -> Res {
    let list = get_list(tx, id)?;
    let found = entries(tx, " WHERE e.list_id = ?", &[text(id)])?;
    Ok(json!({"list": list, "entries": found}))
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct Add {
    list: String,
    verse_start: i64,
    verse_end: i64,
    word: String,
    strong: String,
    lemma: String,
    language: String,
    item_id: String,
    locator: Option<Map<String, Json>>,
    text: String,
    note: String,
    attribution: String,
}

fn kind(tx: &Tx, id: &str) -> Res<String> {
    let found = tx.first(
        "SELECT kind FROM lists WHERE id = ? AND deleted_at IS NULL",
        &[text(id)],
    )?;
    found
        .map(|r| string(&r, "kind"))
        .ok_or_else(|| not_found(format!("no list {id}")))
}

/// An excerpt's place in its book, as it is stored. The app copies the text under the book's
/// licence before anything is added.
fn locator(p: &Add) -> Res<String> {
    let excerpt = p.text.trim();
    let (false, Some(given), false) = (p.item_id.is_empty(), &p.locator, excerpt.is_empty()) else {
        return Err(bad_params(
            "list.add: this is a list of excerpts; give item_id, locator and text",
        ));
    };
    if !given
        .get("section")
        .and_then(Json::as_f64)
        .is_some_and(|n| n >= 1.0)
    {
        return Err(bad_params(
            "list.add: the locator needs a section of 1 or more",
        ));
    }
    let mut locator = given.clone();
    locator.insert("text".into(), excerpt.into());
    let raw = crate::store::text(&Json::Object(locator));
    if raw.len() > 64 << 10 {
        return Err(bad_params("list.add: the locator is not valid"));
    }
    Ok(raw)
}

/// Upper-cases a Strong's number such as "g26" and drops spaces.
fn strong_number(s: &str) -> String {
    s.trim().replace(' ', "").to_uppercase()
}

fn add(tx: &mut Tx, p: Add) -> Res {
    let kind = kind(tx, &p.list)?;
    let next = tx.first(
        "SELECT COALESCE(MAX(position), 0) + 1 AS n FROM list_entries WHERE list_id = ?",
        &[text(&p.list)],
    )?;
    let position = next.map_or(1, |r| int(&r, "n"));
    let id = tx.new_id()?;
    let mut entry = row([
        ("id", text(&id)),
        ("list_id", text(&p.list)),
        ("position", Val::Int(position)),
        ("note", nullable(p.note.trim())),
    ]);
    let mut anchor = Some(by_id(&tx.new_id()?));
    let mut duplicate: Option<(&str, Vec<Val>)> = None;
    match kind.as_str() {
        "verses" => {
            let a = anchor.get_or_insert_default();
            a.set("verse_start", Val::Int(p.verse_start));
            a.set("verse_end", Val::Int(p.verse_end));
            a.set("versification", text("english"));
            duplicate = Some((
                " AND a.verse_start = ? AND a.verse_end = ?",
                vec![Val::Int(p.verse_start), Val::Int(p.verse_end)],
            ));
        }
        "words" => {
            anchor = None;
            let strong = strong_number(&p.strong);
            let word = [p.word.trim(), p.lemma.trim(), strong.as_str()]
                .into_iter()
                .find(|w| !w.is_empty())
                .ok_or_else(|| {
                    bad_params("list.add: this is a list of words; give word or strong")
                })?
                .to_string();
            entry.set("word", text(&word));
            entry.set("strong", nullable(&strong));
            entry.set("lemma", nullable(p.lemma.trim()));
            entry.set("language", nullable(p.language.trim()));
            duplicate = Some(if strong.is_empty() {
                (
                    " AND e.strong IS NULL AND LOWER(e.word) = ?",
                    vec![text(word.to_lowercase())],
                )
            } else {
                (" AND e.strong = ?", vec![text(strong)])
            });
        }
        "excerpts" => {
            let raw = locator(&p)?;
            let a = anchor.get_or_insert_default();
            a.set("item_id", text(&p.item_id));
            a.set("locator_json", text(raw));
            entry.set("attribution", nullable(&p.attribution));
        }
        _ => {}
    }
    if let Some((condition, more)) = duplicate {
        let mut args = vec![text(&p.list)];
        args.extend(more);
        let have = entries(tx, &format!(" WHERE e.list_id = ?{condition}"), &args)?;
        if let Some(mut first) = have.into_iter().next() {
            first.insert("already".into(), true.into());
            return Ok(Json::Object(first));
        }
    }
    let current = live_list(tx, &p.list)?;
    if let Some(anchor) = anchor {
        tx.create("anchors", &anchor)?;
        entry.set("anchor_id", anchor.value("id"));
    }
    tx.create("list_entries", &entry)?;
    touch(tx, &current)?;
    let added = entries(tx, " WHERE e.id = ?", &[text(id)])?;
    Ok(added.into_iter().next().map_or(Json::Null, Json::Object))
}

fn reorder(tx: &mut Tx, list: &str, ids: &[String]) -> Res {
    let current_entries = entries(tx, " WHERE e.list_id = ?", &[text(list)])?;
    let was: HashMap<String, i64> = current_entries
        .iter()
        .map(|e| {
            let id = e["id"].as_str().unwrap_or_default().to_string();
            (id, e["position"].as_i64().unwrap_or(0))
        })
        .collect();
    let mut order = Vec::new();
    let mut seen = HashSet::new();
    for id in ids {
        if !was.contains_key(id) || !seen.insert(id.as_str()) {
            return Err(bad_params(format!(
                "list.reorder: {id} is not an entry of this list, or is repeated"
            )));
        }
        order.push(id.as_str());
    }
    for e in &current_entries {
        let id = e["id"].as_str().unwrap_or_default();
        if !seen.contains(id) {
            order.push(id);
        }
    }
    let current = live_list(tx, list)?;
    let mut moved = false;
    for (i, id) in order.iter().enumerate() {
        let position = i as i64 + 1;
        if was.get(*id) == Some(&position) {
            continue;
        }
        moved = true;
        tx.update(
            "list_entries",
            &by_id(id),
            &row([("position", Val::Int(position))]),
        )?;
    }
    if moved {
        touch(tx, &current)?;
    }
    items(tx, list)
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "list.create" => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Create {
                kind: String,
                name: String,
            }
            let p: Create = params(p)?;
            let name = clean_name(&p.name)?;
            if !matches!(p.kind.as_str(), "verses" | "words" | "excerpts") {
                return Err(bad_params(
                    "list.create: kind must be verses, words or excerpts",
                ));
            }
            let id = tx.new_id()?;
            let now = Val::Int(tx.ctx.now);
            let new = row([
                ("id", text(&id)),
                ("kind", text(p.kind)),
                ("name", text(name)),
                ("created_at", now.clone()),
                ("updated_at", now),
            ]);
            tx.create("lists", &new)?;
            get_list(tx, &id)
        }
        "list.rename" => {
            #[derive(Deserialize)]
            struct Rename {
                id: String,
                #[serde(default)]
                name: String,
            }
            let p: Rename = params(p)?;
            let name = clean_name(&p.name)?;
            let current = live_list(tx, &p.id)?;
            tx.update("lists", &by_id(&p.id), &row([("name", text(name))]))?;
            touch(tx, &current)?;
            get_list(tx, &p.id)
        }
        "list.delete" => {
            let p: Id = params(p)?;
            live_list(tx, &p.id)?;
            tx.delete("lists", &by_id(&p.id))?;
            Ok(json!({}))
        }
        "list.list" => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Filter {
                kind: String,
            }
            let p: Filter = params(p)?;
            let (mut sql, mut args) = (LIST_SELECT.to_string(), vec![]);
            if !p.kind.is_empty() {
                sql.push_str(" AND l.kind = ?");
                args.push(text(p.kind));
            }
            sql.push_str(" ORDER BY l.updated_at DESC, l.id");
            let found = tx.query(&sql, &args)?;
            Ok(found.iter().map(list_json).collect())
        }
        "list.items" => items(tx, &params::<Id>(p)?.id),
        // What list.add needs to know before it can be called.
        "list.kind" => Ok(kind(tx, &params::<Add>(p)?.list)?.into()),
        "list.excerpt" => Ok(locator(&params(p)?)?.into()),
        "list.add" => add(tx, params(p)?),
        "list.remove" => {
            let p: Id = params(p)?;
            let entry = tx
                .get("list_entries", &by_id(&p.id))?
                .ok_or_else(|| not_found(format!("no list entry {}", p.id)))?;
            let current = live_list(tx, &string(&entry, "list_id"))?;
            tx.delete("list_entries", &by_id(&p.id))?;
            touch(tx, &current)?;
            Ok(json!({}))
        }
        "list.reorder" => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Reorder {
                list: String,
                ids: Option<Vec<String>>,
            }
            let p: Reorder = params(p)?;
            reorder(tx, &p.list, p.ids.as_deref().unwrap_or_default())
        }
        _ => Err(format!("core: no command {name}").into()),
    }
}
