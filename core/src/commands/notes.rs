//! Notes (internal/command/core): made on verses, on a place in a book or on nothing, tagged,
//! filed in folders, searched and linked to one another. The app registers note.* and hands the
//! work here. Which verses a place in a book falls in is the app's to find, and comes as "link".

use super::reference;
use super::tx::{by_id, int, nullable, row, string, text};
use super::{Res, Tx, bad_params, not_found, params};
use crate::fuzzy;
use crate::store::{Row, Val};
use crate::verse::{self, Range};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json, json};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

const MAX_TAGS: usize = 30;
const MAX_TAG_LEN: usize = 40;
const MAX_TAG_NOTES: usize = 500;
const MAX_LOCATOR: usize = 64 << 10;

const SELECT: &str =
    "SELECT n.id, n.title, n.body_md, n.created_at, n.updated_at, a.verse_start, a.verse_end,
    a.item_id, a.locator_json, COALESCE(n.deleted_at, 0) AS deleted_at, it.title AS item_title,
    COALESCE(n.folder_id, '') AS folder_id FROM notes n LEFT JOIN anchors a ON a.id = n.anchor_id
    LEFT JOIN items it ON it.id = a.item_id";

#[derive(Serialize)]
struct Ref {
    start: i64,
    end: i64,
    display: String,
    osis: String,
}

#[derive(Serialize)]
struct Note {
    id: String,
    title: String,
    body: String,
    #[serde(rename = "ref")]
    on: Option<Ref>,
    item_id: String,
    item_title: String,
    locator: Option<Map<String, Json>>,
    tags: Vec<String>,
    folder_id: String,
    created_at: i64,
    updated_at: i64,
    deleted_at: i64,
}

fn reference_of(r: Range) -> Ref {
    let mut osis = reference::osis(r.start);
    if r.end != r.start {
        osis = format!("{osis}-{}", reference::osis(r.end));
    }
    Ref {
        start: r.start,
        end: r.end,
        display: reference::display(r),
        osis,
    }
}

fn parse(reference: &str) -> Res<Range> {
    reference::parse(reference).map_err(bad_params)
}

fn note(r: &Row) -> Note {
    let on = match (r.value("verse_start"), r.value("verse_end")) {
        (Val::Int(start), Val::Int(end)) => Some(reference_of(Range { start, end })),
        _ => None,
    };
    Note {
        id: string(r, "id"),
        title: string(r, "title"),
        body: string(r, "body_md"),
        on,
        item_id: string(r, "item_id"),
        item_title: string(r, "item_title"),
        locator: serde_json::from_str(&string(r, "locator_json")).ok(),
        tags: Vec::new(),
        folder_id: string(r, "folder_id"),
        created_at: int(r, "created_at"),
        updated_at: int(r, "updated_at"),
        deleted_at: int(r, "deleted_at"),
    }
}

fn marks(n: usize) -> String {
    vec!["?"; n].join(",")
}

/// The tags of these notes, each note's in order.
fn tags_of(tx: &Tx, ids: &[String]) -> Res<HashMap<String, Vec<String>>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for batch in ids.chunks(500) {
        let args: Vec<Val> = batch.iter().map(text).collect();
        let sql = format!(
            "SELECT note_id, tag FROM note_tags WHERE note_id IN ({}) ORDER BY tag",
            marks(batch.len())
        );
        for r in tx.query(&sql, &args)? {
            out.entry(string(&r, "note_id"))
                .or_default()
                .push(string(&r, "tag"));
        }
    }
    Ok(out)
}

fn notes(tx: &Tx, sql: &str, args: &[Val]) -> Res<Vec<Note>> {
    let mut out: Vec<Note> = tx.query(sql, args)?.iter().map(note).collect();
    let ids: Vec<String> = out.iter().map(|n| n.id.clone()).collect();
    let mut tags = tags_of(tx, &ids)?;
    for n in &mut out {
        n.tags = tags.remove(&n.id).unwrap_or_default();
    }
    Ok(out)
}

fn one(tx: &Tx, id: &str) -> Res<Json> {
    let sql = format!("{SELECT} WHERE n.id = ? AND n.deleted_at IS NULL");
    let found = notes(tx, &sql, &[text(id)])?.into_iter().next();
    let found = found.ok_or_else(|| not_found(format!("no note {id}")))?;
    Ok(serde_json::to_value(found)?)
}

/// Tags made comparable: trimmed, single-spaced, lower case, no duplicates, no commas.
fn clean(tags: &[String]) -> Res<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        let t = t.replace(',', " ");
        let t = t
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if t.is_empty() || out.contains(&t) {
            continue;
        }
        if t.chars().count() > MAX_TAG_LEN {
            return Err(bad_params(format!(
                "a tag can have at most {MAX_TAG_LEN} characters"
            )));
        }
        out.push(t);
    }
    if out.len() > MAX_TAGS {
        return Err(bad_params(format!(
            "a note can have at most {MAX_TAGS} tags"
        )));
    }
    out.sort();
    Ok(out)
}

/// The tags of a that are not in b.
fn without(a: &[String], b: &[String]) -> Vec<String> {
    a.iter().filter(|t| !b.contains(t)).cloned().collect()
}

/// Makes the note's tags `tags` from `old`, writing only what differs.
fn change_tags(tx: &mut Tx, id: &str, old: &[String], tags: &[String]) -> Res<bool> {
    let (add, remove) = (without(tags, old), without(old, tags));
    for t in &add {
        tx.create("note_tags", &row([("note_id", text(id)), ("tag", text(t))]))?;
    }
    for t in &remove {
        tx.delete("note_tags", &row([("note_id", text(id)), ("tag", text(t))]))?;
    }
    Ok(!add.is_empty() || !remove.is_empty())
}

/// A note that has not been deleted.
fn live(tx: &mut Tx, id: &str) -> Res<Row> {
    let cur = tx
        .get("notes", &by_id(id))?
        .ok_or_else(|| not_found(format!("no note {id}")))?;
    if cur.value("deleted_at") != Val::Null {
        return Err(not_found(format!("note {id} is deleted")));
    }
    Ok(cur)
}

/// An updated_at that moves forward even for two edits within one millisecond.
fn bumped(tx: &Tx, cur: &Row) -> Val {
    Val::Int(tx.ctx.now.max(int(cur, "updated_at") + 1))
}

/// Whether a folder exists and is not in the bin.
fn folder_is_live(tx: &mut Tx, id: &str) -> Res<bool> {
    Ok(tx
        .get("folders", &by_id(id))?
        .is_some_and(|f| f.value("deleted_at") == Val::Null))
}

fn live_folder(tx: &mut Tx, id: &str) -> Res<()> {
    if !folder_is_live(tx, id)? {
        return Err(not_found(format!("no folder {id}")));
    }
    Ok(())
}

#[derive(Deserialize, Clone, Copy)]
struct Link {
    start: i64,
    end: i64,
}

/// What a note is attached to.
#[derive(Default)]
struct Place<'a> {
    verses: Option<Range>,
    item: &'a str,
    locator: String,
    /// For a book typed Bible: also the verses the place is in.
    link: Option<Link>,
}

/// Checks a note's book anchor and returns its locator as it is stored.
fn book_anchor(tx: &Tx, cmd: &str, item: &str, locator: &Option<Map<String, Json>>) -> Res<String> {
    let Some(locator) = locator.as_ref().filter(|_| !item.is_empty()) else {
        return Err(bad_params(format!(
            "{cmd}: give item_id and locator together"
        )));
    };
    if !locator
        .get("section")
        .and_then(Json::as_f64)
        .is_some_and(|n| n >= 1.0)
    {
        return Err(bad_params(format!(
            "{cmd}: the locator needs a section of 1 or more"
        )));
    }
    let raw = super::stored(locator)?;
    if raw.len() > MAX_LOCATOR {
        return Err(bad_params(format!("{cmd}: the locator is not valid")));
    }
    let found = tx.first(
        "SELECT 1 AS n FROM items WHERE id = ? AND deleted_at IS NULL",
        &[text(item)],
    )?;
    if found.is_none() {
        return Err(not_found(format!("no item {item}")));
    }
    Ok(raw)
}

/// Creates the anchor for a place, if it names one, and returns its ID or NULL.
fn anchor(tx: &mut Tx, place: &Place) -> Res<Val> {
    if place.verses.is_none() && place.locator.is_empty() {
        return Ok(Val::Null);
    }
    let id = tx.new_id()?;
    let mut new = by_id(&id);
    let verses = |new: &mut Row, start: i64, end: i64| {
        new.set("verse_start", Val::Int(start));
        new.set("verse_end", Val::Int(end));
        new.set("versification", text("english"));
    };
    match place.verses {
        Some(r) => verses(&mut new, r.start, r.end),
        None => {
            new.set("item_id", text(place.item));
            new.set("locator_json", text(&place.locator));
            if let Some(l) = place.link {
                verses(&mut new, l.start, l.end);
            }
        }
    }
    tx.create("anchors", &new)?;
    Ok(text(id))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Create {
    title: String,
    body: String,
    #[serde(rename = "ref")]
    on: String,
    item_id: String,
    locator: Option<Map<String, Json>>,
    tags: Option<Vec<String>>,
    folder_id: String,
    link: Option<Link>,
}

fn create(tx: &mut Tx, p: Create) -> Res {
    let mut place = Place {
        item: &p.item_id,
        link: p.link,
        ..Place::default()
    };
    if !p.on.is_empty() {
        place.verses = Some(parse(&p.on)?);
    }
    if !p.item_id.is_empty() || p.locator.is_some() {
        if !p.on.is_empty() {
            return Err(bad_params(
                "note.create: attach a note to a book or to verses, not both",
            ));
        }
        place.locator = book_anchor(tx, "note.create", &p.item_id, &p.locator)?;
    }
    let tags = clean(p.tags.as_deref().unwrap_or_default())?;
    let anchor = anchor(tx, &place)?;
    if !p.folder_id.is_empty() {
        live_folder(tx, &p.folder_id)?;
    }
    let id = tx.new_id()?;
    let now = Val::Int(tx.ctx.now);
    tx.create(
        "notes",
        &row([
            ("id", text(&id)),
            ("anchor_id", anchor),
            ("title", nullable(&p.title)),
            ("folder_id", nullable(&p.folder_id)),
            ("body_md", text(&p.body)),
            ("created_at", now.clone()),
            ("updated_at", now),
        ]),
    )?;
    change_tags(tx, &id, &[], &tags)?;
    one(tx, &id)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Id {
    id: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct List {
    #[serde(rename = "ref")]
    on: String,
    item_id: String,
    section: i64,
    limit: i64,
}

fn limit_or(limit: i64, default: i64) -> i64 {
    if limit <= 0 { default } else { limit }
}

fn list(tx: &Tx, p: List) -> Res {
    let mut sql = format!("{SELECT} WHERE n.deleted_at IS NULL");
    let mut args = Vec::new();
    if !p.on.is_empty() {
        let r = parse(&p.on)?;
        sql += " AND a.verse_start <= ? AND a.verse_end >= ?";
        args.extend([Val::Int(r.end), Val::Int(r.start)]);
    }
    if !p.item_id.is_empty() {
        sql += " AND a.item_id = ?";
        args.push(text(&p.item_id));
        if p.section > 0 {
            sql += " AND json_extract(a.locator_json, '$.section') = ?";
            args.push(Val::Int(p.section));
        }
    }
    sql += " ORDER BY n.updated_at DESC, n.id LIMIT ?";
    args.push(Val::Int(limit_or(p.limit, 100)));
    Ok(serde_json::to_value(notes(tx, &sql, &args)?)?)
}

#[derive(Deserialize)]
struct Update {
    id: String,
    title: Option<String>,
    body: Option<String>,
    tags: Option<Vec<String>>,
}

fn update(tx: &mut Tx, p: Update) -> Res {
    let mut fields = Row::default();
    if let Some(title) = &p.title {
        fields.set("title", nullable(title));
    }
    if let Some(body) = &p.body {
        fields.set("body_md", text(body));
    }
    let tags = p.tags.as_deref().map(clean).transpose()?;
    if fields.0.is_empty() && tags.is_none() {
        return one(tx, &p.id);
    }
    let cur = live(tx, &p.id)?;
    if let Some(tags) = tags {
        let old = tags_of(tx, std::slice::from_ref(&p.id))?
            .remove(&p.id)
            .unwrap_or_default();
        if !change_tags(tx, &p.id, &old, &tags)? && fields.0.is_empty() {
            return one(tx, &p.id);
        }
    }
    fields.set("updated_at", bumped(tx, &cur));
    tx.update("notes", &by_id(&p.id), &fields)?;
    one(tx, &p.id)
}

fn delete(tx: &mut Tx, p: Id) -> Res {
    live(tx, &p.id)?;
    tx.delete("notes", &by_id(&p.id))?;
    Ok(json!({}))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Move {
    id: String,
    #[serde(rename = "ref")]
    on: String,
    item_id: String,
    locator: Option<Map<String, Json>>,
    free: bool,
    folder_id: Option<String>,
    link: Option<Link>,
}

fn move_note(tx: &mut Tx, p: Move) -> Res {
    let to_book = !p.item_id.is_empty() || p.locator.is_some();
    let given = [!p.on.is_empty(), to_book, p.free, p.folder_id.is_some()];
    if given.iter().filter(|g| **g).count() != 1 {
        return Err(bad_params(
            "note.move: give one of ref, item_id with locator, free, or folder_id",
        ));
    }
    // Filing is not an edit, so the note's updated_at stays.
    if let Some(folder) = &p.folder_id {
        live(tx, &p.id)?;
        if !folder.is_empty() {
            live_folder(tx, folder)?;
        }
        tx.update(
            "notes",
            &by_id(&p.id),
            &row([("folder_id", nullable(folder))]),
        )?;
        return one(tx, &p.id);
    }
    let mut place = Place {
        item: &p.item_id,
        link: p.link,
        ..Place::default()
    };
    if !p.on.is_empty() {
        place.verses = Some(parse(&p.on)?);
    } else if !p.free {
        place.locator = book_anchor(tx, "note.move", &p.item_id, &p.locator)?;
    }
    let cur = live(tx, &p.id)?;
    let anchor = anchor(tx, &place)?;
    let fields = row([("anchor_id", anchor), ("updated_at", bumped(tx, &cur))]);
    tx.update("notes", &by_id(&p.id), &fields)?;
    one(tx, &p.id)
}

fn restore(tx: &mut Tx, p: Id) -> Res {
    let cur = tx
        .get("notes", &by_id(&p.id))?
        .ok_or_else(|| not_found(format!("no note {}", p.id)))?;
    if cur.value("deleted_at") == Val::Null {
        return Err(bad_params(format!("note {} is not deleted", p.id)));
    }
    let mut fields = row([("deleted_at", Val::Null)]);
    // A note whose folder is gone comes back at the top rather than out of sight.
    let folder = string(&cur, "folder_id");
    if !folder.is_empty() && !folder_is_live(tx, &folder)? {
        fields.set("folder_id", Val::Null);
    }
    tx.update("notes", &by_id(&p.id), &fields)?;
    one(tx, &p.id)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Tag {
    ids: Vec<String>,
    add: Option<Vec<String>>,
    remove: Option<Vec<String>>,
}

/// Changes the tags of several notes at once: all of them, or none if one cannot be changed. Notes
/// it leaves as they were are not in the answer.
fn tag(tx: &mut Tx, p: Tag) -> Res {
    if p.ids.is_empty() || p.ids.len() > MAX_TAG_NOTES {
        return Err(bad_params(format!(
            "note.tag: give 1 to {MAX_TAG_NOTES} notes"
        )));
    }
    let add = clean(p.add.as_deref().unwrap_or_default())?;
    let remove = without(&clean(p.remove.as_deref().unwrap_or_default())?, &add);
    if add.is_empty() && remove.is_empty() {
        return Err(bad_params("note.tag: give tags to add or remove"));
    }
    let mut seen = HashSet::new();
    let ids: Vec<String> = p
        .ids
        .into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect();
    let mut tags = tags_of(tx, &ids)?;
    let mut out = Vec::new();
    for id in ids {
        let cur = live(tx, &id)?;
        let have = tags.remove(&id).unwrap_or_default();
        let added = without(&add, &have);
        let removed: Vec<String> = remove
            .iter()
            .filter(|t| have.contains(t))
            .cloned()
            .collect();
        let mut want = without(&have, &remove);
        want.extend(add.iter().cloned());
        if !change_tags(tx, &id, &have, &clean(&want)?)? {
            continue;
        }
        let fields = row([("updated_at", bumped(tx, &cur))]);
        tx.update("notes", &by_id(&id), &fields)?;
        out.push(json!({"id": id, "added": added, "removed": removed}));
    }
    Ok(Json::Array(out))
}

fn like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Prefix {
    prefix: String,
}

fn tag_counts(tx: &Tx, p: Prefix) -> Res {
    let pattern = format!("{}%", like(&p.prefix.trim().to_lowercase()));
    let rows = tx.query(
        "SELECT t.tag, COUNT(*) AS n FROM note_tags t JOIN notes n ON n.id = t.note_id
        WHERE n.deleted_at IS NULL AND t.tag LIKE ? ESCAPE '\\' GROUP BY t.tag ORDER BY COUNT(*) DESC, t.tag",
        &[text(pattern)],
    )?;
    Ok(rows
        .iter()
        .map(|r| json!({"tag": string(r, "tag"), "count": int(r, "n")}))
        .collect())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Search {
    query: String,
    exact: bool,
    tag: String,
    book: String,
    item_id: String,
    on: String,
    folder_id: String,
    limit: i64,
    offset: i64,
}

fn search(tx: &Tx, p: Search) -> Res {
    let mut sql = format!("{SELECT} WHERE n.deleted_at IS NULL");
    let mut args = Vec::new();
    // Each word must be in the note's title or text (in any of its forms, or a near spelling) or
    // in a tag.
    for w in p.query.to_lowercase().split_whitespace() {
        // Punctuation only: the full-text index holds no such word.
        if fuzzy::words(w).is_empty() {
            sql += " AND (LOWER(n.title) LIKE ? ESCAPE '\\' OR LOWER(n.body_md) LIKE ? ESCAPE '\\'
                OR EXISTS (SELECT 1 FROM note_tags t WHERE t.note_id = n.id AND t.tag LIKE ? ESCAPE '\\'))";
            let pattern = text(format!("%{}%", like(w)));
            args.extend([pattern.clone(), pattern.clone(), pattern]);
            continue;
        }
        let matching = if p.exact {
            fuzzy::exact(w, "all")
        } else {
            let mut words = |start: &str, n: usize| -> Res<Vec<String>> {
                let rows = tx.query(
                    "SELECT term FROM notes_vocab WHERE term >= ? AND term < ? LIMIT ?",
                    &[
                        text(start),
                        text(format!("{start}\u{10FFFF}")),
                        Val::Int(n as i64),
                    ],
                )?;
                Ok(rows.iter().map(|r| string(r, "term")).collect())
            };
            fuzzy::matching_by(&mut words, w, "all")?
        };
        sql += " AND (n.id IN (SELECT note_id FROM notes_fts WHERE notes_fts MATCH ?)
            OR EXISTS (SELECT 1 FROM note_tags t WHERE t.note_id = n.id AND t.tag LIKE ? ESCAPE '\\'))";
        args.extend([text(matching), text(format!("%{}%", like(w)))]);
    }
    let tag = p
        .tag
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if !tag.is_empty() {
        sql += " AND EXISTS (SELECT 1 FROM note_tags t WHERE t.note_id = n.id AND t.tag = ?)";
        args.push(text(tag));
    }
    if !p.book.is_empty() {
        let b = verse::lookup(p.book.trim()).ok_or_else(|| {
            bad_params(format!(
                "note.search: no book of the Bible called {:?}",
                p.book
            ))
        })?;
        sql += " AND a.verse_start >= ? AND a.verse_start < ?";
        args.extend([
            Val::Int(b.number * 1_000_000),
            Val::Int((b.number + 1) * 1_000_000),
        ]);
    }
    if !p.item_id.is_empty() {
        sql += " AND a.item_id = ?";
        args.push(text(&p.item_id));
    }
    match p.folder_id.as_str() {
        "" => {}
        "none" => sql += " AND n.folder_id IS NULL",
        folder => {
            sql += " AND n.folder_id = ?";
            args.push(text(folder));
        }
    }
    match p.on.as_str() {
        "verses" => sql += " AND a.verse_start IS NOT NULL AND a.item_id IS NULL",
        "books" => sql += " AND a.item_id IS NOT NULL",
        "nothing" => sql += " AND n.anchor_id IS NULL",
        "" => {}
        _ => {
            return Err(bad_params(
                "note.search: on must be verses, books or nothing",
            ));
        }
    }
    sql += " ORDER BY n.updated_at DESC, n.id LIMIT ? OFFSET ?";
    args.extend([Val::Int(limit_or(p.limit, 100)), Val::Int(p.offset.max(0))]);
    Ok(serde_json::to_value(notes(tx, &sql, &args)?)?)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Limit {
    limit: i64,
}

fn deleted(tx: &Tx, p: Limit) -> Res {
    let sql =
        format!("{SELECT} WHERE n.deleted_at IS NOT NULL ORDER BY n.deleted_at DESC, n.id LIMIT ?");
    let args = [Val::Int(limit_or(p.limit, 100))];
    Ok(serde_json::to_value(notes(tx, &sql, &args)?)?)
}

fn count(tx: &Tx, sql: &str) -> Res<i64> {
    Ok(tx.first(sql, &[])?.map_or(0, |r| int(&r, "n")))
}

/// The books of the Bible and library books that have notes, to filter notes by.
fn sources(tx: &Tx) -> Res {
    let bible: Vec<Json> = tx
        .query(
            "SELECT a.verse_start / 1000000 AS book, COUNT(*) AS n FROM notes n JOIN anchors a ON a.id = n.anchor_id
            WHERE n.deleted_at IS NULL AND a.verse_start IS NOT NULL GROUP BY 1 ORDER BY 1",
            &[],
        )?
        .iter()
        .filter_map(|r| {
            let b = reference::book(int(r, "book"))?;
            Some(json!({"name": b.name, "count": int(r, "n")}))
        })
        .collect();
    let library: Vec<Json> = tx
        .query(
            "SELECT i.id, i.title, COUNT(*) AS n FROM notes n JOIN anchors a ON a.id = n.anchor_id
            JOIN items i ON i.id = a.item_id WHERE n.deleted_at IS NULL GROUP BY i.id ORDER BY i.title",
            &[],
        )?
        .iter()
        .map(|r| json!({"item_id": string(r, "id"), "title": string(r, "title"), "count": int(r, "n")}))
        .collect();
    Ok(json!({
        "bible_books": bible,
        "library_books": library,
        "free": count(tx, "SELECT COUNT(*) AS n FROM notes WHERE anchor_id IS NULL AND deleted_at IS NULL")?,
        "deleted": count(tx, "SELECT COUNT(*) AS n FROM notes WHERE deleted_at IS NOT NULL")?,
    }))
}

/// A Markdown link to a note, as the editor writes one; there is no link table.
static NOTE_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"#notes/note/([0-9A-Za-z]{10,40})").expect("pattern"));

/// Which notes link to which, as of one change to the library, so showing the same note's panel
/// again reads no note text.
static BACKLINKS: LazyLock<Mutex<(String, HashMap<String, Vec<String>>)>> =
    LazyLock::new(Default::default);

fn linked_from(tx: &Tx, id: &str, needle: &str) -> Res<Vec<String>> {
    let newest = tx.first("SELECT MAX(hlc) AS hlc FROM changes", &[])?;
    let newest = newest.map_or_else(String::new, |r| string(&r, "hlc"));
    let mut known = BACKLINKS.lock().unwrap_or_else(|e| e.into_inner());
    if known.0 != newest {
        *known = (newest, HashMap::new());
    }
    if let Some(ids) = known.1.get(id) {
        return Ok(ids.clone());
    }
    let rows = tx.query(
        "SELECT id FROM notes WHERE deleted_at IS NULL AND id <> ? AND body_md LIKE ? ESCAPE '\\' ORDER BY updated_at DESC",
        &[text(id), text(format!("%{}%", like(needle)))],
    )?;
    let ids: Vec<String> = rows.iter().map(|r| string(r, "id")).collect();
    known.1.insert(id.to_string(), ids.clone());
    Ok(ids)
}

/// The live notes with these ids, newest first.
fn by_ids(tx: &Tx, ids: &[String], limit: i64) -> Res<Vec<Note>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!(
        "{SELECT} WHERE n.deleted_at IS NULL AND n.id IN ({}) ORDER BY n.updated_at DESC, n.id LIMIT ?",
        marks(ids.len())
    );
    let mut args: Vec<Val> = ids.iter().map(text).collect();
    args.push(Val::Int(limit));
    notes(tx, &sql, &args)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Related {
    id: String,
    limit: i64,
}

/// The notes connected to a note or sermon: those its text links to, those that link to it, and
/// those sharing a tag with it.
fn related(tx: &Tx, p: Related) -> Res {
    let limit = limit_or(p.limit, 30);
    let body = |table: &str| -> Res<Option<String>> {
        let sql = format!("SELECT body_md FROM {table} WHERE id = ? AND deleted_at IS NULL");
        Ok(tx
            .first(&sql, &[text(&p.id)])?
            .map(|r| string(&r, "body_md")))
    };
    let (body, needle, is_note) = match body("notes")? {
        Some(b) => (b, format!("#notes/note/{}", p.id), true),
        None => match body("documents")? {
            Some(b) => (b, format!("#sermons/{}", p.id), false),
            None => return Err(not_found(format!("no note or sermon {}", p.id))),
        },
    };
    let mut seen = HashSet::from([p.id.clone()]);
    let to: Vec<String> = NOTE_LINK
        .captures_iter(&body)
        .map(|m| m[1].to_string())
        .filter(|id| seen.insert(id.clone()))
        .collect();
    let from = linked_from(tx, &p.id, &needle)?;
    let mut same = Vec::new();
    if is_note {
        let rows = tx.query(
            "SELECT DISTINCT o.note_id FROM note_tags t JOIN note_tags o ON o.tag = t.tag WHERE t.note_id = ? AND o.note_id <> ?",
            &[text(&p.id), text(&p.id)],
        )?;
        same = rows
            .iter()
            .map(|r| string(r, "note_id"))
            .filter(|id| !seen.contains(id) && !from.contains(id))
            .collect();
    }
    Ok(json!({
        "links_to": by_ids(tx, &to, limit)?,
        "linked_from": by_ids(tx, &from, limit)?,
        "same_tags": by_ids(tx, &same, limit)?,
    }))
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "note.create" => create(tx, params(p)?),
        "note.get" => one(tx, &params::<Id>(p)?.id),
        "note.list" => list(tx, params(p)?),
        "note.update" => update(tx, params(p)?),
        "note.delete" => delete(tx, params(p)?),
        "note.search" => search(tx, params(p)?),
        "note.tags" => tag_counts(tx, params(p)?),
        "note.tag" => tag(tx, params(p)?),
        "note.sources" => sources(tx),
        "note.move" => move_note(tx, params(p)?),
        "note.deleted" => deleted(tx, params(p)?),
        "note.related" => related(tx, params(p)?),
        "note.restore" => restore(tx, params(p)?),
        _ => Err(format!("core: no command {name}").into()),
    }
}
