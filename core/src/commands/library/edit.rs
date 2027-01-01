//! Editing a book's catalogue details and removing books (library.update_item and
//! library.remove_items).

use super::{BATCH, marks, strings};
use crate::commands::tx::{Tx, by_id, nullable, row, string, text};
use crate::commands::{Res, bad_params, not_found};
use crate::store::{Row, Val};
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::collections::HashMap;

#[derive(Deserialize, Default)]
#[serde(default)]
struct Facet {
    facet: String,
    value: String,
}

/// A credited person, with the names already tidied by the app.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Person {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "SortName")]
    sort_name: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Update {
    id: String,
    kind: Option<String>,
    title: Option<String>,
    subtitle: Option<String>,
    language: Option<String>,
    year: Option<i64>,
    publisher: Option<String>,
    series: Option<String>,
    series_no: Option<String>,
    isbn: Option<String>,
    /// The new authors, in order; absent to leave them as they are.
    people: Option<Vec<Person>>,
    add_facets: Option<Vec<Facet>>,
    remove_facets: Option<Vec<Facet>>,
}

impl Update {
    fn fields(&self) -> Res<Row> {
        let mut out = Row::default();
        for (column, value) in [
            ("kind", &self.kind),
            ("title", &self.title),
            ("subtitle", &self.subtitle),
            ("language", &self.language),
            ("publisher", &self.publisher),
            ("series", &self.series),
            ("series_no", &self.series_no),
            ("isbn", &self.isbn),
        ] {
            if let Some(v) = value {
                out.set(column, nullable(v.trim()));
            }
        }
        if let Some(year) = self.year {
            out.set("year", if year == 0 { Val::Null } else { Val::Int(year) });
        }
        for column in ["kind", "title"] {
            if out.get(column) == Some(&Val::Null) {
                return Err(bad_params(format!("{column} cannot be empty")));
            }
        }
        Ok(out)
    }
}

/// The person of each name, making any who is new.
fn people_ids(tx: &mut Tx, people: &[Person]) -> Res<Vec<String>> {
    let names: Vec<&str> = people.iter().map(|p| p.name.as_str()).collect();
    let mut known = HashMap::new();
    for batch in names.chunks(BATCH) {
        let (marks, args) = marks(batch);
        let sql = format!(
            "SELECT name, MIN(id) AS id FROM people WHERE name IN ({marks}) GROUP BY name"
        );
        for r in tx.query(&sql, &args)? {
            known.insert(string(&r, "name"), string(&r, "id"));
        }
    }
    let mut out = Vec::new();
    for p in people {
        let id = match known.get(&p.name) {
            Some(id) => id.clone(),
            None => {
                let id = tx.new_id()?;
                let new = row([
                    ("id", text(&id)),
                    ("name", text(&p.name)),
                    ("sort_name", text(&p.sort_name)),
                ]);
                tx.create("people", &new)?;
                known.insert(p.name.clone(), id.clone());
                id
            }
        };
        out.push(id);
    }
    Ok(out)
}

fn replace_authors(tx: &mut Tx, item: &str, people: &[Person]) -> Res<()> {
    let sql = "SELECT person_id FROM item_people WHERE item_id = ? AND role = 'author'";
    let credit = |person: &str| {
        row([
            ("item_id", text(item)),
            ("person_id", text(person)),
            ("role", text("author")),
        ])
    };
    for person in strings(tx, sql, "person_id", &[text(item)])? {
        tx.delete("item_people", &credit(&person))?;
    }
    for (i, person) in people_ids(tx, people)?.iter().enumerate() {
        let mut new = credit(person);
        new.set("position", Val::Int(i as i64));
        tx.create("item_people", &new)?;
    }
    Ok(())
}

fn edit_facets(tx: &mut Tx, item: &str, add: &[Facet], remove: &[Facet]) -> Res<()> {
    let key = |facet: &str, value: &str| {
        row([
            ("item_id", text(item)),
            ("facet", text(facet)),
            ("value", text(value)),
        ])
    };
    for f in remove {
        let key = key(&f.facet, &f.value);
        if tx.get("item_facets", &key)?.is_some() {
            tx.delete("item_facets", &key)?;
        }
    }
    for f in add {
        let (facet, value) = (f.facet.trim(), f.value.trim());
        if facet.is_empty() || value.is_empty() {
            return Err(bad_params("a facet needs a name and a value"));
        }
        let mut new = key(facet, value);
        if tx.get("item_facets", &new)?.is_none() {
            new.set("origin", text("user"));
            tx.create("item_facets", &new)?;
        }
    }
    Ok(())
}

pub fn update_item(tx: &mut Tx, p: Update) -> Res {
    let mut fields = p.fields()?;
    let item = tx
        .get("items", &by_id(&p.id))?
        .ok_or_else(|| not_found(format!("no item {}", p.id)))?;
    if item.value("deleted_at") != Val::Null {
        return Err(not_found(format!("item {} is deleted", p.id)));
    }
    if let Some(people) = &p.people {
        replace_authors(tx, &p.id, people)?;
    }
    edit_facets(
        tx,
        &p.id,
        p.add_facets.as_deref().unwrap_or_default(),
        p.remove_facets.as_deref().unwrap_or_default(),
    )?;
    fields.set("updated_at", Val::Int(tx.ctx.now));
    tx.update("items", &by_id(&p.id), &fields)?;
    Ok(Json::Null)
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Remove {
    item_ids: Option<Vec<String>>,
}

/// Takes books out of the library. Nothing on disk is touched. The books wait in the bin
/// (bin.restore brings them back), and ignored_files tells the scan to leave their files alone.
pub fn remove_items(tx: &mut Tx, p: Remove) -> Res {
    let ids = p.item_ids.unwrap_or_default();
    if ids.is_empty() {
        return Err(bad_params("name at least one book"));
    }
    let mut removed = Vec::new();
    for batch in ids.chunks(BATCH) {
        let (list, args) = marks(batch);
        let sql = format!("SELECT id FROM items WHERE deleted_at IS NULL AND id IN ({list})");
        let live = strings(tx, &sql, "id", &args)?;
        if live.is_empty() {
            continue;
        }
        let (list, args) = marks(&live);
        let sql = format!(
            "SELECT id, item_id, folder_id, rel_path FROM files WHERE deleted_at IS NULL AND item_id IN ({list})"
        );
        for file in tx.query(&sql, &args)? {
            tx.delete("files", &by_id(&string(&file, "id")))?;
            let (folder, path) = (file.value("folder_id"), file.value("rel_path"));
            let key = row([("folder_id", folder), ("rel_path", path)]);
            if tx.get("ignored_files", &key)?.is_some() {
                tx.purge("ignored_files", &key)?;
            }
            let mut ignored = key;
            ignored.set("item_id", file.value("item_id"));
            ignored.set("removed_at", Val::Int(tx.ctx.now));
            tx.create("ignored_files", &ignored)?;
        }
        for id in &live {
            tx.delete("items", &by_id(id))?;
        }
        removed.extend(live);
    }
    Ok(json!({"removed": removed.len(), "ids": removed}))
}
