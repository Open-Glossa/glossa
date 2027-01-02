//! The catalogue: which books a filter picks, collections and duplicate copies (the collection.*
//! commands and parts of library.*). Finding and reading files is still in the Go app.

mod classify;
mod collections;
mod covers;
mod duplicates;
mod edit;
mod facets;
mod filter;
mod item;
mod licences;
mod scan;

pub(super) use item::{item, items};

use super::tx::{Tx, text};
use super::{Res, not_found};
use crate::store::Val;
use serde_json::Value as Json;
use std::collections::{HashMap, HashSet};

/// How many ids one query is given.
const BATCH: usize = 500;

/// "?, ?, ?" for n values, and the values as query arguments.
fn marks<S: AsRef<str>>(values: &[S]) -> (String, Vec<Val>) {
    let marks = vec!["?"; values.len()].join(", ");
    (marks, values.iter().map(|v| text(v.as_ref())).collect())
}

/// The first column of each row.
fn strings(tx: &Tx, sql: &str, column: &str, args: &[Val]) -> Res<Vec<String>> {
    let rows = tx.query(sql, args)?;
    Ok(rows.iter().map(|r| super::tx::string(r, column)).collect())
}

/// The ids that name books in the library, each once. Any that does not is an error.
fn existing_items(tx: &Tx, ids: &[String]) -> Res<Vec<String>> {
    let mut wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for batch in ids.chunks(BATCH) {
        let (marks, args) = marks(batch);
        let sql = format!("SELECT id FROM items WHERE deleted_at IS NULL AND id IN ({marks})");
        for id in strings(tx, &sql, "id", &args)? {
            if wanted.remove(id.as_str()) {
                out.push(id);
            }
        }
    }
    match ids.iter().find(|id| wanted.contains(id.as_str())) {
        Some(id) => Err(not_found(format!("no item {id}"))),
        None => Ok(out),
    }
}

/// Each book's authors, in the order it credits them.
fn authors_of(tx: &Tx, ids: &[String]) -> Res<HashMap<String, Vec<String>>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for batch in ids.chunks(BATCH) {
        let (marks, args) = marks(batch);
        let sql = format!(
            "SELECT ip.item_id, pe.name FROM item_people ip JOIN people pe ON pe.id = ip.person_id
		WHERE ip.role = 'author' AND ip.item_id IN ({marks}) ORDER BY ip.item_id, ip.position"
        );
        for r in tx.query(&sql, &args)? {
            out.entry(super::tx::string(&r, "item_id"))
                .or_default()
                .push(super::tx::string(&r, "name"));
        }
    }
    Ok(out)
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "library.scan_apply"
        | "library.delete_files"
        | "library.scanned"
        | "library.folder_seen"
        | "library.put_folder"
        | "library.label_folder"
        | "library.drop_folder"
        | "library.put_search_roots"
        | "library.attach_file" => scan::run(tx, name, p),
        "library.cover_of" | "library.cover_file" | "library.prune_covers" => {
            covers::run(tx, name, p)
        }
        "library.item" => item::item(tx, p),
        "library.items" => item::items(tx, p),
        "library.update_item" => edit::update_item(tx, super::params(p)?),
        "library.remove_items" => edit::remove_items(tx, super::params(p)?),
        "library.set_licence" => licences::set(tx, super::params(p)?),
        "library.fill_licences" => licences::fill(tx, super::params(p)?),
        "library.duplicates" => duplicates::duplicates(tx, super::params(p)?),
        _ if name.starts_with("facet.") => facets::run(tx, name, p),
        _ => collections::run(tx, name, p),
    }
}
