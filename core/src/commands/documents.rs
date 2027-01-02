//! Sermons, lessons and Bible studies (internal/document): a title, passages, an outline and the
//! text in Markdown. The app registers document.* and note.turn_into and hands the work here.
//! Quoting Bible text is put together by the app, which holds the Bibles; `append` saves it.

use super::reference;
use super::tx::{by_id, int, nullable, row, string, text};
use super::{Res, Tx, bad_params, not_found, params, stored};
use crate::store::{Row, Val};
use crate::verse::Range;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

const MAX_TITLE: usize = 300;
const MAX_THEME: usize = 200;
const MAX_PASSAGES: usize = 20;
const MAX_POINTS: usize = 200;
const MAX_BODY: usize = 4 << 20;

const SELECT: &str = "SELECT id, kind, title, body_md, outline_json, created_at, updated_at,
    COALESCE(deleted_at, 0) AS deleted_at, COALESCE(preached_on, '') AS preached_on,
    COALESCE(theme, '') AS theme, COALESCE(folder_id, '') AS folder_id FROM documents";

/// One point of an outline.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Point {
    pub h: String,
    #[serde(rename = "ref", skip_serializing_if = "String::is_empty")]
    pub on: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub level: i64,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

/// How outline_json is stored. Older rows may hold just the points as an array.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Outline {
    /// The first passage, kept for older readers.
    #[serde(skip_serializing_if = "String::is_empty")]
    passage: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    passages: Vec<String>,
    points: Vec<Point>,
    /// Kept from the note this was turned from.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    /// That note's id.
    #[serde(skip_serializing_if = "String::is_empty")]
    from_note: String,
}

impl Outline {
    fn read(raw: &str) -> Outline {
        let raw = raw.trim();
        if raw.starts_with('[') {
            Outline {
                points: serde_json::from_str(raw).unwrap_or_default(),
                ..Outline::default()
            }
        } else {
            serde_json::from_str(raw).unwrap_or_default()
        }
    }

    /// The passages; a row from before several passages holds just `passage`.
    fn all(&self) -> Vec<String> {
        if !self.passages.is_empty() {
            self.passages.clone()
        } else if !self.passage.is_empty() {
            vec![self.passage.clone()]
        } else {
            Vec::new()
        }
    }
}

#[derive(Serialize, Clone)]
struct Ref {
    start: i64,
    end: i64,
    display: String,
    osis: String,
}

/// The reference a text names, or None for an empty one.
fn reference_of(s: &str) -> Res<Option<Ref>> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    let r = reference::parse(s).map_err(bad_params)?;
    let mut osis = reference::osis(r.start);
    if r.end != r.start {
        osis = format!("{osis}-{}", reference::osis(r.end));
    }
    Ok(Some(Ref {
        start: r.start,
        end: r.end,
        display: reference::display(r),
        osis,
    }))
}

#[derive(Serialize)]
struct Document {
    id: String,
    kind: String,
    title: String,
    passage: Option<Ref>,
    passages: Vec<Ref>,
    tags: Vec<String>,
    from_note: String,
    points: Vec<Point>,
    body: String,
    words: usize,
    preached_on: String,
    theme: String,
    folder_id: String,
    created_at: i64,
    updated_at: i64,
    deleted_at: i64,
}

fn document(r: &Row) -> Document {
    let o = Outline::read(&string(r, "outline_json"));
    let passages: Vec<Ref> = o
        .all()
        .iter()
        .filter_map(|x| reference_of(x).ok().flatten())
        .collect();
    let body = string(r, "body_md");
    Document {
        id: string(r, "id"),
        kind: string(r, "kind"),
        title: string(r, "title"),
        passage: passages.first().cloned(),
        passages,
        tags: o.tags,
        from_note: o.from_note,
        points: o.points,
        words: body.split_whitespace().count(),
        body,
        preached_on: string(r, "preached_on"),
        theme: string(r, "theme"),
        folder_id: string(r, "folder_id"),
        created_at: int(r, "created_at"),
        updated_at: int(r, "updated_at"),
        deleted_at: int(r, "deleted_at"),
    }
}

fn documents(tx: &Tx, rest: &str, args: &[Val]) -> Res<Vec<Document>> {
    let rows = tx.query(&format!("{SELECT} {rest}"), args)?;
    Ok(rows.iter().map(document).collect())
}

pub fn get(tx: &Tx, id: &str) -> Res {
    let found = documents(tx, "WHERE id = ? AND deleted_at IS NULL", &[text(id)])?;
    let found = found.into_iter().next();
    let found = found.ok_or_else(|| not_found(format!("no document {id}")))?;
    Ok(serde_json::to_value(found)?)
}

fn clean_title(s: &str) -> Res<String> {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.len() > MAX_TITLE {
        return Err(bad_params(format!(
            "the title can be up to {MAX_TITLE} characters"
        )));
    }
    Ok(s)
}

fn clean_kind(k: &str) -> Res<&str> {
    match k {
        "" => Ok("sermon"),
        "sermon" | "lesson" | "study" => Ok(k),
        _ => Err(bad_params("kind must be sermon, lesson or study")),
    }
}

/// Checks the passages and points and returns outline_json, keeping `keep`'s tags and note.
fn clean_outline(passages: &[String], points: &[Point], keep: Outline) -> Res<String> {
    let mut o = Outline {
        tags: keep.tags,
        from_note: keep.from_note,
        ..Outline::default()
    };
    if passages.len() > MAX_PASSAGES {
        return Err(bad_params(format!(
            "a document can have up to {MAX_PASSAGES} passages"
        )));
    }
    for x in passages {
        if let Some(r) = reference_of(x)? {
            o.passages.push(r.display);
        }
    }
    o.passage = o.passages.first().cloned().unwrap_or_default();
    if points.len() > MAX_POINTS {
        return Err(bad_params(format!(
            "an outline can have up to {MAX_POINTS} points"
        )));
    }
    for p in points {
        let h = p.h.split_whitespace().collect::<Vec<_>>().join(" ");
        if h.is_empty() && p.on.trim().is_empty() {
            continue;
        }
        if h.len() > MAX_TITLE {
            return Err(bad_params(format!(
                "an outline point can be up to {MAX_TITLE} characters"
            )));
        }
        let on = reference_of(&p.on)?.map_or_else(String::new, |r| r.display);
        let level = if p.level == 2 { 2 } else { 1 };
        o.points.push(Point { h, on, level });
    }
    stored(&o)
}

/// A YYYY-MM-DD date, or NULL for none.
fn clean_date(s: &str) -> Res<Val> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(Val::Null);
    }
    let real = || {
        let b = s.as_bytes();
        let shaped = b.len() == 10
            && b.iter().enumerate().all(|(i, c)| match i {
                4 | 7 => *c == b'-',
                _ => c.is_ascii_digit(),
            });
        if !shaped {
            return false;
        }
        let number = |from: usize, to: usize| s[from..to].parse::<u32>().unwrap_or(0);
        let (y, m, d) = (number(0, 4), number(5, 7), number(8, 10));
        let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
        let days = match m {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => 28 + u32::from(leap),
            _ => 0,
        };
        (1..=days).contains(&d)
    };
    if !real() {
        return Err(bad_params(
            "the date preached must be YYYY-MM-DD, e.g. 2026-11-01",
        ));
    }
    Ok(text(s))
}

fn clean_theme(s: &str) -> Res<Val> {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.len() > MAX_THEME {
        return Err(bad_params(format!(
            "the theme can be up to {MAX_THEME} characters"
        )));
    }
    Ok(nullable(&s))
}

/// The title a document gets when none is given.
fn untitled(kind: &str) -> String {
    match kind {
        "lesson" => "Untitled lesson",
        "study" => "Untitled study",
        _ => "Untitled sermon",
    }
    .to_string()
}

fn folder_is_live(tx: &mut Tx, id: &str) -> Res<bool> {
    Ok(tx
        .get("folders", &by_id(id))?
        .is_some_and(|f| f.value("deleted_at") == Val::Null))
}

/// The folder to file under: NULL for none, or one that exists and is not in the bin.
fn folder(tx: &mut Tx, id: &str) -> Res<Val> {
    if !id.is_empty() && !folder_is_live(tx, id)? {
        return Err(not_found(format!("no folder {id}")));
    }
    Ok(nullable(id))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Create {
    pub kind: String,
    pub title: String,
    pub passage: String,
    pub passages: Option<Vec<String>>,
    pub points: Option<Vec<Point>>,
    pub body: String,
    pub preached_on: String,
    pub theme: String,
    pub folder_id: String,
    /// For an importer, which keeps the dates of what it brings in.
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
}

pub fn create(tx: &mut Tx, p: Create) -> Res {
    let kind = clean_kind(&p.kind)?.to_string();
    let mut title = clean_title(&p.title)?;
    if title.is_empty() {
        title = untitled(&kind);
    }
    let passages = p.passages.unwrap_or_else(|| vec![p.passage.clone()]);
    let outline = clean_outline(
        &passages,
        p.points.as_deref().unwrap_or_default(),
        Outline::default(),
    )?;
    if p.body.len() > MAX_BODY {
        return Err(bad_params("the text is too long"));
    }
    let preached = clean_date(&p.preached_on)?;
    let theme = clean_theme(&p.theme)?;
    let folder = folder(tx, &p.folder_id)?;
    let id = tx.new_id()?;
    let now = tx.ctx.now;
    tx.create(
        "documents",
        &row([
            ("id", text(&id)),
            ("kind", text(kind)),
            ("title", text(title)),
            ("body_md", text(p.body)),
            ("outline_json", text(outline)),
            ("created_at", Val::Int(p.created_at.unwrap_or(now))),
            ("updated_at", Val::Int(p.updated_at.unwrap_or(now))),
            ("preached_on", preached),
            ("theme", theme),
            ("folder_id", folder),
        ]),
    )?;
    get(tx, &id)
}

/// A document that has not been deleted.
fn live(tx: &mut Tx, id: &str) -> Res<Row> {
    let cur = tx
        .get("documents", &by_id(id))?
        .ok_or_else(|| not_found(format!("no document {id}")))?;
    if cur.value("deleted_at") != Val::Null {
        return Err(not_found(format!("document {id} is deleted")));
    }
    Ok(cur)
}

/// An updated_at that moves forward even for two edits within one millisecond.
fn bumped(tx: &Tx, cur: &Row) -> Val {
    Val::Int(tx.ctx.now.max(int(cur, "updated_at") + 1))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Update {
    pub id: String,
    pub kind: Option<String>,
    pub title: Option<String>,
    pub passage: Option<String>,
    pub passages: Option<Vec<String>>,
    pub points: Option<Vec<Point>>,
    pub body: Option<String>,
    pub preached_on: Option<String>,
    pub theme: Option<String>,
    /// For an importer.
    pub updated_at: Option<i64>,
}

pub fn update(tx: &mut Tx, p: Update) -> Res {
    let mut fields = Row::default();
    let kind = p.kind.as_deref().map(clean_kind).transpose()?;
    if let Some(kind) = kind {
        fields.set("kind", text(kind));
    }
    if let Some(body) = &p.body {
        if body.len() > MAX_BODY {
            return Err(bad_params("the text is too long"));
        }
        fields.set("body_md", text(body));
    }
    if let Some(date) = &p.preached_on {
        fields.set("preached_on", clean_date(date)?);
    }
    if let Some(theme) = &p.theme {
        fields.set("theme", clean_theme(theme)?);
    }
    let title = p.title.as_deref().map(clean_title).transpose()?;
    let cur = live(tx, &p.id)?;
    if let Some(mut title) = title {
        if title.is_empty() {
            let now = string(&cur, "kind");
            title = untitled(kind.unwrap_or(&now));
        }
        fields.set("title", text(title));
    }
    if p.passage.is_some() || p.passages.is_some() || p.points.is_some() {
        let old = Outline::read(&string(&cur, "outline_json"));
        let mut passages = old.all();
        if let Some(one) = &p.passage {
            passages = vec![one.clone()];
        }
        if let Some(all) = p.passages {
            passages = all;
        }
        let points = p.points.unwrap_or_else(|| old.points.clone());
        fields.set(
            "outline_json",
            text(clean_outline(&passages, &points, old)?),
        );
    }
    if fields.0.is_empty() {
        return get(tx, &p.id);
    }
    let at = p.updated_at.map_or_else(|| bumped(tx, &cur), Val::Int);
    fields.set("updated_at", at);
    tx.update("documents", &by_id(&p.id), &fields)?;
    get(tx, &p.id)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Id {
    id: String,
}

fn delete(tx: &mut Tx, p: Id) -> Res {
    live(tx, &p.id)?;
    tx.delete("documents", &by_id(&p.id))?;
    Ok(json!({}))
}

fn restore(tx: &mut Tx, p: Id) -> Res {
    let cur = tx
        .get("documents", &by_id(&p.id))?
        .ok_or_else(|| not_found(format!("no document {}", p.id)))?;
    if cur.value("deleted_at") == Val::Null {
        return Err(bad_params(format!("document {} is not deleted", p.id)));
    }
    let mut fields = row([("deleted_at", Val::Null)]);
    // One whose folder is gone comes back at the top rather than out of sight.
    let folder = string(&cur, "folder_id");
    if !folder.is_empty() && !folder_is_live(tx, &folder)? {
        fields.set("folder_id", Val::Null);
    }
    tx.update("documents", &by_id(&p.id), &fields)?;
    get(tx, &p.id)
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Move {
    pub id: String,
    pub folder_id: String,
}

/// Files a document in a folder. It is not an edit, so updated_at stays.
pub fn move_to(tx: &mut Tx, p: Move) -> Res {
    live(tx, &p.id)?;
    let folder = folder(tx, &p.folder_id)?;
    tx.update("documents", &by_id(&p.id), &row([("folder_id", folder)]))?;
    get(tx, &p.id)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Append {
    id: String,
    text: String,
}

/// Adds a quotation to the end of a document's text.
pub fn append(tx: &mut Tx, id: &str, addition: &str) -> Res {
    let cur = live(tx, id)?;
    let body = string(&cur, "body_md");
    let mut body = body.trim_end_matches(['\n', ' ']).to_string();
    if !body.is_empty() {
        body += "\n\n";
    }
    body += addition;
    let fields = row([("body_md", text(body)), ("updated_at", bumped(tx, &cur))]);
    tx.update("documents", &by_id(id), &fields)?;
    get(tx, id)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct List {
    kind: String,
    query: String,
    #[serde(rename = "ref")]
    on: String,
    folder_id: String,
    limit: i64,
}

/// Whether a document's passages or any point's verses overlap r.
fn touches(d: &Document, r: Range) -> bool {
    let over = |x: &Ref| x.start <= r.end && x.end >= r.start;
    d.passages.iter().any(over)
        || d.points
            .iter()
            .any(|p| matches!(reference_of(&p.on), Ok(Some(x)) if over(&x)))
}

fn list(tx: &Tx, p: List) -> Res {
    let limit = if p.limit <= 0 { 200 } else { p.limit as usize };
    let mut rest = String::from("WHERE deleted_at IS NULL");
    let mut args = Vec::new();
    if !p.kind.is_empty() {
        clean_kind(&p.kind)?;
        rest += " AND kind = ?";
        args.push(text(&p.kind));
    }
    for w in p.query.to_lowercase().split_whitespace() {
        rest += " AND instr(lower(title || ' ' || body_md || ' ' || COALESCE(outline_json, '') || ' ' || COALESCE(theme, '')), ?) > 0";
        args.push(text(w));
    }
    match p.folder_id.as_str() {
        "" => {}
        "none" => rest += " AND folder_id IS NULL",
        folder => {
            rest += " AND folder_id = ?";
            args.push(text(folder));
        }
    }
    rest += " ORDER BY updated_at DESC, rowid DESC";
    let all = documents(tx, &rest, &args)?;
    let want = if p.on.is_empty() {
        None
    } else {
        Some(reference::parse(&p.on).map_err(bad_params)?)
    };
    let out: Vec<Document> = all
        .into_iter()
        .filter(|d| want.is_none_or(|r| touches(d, r)))
        .take(limit)
        .collect();
    Ok(serde_json::to_value(out)?)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Deleted {
    limit: i64,
}

fn deleted(tx: &Tx, p: Deleted) -> Res {
    let limit = if p.limit <= 0 { 100 } else { p.limit };
    let out = documents(
        tx,
        "WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC, id LIMIT ?",
        &[Val::Int(limit)],
    )?;
    Ok(serde_json::to_value(out)?)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TurnInto {
    id: String,
    kind: String,
}

/// Makes a document from a note, in one logged change. The note's verses become the passage, its
/// tags and folder come along, and the note stays as it is.
fn turn_into(tx: &mut Tx, p: TurnInto) -> Res {
    let kind = clean_kind(&p.kind)?.to_string();
    let note = tx
        .first(
            "SELECT COALESCE(n.title, '') AS title, n.body_md, n.created_at, n.folder_id, a.verse_start, a.verse_end
            FROM notes n LEFT JOIN anchors a ON a.id = n.anchor_id WHERE n.id = ? AND n.deleted_at IS NULL",
            &[text(&p.id)],
        )?
        .ok_or_else(|| not_found(format!("no note {}", p.id)))?;
    let tags = tx.query(
        "SELECT tag FROM note_tags WHERE note_id = ? ORDER BY tag",
        &[text(&p.id)],
    )?;
    let passages = match (note.value("verse_start"), note.value("verse_end")) {
        (Val::Int(start), Val::Int(end)) => vec![reference::display(Range { start, end })],
        _ => Vec::new(),
    };
    let mut title = clean_title(&string(&note, "title"))?;
    if title.is_empty() {
        title = untitled(&kind);
    }
    let keep = Outline {
        tags: tags.iter().map(|r| string(r, "tag")).collect(),
        from_note: p.id.clone(),
        ..Outline::default()
    };
    let outline = clean_outline(&passages, &[], keep)?;
    let id = tx.new_id()?;
    let now = tx.ctx.now;
    tx.create(
        "documents",
        &row([
            ("id", text(&id)),
            ("kind", text(kind)),
            ("title", text(title)),
            ("body_md", note.value("body_md")),
            ("outline_json", text(outline)),
            ("created_at", note.value("created_at")),
            ("updated_at", Val::Int(now)),
            ("folder_id", note.value("folder_id")),
        ]),
    )?;
    get(tx, &id)
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "document.create" => create(tx, params(p)?),
        "document.get" => get(tx, &params::<Id>(p)?.id),
        "document.list" => list(tx, params(p)?),
        "document.update" => update(tx, params(p)?),
        "document.delete" => delete(tx, params(p)?),
        "document.restore" => restore(tx, params(p)?),
        "document.deleted" => deleted(tx, params(p)?),
        "document.move" => move_to(tx, params(p)?),
        "document.quote" => {
            let p: Append = params(p)?;
            append(tx, &p.id, &p.text)
        }
        "note.turn_into" => turn_into(tx, params(p)?),
        _ => Err(format!("core: no command {name}").into()),
    }
}
