//! glossa.items and glossa.reading: what a plugin asks of the person's notes, documents, highlights and places, as
//! the commands it takes and the plain shape the plugin gets back. Which commands a plugin may run, Go checks again.
//!
//! The web version's plugin code cannot call Go and wait for it, so nothing here runs a command. Each call is asked
//! for in turn: Go runs it and asks again with every result so far, and the work is done over up to where it was.

use crate::plugin_books;
use crate::verse::{self, Range};
use serde::Deserialize;
use serde_json::{Map, Value as Json, json};
use std::collections::{HashMap, HashSet};

const MAX_LIST: i64 = 500;
const MAX_BODY: usize = 2 << 20;
/// A list can be read further than one page with an offset; offset and limit together stay under this.
const MAX_REACH: i64 = 50000;
const MAX_PASSAGES: usize = 200;
const MAX_BOOKS: i64 = 1000;
const MAX_SESSIONS: f64 = 5000.0;
const MAX_CFI: usize = 2000;
const COLOURS: &[&str] = &["yellow", "green", "blue", "pink", "purple", "orange"];

/// What one command answered.
#[derive(Deserialize)]
pub enum Ran {
    #[serde(rename = "ok")]
    Ok(Json),
    #[serde(rename = "err")]
    Failed(String),
}

/// Why the work stopped short.
pub enum Stop {
    /// This command is to be run next.
    Need(&'static str, Json),
    /// The command at this place in the results failed, and its failure is the answer.
    Failed(usize),
    Refused(String),
}

pub(crate) fn refused<T>(message: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Refused(message.into()))
}

pub(crate) struct Work<'a> {
    ran: &'a [Ran],
    next: usize,
}

impl Work<'_> {
    pub(crate) fn call(&mut self, command: &'static str, params: Json) -> Result<&Json, Stop> {
        let at = self.next;
        self.next += 1;
        match self.ran.get(at) {
            Some(Ran::Ok(value)) => Ok(value),
            Some(Ran::Failed(_)) => Err(Stop::Failed(at)),
            None => Err(Stop::Need(command, params)),
        }
    }
}

pub(crate) fn text(v: &Json) -> &str {
    v.as_str().unwrap_or_default()
}

fn copy_if(p: &mut Map<String, Json>, key: &str, v: &Json) {
    if !text(v).is_empty() {
        p.insert(key.into(), v.clone());
    }
}

/// A plugin's name for a kind of item.
fn item_kind(s: &str) -> Result<&'static str, Stop> {
    match s {
        "note" => Ok("note"),
        // Sermons, lessons and studies are all documents.
        "sermon" | "document" => Ok("sermon"),
        "highlight" => Ok("highlight"),
        _ => refused(format!(
            "{} is not a kind of item (use note, sermon or highlight)",
            crate::manifest::quote(s)
        )),
    }
}

// The plain shapes: camelCase names, and only what a connection needs.

fn display(v: &Json) -> &str {
    text(&v["display"])
}

fn tags(v: &Json) -> Json {
    if v.is_array() { v.clone() } else { json!([]) }
}

fn note(n: &Json) -> Json {
    json!({"id": n["id"], "kind": "note", "title": text(&n["title"]), "body": text(&n["body"]), "tags": tags(&n["tags"]),
        "passage": display(&n["ref"]), "bookId": text(&n["item_id"]), "bookTitle": text(&n["item_title"]),
        "location": n["locator"], "folderId": text(&n["folder_id"]),
        "createdAt": n["created_at"], "updatedAt": n["updated_at"]})
}

fn document(d: &Json) -> Json {
    let passages: Vec<&str> = d["passages"]
        .as_array()
        .into_iter()
        .flatten()
        .map(display)
        .collect();
    json!({"id": d["id"], "kind": "sermon", "docKind": text(&d["kind"]), "title": text(&d["title"]),
        "body": text(&d["body"]), "tags": tags(&d["tags"]), "passage": display(&d["passage"]), "passages": passages,
        "preachedOn": text(&d["preached_on"]), "theme": text(&d["theme"]), "folderId": text(&d["folder_id"]),
        "createdAt": d["created_at"], "updatedAt": d["updated_at"]})
}

/// The plain shape of a highlight, which stays beside items.annotations so that plugins written before it keep
/// working.
fn highlight(h: &Json, notes: &HashMap<&str, Vec<Json>>) -> Json {
    let mut out = json!({"id": h["id"], "kind": "highlight", "text": text(&h["text"]), "passage": text(&h["ref"]),
        "style": text(&h["style"]), "bookId": text(&h["item_id"]), "bookTitle": text(&h["item_title"]),
        "createdAt": h["created_at"], "location": h["locator"]});
    // The id the highlight has in the set items.annotations gives: the one it came with, else the one made for it.
    if !text(&h["annotation_id"]).is_empty() {
        out["annotationId"] = h["annotation_id"].clone();
    } else if !text(&h["id"]).is_empty() {
        out["annotationId"] = crate::annotations::new_id(text(&h["id"])).into();
    }
    if let Some(updated) = h.get("updated_at") {
        out["updatedAt"] = updated.clone();
    }
    if !text(&h["note"]).is_empty() {
        out["importedNote"] = h["note"].clone();
    }
    if let Some(t) = h.get("tags") {
        out["tags"] = t.clone();
    }
    // A note belongs to a highlight when it sits at the same place in the book.
    let place = &h["locator"];
    out["notes"] = notes
        .get(text(&h["item_id"]))
        .into_iter()
        .flatten()
        .filter(|n| {
            let at = &n["location"];
            !at["section"].is_null()
                && at["section"] == place["section"]
                && at["para"] == place["para"]
        })
        .cloned()
        .collect();
    out
}

fn list_of(v: &Json) -> impl Iterator<Item = &Json> {
    v.as_array().into_iter().flatten()
}

/// The newest limit items of a kind.
fn list_kind(w: &mut Work, kind: &str, opts: &Json, limit: i64) -> Result<Vec<Json>, Stop> {
    let mut p = Map::new();
    p.insert("limit".into(), limit.into());
    copy_if(&mut p, "ref", &opts["passage"]);
    match kind {
        "note" => {
            copy_if(&mut p, "item_id", &opts["bookId"]);
            Ok(list_of(w.call("note.list", p.into())?).map(note).collect())
        }
        "sermon" => {
            copy_if(&mut p, "query", &opts["query"]);
            copy_if(&mut p, "kind", &opts["docKind"]);
            Ok(list_of(w.call("document.list", p.into())?)
                .map(document)
                .collect())
        }
        _ => {
            copy_if(&mut p, "item_id", &opts["bookId"]);
            copy_if(&mut p, "query", &opts["query"]);
            let found = w.call("highlight.list", p.into())?.clone();
            // The notes of the books the highlights are in, so each highlight carries its notes.
            let mut notes: HashMap<&str, Vec<Json>> = HashMap::new();
            let mut seen = HashSet::new();
            let books: Vec<&str> = list_of(&found)
                .map(|h| text(&h["item_id"]))
                .filter(|id| !id.is_empty() && seen.insert(*id))
                .take(20)
                .collect();
            for id in books {
                match w.call("note.list", json!({"item_id": id, "limit": MAX_LIST})) {
                    Ok(v) => notes.insert(id, list_of(v).map(note).collect()),
                    Err(Stop::Failed(_)) => continue,
                    Err(stop) => return Err(stop),
                };
            }
            Ok(list_of(&found).map(|h| highlight(h, &notes)).collect())
        }
    }
}

fn list(w: &mut Work, kind: &str, opts: &Json) -> Result<Vec<Json>, Stop> {
    let kind = item_kind(kind)?;
    let n = opts["limit"].as_f64().unwrap_or(0.0);
    let limit = if n < 1.0 {
        100
    } else {
        (n as i64).min(MAX_LIST)
    };
    let n = opts["offset"].as_f64().unwrap_or(0.0);
    let offset = if n >= 1.0 {
        n.min((MAX_REACH - limit) as f64) as i64
    } else {
        0
    };
    if offset == 0 {
        return list_kind(w, kind, opts, limit);
    }
    // The commands have no offset: ask for everything up to the end of the page and cut the front off.
    let items = list_kind(w, kind, opts, offset + limit)?;
    Ok(items
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
        .collect())
}

/// One item. An item in the bin is not handed over.
fn get(w: &mut Work, kind: &str, id: &str) -> Result<Json, Stop> {
    match item_kind(kind)? {
        "note" => {
            let v = w.call("note.get", json!({"id": id}))?;
            if !v["deleted_at"].is_null() {
                return refused("that note is in the bin");
            }
            Ok(note(v))
        }
        "sermon" => {
            let v = w.call("document.get", json!({"id": id}))?;
            if !v["deleted_at"].is_null() {
                return refused("that document is in the bin");
            }
            Ok(document(v))
        }
        _ => {
            let all = list(w, "highlight", &json!({"limit": MAX_LIST}))?;
            match all.into_iter().find(|h| h["id"] == id) {
                Some(h) => Ok(h),
                None => refused(format!("no highlight {id}")),
            }
        }
    }
}

/// The library's books by title, with what is needed to tell one from another and nothing more. It reads the
/// catalogue only, never a book's contents.
fn books(w: &mut Work, opts: &Json) -> Result<Json, Stop> {
    let mut p = Map::new();
    let n = opts["limit"].as_f64().unwrap_or(0.0);
    let limit = if n >= 1.0 && n < MAX_BOOKS as f64 {
        n as i64
    } else {
        MAX_BOOKS
    };
    p.insert("limit".into(), limit.into());
    let n = opts["offset"].as_f64().unwrap_or(0.0);
    p.insert("offset".into(), if n >= 1.0 { n as i64 } else { 0 }.into());
    copy_if(&mut p, "text", &opts["query"]);
    let v = w.call("library.items", p.into())?;
    Ok(list_of(&v["items"])
        .map(|b| {
            let authors = if b["authors"].is_array() { b["authors"].clone() } else { json!([]) };
            json!({"id": b["id"], "kind": "book", "title": text(&b["title"]), "subtitle": text(&b["subtitle"]),
                "authors": authors})
        })
        .collect())
}

/// The fields a plugin may set, by the name it uses and the name the command uses.
type Fields = &'static [(&'static str, &'static str)];
const NOTE_FIELDS: Fields = &[("title", "title"), ("body", "body"), ("tags", "tags")];
const NOTE_NEW: Fields = &[
    ("passage", "ref"),
    ("folderId", "folder_id"),
    ("bookId", "item_id"),
];
const DOC_FIELDS: Fields = &[
    ("title", "title"),
    ("body", "body"),
    ("docKind", "kind"),
    ("passage", "passage"),
    ("passages", "passages"),
    ("preachedOn", "preached_on"),
    ("theme", "theme"),
];
const DOC_NEW: Fields = &[("folderId", "folder_id")];

/// What the plugin gave as command parameters, refusing a field it may not set.
fn pick<'a>(
    given: impl Iterator<Item = (&'a String, &'a Json)>,
    allowed: &[Fields],
) -> Result<Map<String, Json>, Stop> {
    let mut out = Map::new();
    for (key, v) in given {
        let Some((_, name)) = allowed
            .iter()
            .flat_map(|a| a.iter())
            .find(|(k, _)| k == key)
        else {
            return refused(format!(
                "{} is not a field a plugin can set",
                crate::manifest::quote(key)
            ));
        };
        if text(v).len() > MAX_BODY {
            return refused(format!("{} is too long", crate::manifest::quote(key)));
        }
        out.insert((*name).into(), v.clone());
    }
    Ok(out)
}

fn create(w: &mut Work, kind: &str, fields: &Map<String, Json>) -> Result<Json, Stop> {
    match item_kind(kind)? {
        "note" => {
            let mut p = pick(fields.iter(), &[NOTE_FIELDS, NOTE_NEW])?;
            if p.get("item_id").is_some_and(|v| !v.is_null()) {
                // A note on a book as a whole: the first section, where the book's notes panel lists it.
                p.insert("locator".into(), json!({"section": 1}));
            }
            Ok(note(w.call("note.create", p.into())?))
        }
        "sermon" => {
            let p = pick(fields.iter(), &[DOC_FIELDS, DOC_NEW])?;
            Ok(document(w.call("document.create", p.into())?))
        }
        _ => refused("a plugin can't create highlights"),
    }
}

/// Changes an item, reading it first so nothing in the bin is changed.
fn update(w: &mut Work, kind: &str, id: &str, fields: &Map<String, Json>) -> Result<Json, Stop> {
    match item_kind(kind)? {
        "note" => {
            // A note's passage is changed by moving it; the other fields are an update.
            let mut p = pick(
                fields.iter().filter(|(k, _)| *k != "passage"),
                &[NOTE_FIELDS],
            )?;
            get(w, "note", id)?;
            p.insert("id".into(), id.into());
            let mut v = w.call("note.update", p.into())?.clone();
            if let Some(passage) = fields.get("passage") {
                let to = text(passage);
                let moved = if to.trim().is_empty() {
                    json!({"id": id, "free": true})
                } else {
                    json!({"id": id, "ref": to})
                };
                v = w.call("note.move", moved)?.clone();
            }
            Ok(note(&v))
        }
        "sermon" => {
            let mut p = pick(fields.iter(), &[DOC_FIELDS])?;
            get(w, "sermon", id)?;
            p.insert("id".into(), id.into());
            Ok(document(w.call("document.update", p.into())?))
        }
        _ => refused("a plugin can't change highlights"),
    }
}

/// A book's or a Bible's highlights as a Readium AnnotationSet, as data: no file is written.
fn annotations(w: &mut Work, opts: &Json) -> Result<Json, Stop> {
    let mut p = Map::new();
    copy_if(&mut p, "item_id", &opts["bookId"]);
    copy_if(&mut p, "module", &opts["bible"]);
    let v = w.call("highlight.export", p.into())?;
    let Ok(set) = serde_json::from_str::<Json>(text(&v["data"])) else {
        return refused("OpenGlossa could not make the file");
    };
    Ok(json!({"set": set, "count": v["count"], "quotesLeftOut": v["quotes_left_out"] == true}))
}

/// Places a plugin's annotations by the same rules as importing a file. It only adds, and only counts and the book
/// come back.
fn place_annotations(w: &mut Work, data: &Json, opts: &Json) -> Result<Json, Stop> {
    let data = match data {
        Json::String(s) => s.clone(),
        Json::Object(_) | Json::Array(_) => data.to_string(),
        _ => return refused("give an AnnotationSet, an annotation or a list of annotations"),
    };
    if data.len() > MAX_BODY * 4 {
        return refused("that is too much to place at once");
    }
    let mut p = Map::new();
    p.insert("data".into(), data.into());
    copy_if(&mut p, "item_id", &opts["bookId"]);
    copy_if(&mut p, "module", &opts["bible"]);
    if opts["preview"] == true {
        p.insert("preview".into(), true.into());
    }
    let v = w.call("highlight.import", p.into())?;
    Ok(
        json!({"added": v["added"], "alreadyThere": v["already_there"], "couldntPlace": v["unplaced"],
        "notHighlights": v["not_highlights"], "bookId": text(&v["book"]["item_id"]),
        "needsBook": v["needs_book"] == true}),
    )
}

/// A highlight's colour and note. It is read first, so one in the bin is left alone, and only what is given changes.
fn change_highlight(w: &mut Work, id: &str, fields: &Json) -> Result<Json, Stop> {
    if id.is_empty() {
        return refused("give the highlight's id");
    }
    let mut out = None;
    let style = text(&fields["style"]);
    if !style.is_empty() {
        if !COLOURS.contains(&style) {
            return refused("the colour must be yellow, green, blue, pink, purple or orange");
        }
        out = Some(
            w.call("highlight.update", json!({"id": id, "style": style}))?
                .clone(),
        );
    }
    if let Some(n) = fields["note"].as_str() {
        out = Some(
            w.call("highlight.set_note", json!({"id": id, "note": n}))?
                .clone(),
        );
    }
    match out {
        Some(v) if !v.is_null() => {
            Ok(json!({"id": id, "style": text(&v["style"]), "note": text(&v["note"])}))
        }
        _ => refused("give a colour (style) or a note to change"),
    }
}

/// Moves a highlight to the bin, from which its history can bring it back. One already there is not an error.
fn bin_highlight(w: &mut Work, id: &str) -> Result<Json, Stop> {
    if id.is_empty() {
        return refused("give the highlight's id");
    }
    match w.call("highlight.delete", json!({"id": id})).map(|_| ()) {
        Ok(()) => Ok(json!({"binned": true})),
        Err(Stop::Failed(at)) if matches!(&w.ran[at], Ran::Failed(m) if m.contains("is deleted")) => {
            Ok(json!({"binned": false}))
        }
        Err(stop) => Err(stop),
    }
}

/// Each text as the passage it names is written ("Jn 3:16" is "John 3:16"), or "" when it is not one.
fn passages(list: &Json) -> Result<Json, Stop> {
    let Some(list) = list.as_array() else {
        return refused("give a list of passages");
    };
    if list.len() > MAX_PASSAGES {
        return refused(format!("at most {MAX_PASSAGES} passages at a time"));
    }
    Ok(list
        .iter()
        .map(|v| {
            let s = text(v);
            let found = (s.len() < 200).then(|| read_passage(s.trim())).flatten();
            found
                .map(crate::commands::reference::display)
                .unwrap_or_default()
        })
        .collect())
}

/// A passage as the host reads one, which takes the OSIS form ("Rom.8.28-Rom.8.30") as well.
fn read_passage(s: &str) -> Option<Range> {
    let s = s.trim().replace('–', "-");
    if s.matches('.').count() < 2 || s.contains([' ', ':']) {
        return verse::parse(&s);
    }
    let one = |part: &str| {
        let mut p = part.split('.');
        let (book, c, v) = (p.next()?, p.next()?, p.next()?);
        let (c, v): (i64, i64) = (c.parse().ok()?, v.parse().ok()?);
        if p.next().is_some() {
            return None;
        }
        let book = verse::lookup(book)?;
        Some(Range {
            start: verse::make(book, c, v)?,
            end: verse::make(book, c, v)?,
        })
    };
    let Some((first, last)) = s.split_once('-') else {
        return one(&s);
    };
    let (start, end) = (one(first)?.start, one(last)?.start);
    (end >= start).then_some(Range { start, end })
}

/// A plugin's view of a saved place: the chapter or page counted from 0, a CFI for an EPUB, and when it was saved.
fn place(book: &str, v: &Json) -> Json {
    if v["saved"] != true {
        return Json::Null;
    }
    let mut out = json!({"bookId": book, "format": v["format"], "updatedAt": v["updated_at"]});
    for key in ["spine", "cfi", "page"] {
        if !v[key].is_null() {
            out[key] = v[key].clone();
        }
    }
    out
}

/// Moves the saved place of a book. asked is when the plugin asked: the reader follows only when the person has not
/// moved since.
fn set_position(
    w: &mut Work,
    book: &str,
    to: &Map<String, Json>,
    asked: i64,
) -> Result<Json, Stop> {
    let mut p = Map::new();
    p.insert("item_id".into(), book.into());
    p.insert("asked_at".into(), asked.into());
    for (key, v) in to {
        match key.as_str() {
            "spine" | "page" => match v.as_f64() {
                Some(n) if (0.0..=1e7).contains(&n) && n.fract() == 0.0 => {
                    p.insert(key.clone(), (n as i64).into())
                }
                _ => return refused(format!("{key} is a whole number from 0")),
            },
            "cfi" => match v.as_str() {
                Some(s) if s.len() <= MAX_CFI => p.insert(key.clone(), s.into()),
                _ => return refused(format!("cfi is text of up to {MAX_CFI} characters")),
            },
            _ => {
                return refused(format!(
                    "{} is not part of a place (use spine, cfi or page)",
                    crate::manifest::quote(key)
                ));
            }
        };
    }
    Ok(place(book, w.call("book.set_place", p.into())?))
}

/// The reading sessions that ended at or after since, oldest first.
fn sessions(w: &mut Work, opts: &Json) -> Result<Json, Stop> {
    let mut p = Map::new();
    if let Some(n) = opts["since"].as_f64().filter(|n| *n > 0.0) {
        p.insert("since".into(), (n as i64).into());
    }
    if let Some(n) = opts["limit"].as_f64().filter(|n| *n >= 1.0) {
        p.insert("limit".into(), (n.min(MAX_SESSIONS) as i64).into());
    }
    let v = w.call("book.reading_sessions", p.into())?;
    Ok(list_of(v)
        .map(|s| {
            json!({"id": s["id"], "bookId": s["item_id"], "start": s["started_at"], "end": s["ended_at"],
                "seconds": s["seconds"]})
        })
        .collect())
}

/// One of the plugin's calls, with its arguments in order, and what its commands have answered so far.
pub fn run(name: &str, args: &[Json], ran: &[Ran]) -> Result<Json, Stop> {
    let none = Json::Null;
    let arg = |i: usize| args.get(i).unwrap_or(&none);
    let empty = Map::new();
    let map = |i: usize| arg(i).as_object().unwrap_or(&empty);
    let w = &mut Work { ran, next: 0 };
    match name {
        "items.list" => Ok(list(w, text(arg(0)), arg(1))?.into()),
        "items.books" => books(w, arg(0)),
        "items.get" => get(w, text(arg(0)), text(arg(1))),
        "items.create" => create(w, text(arg(0)), map(1)),
        "items.update" => update(w, text(arg(0)), text(arg(1)), map(2)),
        "items.annotations" => annotations(w, arg(0)),
        "items.placeAnnotations" => place_annotations(w, arg(0), arg(1)),
        "items.changeHighlight" => change_highlight(w, text(arg(0)), arg(1)),
        "items.binHighlight" => bin_highlight(w, text(arg(0))),
        "items.passages" => passages(arg(0)),
        "reading.position" => {
            let book = text(arg(0));
            Ok(place(book, w.call("book.place", json!({"item_id": book}))?))
        }
        "reading.setPosition" => {
            set_position(w, text(arg(0)), map(1), arg(2).as_i64().unwrap_or_default())
        }
        "reading.sessions" => sessions(w, arg(0)),
        "books.new" => Ok(plugin_books::new_book(arg(0))),
        "books.check" => plugin_books::check_book(
            text(arg(0)),
            text(arg(1)),
            arg(2).as_i64().unwrap_or_default(),
            arg(3).as_i64().unwrap_or_default(),
        ),
        "books.describe" => Ok(plugin_books::describe(text(arg(0)), arg(1))),
        "text.passage" => plugin_books::passage(w, text(arg(0)), text(arg(1))),
        "text.book" => {
            let section = arg(1).as_i64().unwrap_or_default();
            plugin_books::book(w, text(arg(0)), section, text(arg(2)))
        }
        "text.bookOptions" => plugin_books::book_options(arg(0)),
        "ui.open" => plugin_books::open_request(arg(0)),
        name if name.starts_with("files.") => crate::plugin_files::run(name, args),
        name if name.starts_with("auth.") => crate::signin::run(name, args)
            .map_or_else(|| refused("that is not something a plugin may do"), Ok),
        name if name.starts_with("lint.") => crate::plugin_lint::run(name, args)
            .map_or_else(|| refused("that is not something a plugin may do"), Ok),
        _ => refused("that is not something a plugin may do"),
    }
}
