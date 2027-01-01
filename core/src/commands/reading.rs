//! What reading a book records: the place reached, and what was copied against the licence's limit.

use super::tx::{Tx, int, row, text};
use super::{Res, not_found, params, stored};
use crate::licence::Licence;
use crate::store::Val;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

/// Licence limits are in pages: copied text is measured in this many characters a page.
const CHARS_PER_PAGE: i64 = 2000;

/// Where the user was reading.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Position {
    #[serde(skip_serializing_if = "String::is_empty")]
    file_id: String,
    section: i64,
    #[serde(skip_serializing_if = "zero")]
    para: i64,
    #[serde(skip_serializing_if = "zero")]
    updated_at: i64,
}

fn zero(v: &i64) -> bool {
    *v == 0
}

fn position_key(item: &str) -> String {
    format!("reader.position.{item}")
}

#[derive(Deserialize)]
struct Item {
    item_id: String,
}

/// The saved place in a book, or null.
fn position(tx: &mut Tx, p: Item) -> Res {
    let sql = "SELECT value_json FROM settings WHERE key = ?";
    let Some(r) = tx.first(sql, &[text(position_key(&p.item_id))])? else {
        return Ok(Json::Null);
    };
    let saved = super::tx::string(&r, "value_json");
    Ok(serde_json::from_str::<Position>(&saved).map_or(Json::Null, |p| json!(p)))
}

#[derive(Deserialize)]
struct SetPosition {
    item_id: String,
    #[serde(default)]
    file_id: String,
    section: i64,
    #[serde(default)]
    para: i64,
}

fn set_position(tx: &mut Tx, p: SetPosition) -> Res {
    let sql = "SELECT 1 AS n FROM items WHERE id = ? AND deleted_at IS NULL";
    if tx.first(sql, &[text(&p.item_id)])?.is_none() {
        return Err(not_found(format!("no item {}", p.item_id)));
    }
    let position = Position {
        file_id: p.file_id,
        section: p.section,
        para: p.para,
        updated_at: tx.ctx.now,
    };
    let key = position_key(&p.item_id);
    let value = text(stored(&position)?);
    let at = row([("key", text(&key))]);
    if tx.get("settings", &at)?.is_some() {
        tx.update("settings", &at, &row([("value_json", value)]))?;
    } else {
        tx.create(
            "settings",
            &row([("key", text(&key)), ("value_json", value)]),
        )?;
    }
    Ok(json!(position))
}

#[derive(Deserialize)]
struct Copy {
    item_id: String,
    text: String,
    /// The local date, which the daily limit counts by.
    day: String,
    #[serde(default)]
    preview: bool,
    /// The credit to add when the licence asks for none, if the person wants one.
    #[serde(default)]
    credit: String,
    /// The book's length, for a limit that is a percentage.
    #[serde(default)]
    total_pages: i64,
    licence: Licence,
}

#[derive(Serialize, Default)]
struct Copied {
    allowed: bool,
    text: String,
    attribution: String,
    reason: String,
    chars: i64,
    copied_today: i64,
    daily_limit: i64,
    confirm: bool,
}

/// Copies text from a book within its licence, which limits both one copy and a day's copies.
fn copy(tx: &mut Tx, p: Copy) -> Res {
    let sql = "SELECT COALESCE(SUM(chars), 0) AS n FROM copy_log WHERE item_id = ? AND day = ? AND action = 'export'";
    let used = tx
        .first(sql, &[text(&p.item_id), text(&p.day)])?
        .map_or(0, |r| int(&r, "n"));
    let n = p.text.chars().count() as i64;
    let mut out = Copied {
        chars: n,
        copied_today: used,
        attribution: p.licence.attribution_line(),
        confirm: !p.licence.confirmed_by_user,
        ..Copied::default()
    };
    let pages = |chars: i64| (chars + CHARS_PER_PAGE - 1) / CHARS_PER_PAGE;
    let once = p.licence.may_export(pages(n), p.total_pages);
    let daily = p.licence.may_export(pages(used + n), p.total_pages);
    out.daily_limit = daily.max_pages * CHARS_PER_PAGE;
    if !once.allowed {
        out.reason = format!(
            "this selection is too long to copy: {} (about {} characters)",
            once.reason,
            once.max_pages * CHARS_PER_PAGE
        );
        return Ok(json!(out));
    }
    if !daily.allowed {
        out.reason = format!(
            "the licence allows copying about {} characters of this book a day, and {used} have been copied today",
            out.daily_limit
        );
        return Ok(json!(out));
    }
    out.allowed = true;
    if p.preview {
        return Ok(json!(out));
    }
    let entry = row([
        ("id", text(tx.new_id()?)),
        ("item_id", text(&p.item_id)),
        ("day", text(&p.day)),
        ("chars", Val::Int(n)),
        ("created_at", Val::Int(tx.ctx.now)),
    ]);
    tx.create("copy_log", &entry)?;
    out.copied_today += n;
    if out.attribution.is_empty() {
        out.attribution = p.credit;
    }
    out.text = match out.attribution.as_str() {
        "" => p.text,
        credit => format!("{}\n\n{credit}", p.text.trim_end_matches(['\r', '\n', ' '])),
    };
    Ok(json!(out))
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "reading.position" => position(tx, params(p)?),
        "reading.set_position" => set_position(tx, params(p)?),
        "reading.copy" => copy(tx, params(p)?),
        _ => Err(format!("core: no command {name}").into()),
    }
}
