//! Recording books' licences (library.set_licence). The rules themselves are in crate::licence.

use super::{BATCH, existing_items, marks, strings};
use crate::commands::tx::{Tx, int, nullable, row, string, text};
use crate::commands::{Res, bad_params, stored};
use crate::licence::{self, Licence, Limit};
use crate::store::{Row, Val};
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::collections::HashMap;

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SetParams {
    item_ids: Option<Vec<String>>,
    pending: bool,
    folder_id: String,
    use_suggested: bool,
    #[serde(rename = "type")]
    kind_of: String,
    spdx: String,
    rights_holder: String,
    url: String,
    attribution: String,
    print_limit: Option<Limit>,
    export_limit: Option<Limit>,
    no_limits: bool,
    commercial_allowed: Option<bool>,
    share_allowed: Option<bool>,
    store_allowed: Option<bool>,
    ai_use: String,
    ai_cap_percent: f64,
    ai_cap_days: i64,
    ai_permission: bool,
    /// The local date, which the app gives.
    today: String,
}

impl SetParams {
    /// The licence with what the person gave.
    fn apply(&self, mut l: Licence) -> Licence {
        let set = |to: &mut String, value: &str| {
            if !value.is_empty() {
                *to = value.into();
            }
        };
        set(&mut l.rights_holder, &self.rights_holder);
        set(&mut l.url, &self.url);
        set(&mut l.attribution, &self.attribution);
        if self.use_suggested {
            set(&mut l.spdx, &self.spdx);
        }
        if self.no_limits {
            (l.print_limit, l.export_limit) = (None, None);
        }
        if self.print_limit.is_some() {
            l.print_limit = self.print_limit.clone();
        }
        if self.export_limit.is_some() {
            l.export_limit = self.export_limit.clone();
        }
        l.commercial_allowed = self.commercial_allowed.unwrap_or(l.commercial_allowed);
        l.share_allowed = self.share_allowed.unwrap_or(l.share_allowed);
        l.store_allowed = self.store_allowed.unwrap_or(l.store_allowed);
        l.confirmed_by_user = true;
        l.origin = "user".into();
        l
    }
}

/// The books with no licence decided yet.
fn pending(tx: &Tx, folder_id: &str) -> Res<Vec<String>> {
    let mut sql = "SELECT i.id FROM items i WHERE i.deleted_at IS NULL
			AND NOT EXISTS (SELECT 1 FROM licences l WHERE l.item_id = i.id)"
        .to_string();
    let mut args = Vec::new();
    if !folder_id.is_empty() {
        sql += " AND EXISTS (SELECT 1 FROM files f WHERE f.item_id = i.id AND f.folder_id = ? AND f.deleted_at IS NULL)";
        args.push(text(folder_id));
    }
    sql += " ORDER BY i.id";
    strings(tx, &sql, "id", &args)
}

/// The licences recorded for items, with the ids of their rows.
fn held(tx: &Tx, ids: &[String]) -> Res<HashMap<String, (String, Licence)>> {
    let (marks, args) = marks(ids);
    let sql = format!("SELECT * FROM licences WHERE item_id IN ({marks})");
    let rows = tx.query(&sql, &args)?;
    Ok(rows
        .iter()
        .map(|r| (string(r, "item_id"), (string(r, "id"), from_row(r))))
        .collect())
}

fn from_row(r: &Row) -> Licence {
    let limit = |column| serde_json::from_str::<Limit>(&string(r, column)).ok();
    Licence {
        kind_of: string(r, "type"),
        spdx: string(r, "spdx_or_cc"),
        rights_holder: string(r, "rights_holder"),
        url: string(r, "licence_url"),
        attribution: string(r, "attribution_text"),
        print_limit: limit("print_limit"),
        export_limit: limit("export_limit"),
        commercial_allowed: int(r, "commercial_allowed") == 1,
        share_allowed: int(r, "share_allowed") == 1,
        store_allowed: int(r, "store_allowed") == 1,
        confirmed_by_user: int(r, "confirmed_by_user") == 1,
        ai_use: string(r, "ai_use"),
        ai_words: string(r, "ai_words"),
        ai_confirmed: string(r, "ai_confirmed"),
        ai_cap_percent: match r.get("ai_cap_percent") {
            Some(Val::Real(v)) => *v,
            Some(Val::Int(v)) => *v as f64,
            _ => 0.0,
        },
        ai_cap_days: int(r, "ai_cap_days"),
        ai_cap_confirmed: string(r, "ai_cap_confirmed"),
        origin: string(r, "origin"),
    }
}

/// Records a book's licence, in the row it has or a new one.
fn put(tx: &mut Tx, item: &str, licence_id: Option<&str>, l: &Licence) -> Res<()> {
    let limit = |l: &Option<Limit>| -> Res<Val> {
        Ok(match l {
            Some(l) => text(stored(l)?),
            None => Val::Null,
        })
    };
    let flag = |b: bool| Val::Int(b.into());
    let origin = match l.origin.as_str() {
        "" => "user",
        origin => origin,
    };
    let cap = match l.ai_cap_percent {
        0.0 => Val::Null,
        percent => Val::Real(percent),
    };
    let days = match l.ai_cap_days {
        0 => Val::Null,
        days => Val::Int(days),
    };
    let mut fields = row([
        ("type", text(&l.kind_of)),
        ("spdx_or_cc", nullable(&l.spdx)),
        ("rights_holder", nullable(&l.rights_holder)),
        ("licence_url", nullable(&l.url)),
        ("attribution_text", nullable(&l.attribution)),
        ("print_limit", limit(&l.print_limit)?),
        ("export_limit", limit(&l.export_limit)?),
        ("commercial_allowed", flag(l.commercial_allowed)),
        ("share_allowed", flag(l.share_allowed)),
        ("store_allowed", flag(l.store_allowed)),
        ("confirmed_by_user", flag(l.confirmed_by_user)),
        ("origin", text(origin)),
        ("ai_use", nullable(&l.ai_use)),
        ("ai_words", nullable(&l.ai_words)),
        ("ai_confirmed", nullable(&l.ai_confirmed)),
        ("ai_cap_percent", cap),
        ("ai_cap_days", days),
        ("ai_cap_confirmed", nullable(&l.ai_cap_confirmed)),
        ("updated_at", Val::Int(tx.ctx.now)),
    ]);
    if let Some(id) = licence_id {
        return tx.update("licences", &row([("id", text(id))]), &fields);
    }
    let id = tx.new_id()?;
    fields.0.push(("id".into(), text(id)));
    fields.0.push(("item_id".into(), text(item)));
    tx.create("licences", &fields)
}

/// What each book's own details say about rights.
fn rights_of(tx: &Tx, ids: &[String]) -> Res<HashMap<String, String>> {
    let (marks, args) = marks(ids);
    let sql = format!(
        "SELECT item_id, value FROM item_facets WHERE facet = 'rights' AND item_id IN ({marks})"
    );
    let rows = tx.query(&sql, &args)?;
    Ok(rows
        .iter()
        .map(|r| (string(r, "item_id"), string(r, "value")))
        .collect())
}

fn suggested(rights: &HashMap<String, String>, id: &str) -> Licence {
    licence::detect(rights.get(id).map_or("", String::as_str))
}

pub fn set(tx: &mut Tx, p: SetParams) -> Res {
    let item_ids = p.item_ids.clone().unwrap_or_default();
    if item_ids.is_empty() != p.pending {
        return Err(bad_params("give either item_ids or pending"));
    }
    let ai_only = p.kind_of.is_empty()
        && !p.use_suggested
        && (!p.ai_use.is_empty() || p.ai_cap_percent != 0.0 || p.ai_cap_days != 0);
    if !p.kind_of.is_empty() == p.use_suggested && !ai_only {
        return Err(bad_params(
            "give either type or use_suggested (or only ai_use or an AI cap)",
        ));
    }
    if !matches!(p.ai_use.as_str(), "" | "allowed" | "local" | "none") {
        return Err(bad_params("ai_use must be allowed, local or none"));
    }
    let base = match p.kind_of.as_str() {
        "" => Licence::default(),
        kind_of => licence::defaults(kind_of, &p.spdx).map_err(bad_params)?,
    };
    let ids = if p.pending {
        pending(tx, &p.folder_id)?
    } else {
        existing_items(tx, &item_ids)?
    };
    for batch in ids.chunks(BATCH) {
        let held = held(tx, batch)?;
        let rights = match p.use_suggested {
            true => rights_of(tx, batch)?,
            false => HashMap::new(),
        };
        for id in batch {
            let current = held.get(id);
            let mut l = if p.use_suggested {
                suggested(&rights, id)
            } else if ai_only {
                current.map_or_else(licence::default, |c| c.1.clone())
            } else {
                // Another type keeps what the item's record says about AI.
                let mut l = base.clone();
                if let Some((_, c)) = current {
                    l.ai_use = c.ai_use.clone();
                    l.ai_words = c.ai_words.clone();
                    l.ai_confirmed = c.ai_confirmed.clone();
                    l.ai_cap_percent = c.ai_cap_percent;
                    l.ai_cap_days = c.ai_cap_days;
                    l.ai_cap_confirmed = c.ai_cap_confirmed.clone();
                }
                l
            };
            // A change of the AI rule alone does not confirm the rest of the licence.
            if !ai_only {
                l = p.apply(l);
            }
            if !p.ai_use.is_empty() {
                l = l
                    .with_ai(&p.ai_use, p.ai_permission, &p.today, false)
                    .map_err(bad_params)?;
            }
            if p.ai_cap_percent != 0.0 || p.ai_cap_days != 0 {
                l = l
                    .with_ai_cap(p.ai_cap_percent, p.ai_cap_days, p.ai_permission, &p.today)
                    .map_err(bad_params)?;
            }
            put(tx, id, current.map(|c| c.0.as_str()), &l)?;
        }
    }
    Ok(json!({"updated": ids.len()}))
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct FillParams {
    folder_id: String,
}

/// Gives every book in a folder that has no licence row the licence its own details name, or a
/// personal copy. Licences already recorded, above all the user's, are left alone.
pub fn fill(tx: &mut Tx, p: FillParams) -> Res<Json> {
    let ids = pending(tx, &p.folder_id)?;
    for batch in ids.chunks(BATCH) {
        let rights = rights_of(tx, batch)?;
        for id in batch {
            put(tx, id, None, &suggested(&rights, id))?;
        }
    }
    Ok(json!(ids.len()))
}
