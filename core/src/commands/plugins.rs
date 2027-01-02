//! What the library keeps for plugins: their links to outside items (the plugin_links table) and their settings.

use super::tx::{Tx, int, row, string, text};
use super::{Res, params};
use crate::store::{Row, Val};
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::collections::HashSet;

/// The most links one listing gives.
const LIST_LIMIT: usize = 20000;

#[derive(Deserialize)]
struct Of {
    plugin: String,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    kind: String,
    #[serde(default, rename = "itemId")]
    item: String,
    #[serde(default)]
    prefix: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    kind: String,
    item_id: String,
    outside_id: String,
    #[serde(default)]
    fingerprint: String,
    /// JSON, kept as written.
    #[serde(default)]
    extra: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Name {
    kind: String,
    item_id: String,
}

#[derive(Deserialize)]
struct Batch {
    plugin: String,
    scope: String,
    #[serde(default)]
    set: Option<Vec<Link>>,
    #[serde(default)]
    remove: Option<Vec<Name>>,
}

#[derive(Deserialize)]
struct Settings {
    plugin: String,
    #[serde(default)]
    scope: String,
    /// The settings object as JSON.
    #[serde(default)]
    value: String,
}

const SELECT: &str =
    "SELECT kind, item_id, outside_id, fingerprint, extra_json, updated_at FROM plugin_links";

fn link_json(r: &Row) -> Json {
    json!({"kind": string(r, "kind"), "itemId": string(r, "item_id"), "outsideId": string(r, "outside_id"),
        "fingerprint": string(r, "fingerprint"), "extra": string(r, "extra_json"), "updatedAt": int(r, "updated_at")})
}

fn key(scope: &str, plugin: &str, kind: &str, item: &str) -> Row {
    row([
        ("scope", text(scope)),
        ("plugin_id", text(plugin)),
        ("kind", text(kind)),
        ("item_id", text(item)),
    ])
}

/// The keys of the rows a query of scope, plugin_id, kind and item_id finds.
fn keys(tx: &Tx, condition: &str, args: &[Val]) -> Res<Vec<Row>> {
    let sql = format!("SELECT scope, plugin_id, kind, item_id FROM plugin_links WHERE {condition}");
    Ok(tx
        .query(&sql, args)?
        .iter()
        .map(|r| {
            key(
                &string(r, "scope"),
                &string(r, "plugin_id"),
                &string(r, "kind"),
                &string(r, "item_id"),
            )
        })
        .collect())
}

fn list(tx: &Tx, of: &Of) -> Res {
    let mut sql = format!("{SELECT} WHERE scope = ? AND plugin_id = ?");
    let mut args = vec![text(&of.scope), text(&of.plugin)];
    if !of.kind.is_empty() {
        sql.push_str(" AND kind = ?");
        args.push(text(&of.kind));
    }
    if !of.prefix.is_empty() {
        sql.push_str(" AND substr(item_id, 1, ?) = ?");
        args.push(Val::Int(of.prefix.chars().count() as i64));
        args.push(text(&of.prefix));
    }
    sql.push_str(&format!(" ORDER BY kind, item_id LIMIT {LIST_LIMIT}"));
    Ok(tx.query(&sql, &args)?.iter().map(link_json).collect())
}

/// Makes, changes and removes links. An outside item has one match: another item holding an outside id that is set
/// here loses its link.
fn batch(tx: &mut Tx, b: Batch) -> Res {
    let (set, remove) = (b.set.unwrap_or_default(), b.remove.unwrap_or_default());
    let mut others = Vec::new();
    for l in &set {
        others.extend(keys(
            tx,
            "scope = ? AND plugin_id = ? AND outside_id = ? AND NOT (kind = ? AND item_id = ?)",
            &[
                text(&b.scope),
                text(&b.plugin),
                text(&l.outside_id),
                text(&l.kind),
                text(&l.item_id),
            ],
        )?);
    }
    let mut gone = HashSet::new();
    for k in others {
        if gone.insert((string(&k, "kind"), string(&k, "item_id")))
            && tx.get("plugin_links", &k)?.is_some()
        {
            tx.delete("plugin_links", &k)?;
        }
    }
    for n in remove {
        let k = key(&b.scope, &b.plugin, &n.kind, &n.item_id);
        if tx.get("plugin_links", &k)?.is_some() {
            tx.delete("plugin_links", &k)?;
        }
    }
    for l in set {
        let k = key(&b.scope, &b.plugin, &l.kind, &l.item_id);
        let extra = if matches!(l.extra.as_str(), "" | "null") {
            "{}"
        } else {
            &l.extra
        };
        let fields = [
            ("outside_id", text(&l.outside_id)),
            ("fingerprint", text(&l.fingerprint)),
            ("extra_json", text(extra)),
            ("updated_at", Val::Int(tx.ctx.now)),
        ];
        if tx.get("plugin_links", &k)?.is_some() {
            tx.update("plugin_links", &k, &row(fields))?;
        } else {
            let mut new = k;
            for (column, value) in fields {
                new.set(column, value);
            }
            tx.create("plugin_links", &new)?;
        }
    }
    Ok(Json::Null)
}

/// A per-device setting never syncs (core/src/store).
fn settings_key(plugin: &str, scope: &str) -> String {
    let area = if scope == "library" {
        "plugin.settings."
    } else {
        "plugin.device."
    };
    format!("{area}{plugin}")
}

/// Reads one row of the settings table.
pub(super) fn setting(tx: &Tx, name: &str) -> Res<Option<String>> {
    let found = tx.first(
        "SELECT value_json FROM settings WHERE key = ?",
        &[text(name)],
    )?;
    Ok(found.map(|r| string(&r, "value_json")))
}

/// Writes one row of the settings table.
pub(super) fn set_setting(tx: &mut Tx, name: &str, value: &str) -> Res<()> {
    let k = row([("key", text(name))]);
    if tx.get("settings", &k)?.is_some() {
        tx.update("settings", &k, &row([("value_json", text(value))]))
    } else {
        tx.create(
            "settings",
            &row([("key", text(name)), ("value_json", text(value))]),
        )
    }
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "plugin.link.get" => {
            let of: Of = params(p)?;
            let sql =
                format!("{SELECT} WHERE scope = ? AND plugin_id = ? AND kind = ? AND item_id = ?");
            let args = [
                text(&of.scope),
                text(&of.plugin),
                text(&of.kind),
                text(&of.item),
            ];
            Ok(tx.first(&sql, &args)?.map_or(Json::Null, |r| link_json(&r)))
        }
        "plugin.link.list" => list(tx, &params(p)?),
        "plugin.link.count" => {
            let of: Of = params(p)?;
            let found = tx.first(
                "SELECT COUNT(*) AS n FROM plugin_links WHERE plugin_id = ?",
                &[text(&of.plugin)],
            )?;
            Ok(found.map_or(0, |r| int(&r, "n")).into())
        }
        "plugin.link" => batch(tx, params(p)?),
        "plugin.unlink" => {
            let of: Of = params(p)?;
            let k = key(&of.scope, &of.plugin, &of.kind, &of.item);
            if tx.get("plugin_links", &k)?.is_some() {
                tx.delete("plugin_links", &k)?;
            }
            Ok(Json::Null)
        }
        "plugin.unlink_all" => {
            let of: Of = params(p)?;
            for k in keys(tx, "plugin_id = ?", &[text(&of.plugin)])? {
                tx.delete("plugin_links", &k)?;
            }
            Ok(Json::Null)
        }
        "plugin.settings.load" => {
            let s: Settings = params(p)?;
            Ok(setting(tx, &settings_key(&s.plugin, &s.scope))?
                .unwrap_or_default()
                .into())
        }
        "plugin.settings.save" => {
            let s: Settings = params(p)?;
            set_setting(tx, &settings_key(&s.plugin, &s.scope), &s.value)?;
            Ok(Json::Null)
        }
        "plugin.settings.delete" => {
            let s: Settings = params(p)?;
            for scope in ["device", "library"] {
                let k = row([("key", text(settings_key(&s.plugin, scope)))]);
                if tx.get("settings", &k)?.is_some() {
                    tx.delete("settings", &k)?;
                }
            }
            Ok(Json::Null)
        }
        _ => Err(format!("core: no command {name}").into()),
    }
}
