//! One book with all that is recorded about it (library.item), and a page of the catalogue
//! (library.items). Which folders are online, and where, the app finds and passes in.

use super::{BATCH, authors_of, filter, marks};
use crate::commands::tx::{Tx, int, string, text};
use crate::commands::{Res, not_found, params};
use crate::licence::{Licence, Limit};
use crate::store::{Row, Val};
use serde::Deserialize;
use serde_json::{Map, Value as Json, json};
use std::collections::HashMap;

/// Folder ID to where the folder is now; one that is offline is left out.
type Folders = HashMap<String, String>;

fn real(row: &Row, column: &str) -> f64 {
    match row.value(column) {
        Val::Real(f) => f,
        Val::Int(i) => i as f64,
        _ => 0.0,
    }
}

/// The rows of `sql` for these books; the statement's `{ids}` stands for their placeholders.
fn for_items(tx: &Tx, ids: &[String], sql: &str) -> Res<Vec<Row>> {
    let mut out = Vec::new();
    for batch in ids.chunks(BATCH) {
        let (marks, args) = marks(batch);
        out.extend(tx.query(&sql.replace("{ids}", &marks), &args)?);
    }
    Ok(out)
}

/// Whether each book can be opened now: online, offline (its folder's drive is not there) or
/// missing (its files are gone).
fn statuses(tx: &Tx, ids: &[String], folders: &Folders) -> Res<HashMap<String, &'static str>> {
    let mut out: HashMap<String, &'static str> = HashMap::new();
    let sql =
        "SELECT item_id, folder_id, deleted_at IS NULL AS live FROM files WHERE item_id IN ({ids})";
    for r in for_items(tx, ids, sql)? {
        let live = int(&r, "live") == 1;
        let here = folders.contains_key(&string(&r, "folder_id"));
        let status = out.entry(string(&r, "item_id")).or_insert("missing");
        if live && here {
            *status = "online";
        } else if live && *status != "online" {
            *status = "offline";
        }
    }
    // A book with no files, such as a Bible module, is not file-backed.
    for id in ids {
        out.entry(id.clone()).or_insert("online");
    }
    Ok(out)
}

/// A facet's value to show for a book, who set it and why: the user's if there is one.
fn chosen(rows: &[Row]) -> (String, &'static str, String) {
    if let Some(r) = rows.iter().find(|r| string(r, "origin") == "user") {
        return (string(r, "value"), "user", String::new());
    }
    match rows.first() {
        Some(r) => (string(r, "value"), "auto", string(r, "reason")),
        None => (String::new(), "", String::new()),
    }
}

fn facet_rows(tx: &Tx, facet: &str, ids: &[String]) -> Res<HashMap<String, Vec<Row>>> {
    let mut out: HashMap<String, Vec<Row>> = HashMap::new();
    for batch in ids.chunks(BATCH) {
        let (marks, mut args) = marks(batch);
        args.insert(0, text(facet));
        let sql = format!(
            "SELECT item_id, value, origin, reason FROM item_facets WHERE facet = ? AND item_id IN ({marks})"
        );
        for r in tx.query(&sql, &args)? {
            out.entry(string(&r, "item_id")).or_default().push(r);
        }
    }
    Ok(out)
}

fn limit(json: &str) -> Option<Limit> {
    serde_json::from_str(json).ok()
}

fn licence_of(r: &Row) -> Licence {
    let flag = |column: &str| int(r, column) == 1;
    Licence {
        kind_of: string(r, "type"),
        spdx: string(r, "spdx_or_cc"),
        rights_holder: string(r, "rights_holder"),
        url: string(r, "licence_url"),
        attribution: string(r, "attribution_text"),
        print_limit: limit(&string(r, "print_limit")),
        export_limit: limit(&string(r, "export_limit")),
        commercial_allowed: flag("commercial_allowed"),
        share_allowed: flag("share_allowed"),
        store_allowed: flag("store_allowed"),
        confirmed_by_user: flag("confirmed_by_user"),
        ai_use: string(r, "ai_use"),
        ai_words: string(r, "ai_words"),
        ai_confirmed: string(r, "ai_confirmed"),
        ai_cap_percent: real(r, "ai_cap_percent"),
        ai_cap_days: int(r, "ai_cap_days"),
        ai_cap_confirmed: string(r, "ai_cap_confirmed"),
        origin: string(r, "origin"),
    }
}

/// The licence in plain words, and as one of the four kinds.
fn put_words(out: &mut Map<String, Json>, l: &Licence) {
    let info = l.shown();
    out.insert("licence_name".into(), info["name"].clone());
    out.insert("licence_kind".into(), info);
}

fn put_text(out: &mut Map<String, Json>, key: &str, value: String) {
    if !value.is_empty() {
        out.insert(key.into(), value.into());
    }
}

fn object(v: Json) -> Map<String, Json> {
    match v {
        Json::Object(m) => m,
        _ => Map::new(),
    }
}

#[derive(Deserialize)]
struct ItemParams {
    id: String,
    #[serde(default)]
    folders: Folders,
}

pub fn item(tx: &mut Tx, p: Json) -> Res {
    let p: ItemParams = params(p)?;
    let key = [text(&p.id)];
    let sql = "SELECT * FROM items WHERE id = ? AND deleted_at IS NULL";
    let Some(r) = tx.first(sql, &key)? else {
        return Err(not_found(format!("no item {}", p.id)));
    };
    let ids = [p.id.clone()];
    let status = statuses(tx, &ids, &p.folders)?;
    let mut out = object(json!({
        "id": p.id, "kind": string(&r, "kind"), "title": string(&r, "title"),
        "year": int(&r, "year"), "source": string(&r, "source"),
        "created_at": int(&r, "created_at"), "updated_at": int(&r, "updated_at"),
        "status": status.get(&p.id),
    }));
    for column in [
        "subtitle",
        "language",
        "publisher",
        "series",
        "series_no",
        "isbn",
        "source_ref",
        "module_id",
    ] {
        put_text(&mut out, column, string(&r, column));
    }
    let sql = "SELECT id, folder_id, rel_path, format, size_bytes, sha256 FROM files
		WHERE item_id = ? AND deleted_at IS NULL ORDER BY rel_path";
    let files: Vec<Json> = tx
        .query(sql, &key)?
        .iter()
        .map(|f| {
            let (folder, rel) = (string(f, "folder_id"), string(f, "rel_path"));
            let mut file = json!({"id": string(f, "id"), "folder_id": folder, "rel_path": rel,
                "format": string(f, "format"), "size": int(f, "size_bytes"),
                "sha256": string(f, "sha256"), "online": false});
            if let Some(dir) = p.folders.get(&folder) {
                let mut path = std::path::PathBuf::from(dir);
                path.extend(rel.split('/'));
                file["online"] = true.into();
                file["path"] = path.to_string_lossy().into_owned().into();
            }
            file
        })
        .collect();
    out.insert("files".into(), files.into());
    let sql = "SELECT pe.id, pe.name, pe.sort_name, ip.role FROM item_people ip
		JOIN people pe ON pe.id = ip.person_id WHERE ip.item_id = ? ORDER BY ip.role, ip.position";
    let people: Vec<Json> = tx
        .query(sql, &key)?
        .iter()
        .map(|r| {
            json!({"id": string(r, "id"), "name": string(r, "name"),
                "sort_name": string(r, "sort_name"), "role": string(r, "role")})
        })
        .collect();
    out.insert("people".into(), people.into());
    let sql = "SELECT facet, value, origin, reason, confidence FROM item_facets WHERE item_id = ?
		ORDER BY facet, value";
    let mut rights = String::new();
    let facets: Vec<Json> = tx
        .query(sql, &key)?
        .iter()
        .map(|r| {
            if string(r, "facet") == "rights" {
                rights = string(r, "value");
            }
            json!({"facet": string(r, "facet"), "value": string(r, "value"),
                "origin": string(r, "origin"), "reason": string(r, "reason"),
                "confidence": real(r, "confidence")})
        })
        .collect();
    out.insert("facets".into(), facets.into());
    let licence = match tx.first("SELECT * FROM licences WHERE item_id = ?", &key)? {
        Some(row) => licence_of(&row),
        None => {
            let suggested = crate::licence::detect(&rights);
            out.insert("suggested_licence".into(), json!(suggested));
            suggested
        }
    };
    out.insert("licence".into(), json!(licence));
    put_words(&mut out, &licence);
    Ok(out.into())
}

pub fn items(tx: &mut Tx, mut p: Json) -> Res {
    let folders: Folders = match p.as_object_mut().and_then(|m| m.remove("folders")) {
        Some(v) => params(v)?,
        None => Folders::new(),
    };
    let page = filter::page(tx, params(p)?)?;
    let rows = page["rows"].as_array().cloned().unwrap_or_default();
    let word = |r: &Json, k: &str| r[k].as_str().unwrap_or_default().to_string();
    let ids: Vec<String> = rows.iter().map(|r| word(r, "id")).collect();
    let mut authors = authors_of(tx, &ids)?;
    let status = statuses(tx, &ids, &folders)?;
    let sql =
        "SELECT item_id, value FROM item_facets WHERE facet = 'rights' AND item_id IN ({ids})";
    let rights: HashMap<String, String> = for_items(tx, &ids, sql)?
        .iter()
        .map(|r| (string(r, "item_id"), string(r, "value")))
        .collect();
    let types = facet_rows(tx, "type", &ids)?;
    let traditions = facet_rows(tx, "tradition", &ids)?;
    let mut out = Vec::with_capacity(rows.len());
    for (r, id) in rows.iter().zip(&ids) {
        let mut it = object(json!({"id": id, "kind": r["kind"], "title": r["title"],
            "year": r["year"], "authors": authors.remove(id).unwrap_or_default(),
            "status": status.get(id)}));
        put_text(&mut it, "subtitle", word(r, "subtitle"));
        put_text(&mut it, "language", word(r, "language"));
        let (mut kind_of, mut origin) = (word(r, "licence"), word(r, "origin"));
        let mut licence = Licence {
            kind_of: kind_of.clone(),
            spdx: word(r, "spdx"),
            share_allowed: r["share"] == 1,
            commercial_allowed: r["commercial"] == 1,
            export_limit: limit(&word(r, "export_limit")),
            ..Licence::default()
        };
        if kind_of.is_empty() {
            licence = crate::licence::detect(rights.get(id).map_or("", String::as_str));
            it.insert("suggested_licence".into(), json!(licence));
            (kind_of, origin) = (licence.kind_of.clone(), licence.origin.clone());
        }
        it.insert("licence".into(), kind_of.into());
        it.insert("licence_origin".into(), origin.into());
        put_words(&mut it, &licence);
        for (name, facet) in [("type", &types), ("tradition", &traditions)] {
            let (value, by, reason) = chosen(facet.get(id).map_or(&[], Vec::as_slice));
            put_text(&mut it, name, value);
            put_text(&mut it, &format!("{name}_by"), by.into());
            put_text(&mut it, &format!("{name}_reason"), reason);
        }
        out.push(Json::Object(it));
    }
    Ok(json!({"items": out, "total": page["total"]}))
}
