//! Clippings, passage, word and prayer lists, and reading plans.

use super::richtext::{plain_text, to_markdown};
use super::{
    Catalog, FROM_LOGOS_TAG, Found, Item, List, ListEntry, Note, Plan, Res, add_tag, bytes,
    first_words, int, millis, refs, resource_link, rows, text,
};
use flate2::read::{DeflateDecoder, MultiGzDecoder, ZlibDecoder};
use rusqlite::Connection;
use serde_json::Value as Json;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::io::Read;

/// The text Logos packs into some columns: a marker byte, a 4-byte length, then the text itself,
/// either as it is (marker 2) or compressed.
fn unpack(b: &[u8]) -> Result<String, &'static str> {
    if b.is_empty() {
        return Ok(String::new());
    }
    if b.len() < 5 {
        return Err("a short packed value");
    }
    let body = &b[5..];
    if b[0] == 2 {
        return Ok(String::from_utf8_lossy(body).into_owned());
    }
    let readers: [Box<dyn Read + '_>; 3] = [
        Box::new(MultiGzDecoder::new(body)),
        Box::new(DeflateDecoder::new(body)),
        Box::new(ZlibDecoder::new(body)),
    ];
    for reader in readers {
        let mut out = Vec::new();
        if reader.take(64 << 20).read_to_end(&mut out).is_ok() {
            return Ok(String::from_utf8_lossy(&out).into_owned());
        }
    }
    Err("an unknown packing")
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// A 16-byte .NET GUID (its first three groups little-endian) as 32 hex digits.
fn net_guid(b: &[u8]) -> String {
    if b.len() != 16 {
        return hex(b);
    }
    let mut o = vec![b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6]];
    o.extend_from_slice(&b[8..]);
    hex(&o)
}

/// The GUID off the end of "Document:WordList:<guid>", without its dashes.
fn text_guid(s: &str) -> String {
    let s = s.rsplit(':').next().unwrap_or(s);
    s.replace('-', "").to_lowercase()
}

fn single_spaced(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn list_name(title: &str, fallback: &str) -> String {
    let name = single_spaced(title);
    if name.is_empty() {
        fallback.into()
    } else {
        name
    }
}

/// Reads clipping folders and the clippings in them. Each clipping becomes a note.
pub(super) fn clippings(c: &Connection, found: &mut Found, catalog: &mut Catalog) -> Res<()> {
    struct Folder {
        key: String,
        name: String,
        gone: bool,
    }
    let folders: HashMap<i64, Folder> = rows(
        c,
        "SELECT RowId, DocumentId, Title, IsDeleted FROM ClippingsDocuments ORDER BY RowId",
        |r| {
            let folder = Folder {
                key: format!("clippings:{}", hex(&bytes(r, 1)?)),
                name: list_name(&text(r, 2)?, "Clippings"),
                gone: int(r, 3)? != 0,
            };
            Ok((int(r, 0)?, folder))
        },
    )?
    .into_iter()
    .collect();
    struct Clipping {
        item: Vec<u8>,
        revision: Vec<u8>,
        folder: i64,
        resource: String,
        created: String,
        title: Vec<u8>,
        content: Vec<u8>,
        notes: Vec<u8>,
        tags: String,
    }
    let all = rows(
        c,
        "SELECT ItemId, Revision, DocumentRowId, ResourceId, CreatedDate, Title, Content, Notes, COALESCE(Tags, '')
		FROM Clippings ORDER BY DocumentRowId, Rank, RowId",
        |r| {
            Ok(Clipping {
                item: bytes(r, 0)?,
                revision: bytes(r, 1)?,
                folder: int(r, 2)?,
                resource: text(r, 3)?,
                created: text(r, 4)?,
                title: bytes(r, 5)?,
                content: bytes(r, 6)?,
                notes: bytes(r, 7)?,
                tags: text(r, 8)?,
            })
        },
    )?;
    for clip in all {
        let key = format!("clipping:{}", hex(&clip.item));
        let resource = catalog.title(&clip.resource);
        let Some(folder) = folders.get(&clip.folder).filter(|f| !f.gone) else {
            let reason = "In a clippings folder that was deleted";
            found.skip("clipping", &key, &resource, reason);
            continue;
        };
        let Ok(body) = unpack(&clip.content) else {
            let reason = "The clipping's text could not be read";
            found.skip("clipping", &key, &resource, reason);
            continue;
        };
        let markdown = to_markdown(&body);
        if markdown.is_empty() {
            found.skip("clipping", &key, &resource, "An empty clipping");
            continue;
        }
        let mut name = plain_text(&unpack(&clip.title).unwrap_or_default());
        if name.is_empty() {
            name = first_words(&plain_text(&body), 60);
        }
        let mut note = format!(
            "**Logos:** *{resource}* — [Open in Logos]({})\n\n{markdown}",
            resource_link(&clip.resource)
        );
        let own = to_markdown(&unpack(&clip.notes).unwrap_or_default());
        if !own.is_empty() {
            note.push_str("\n\n**My note:** ");
            note.push_str(&own);
        }
        let mut tags = Vec::new();
        add_tag(&mut tags, FROM_LOGOS_TAG);
        for t in clip.tags.split(['\t', ',', ';']) {
            add_tag(&mut tags, t);
        }
        found.add_folder(&folder.key, &folder.name);
        found.items.push(Item {
            kind: "clipping".into(),
            key,
            changed: hex(&clip.revision),
            title: name.clone(),
            sample: first_words(&plain_text(&body), 120),
            folder: folder.key.clone(),
            note: Some(Note {
                title: name,
                body: note,
                tags,
                created: millis(&clip.created),
                updated: millis(&clip.created),
                ..Default::default()
            }),
            ..Default::default()
        });
    }
    Ok(())
}

/// Saved lists of verses, from passage lists.
pub(super) fn passage_lists(c: &Connection, found: &mut Found) -> Res<()> {
    let all = rows(
        c,
        "SELECT Id, DocumentGuid, COALESCE(Title, ''), CompressedItems, COALESCE(ModifiedDate, ''), IsDeleted
		FROM PassageLists ORDER BY Id",
        |r| {
            Ok((
                int(r, 0)?,
                bytes(r, 1)?,
                text(r, 2)?,
                bytes(r, 3)?,
                text(r, 4)?,
                int(r, 5)? != 0,
            ))
        },
    )?;
    for (id, guid, title, items, modified, gone) in all {
        if gone {
            continue;
        }
        let key = if guid.is_empty() {
            format!("passage_list:id{id}")
        } else {
            format!("passage_list:{}", net_guid(&guid))
        };
        let name = list_name(&title, "Passage list");
        let listed = unpack(&items)
            .ok()
            .and_then(|t| serde_json::from_str::<Option<Vec<Json>>>(&t).ok());
        let Some(listed) = listed else {
            let reason = "The list's passages could not be read";
            found.skip("passage_list", &key, &name, reason);
            continue;
        };
        let mut entries = Vec::new();
        for r in listed.unwrap_or_default() {
            let reference = r["ref"].as_str().unwrap_or("");
            match refs::parse(reference) {
                Ok(verses) if refs::is_bible(reference) => entries.push(ListEntry {
                    verses: Some(verses.into()),
                    ..Default::default()
                }),
                _ => found.note("passages in lists that are not Bible passages were left out"),
            }
        }
        found.items.push(Item {
            kind: "passage_list".into(),
            key,
            changed: modified.clone(),
            title: name.clone(),
            sample: format!("{} passages", entries.len()),
            list: Some(List {
                kind: "verses".into(),
                name,
                entries,
                created: millis(&modified),
                updated: millis(&modified),
            }),
            ..Default::default()
        });
    }
    Ok(())
}

/// The language part of a Logos lemma reference as a language code.
fn lemma_language(code: &str) -> &str {
    match code {
        "el" | "gr" | "grc" => "grc",
        "he" | "hbo" => "hbo",
        "arc" | "aram" => "arc",
        _ => code,
    }
}

/// Saved lists of words, from word lists.
pub(super) fn word_lists(c: &Connection, found: &mut Found) -> Res<()> {
    struct Word {
        word: String,
        gloss: String,
        lemma: String,
        language: String,
    }
    let mut by_list: HashMap<String, Vec<Word>> = HashMap::new();
    for (list, word) in rows(
        c,
        "SELECT DocumentId, DisplayText, Gloss, COALESCE(LemmaText, ''), COALESCE(LemmaReference, '')
		FROM WordListEntries ORDER BY Id",
        |r| {
            let mut word = Word {
                word: text(r, 1)?.trim().into(),
                gloss: text(r, 2)?.trim().into(),
                lemma: text(r, 3)?.trim().into(),
                language: String::new(),
            };
            let reference = text(r, 4)?;
            let parts: Vec<&str> = reference.splitn(4, '.').collect();
            if let ["lemma", _, language, lemma] = parts[..] {
                word.language = lemma_language(language).into();
                if word.lemma.is_empty() {
                    word.lemma = lemma.into();
                }
            }
            Ok((net_guid(&bytes(r, 0)?), word))
        },
    )? {
        by_list.entry(list).or_default().push(word);
    }
    let lists = rows(
        c,
        "SELECT DocumentId, Title, COALESCE(ModifiedDate, ''), COALESCE(CreatedDate, ''), IsDeleted
		FROM WordListDocuments ORDER BY Id",
        |r| {
            Ok((
                text(r, 0)?,
                text(r, 1)?,
                text(r, 2)?,
                text(r, 3)?,
                int(r, 4)? != 0,
            ))
        },
    )?;
    for (document, title, modified, created, gone) in lists {
        if gone {
            continue;
        }
        let guid = text_guid(&document);
        let name = list_name(&title, "Word list");
        let entries: Vec<ListEntry> = by_list
            .get(&guid)
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let word = if e.word.is_empty() { &e.lemma } else { &e.word };
                (!word.is_empty()).then(|| ListEntry {
                    word: word.clone(),
                    lemma: e.lemma.clone(),
                    language: e.language.clone(),
                    note: e.gloss.clone(),
                    ..Default::default()
                })
            })
            .collect();
        found.items.push(Item {
            kind: "word_list".into(),
            key: format!("word_list:{guid}"),
            changed: modified.clone(),
            title: name.clone(),
            sample: format!("{} words", entries.len()),
            list: Some(List {
                kind: "words".into(),
                name,
                entries,
                created: millis(&created),
                updated: millis(&modified),
            }),
            ..Default::default()
        });
    }
    Ok(())
}

/// A note, in the "Prayer lists" folder, of each prayer list.
pub(super) fn prayer_lists(c: &Connection, found: &mut Found) -> Res<()> {
    // When each prayer was last prayed. Without the table, nothing is said.
    let last: HashMap<String, String> = rows(
        c,
        "SELECT PrayerId, COALESCE(LastPrayed, '') FROM PrayerListStatus WHERE IsDeleted = 0",
        |r| Ok((net_guid(&bytes(r, 0)?), text(r, 1)?)),
    )
    .unwrap_or_default()
    .into_iter()
    .filter(|(_, when)| !when.is_empty())
    .collect();
    let mut by_list: HashMap<String, Vec<(String, Json)>> = HashMap::new();
    for (list, id, raw) in rows(
        c,
        "SELECT DocumentSyncId, PrayerId, Prayer FROM Prayers ORDER BY Id",
        |r| {
            Ok((
                net_guid(&bytes(r, 0)?),
                net_guid(&bytes(r, 1)?),
                text(r, 2)?,
            ))
        },
    )? {
        if let Ok(prayer) = serde_json::from_str(&raw) {
            by_list.entry(list).or_default().push((id, prayer));
        }
    }
    let lists = rows(
        c,
        "SELECT DocumentSyncId, COALESCE(Title, ''), COALESCE(ModifiedDate, ''), IsDeleted FROM PrayerListDocuments ORDER BY Id",
        |r| {
            Ok((
                net_guid(&bytes(r, 0)?),
                text(r, 1)?,
                text(r, 2)?,
                int(r, 3)? != 0,
            ))
        },
    )?;
    for (guid, title, modified, gone) in lists {
        if gone {
            continue;
        }
        let name = list_name(&title, "Prayer list");
        let prayers = by_list.get(&guid).map_or(&[][..], Vec::as_slice);
        let mut body = String::new();
        let mut tags = Vec::new();
        for (id, p) in prayers {
            let field = |name: &str| p[name].as_str().unwrap_or("");
            if !body.is_empty() {
                body.push_str("\n\n");
            }
            let _ = write!(body, "**{}**", list_name(field("title"), "Prayer"));
            let notes = to_markdown(field("notes"));
            if !notes.is_empty() {
                let _ = write!(body, "\n{notes}");
            }
            let answer = to_markdown(field("answer"));
            if !answer.is_empty() {
                let _ = write!(body, "\n*Answer:* {answer}");
            }
            if let Some(when) = last.get(id) {
                let _ = write!(body, "\n*Last prayed:* {when}");
            }
            let schedule = &p["schedule"];
            let repeats = schedule["recurrence"].as_str().unwrap_or("");
            if schedule["isEnabled"].as_bool() == Some(true) && !repeats.is_empty() {
                let _ = write!(body, "\n*Repeats:* {}", repeats.to_lowercase());
            }
            for t in p["tags"].as_array().into_iter().flatten() {
                add_tag(&mut tags, t.as_str().unwrap_or(""));
            }
        }
        let key = format!("prayer_list:{guid}");
        if body.is_empty() {
            found.skip("prayer_list", &key, &name, "An empty prayer list");
            continue;
        }
        add_tag(&mut tags, FROM_LOGOS_TAG);
        found.add_folder("prayer-lists", "Prayer lists");
        found.items.push(Item {
            kind: "prayer_list".into(),
            key,
            changed: modified.clone(),
            title: name.clone(),
            sample: format!("{} prayers", prayers.len()),
            folder: "prayer-lists".into(),
            note: Some(Note {
                title: name,
                body,
                tags,
                created: millis(&modified),
                updated: millis(&modified),
                ..Default::default()
            }),
            ..Default::default()
        });
    }
    Ok(())
}

/// The date at the start of a time.
fn date(s: &str) -> &str {
    s.get(..10).unwrap_or(s)
}

/// A day of a plan: its date and what it reads, each a resource and a reference.
struct Day {
    date: String,
    readings: Vec<(String, String)>,
}

fn days(sessions: &str) -> Vec<Day> {
    let all: Vec<Json> = serde_json::from_str(sessions).unwrap_or_default();
    let field = |v: &Json, name: &str| v[name].as_str().unwrap_or("").to_string();
    all.iter()
        .map(|d| Day {
            date: field(d, "date"),
            readings: d["readings"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Json::as_array)
                .flatten()
                .map(|r| (field(r, "resourceId"), field(r, "reference")))
                .collect(),
        })
        .collect()
}

/// Which days were read, by plan. Logos keeps this as a list of dates or of day numbers; anything
/// else is taken as nothing read.
fn progress(c: &Connection) -> HashMap<String, HashSet<String>> {
    let all = rows(
        c,
        "SELECT SyncId, COALESCE(ReadSessions, '') FROM ReadingPlanStatus WHERE IsDeleted = 0",
        |r| Ok((text(r, 0)?, text(r, 1)?)),
    )
    .unwrap_or_default();
    let mut out = HashMap::new();
    for (id, raw) in all {
        let Ok(items) = serde_json::from_str::<Vec<Json>>(&raw) else {
            continue;
        };
        let read = items
            .iter()
            .filter_map(|it| match it {
                Json::String(s) => Some(date(s).to_string()),
                Json::Number(n) => n.as_f64().map(|n| format!("#{}", n as i64)),
                _ => None,
            })
            .collect();
        out.insert(id.to_lowercase(), read);
    }
    out
}

fn was_read(done: &HashSet<String>, day: &Day, i: usize) -> bool {
    done.contains(date(&day.date)) || done.contains(&format!("#{i}"))
}

/// A plan, when every reading is a Bible passage.
fn bible_plan(name: &str, days: &[Day], done: &HashSet<String>) -> Option<Plan> {
    let mut plan = Plan {
        name: name.into(),
        start: date(&days[0].date).into(),
        days: Vec::new(),
        done: Vec::new(),
        dates: Vec::new(),
    };
    for (i, d) in days.iter().enumerate() {
        let passages = d
            .readings
            .iter()
            .map(|(_, r)| {
                let verses = refs::parse(r).ok().filter(|_| refs::is_bible(r))?;
                Some(refs::display(verses))
            })
            .collect::<Option<Vec<String>>>()?;
        if passages.is_empty() {
            return None;
        }
        plan.days.push(passages);
        plan.dates.push(date(&d.date).into());
        if was_read(done, d, i) {
            plan.done.push(i + 1);
        }
    }
    Some(plan)
}

/// A plan that reads in books, as a list of its days.
fn plan_note(days: &[Day], done: &HashSet<String>, catalog: &mut Catalog) -> String {
    let mut out = String::from(
        "A reading plan from Logos. It reads in books, so it is kept as a list of days.\n",
    );
    for (i, d) in days.iter().enumerate() {
        let parts: Vec<String> = d
            .readings
            .iter()
            .map(|(resource, r)| reading(resource, r, catalog))
            .collect();
        let mark = if was_read(done, d, i) { " (read)" } else { "" };
        let _ = write!(out, "\n- {}: {}{mark}", date(&d.date), parts.join("; "));
    }
    out
}

fn reading(resource: &str, reference: &str, catalog: &mut Catalog) -> String {
    if refs::is_bible(reference)
        && let Ok(verses) = refs::parse(reference)
    {
        return refs::display(verses);
    }
    let place = match reference.strip_prefix("page.") {
        Some(pages) => format!("pages {}", pages.replace('-', "–")),
        None => reference.to_string(),
    };
    format!("{}, {place}", catalog.title(resource))
}

/// A plan of each reading plan that is all Bible passages, and a note of each other one. What was
/// read comes with it where Logos keeps it in a form we know.
pub(super) fn plans(c: &Connection, found: &mut Found, catalog: &mut Catalog) -> Res<()> {
    let progress = progress(c);
    let all = rows(
        c,
        "SELECT DocumentId, COALESCE(Title, ''), COALESCE(Sessions, '[]'), COALESCE(ModifiedDate, ''), ScheduleId, IsDeleted
		FROM ReadingPlanDocuments ORDER BY Id",
        |r| {
            Ok((
                text(r, 0)?,
                text(r, 1)?,
                text(r, 2)?,
                text(r, 3)?,
                bytes(r, 4)?,
                int(r, 5)? != 0,
            ))
        },
    )?;
    let nothing = HashSet::new();
    for (document, title, sessions, modified, schedule, gone) in all {
        if gone {
            continue;
        }
        let key = format!("reading_plan:{}", text_guid(&document));
        let name = list_name(&title, "Reading plan");
        let days = days(&sessions);
        if days.is_empty() {
            let reason = "The plan has no days OpenGlossa could read";
            found.skip("reading_plan", &key, &name, reason);
            continue;
        }
        let done = progress.get(&net_guid(&schedule)).unwrap_or(&nothing);
        let mut item = Item {
            kind: "reading_plan".into(),
            key,
            changed: modified.clone(),
            title: name.clone(),
            ..Default::default()
        };
        if let Some(plan) = bible_plan(&name, &days, done) {
            item.sample = format!("{} days, {} read", plan.days.len(), plan.done.len());
            item.plan = Some(plan);
            found.items.push(item);
            continue;
        }
        let mut tags = Vec::new();
        add_tag(&mut tags, FROM_LOGOS_TAG);
        item.sample = format!(
            "{} days, as a note: it reads in books, not Bible passages",
            days.len()
        );
        item.folder = "reading-plans".into();
        item.note = Some(Note {
            title: name,
            body: plan_note(&days, done, catalog),
            tags,
            created: millis(&modified),
            updated: millis(&modified),
            ..Default::default()
        });
        found.add_folder("reading-plans", "Reading plans");
        found.items.push(item);
        found.note("reading plans that read in books became notes");
    }
    Ok(())
}
