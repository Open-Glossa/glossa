//! logos.*: what was read from the user's Logos data (core/src/logos) kept in the library, and the
//! list of books in their Logos library. Go copies the files, and writes the text of sermons,
//! whose verse quotes come from the Bibles it still reads.

use super::tx::{Tx, by_id, int, nullable, row, string, text};
use super::{Error, Res, bad_params, documents, not_found, params};
use crate::bookmatch::{self, Book, FreeItem};
use crate::logos::{self, Found, Item, Verses, add_tag};
use crate::store::{Row, Val};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, HashMap};

const MAX_TAGS: usize = 30;
const MAX_TAG_LENGTH: usize = 40;

/// The kinds of thing that can be imported, in the order they are shown, with their plain names.
const KINDS: &[(&str, &str)] = &[
    ("note", "Notes"),
    ("highlight", "Highlights"),
    ("clipping", "Clippings"),
    ("passage_list", "Passage lists"),
    ("word_list", "Word lists"),
    ("prayer_list", "Prayer lists"),
    ("reading_plan", "Reading plans"),
    ("sermon", "Sermons"),
];

fn label(kind: &str) -> &'static str {
    KINDS.iter().find(|k| k.0 == kind).map_or("", |k| k.1)
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "logos.preview" => preview(tx, params(p)?),
        "logos.import" => import(tx, params(p)?),
        "logos.sermon" => sermon(tx, params(p)?),
        "logos.import.finish" => finish(tx, params(p)?),
        "logos.runs" => runs(tx),
        "logos.undo" => undo(tx, params(p)?),
        "logos.library.refresh" => refresh(tx, params(p)?),
        "logos.library" => library(tx, params(p)?),
        _ => Err(format!("core: no command {name}").into()),
    }
}

// The import log ------------------------------------------------------------------------------

/// A line of the import log: what a Logos thing became.
#[derive(Clone)]
struct Logged {
    changed: String,
    object_type: String,
    object_id: String,
    run_id: String,
}

type Log = HashMap<(String, String), Logged>;

fn load_log(tx: &Tx) -> Res<Log> {
    let rows = tx.query(
        "SELECT kind, logos_key, changed, object_type, object_id, run_id FROM logos_import_log",
        &[],
    )?;
    Ok(rows
        .iter()
        .map(|r| {
            let logged = Logged {
                changed: string(r, "changed"),
                object_type: string(r, "object_type"),
                object_id: string(r, "object_id"),
                run_id: string(r, "run_id"),
            };
            ((string(r, "kind"), string(r, "logos_key")), logged)
        })
        .collect())
}

/// Whether a row of a table with deleted_at is still there and not deleted.
fn live(tx: &Tx, table: &str, id: &str) -> bool {
    // The table's name comes from the import log, which syncs between devices.
    if table.is_empty() || !table.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
        return false;
    }
    let sql = format!("SELECT id FROM {table} WHERE id = ? AND deleted_at IS NULL");
    matches!(tx.first(&sql, &[text(id)]), Ok(Some(_)))
}

/// Records, or updates, what a Logos thing became.
fn put_log(
    tx: &mut Tx,
    kind: &str,
    key: &str,
    logged: &Logged,
    detail: &str,
    exists: bool,
) -> Res<()> {
    let mut fields = row([
        ("changed", text(&logged.changed)),
        ("object_type", text(&logged.object_type)),
        ("object_id", text(&logged.object_id)),
    ]);
    if !detail.is_empty() {
        fields.set("detail_json", text(detail));
    }
    if exists {
        let at = row([("kind", text(kind)), ("logos_key", text(key))]);
        return tx.update("logos_import_log", &at, &fields);
    }
    fields.set("kind", text(kind));
    fields.set("logos_key", text(key));
    fields.set("run_id", text(&logged.run_id));
    fields.set("created_at", Val::Int(tx.ctx.now));
    tx.create("logos_import_log", &fields)
}

// Preview -------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Preview {
    found: Found,
    source: String,
    /// Whether a library is open, whose log says what was imported before.
    library: bool,
    /// More things worth telling, which only Go knows.
    #[serde(default)]
    notes: BTreeMap<String, i64>,
}

const SAMPLES: usize = 5;

#[derive(Serialize)]
struct Sample<'a> {
    title: &'a str,
    text: &'a str,
    status: &'static str,
}

#[derive(Serialize)]
struct KindCount<'a> {
    kind: &'static str,
    label: &'static str,
    found: usize,
    new: usize,
    changed: usize,
    imported: usize,
    samples: Vec<Sample<'a>>,
}

#[derive(Serialize)]
struct UnmappedGroup {
    kind: String,
    label: &'static str,
    reason: String,
    count: usize,
    examples: Vec<String>,
}

/// What was left out, counted by kind and reason, biggest first, with a few examples.
fn group(list: &[logos::Unmapped]) -> Vec<UnmappedGroup> {
    let mut out: Vec<UnmappedGroup> = Vec::new();
    for u in list {
        let at = out
            .iter()
            .position(|g| g.kind == u.kind && g.reason == u.reason);
        let at = at.unwrap_or_else(|| {
            out.push(UnmappedGroup {
                kind: u.kind.clone(),
                label: label(&u.kind),
                reason: u.reason.clone(),
                count: 0,
                examples: Vec::new(),
            });
            out.len() - 1
        });
        let g = &mut out[at];
        g.count += 1;
        if !u.title.is_empty() && g.examples.len() < SAMPLES && !g.examples.contains(&u.title) {
            g.examples.push(u.title.clone());
        }
    }
    out.sort_by_key(|g| std::cmp::Reverse(g.count));
    out
}

/// Notes written with how many they apply to, "Highlights that ... (3)", in order.
fn note_lines<'a>(notes: impl IntoIterator<Item = (&'a String, &'a i64)>) -> Vec<String> {
    let mut out: Vec<String> = notes
        .into_iter()
        .map(|(note, n)| {
            let mut chars = note.chars();
            let first = chars.next().into_iter().flat_map(char::to_uppercase);
            format!("{} ({n})", first.chain(chars).collect::<String>())
        })
        .collect();
    out.sort();
    out
}

fn preview(tx: &mut Tx, p: Preview) -> Res {
    let log = if p.library { load_log(tx)? } else { Log::new() };
    let mut counts: Vec<KindCount> = KINDS
        .iter()
        .map(|&(kind, label)| KindCount {
            kind,
            label,
            found: 0,
            new: 0,
            changed: 0,
            imported: 0,
            samples: Vec::new(),
        })
        .collect();
    let mut folders = Vec::new();
    for it in &p.found.items {
        let Some(c) = counts.iter_mut().find(|c| c.kind == it.kind) else {
            continue;
        };
        c.found += 1;
        let status = match log.get(&(it.kind.clone(), it.key.clone())) {
            None => {
                c.new += 1;
                let made = log.contains_key(&("folder".into(), it.folder.clone()));
                if !it.folder.is_empty() && !made && !folders.contains(&&it.folder) {
                    folders.push(&it.folder);
                }
                "new"
            }
            Some(logged) if logged.changed != it.changed => {
                c.changed += 1;
                "changed"
            }
            Some(_) => {
                c.imported += 1;
                "imported"
            }
        };
        if c.samples.len() < SAMPLES {
            c.samples.push(Sample {
                title: &it.title,
                text: &it.sample,
                status,
            });
        }
    }
    counts.retain(|c| c.found > 0 || p.found.unmapped.iter().any(|u| u.kind == c.kind));
    let mut notes = p.found.notes.clone();
    notes.extend(p.notes);
    Ok(
        json!({"source": p.source, "kinds": counts, "folders": folders.len(),
        "unmapped": group(&p.found.unmapped), "notes": note_lines(&notes)}),
    )
}

// Import --------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
struct KindResult {
    kind: String,
    label: String,
    created: i64,
    updated: i64,
    skipped: i64,
    failed: i64,
}

#[derive(Deserialize)]
struct Import {
    source: String,
    /// Only these kinds; all when empty.
    #[serde(default, deserialize_with = "logos::nullable")]
    kinds: Vec<String>,
    found: Found,
    /// Today's date, for the reading plans.
    today: String,
}

#[derive(Clone, Copy)]
enum Outcome {
    Created,
    Updated,
    Skipped,
}

/// One import as it goes.
struct Run {
    id: String,
    log: Log,
    today: String,
}

/// Brings in everything but the sermons, whose folders it makes, and names those that are new or
/// changed for Go to write the text of. Each
/// thing is kept or not as a whole: one that fails is reported and leaves nothing behind.
fn import(tx: &mut Tx, p: Import) -> Res {
    let mut run = Run {
        id: tx.new_id()?,
        log: load_log(tx)?,
        today: p.today,
    };
    let started = row([
        ("id", text(&run.id)),
        ("started_at", Val::Int(tx.ctx.now)),
        ("source", text(&p.source)),
        ("counts_json", text("{}")),
    ]);
    tx.create("logos_import_runs", &started)?;
    let names: HashMap<&str, &str> = p
        .found
        .folders
        .iter()
        .map(|f| (f.key.as_str(), f.name.as_str()))
        .collect();
    let mut kinds: Vec<KindResult> = KINDS
        .iter()
        .map(|&(kind, label)| KindResult {
            kind: kind.into(),
            label: label.into(),
            ..Default::default()
        })
        .collect();
    let mut folders: HashMap<String, String> = HashMap::new();
    let mut made = 0;
    let mut failures = Vec::new();
    let mut sermons = Vec::new();
    for it in &p.found.items {
        if !p.kinds.is_empty() && !p.kinds.contains(&it.kind) {
            continue;
        }
        let Some(result) = kinds.iter_mut().find(|k| k.kind == it.kind) else {
            continue;
        };
        let done = attempt(tx, |tx| {
            let mut folder = String::new();
            if !it.folder.is_empty() {
                let name = names.get(it.folder.as_str()).copied().unwrap_or_default();
                let (id, new) = ensure_folder(tx, &mut run, &mut folders, &it.folder, name)?;
                folder = id;
                made += i64::from(new);
            }
            Ok(folder)
        })
        .and_then(|folder| {
            if it.kind == "sermon" {
                if unchanged(tx, &run, it) {
                    return Ok(Some(Outcome::Skipped));
                }
                sermons.push(json!({"key": it.key, "folder_id": folder}));
                return Ok(None);
            }
            attempt(tx, |tx| apply(tx, &mut run, it, &folder)).map(Some)
        });
        match done {
            Ok(Some(Outcome::Created)) => result.created += 1,
            Ok(Some(Outcome::Updated)) => result.updated += 1,
            Ok(Some(Outcome::Skipped)) => result.skipped += 1,
            Ok(None) => {}
            Err(e) => {
                result.failed += 1;
                if failures.len() < 20 {
                    let kind = label(&it.kind).to_lowercase();
                    failures.push(format!("{kind} {:?}: {}", it.title, e.message));
                }
            }
        }
    }
    Ok(json!({"run_id": run.id, "kinds": kinds, "folders": made,
        "failures": failures, "sermons": sermons}))
}

/// Whether it was imported before and is left as it is: unchanged in Logos since, or deleted
/// here, which is not undone.
fn unchanged(tx: &Tx, run: &Run, it: &Item) -> bool {
    let at = (it.kind.clone(), it.key.clone());
    run.log
        .get(&at)
        .is_some_and(|l| !live(tx, &l.object_type, &l.object_id) || l.changed == it.changed)
}

/// A sermon of an import, its text written.
#[derive(Deserialize)]
struct Sermon {
    run_id: String,
    key: String,
    changed: String,
    folder_id: String,
    title: String,
    #[serde(default, deserialize_with = "logos::nullable")]
    passages: Vec<String>,
    #[serde(default, deserialize_with = "logos::nullable")]
    points: Vec<documents::Point>,
    body: String,
    preached_on: String,
    theme: String,
    /// When Logos last changed it, or 0.
    updated: i64,
}

/// Makes the document a sermon becomes, or changes the one made before, and records it. The dates
/// Logos has are kept.
fn sermon(tx: &mut Tx, p: Sermon) -> Res {
    let at = ("sermon".to_string(), p.key);
    let before = load_log(tx)?.remove(&at);
    let dated = (p.updated > 0).then_some(p.updated);
    let (outcome, object_id, run_id) = match &before {
        Some(l) => {
            documents::update(
                tx,
                documents::Update {
                    id: l.object_id.clone(),
                    title: Some(p.title),
                    passages: Some(p.passages),
                    points: Some(p.points),
                    body: Some(p.body),
                    preached_on: Some(p.preached_on),
                    theme: Some(p.theme),
                    updated_at: dated,
                    ..Default::default()
                },
            )?;
            if !p.folder_id.is_empty() {
                let to = documents::Move {
                    id: l.object_id.clone(),
                    folder_id: p.folder_id,
                };
                documents::move_to(tx, to)?;
            }
            ("updated", l.object_id.clone(), l.run_id.clone())
        }
        None => {
            let made = documents::create(
                tx,
                documents::Create {
                    kind: "sermon".into(),
                    title: p.title,
                    passages: Some(p.passages),
                    points: Some(p.points),
                    body: p.body,
                    preached_on: p.preached_on,
                    theme: p.theme,
                    folder_id: p.folder_id,
                    created_at: dated,
                    updated_at: dated,
                    ..Default::default()
                },
            )?;
            let id = made["id"].as_str().unwrap_or_default().to_string();
            ("created", id, p.run_id)
        }
    };
    let logged = Logged {
        changed: p.changed,
        object_type: "documents".into(),
        object_id,
        run_id,
    };
    put_log(tx, &at.0, &at.1, &logged, "", before.is_some())?;
    Ok(json!({"outcome": outcome}))
}

/// Does f, and undoes what it wrote if it fails.
fn attempt<T>(tx: &mut Tx, f: impl FnOnce(&mut Tx) -> Res<T>) -> Res<T> {
    tx.query("SAVEPOINT logos_item", &[])?;
    let out = f(tx);
    if out.is_err() {
        tx.query("ROLLBACK TO logos_item", &[])?;
    }
    tx.query("RELEASE logos_item", &[])?;
    out
}

/// The folder for a Logos notebook or clippings folder, and whether it was made now.
fn ensure_folder(
    tx: &mut Tx,
    run: &mut Run,
    made: &mut HashMap<String, String>,
    key: &str,
    name: &str,
) -> Res<(String, bool)> {
    if let Some(id) = made.get(key) {
        return Ok((id.clone(), false));
    }
    let at = ("folder".to_string(), key.to_string());
    let before = run.log.get(&at);
    if let Some(l) = before.filter(|l| live(tx, "folders", &l.object_id)) {
        made.insert(key.into(), l.object_id.clone());
        return Ok((l.object_id.clone(), false));
    }
    let folder = super::folder::run(tx, "folder.create", json!({"name": name}))?;
    let id = folder["id"].as_str().unwrap_or_default().to_string();
    let logged = Logged {
        changed: String::new(),
        object_type: "folders".into(),
        object_id: id.clone(),
        run_id: run.id.clone(),
    };
    put_log(tx, "folder", key, &logged, "", before.is_some())?;
    run.log.insert(at, logged);
    made.insert(key.into(), id.clone());
    Ok((id, true))
}

/// Brings one item in: made if new, changed if it changed in Logos since, else left alone.
fn apply(tx: &mut Tx, run: &mut Run, it: &Item, folder: &str) -> Res<Outcome> {
    let at = (it.kind.clone(), it.key.clone());
    if unchanged(tx, run, it) {
        return Ok(Outcome::Skipped);
    }
    let before = run.log.get(&at).cloned();
    let before = before.as_ref();
    let (object_type, object_id, detail) = if let Some(h) = &it.highlight {
        let detail = super::stored(&json!({"original_style": h.original_style}))?;
        let id = highlight(tx, h, before)?;
        ("highlights", id, detail)
    } else if let Some(l) = &it.list {
        ("lists", list(tx, l, before)?, String::new())
    } else if let Some(d) = &it.plan {
        (
            "reading_plans",
            plan(tx, d, before, &run.today)?,
            String::new(),
        )
    } else if let Some(n) = &it.note {
        ("notes", note(tx, n, folder, before)?, String::new())
    } else {
        return Ok(Outcome::Skipped);
    };
    let logged = Logged {
        changed: it.changed.clone(),
        object_type: object_type.into(),
        object_id,
        run_id: before.map_or_else(|| run.id.clone(), |l| l.run_id.clone()),
    };
    put_log(tx, &it.kind, &it.key, &logged, &detail, before.is_some())?;
    run.log.insert(at, logged);
    Ok(if before.is_some() {
        Outcome::Updated
    } else {
        Outcome::Created
    })
}

fn stamp(tx: &Tx, ms: i64) -> i64 {
    if ms <= 0 { tx.ctx.now } else { ms }
}

fn anchor(tx: &mut Tx, v: Verses) -> Res<String> {
    let id = tx.new_id()?;
    tx.create(
        "anchors",
        &row([
            ("id", text(&id)),
            ("verse_start", Val::Int(v.start)),
            ("verse_end", Val::Int(v.end)),
            ("versification", text("english")),
        ]),
    )?;
    Ok(id)
}

fn tag_row(note: &str, tag: &str) -> Row {
    row([("note_id", text(note)), ("tag", text(tag))])
}

fn note(tx: &mut Tx, n: &logos::Note, folder: &str, before: Option<&Logged>) -> Res<String> {
    let mut tags = Vec::new();
    for t in &n.tags {
        if t.chars().count() <= MAX_TAG_LENGTH && tags.len() < MAX_TAGS {
            add_tag(&mut tags, t);
        }
    }
    if let Some(l) = before {
        let id = l.object_id.clone();
        let current = tx
            .get("notes", &by_id(&id))?
            .ok_or_else(|| not_found("notes: not found"))?;
        let mut updated = stamp(tx, n.updated);
        if updated <= int(&current, "updated_at") {
            updated = int(&current, "updated_at") + 1;
        }
        let fields = row([
            ("title", nullable(&n.title)),
            ("body_md", text(&n.body)),
            ("updated_at", Val::Int(updated)),
        ]);
        tx.update("notes", &by_id(&id), &fields)?;
        // Tags the user added are kept.
        let mut have: Vec<String> = tx
            .query("SELECT tag FROM note_tags WHERE note_id = ?", &[text(&id)])?
            .iter()
            .map(|r| string(r, "tag"))
            .collect();
        for t in &tags {
            if !have.contains(t) && have.len() < MAX_TAGS {
                tx.create("note_tags", &tag_row(&id, t))?;
                have.push(t.clone());
            }
        }
        return Ok(id);
    }
    let id = tx.new_id()?;
    let mut fields = row([
        ("id", text(&id)),
        ("title", nullable(&n.title)),
        ("body_md", text(&n.body)),
        ("folder_id", nullable(folder)),
        ("created_at", Val::Int(stamp(tx, n.created))),
        ("updated_at", Val::Int(stamp(tx, n.updated.max(n.created)))),
    ]);
    if let Some(v) = n.verses {
        let anchor = anchor(tx, v)?;
        fields.set("anchor_id", text(anchor));
    }
    tx.create("notes", &fields)?;
    for t in &tags {
        tx.create("note_tags", &tag_row(&id, t))?;
    }
    Ok(id)
}

fn highlight(tx: &mut Tx, h: &logos::Highlight, before: Option<&Logged>) -> Res<String> {
    if let Some(l) = before {
        let style = row([("style", text(&h.style))]);
        tx.update("highlights", &by_id(&l.object_id), &style)?;
        return Ok(l.object_id.clone());
    }
    let id = tx.new_id()?;
    let anchor = anchor(tx, h.range)?;
    let fields = row([
        ("id", text(&id)),
        ("anchor_id", text(anchor)),
        ("style", text(&h.style)),
        ("created_at", Val::Int(stamp(tx, h.created))),
    ]);
    tx.create("highlights", &fields)?;
    Ok(id)
}

fn list(tx: &mut Tx, l: &logos::List, before: Option<&Logged>) -> Res<String> {
    // A changed list is replaced; the old one waits in the bin.
    if let Some(old) = before {
        tx.delete("lists", &by_id(&old.object_id))?;
    }
    let id = tx.new_id()?;
    let name: String = l.name.chars().take(200).collect();
    let fields = row([
        ("id", text(&id)),
        ("kind", text(&l.kind)),
        ("name", text(name)),
        ("created_at", Val::Int(stamp(tx, l.created))),
        ("updated_at", Val::Int(stamp(tx, l.updated.max(l.created)))),
    ]);
    tx.create("lists", &fields)?;
    for (i, e) in l.entries.iter().enumerate() {
        let entry = tx.new_id()?;
        let mut fields = row([
            ("id", text(entry)),
            ("list_id", text(&id)),
            ("position", Val::Int(i as i64 + 1)),
            ("note", nullable(&e.note)),
        ]);
        if let Some(v) = e.verses {
            let anchor = anchor(tx, v)?;
            fields.set("anchor_id", text(anchor));
        } else {
            fields.set("word", text(&e.word));
            fields.set("lemma", nullable(&e.lemma));
            fields.set("language", nullable(&e.language));
        }
        tx.create("list_entries", &fields)?;
    }
    Ok(id)
}

const WEEKDAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// The days of the week a plan's dates fall on, or none when it reads every day.
fn weekdays(dates: &[String]) -> Vec<&'static str> {
    let mut on = [false; 7];
    for d in dates.iter().filter(|d| d.len() == 10) {
        let ms = logos::millis(d);
        if ms != 0 || d == "1970-01-01" {
            // 1 January 1970 was a Thursday.
            on[(ms.div_euclid(86_400_000) + 3).rem_euclid(7) as usize] = true;
        }
    }
    if on.iter().all(|d| *d) {
        return Vec::new();
    }
    WEEKDAYS
        .iter()
        .zip(on)
        .filter_map(|(name, on)| on.then_some(*name))
        .collect()
}

fn plan(tx: &mut Tx, d: &logos::Plan, before: Option<&Logged>, today: &str) -> Res<String> {
    let manual: Vec<Json> = d.days.iter().map(|refs| json!({"refs": refs})).collect();
    let mut p = json!({"name": d.name, "manual": manual, "today": today});
    if !d.start.is_empty() {
        p["start"] = d.start.as_str().into();
    }
    let days = weekdays(&d.dates);
    if !days.is_empty() {
        p["weekdays"] = json!(days);
    }
    let made = super::plan::run(tx, "plan.create", p)?;
    let id = made["id"].as_str().unwrap_or_default().to_string();
    if !d.done.is_empty() {
        let mark = json!({"plan_id": id, "days": d.done, "today": today});
        super::plan::run(tx, "plan.mark", mark)?;
    }
    if let Some(old) = before {
        delete_plan(tx, &old.object_id)?;
    }
    Ok(id)
}

fn delete_plan(tx: &mut Tx, id: &str) -> Res<()> {
    super::plan::run(tx, "plan.delete", json!({"id": id})).map(drop)
}

#[derive(Deserialize)]
struct Finish {
    run_id: String,
    kinds: Vec<KindResult>,
    folders: i64,
    #[serde(default, deserialize_with = "logos::nullable")]
    failures: Vec<String>,
    found: Found,
    /// More things worth telling, from writing the sermons.
    #[serde(default, deserialize_with = "logos::nullable")]
    notes: BTreeMap<String, i64>,
}

/// Writes the report of an import, or forgets the run if nothing happened.
fn finish(tx: &mut Tx, p: Finish) -> Res {
    let kinds: Vec<&KindResult> = p
        .kinds
        .iter()
        .filter(|k| {
            k.created + k.updated + k.skipped + k.failed > 0
                || p.found.unmapped.iter().any(|u| u.kind == k.kind)
        })
        .collect();
    let did = p.folders + p.kinds.iter().map(|k| k.created + k.updated).sum::<i64>();
    let mut notes = note_lines(&p.found.notes);
    notes.extend(note_lines(&p.notes));
    notes.sort();
    let mut report = json!({"run_id": p.run_id, "kinds": kinds, "folders": p.folders,
        "unmapped": group(&p.found.unmapped), "notes": notes});
    if !p.failures.is_empty() {
        report["failures"] = json!(p.failures);
    }
    let at = by_id(&p.run_id);
    if did == 0 {
        // Nothing happened, so there is no import to list or take back.
        tx.delete("logos_import_runs", &at)?;
        report["run_id"] = "".into();
    } else {
        let counts = row([("counts_json", text(super::stored(&report)?))]);
        tx.update("logos_import_runs", &at, &counts)?;
    }
    Ok(report)
}

// Runs and undo -------------------------------------------------------------------------------

fn runs(tx: &mut Tx) -> Res {
    let rows = tx.query(
        "SELECT r.id, r.started_at, COALESCE(r.source, '') AS source, r.counts_json,
		r.undone_at IS NOT NULL AS undone,
		(SELECT COUNT(*) FROM logos_import_log l WHERE l.run_id = r.id AND l.kind <> 'folder') AS added
		FROM logos_import_runs r ORDER BY r.started_at DESC, r.id DESC",
        &[],
    )?;
    Ok(rows
        .iter()
        .map(|r| {
            let mut run = json!({"id": string(r, "id"), "started_at": int(r, "started_at"),
                "source": string(r, "source"), "added": int(r, "added"),
                "undone": int(r, "undone") != 0});
            let report: Json = serde_json::from_str(&string(r, "counts_json")).unwrap_or_default();
            if report["run_id"].as_str().is_some_and(|id| !id.is_empty()) {
                run["report"] = report;
            }
            run
        })
        .collect())
}

#[derive(Deserialize)]
struct Undo {
    run_id: String,
}

fn undo(tx: &mut Tx, p: Undo) -> Res {
    let run = by_id(&p.run_id);
    let found = tx
        .first(
            "SELECT undone_at FROM logos_import_runs WHERE id = ?",
            &[text(&p.run_id)],
        )?
        .ok_or_else(|| not_found(format!("no import {}", p.run_id)))?;
    if !matches!(found.value("undone_at"), Val::Null) {
        return Err(bad_params("logos.undo: that import was already taken back"));
    }
    let entries = tx.query(
        "SELECT kind, logos_key, object_type, object_id FROM logos_import_log WHERE run_id = ?
		ORDER BY created_at DESC, rowid DESC",
        &[text(&p.run_id)],
    )?;
    let (mut removed, mut folders_removed, mut kept) = (0, 0, 0);
    let mut folders = Vec::new();
    for e in &entries {
        let (object_type, id) = (string(e, "object_type"), string(e, "object_id"));
        if object_type == "folders" {
            folders.push(e);
            continue;
        }
        if !live(tx, &object_type, &id) {
            kept += 1;
        } else if object_type == "reading_plans" {
            delete_plan(tx, &id)?;
            removed += 1;
        } else {
            tx.delete(&object_type, &by_id(&id))?;
            removed += 1;
        }
        drop_log(tx, e)?;
    }
    for f in folders {
        let id = string(f, "object_id");
        if live(tx, "folders", &id) && empty(tx, &id)? {
            tx.delete("folders", &by_id(&id))?;
            folders_removed += 1;
            drop_log(tx, f)?;
        }
    }
    let now = tx.ctx.now;
    tx.update(
        "logos_import_runs",
        &run,
        &row([("undone_at", Val::Int(now))]),
    )?;
    Ok(json!({"removed": removed, "folders": folders_removed, "kept": kept}))
}

fn drop_log(tx: &mut Tx, entry: &Row) -> Res<()> {
    let at = row([
        ("kind", entry.value("kind")),
        ("logos_key", entry.value("logos_key")),
    ]);
    tx.delete("logos_import_log", &at)
}

/// Whether no note, document or folder of the user's is left in a folder.
fn empty(tx: &Tx, id: &str) -> Res<bool> {
    let n = tx.first(
        "SELECT (SELECT COUNT(*) FROM notes WHERE folder_id = ?1 AND deleted_at IS NULL)
		+ (SELECT COUNT(*) FROM documents WHERE folder_id = ?1 AND deleted_at IS NULL)
		+ (SELECT COUNT(*) FROM folders WHERE parent_id = ?1 AND deleted_at IS NULL) AS n",
        &[text(id)],
    )?;
    Ok(n.is_some_and(|r| int(&r, "n") == 0))
}

// The Logos library ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct Refresh {
    /// The copy of Logos's catalogue.
    catalog: String,
    /// The Logos data folder it was copied from.
    source: String,
}

const STORED: [&str; 11] = [
    "resource_id",
    "title",
    "abbreviation",
    "authors",
    "type",
    "published",
    "edition",
    "languages",
    "rights",
    "public_domain",
    "pd_basis",
];

fn stored_row(b: &logos::books::Book) -> Row {
    let values = [
        text(&b.resource_id),
        text(&b.title),
        text(&b.abbreviation),
        text(&b.authors),
        text(&b.kind),
        text(&b.published),
        text(&b.edition),
        text(&b.languages),
        text(&b.rights),
        Val::Int(i64::from(b.public_domain)),
        text(b.pd_basis),
    ];
    let mut out = Row::default();
    for (column, value) in STORED.iter().zip(values) {
        out.set(column, value);
    }
    out
}

fn stored_books(tx: &Tx) -> Res<Vec<Row>> {
    tx.query(
        &format!("SELECT {} FROM logos_books", STORED.join(", ")),
        &[],
    )
}

fn refresh(tx: &mut Tx, p: Refresh) -> Res {
    let books = logos::open(&p.catalog)
        .and_then(|db| logos::books::read(&db))
        .map_err(|e| Error {
            code: "failed",
            message: format!("read the Logos library: {e}"),
        })?;
    let mut old: HashMap<String, Row> = stored_books(tx)?
        .into_iter()
        .map(|r| (string(&r, "resource_id"), r))
        .collect();
    let (mut added, mut changed, mut public_domain) = (0, 0, 0);
    for b in &books {
        public_domain += i64::from(b.public_domain);
        let new = stored_row(b);
        let at = row([("resource_id", text(&b.resource_id))]);
        match old.remove(&b.resource_id) {
            None => {
                added += 1;
                tx.create("logos_books", &new)?;
            }
            Some(before) => {
                let mut fields = Row::default();
                for column in &STORED[1..] {
                    if !before.value(column).same(&new.value(column)) {
                        fields.set(column, new.value(column));
                    }
                }
                if !fields.0.is_empty() {
                    changed += 1;
                    tx.update("logos_books", &at, &fields)?;
                }
            }
        }
    }
    let removed = old.len();
    for id in old.into_keys() {
        tx.delete("logos_books", &row([("resource_id", text(id))]))?;
    }
    let now = tx.ctx.now;
    let mut state = row([
        ("refreshed_at", Val::Int(now)),
        ("source", text(&p.source)),
        ("books", Val::Int(books.len() as i64)),
    ]);
    let at = by_id("library");
    if tx.get("logos_library_state", &at)?.is_some() {
        tx.update("logos_library_state", &at, &state)?;
    } else {
        state.set("id", text("library"));
        tx.create("logos_library_state", &state)?;
    }
    Ok(
        json!({"books": books.len(), "added": added, "changed": changed, "removed": removed,
        "public_domain": public_domain, "source": p.source, "refreshed_at": now}),
    )
}

const TYPE_LABELS: &[(&str, &str)] = &[
    ("text.monograph.bible", "Bible"),
    ("lbx.reverse-interlinear", "Bible (interlinear)"),
    ("text.monograph.commentary", "Commentary"),
    ("text.monograph.lexicon", "Lexicon"),
    ("text.monograph.encyclopedia", "Dictionary or encyclopedia"),
    ("text.monograph.dictionary", "Dictionary or encyclopedia"),
    ("text.monograph.sermon", "Sermons"),
    ("text.monograph.grammar", "Grammar"),
    ("text.monograph.systematic-theology", "Systematic theology"),
    ("text.monograph.church-history", "Church history"),
    ("text.monograph.biography", "Biography"),
    ("text.monograph.ancient-manuscript", "Ancient text"),
    ("text.monograph.study-guide", "Study guide"),
    ("text.monograph.courseware", "Course"),
    ("text.monograph.concordance", "Concordance"),
    ("text.monograph", "Book"),
    ("text.serial", "Journal or magazine"),
    ("text.manual", "Manual"),
    ("lbx.media", "Media"),
    ("lbx.interactive", "Interactive"),
    ("lbx.supplementaldata", "Data"),
    ("lbx", "Logos resource"),
];

fn type_label(kind: &str) -> &'static str {
    let kind = kind.to_lowercase();
    TYPE_LABELS
        .iter()
        .find(|t| kind.starts_with(t.0))
        .map_or("Other", |t| t.1)
}

/// Opens a book in Logos. Logos registers the logosres: protocol when it is installed, so the link
/// needs no web address and OpenGlossa contacts nobody. Only characters that cannot stand in a link
/// are escaped.
pub fn book_link(id: &str) -> String {
    const UNSAFE: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b':')
        .remove(b'.')
        .remove(b'_')
        .remove(b'-');
    format!("logosres:{}", utf8_percent_encode(id, UNSAFE))
}

/// A search on archive.org for the book, which the interface opens in the browser.
fn archive_link(title: &str, authors: &str) -> String {
    const UNSAFE: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b' ')
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'~');
    let mut q = title.to_string();
    let author = authors.split(';').next().unwrap_or_default().trim();
    if !author.is_empty() {
        q = format!("{q} {author}");
    }
    let q = utf8_percent_encode(&q, UNSAFE)
        .to_string()
        .replace(' ', "+");
    format!("https://archive.org/search?query={q}")
}

#[derive(Serialize, Clone)]
struct FreeMatch {
    source: String,
    item: String,
    name: String,
    kind: String,
    confidence: &'static str,
    installed: bool,
    size: i64,
}

#[derive(Serialize)]
struct Listed {
    resource_id: String,
    title: String,
    abbreviation: String,
    authors: String,
    #[serde(rename = "type")]
    kind: String,
    type_label: &'static str,
    published: String,
    edition: String,
    languages: String,
    rights: String,
    public_domain: bool,
    pd_basis: String,
    link: String,
    state: &'static str,
    free: Option<FreeMatch>,
    others: Vec<FreeMatch>,
    in_library: Option<FreeMatch>,
    archive_link: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Query {
    text: String,
    #[serde(rename = "type")]
    kind: String,
    sort: String,
    desc: bool,
    public_domain: bool,
    free_copy: bool,
    state: String,
    limit: i64,
    offset: i64,
    /// The free texts OpenGlossa could get, and the books in its library, from the app.
    #[serde(deserialize_with = "logos::nullable")]
    items: Vec<FreeItem>,
}

fn listed(r: &Row) -> Listed {
    let kind = string(r, "type");
    let resource_id = string(r, "resource_id");
    Listed {
        link: book_link(&resource_id),
        resource_id,
        title: string(r, "title"),
        abbreviation: string(r, "abbreviation"),
        authors: string(r, "authors"),
        type_label: type_label(&kind),
        kind,
        published: string(r, "published"),
        edition: string(r, "edition"),
        languages: string(r, "languages"),
        rights: string(r, "rights"),
        public_domain: int(r, "public_domain") == 1,
        pd_basis: string(r, "pd_basis"),
        state: "",
        free: None,
        others: Vec::new(),
        in_library: None,
        archive_link: String::new(),
    }
}

/// Free copies: every book is compared with every source's cached list, on this computer.
fn match_books(books: &mut [Listed], items: &[FreeItem]) {
    let wanted: Vec<Book> = books
        .iter()
        .map(|b| Book {
            title: b.title.clone(),
            abbreviation: b.abbreviation.clone(),
            authors: b.authors.clone(),
            kind: b.kind.clone(),
            languages: b.languages.clone(),
            published: b.published.clone(),
            rights: b.rights.clone(),
            public_domain: b.public_domain,
        })
        .collect();
    for (n, matches) in bookmatch::match_all(&wanted, items) {
        let b = &mut books[n];
        for m in matches {
            let it = &items[m.item];
            let free = FreeMatch {
                source: it.source.clone(),
                item: it.id.clone(),
                name: it.name.clone(),
                kind: it.kind.clone(),
                confidence: m.confidence,
                installed: it.installed,
                size: it.size,
            };
            if it.source == "library" {
                b.in_library.get_or_insert(free);
            } else if b.free.is_none() {
                b.free = Some(free);
            } else {
                b.others.push(free);
            }
        }
    }
}

fn library(tx: &mut Tx, p: Query) -> Res {
    let mut books: Vec<Listed> = stored_books(tx)?.iter().map(listed).collect();
    let state = tx.first(
        "SELECT refreshed_at, source FROM logos_library_state WHERE id = 'library'",
        &[],
    )?;
    match_books(&mut books, &p.items);
    let all = books.len();
    let (mut public_domain, mut certain, mut likely) = (0, 0, 0);
    let (mut already, mut not_free, mut free_copies) = (0, 0, 0);
    let mut types: BTreeMap<&str, i64> = BTreeMap::new();
    for b in &mut books {
        public_domain += i64::from(b.public_domain);
        *types.entry(b.type_label).or_default() += 1;
        if b.in_library.is_some() || b.free.as_ref().is_some_and(|f| f.installed) {
            b.state = "already";
            already += 1;
        } else if b.free.is_some() {
            b.state = "free";
        } else {
            b.state = "none";
            not_free += 1;
            b.archive_link = archive_link(&b.title, &b.authors);
        }
        if let Some(f) = &b.free {
            free_copies += 1;
            if f.confidence == "certain" {
                certain += 1;
            } else {
                likely += 1;
            }
        }
    }
    let mut types: Vec<(&str, i64)> = types.into_iter().collect();
    types.sort_by_key(|t| std::cmp::Reverse(t.1));
    let types: Vec<Json> = types
        .into_iter()
        .map(|(label, count)| json!({"label": label, "count": count}))
        .collect();

    // Filter, sort, page.
    let words = p.text.to_lowercase();
    books.retain(|b| {
        let hay = format!(
            "{} {} {} {}",
            b.title, b.authors, b.abbreviation, b.resource_id
        )
        .to_lowercase();
        (p.kind.is_empty() || b.type_label == p.kind)
            && (!p.public_domain || b.public_domain)
            && (p.state.is_empty() || b.state == p.state)
            && (!p.free_copy || b.free.is_some())
            && words.split_whitespace().all(|w| hay.contains(w))
    });
    let key = |b: &Listed| match p.sort.as_str() {
        "author" => b.authors.to_lowercase(),
        "type" => b.type_label.to_lowercase(),
        "published" => b.published.clone(),
        "id" => b.resource_id.to_lowercase(),
        _ => String::new(),
    };
    let last = matches!(p.sort.as_str(), "author" | "published");
    let by_title = matches!(p.sort.as_str(), "" | "title");
    books.sort_by(|a, b| {
        let (ka, kb) = (key(a), key(b));
        // Books with nothing to sort by go last, whichever way the order runs.
        if last && ka.is_empty() != kb.is_empty() {
            return ka.is_empty().cmp(&kb.is_empty());
        }
        let flip = |o: std::cmp::Ordering| if p.desc { o.reverse() } else { o };
        if ka != kb {
            return flip(ka.cmp(&kb));
        }
        let titles = a.title.to_lowercase().cmp(&b.title.to_lowercase());
        if by_title { flip(titles) } else { titles }
    });
    let total = books.len();
    let limit = if p.limit <= 0 { 100 } else { p.limit as usize };
    let page: Vec<Listed> = books
        .into_iter()
        .skip(p.offset.max(0) as usize)
        .take(limit)
        .collect();
    Ok(json!({
        "books": page, "total": total, "refreshed": state.is_some(),
        "refreshed_at": state.as_ref().map_or(0, |r| int(r, "refreshed_at")),
        "source": state.as_ref().map_or_else(String::new, |r| string(r, "source")),
        "all": all, "public_domain": public_domain, "certain": certain, "likely": likely,
        "free_copies": free_copies, "already": already, "not_free": not_free, "types": types,
    }))
}
