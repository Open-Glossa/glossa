//! What reading a book records: the place reached, and what was copied against the licence's limit.

use super::tx::{Tx, int, row, string, text};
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
    let saved = string(&r, "value_json");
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

// Reading sessions: kept on this device only, so they are neither logged nor synced ------------

/// The longest time between two beats that still counts as one stretch of reading. The interface
/// beats every 15 s, so a longer silence means the person stopped.
const BEAT_GAP_MS: i64 = 45_000;
/// The most one list of sessions holds.
const MAX_SESSIONS: i64 = 5000;

#[derive(Serialize, Default)]
struct Session {
    id: String,
    item_id: String,
    started_at: i64,
    ended_at: i64,
    seconds: i64,
}

fn session(r: &crate::store::Row) -> Session {
    Session {
        id: string(r, "id"),
        item_id: string(r, "item_id"),
        started_at: int(r, "started_at"),
        ended_at: int(r, "ended_at"),
        seconds: int(r, "seconds"),
    }
}

#[derive(Deserialize)]
struct Beat {
    item_id: String,
    /// The time the session is counted at.
    ms: i64,
}

/// Counts the time since the last beat when it is short enough, and otherwise starts a new
/// session. Time only goes forward: a beat with the clock set back changes nothing.
fn beat(tx: &mut Tx, p: Beat) -> Res {
    let sql = "SELECT 1 AS n FROM items WHERE id = ? AND deleted_at IS NULL";
    if tx.first(sql, &[text(&p.item_id)])?.is_none() {
        return Err(not_found(format!("no item {}", p.item_id)));
    }
    let last = tx.first(
        "SELECT id, item_id, started_at, ended_at, seconds FROM reading_sessions
        WHERE item_id = ? ORDER BY ended_at DESC, started_at DESC LIMIT 1",
        &[text(&p.item_id)],
    )?;
    let t = p.ms;
    let s = match last.as_ref().map(session) {
        Some(last) if t < last.ended_at => return Ok(json!(last)),
        Some(mut last) if t - last.ended_at <= BEAT_GAP_MS => {
            last.ended_at = t;
            last.seconds = (t - last.started_at) / 1000;
            last
        }
        // A lone beat that nothing followed: its row is used again.
        Some(mut last) if last.seconds == 0 => {
            (last.started_at, last.ended_at) = (t, t);
            last
        }
        _ => Session {
            id: tx.new_id()?,
            item_id: p.item_id,
            started_at: t,
            ended_at: t,
            seconds: 0,
        },
    };
    tx.query(
        "INSERT INTO reading_sessions (id, item_id, started_at, ended_at, seconds)
        VALUES (?, ?, ?, ?, ?) ON CONFLICT(id) DO UPDATE SET started_at = excluded.started_at,
        ended_at = excluded.ended_at, seconds = excluded.seconds",
        &[
            text(&s.id),
            text(&s.item_id),
            Val::Int(s.started_at),
            Val::Int(s.ended_at),
            Val::Int(s.seconds),
        ],
    )?;
    Ok(json!(s))
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct Sessions {
    since: i64,
    limit: i64,
}

/// The sessions that ended at or after since and have counted time, oldest first.
fn sessions(tx: &Tx, p: Sessions) -> Res {
    let limit = if p.limit < 1 { 1000 } else { p.limit };
    let rows = tx.query(
        "SELECT id, item_id, started_at, ended_at, seconds FROM reading_sessions
        WHERE ended_at >= ? AND seconds > 0 ORDER BY ended_at, id LIMIT ?",
        &[Val::Int(p.since.max(0)), Val::Int(limit.min(MAX_SESSIONS))],
    )?;
    Ok(json!(rows.iter().map(session).collect::<Vec<_>>()))
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "reading.position" => position(tx, params(p)?),
        "reading.set_position" => set_position(tx, params(p)?),
        "reading.copy" => copy(tx, params(p)?),
        "reading.beat" => beat(tx, params(p)?),
        "reading.sessions" => sessions(tx, params(p)?),
        _ => Err(format!("core: no command {name}").into()),
    }
}
