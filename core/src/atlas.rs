//! The Bible's people, places and events (internal/atlas): building atlas.db from the Theographic
//! Bible Metadata tables, and reading it. Go downloads the tables and opens the database.

use crate::books::{BOOKS, Book};
use crate::task::{Fault, Host};
use crate::verse;
use regex::Regex;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;

const SCHEMA: &str = "
CREATE TABLE event (id INTEGER PRIMARY KEY, title TEXT NOT NULL, fold TEXT NOT NULL, year INTEGER NOT NULL,
    date TEXT NOT NULL, sort REAL NOT NULL, duration TEXT NOT NULL, part_of TEXT NOT NULL);
CREATE TABLE thing (slug TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL, fold TEXT NOT NULL,
    also TEXT NOT NULL, descr TEXT NOT NULL, type TEXT NOT NULL, born INTEGER, died INTEGER,
    lat REAL, lon REAL, precision TEXT NOT NULL, verses INTEGER NOT NULL);
CREATE TABLE verse (verse INTEGER NOT NULL, kind TEXT NOT NULL, ref TEXT NOT NULL);
CREATE INDEX verse_verse ON verse(verse);
CREATE INDEX verse_ref ON verse(kind, ref);
CREATE TABLE event_thing (event INTEGER NOT NULL, thing TEXT NOT NULL);
CREATE INDEX event_thing_event ON event_thing(event);
CREATE INDEX event_thing_thing ON event_thing(thing);
CREATE TABLE family (person TEXT NOT NULL, relation TEXT NOT NULL, other TEXT NOT NULL);
CREATE INDEX family_person ON family(person);
";

#[derive(Debug)]
pub enum Error {
    NotFound,
    Other(String),
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Error {
        Error::Other(e.to_string())
    }
}

type Res<T> = Result<T, Error>;
type Table = Vec<HashMap<String, String>>;

/// A table with a header row (the files start with a byte order mark).
fn read_csv(path: &str) -> Result<Table, String> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_path(path)
        .map_err(|e| e.to_string())?;
    let rows: Vec<csv::StringRecord> = reader
        .records()
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    if rows.len() < 2 {
        return Err("the table is empty".into());
    }
    let header: Vec<&str> = rows[0]
        .iter()
        .map(|h| h.trim_start_matches('\u{feff}'))
        .collect();
    Ok(rows[1..]
        .iter()
        .map(|row| {
            header
                .iter()
                .zip(row)
                .map(|(h, v)| (h.to_string(), v.trim().to_string()))
                .collect()
        })
        .collect())
}

/// The items of a comma-separated field.
fn list(s: &str) -> impl Iterator<Item = &str> {
    s.split(',').map(str::trim).filter(|p| !p.is_empty())
}

fn field<'a>(m: &'a HashMap<String, String>, name: &str) -> &'a str {
    m.get(name).map_or("", String::as_str)
}

fn integer(s: &str) -> Value {
    s.parse().map_or(Value::Null, Value::Integer)
}

fn real(s: &str) -> Value {
    s.parse().map_or(Value::Null, Value::Real)
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

/// The first verse of a reference in the data: "Gen.1.1", or as verse::parse reads one.
fn first_verse(s: &str) -> Option<i64> {
    let s = s.trim().replace('–', "-");
    if s.matches('.').count() < 2 || s.contains([' ', ':']) {
        return verse::parse(&s).map(|r| r.start);
    }
    let one = |s: &str| {
        let mut p = s.split('.');
        let (name, c, v) = (p.next()?, p.next()?, p.next()?);
        if p.next().is_some() {
            return None;
        }
        let (c, v): (i64, i64) = (c.parse().ok()?, v.parse().ok()?);
        verse::parse_numbers(verse::lookup(name)?, &format!("{c}:{v}")).map(|r| r.start)
    };
    match s.split_once('-') {
        Some((a, z)) => {
            let (a, z) = (one(a)?, one(z)?);
            (z >= a).then_some(a)
        }
        None => one(&s),
    }
}

fn verses(c: &Connection, kind: &str, slug: &str, refs: &str) -> Res<()> {
    let mut insert = c.prepare_cached("INSERT INTO verse VALUES (?,?,?)")?;
    for start in list(refs).filter_map(first_verse) {
        insert.execute((start, kind, slug))?;
    }
    Ok(())
}

/// Fills an empty database from the three tables in dir. The caller holds the transaction.
pub fn build(c: &Connection, dir: &str) -> Res<()> {
    let table = |name: &str| {
        read_csv(&format!("{dir}/{name}")).map_err(|e| Error::Other(format!("{name}: {e}")))
    };
    let (people, places, events) = (
        table("People.csv")?,
        table("Places.csv")?,
        table("Events.csv")?,
    );
    let md_link = Regex::new(r"\[([^\]]*)\]\([^)]*\)").expect("pattern");
    c.execute_batch(SCHEMA)?;

    struct Extra<'a> {
        kind: &'a str,
        slug: &'a str,
        typ: &'a str,
        also: &'a str,
        born: Value,
        died: Value,
        lat: Value,
        lon: Value,
    }
    let thing = |m: &HashMap<String, String>, x: Extra| -> Res<()> {
        let name = field(m, "displayTitle");
        c.prepare_cached("INSERT OR IGNORE INTO thing VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)")?
            .execute(params_from_iter([
                text(x.slug),
                text(x.kind),
                text(name),
                Value::Text(name.to_lowercase()),
                text(x.also),
                text(&md_link.replace_all(field(m, "dictText"), "$1")),
                text(x.typ),
                x.born,
                x.died,
                x.lat,
                x.lon,
                text(field(m, "precision")),
                Value::Integer(list(field(m, "verses")).count() as i64),
            ]))?;
        verses(c, x.kind, x.slug, field(m, "verses"))
    };
    for p in &people {
        let slug = field(p, "personLookup");
        thing(
            p,
            Extra {
                kind: "person",
                slug,
                typ: field(p, "gender"),
                also: field(p, "alsoCalled"),
                born: integer(field(p, "birthYear")),
                died: integer(field(p, "deathYear")),
                lat: Value::Null,
                lon: Value::Null,
            },
        )?;
        for rel in ["father", "mother", "partners", "children", "siblings"] {
            for other in list(field(p, rel)) {
                c.prepare_cached("INSERT INTO family VALUES (?,?,?)")?
                    .execute((slug, rel, other))?;
            }
        }
    }
    for p in &places {
        thing(
            p,
            Extra {
                kind: "place",
                slug: field(p, "placeLookup"),
                typ: field(p, "featureType"),
                also: field(p, "aliases"),
                born: Value::Null,
                died: Value::Null,
                lat: real(field(p, "latitude")),
                lon: real(field(p, "longitude")),
            },
        )?;
    }
    let start_year = Regex::new(r"^-?[0-9]+").expect("pattern");
    for e in &events {
        let (id, date) = (field(e, "eventID"), field(e, "startDate"));
        let Some(year) = start_year.find(date) else {
            continue;
        };
        let year: i64 = year.as_str().parse().unwrap_or(0);
        let sort = field(e, "sortKey").parse().unwrap_or(year as f64);
        let title = field(e, "title");
        c.prepare_cached("INSERT INTO event VALUES (?,?,?,?,?,?,?,?)")?
            .execute(params_from_iter([
                integer(id),
                text(title),
                Value::Text(title.to_lowercase()),
                Value::Integer(year),
                text(date),
                Value::Real(sort),
                text(field(e, "duration")),
                text(field(e, "partOf")),
            ]))?;
        verses(c, "event", id, field(e, "verses"))?;
        for t in list(field(e, "participants")).chain(list(field(e, "locations"))) {
            c.prepare_cached("INSERT INTO event_thing VALUES (?,?)")?
                .execute((integer(id), t))?;
        }
    }
    Ok(())
}

/// An astronomical year (0 is 1 BC) as the person reads it.
fn year_label(y: i64) -> String {
    if y <= 0 {
        format!("{} BC", 1 - y)
    } else {
        format!("AD {y}")
    }
}

fn book_of(id: i64) -> Option<&'static Book> {
    let n = usize::try_from(id / 1_000_000).ok()?;
    BOOKS.get(n.checked_sub(1)?)
}

#[derive(Serialize)]
pub struct Counts {
    people: i64,
    places: i64,
    events: i64,
}

pub fn counts(c: &Connection) -> Res<Counts> {
    Ok(c.query_row(
        "SELECT (SELECT count(*) FROM thing WHERE kind='person'),
		(SELECT count(*) FROM thing WHERE kind='place'), (SELECT count(*) FROM event)",
        [],
        |r| {
            Ok(Counts {
                people: r.get(0)?,
                places: r.get(1)?,
                events: r.get(2)?,
            })
        },
    )?)
}

#[derive(Serialize, Clone)]
pub struct Thing {
    id: String,
    kind: String,
    name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    about: String,
    verses: i64,
}

#[derive(Serialize)]
pub struct Event {
    id: i64,
    title: String,
    year: i64,
    date: String,
    duration: String,
    part_of: String,
    #[serde(rename = "ref")]
    reference: String,
    people: Vec<Thing>,
    places: Vec<Thing>,
}

#[derive(Serialize)]
pub struct Events {
    events: Vec<Event>,
    total: i64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct EventsQuery {
    /// The first and last verse of a passage, or 0.
    pub start: i64,
    pub end: i64,
    pub of: String,
    pub q: String,
    pub limit: i64,
    pub offset: i64,
}

/// A LIKE pattern that finds words anywhere, taking % and _ literally.
fn like(s: &str) -> Value {
    let s = s
        .trim()
        .to_lowercase()
        .replace('\\', r"\\")
        .replace('%', r"\%")
        .replace('_', r"\_");
    Value::Text(format!("%{s}%"))
}

pub fn events(c: &Connection, p: &EventsQuery) -> Res<Events> {
    let mut wheres = vec!["1"];
    let mut args = Vec::new();
    if p.start != 0 {
        wheres.push("id IN (SELECT CAST(ref AS INTEGER) FROM verse WHERE kind='event' AND verse BETWEEN ? AND ?)");
        args.extend([Value::Integer(p.start), Value::Integer(p.end)]);
    }
    if !p.of.is_empty() {
        wheres.push("id IN (SELECT event FROM event_thing WHERE thing = ?)");
        args.push(text(&p.of));
    }
    if !p.q.trim().is_empty() {
        wheres.push(r"fold LIKE ? ESCAPE '\'");
        args.push(like(&p.q));
    }
    let cond = wheres.join(" AND ");
    let total = c.query_row(
        &format!("SELECT count(*) FROM event WHERE {cond}"),
        params_from_iter(&args),
        |r| r.get(0),
    )?;
    let limit = if p.limit <= 0 || p.limit > 600 {
        100
    } else {
        p.limit
    };
    args.extend([Value::Integer(limit), Value::Integer(p.offset.max(0))]);
    let mut found: Vec<Event> = c
        .prepare(&format!("SELECT id, title, year, duration, part_of FROM event WHERE {cond} ORDER BY sort, id LIMIT ? OFFSET ?"))?
        .query_map(params_from_iter(&args), |r| {
            let year = r.get(2)?;
            Ok(Event {
                id: r.get(0)?,
                title: r.get(1)?,
                year,
                date: year_label(year),
                duration: r.get(3)?,
                part_of: r.get(4)?,
                reference: String::new(),
                people: Vec::new(),
                places: Vec::new(),
            })
        })?
        .collect::<Result<_, _>>()?;
    for e in &mut found {
        // The book with most of its verses, so one stray reference in the data is not the one shown.
        let first: Option<i64> = c
            .prepare_cached(
                "SELECT min(verse) FROM verse WHERE kind='event' AND ref = ?
			GROUP BY verse/1000000 ORDER BY count(*) DESC, 1 LIMIT 1",
            )?
            .query_row([e.id.to_string()], |r| r.get(0))
            .optional()?;
        if let Some(id) = first {
            e.reference = match book_of(id) {
                Some(b) => format!("{} {}:{}", b.name, id / 1000 % 1000, id % 1000),
                None => id.to_string(),
            };
        }
        for mut t in things(
            c,
            "slug IN (SELECT thing FROM event_thing WHERE event = ?)",
            &[Value::Integer(e.id)],
        )? {
            t.about.clear(); // the list stays short; atlas.show has it
            if t.kind == "person" {
                e.people.push(t);
            } else {
                e.places.push(t);
            }
        }
    }
    Ok(Events {
        events: found,
        total,
    })
}

fn thing_of(r: &Row) -> rusqlite::Result<Thing> {
    let mut about: String = r.get(3)?;
    if about.chars().count() > 160 {
        let start: String = about.chars().take(160).collect();
        about = format!("{}…", start.trim());
    }
    Ok(Thing {
        id: r.get(0)?,
        kind: r.get(1)?,
        name: r.get(2)?,
        about,
        verses: r.get(4)?,
    })
}

fn things(c: &Connection, cond: &str, args: &[Value]) -> Res<Vec<Thing>> {
    let sql = format!(
        "SELECT slug, kind, name, descr, verses FROM thing WHERE {cond} ORDER BY verses DESC, name, slug"
    );
    let found = c
        .prepare_cached(&sql)?
        .query_map(params_from_iter(args), thing_of)?
        .collect::<Result<_, _>>()?;
    Ok(found)
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct FindQuery {
    pub q: String,
    /// The first and last verse of a passage, or 0.
    pub start: i64,
    pub end: i64,
    pub kind: String,
    pub limit: i64,
}

pub fn find(c: &Connection, p: &FindQuery) -> Res<Vec<Thing>> {
    let mut wheres = vec!["1"];
    let mut args = Vec::new();
    if !p.q.trim().is_empty() {
        wheres.push(r"(fold LIKE ? ESCAPE '\' OR lower(also) LIKE ? ESCAPE '\')");
        args.extend([like(&p.q), like(&p.q)]);
    }
    if p.start != 0 {
        wheres.push("slug IN (SELECT ref FROM verse WHERE kind IN ('person','place') AND verse BETWEEN ? AND ?)");
        args.extend([Value::Integer(p.start), Value::Integer(p.end)]);
    }
    if !p.kind.is_empty() {
        wheres.push("kind = ?");
        args.push(text(&p.kind));
    }
    let mut found = things(c, &wheres.join(" AND "), &args)?;
    let limit = if p.limit <= 0 || p.limit > 500 {
        50
    } else {
        p.limit
    };
    found.truncate(limit as usize);
    Ok(found)
}

#[derive(Serialize)]
pub struct Relative {
    relation: String,
    id: String,
    name: String,
}

#[derive(Serialize)]
pub struct Detail {
    #[serde(flatten)]
    thing: Thing,
    description: String,
    also_called: String,
    #[serde(rename = "type")]
    kind_of: String,
    born: String,
    died: String,
    latitude: Option<f64>,
    longitude: Option<f64>,
    precision: String,
    family: Vec<Relative>,
    refs: Vec<String>,
    events: Vec<Event>,
}

pub fn show(c: &Connection, id: &str) -> Res<Detail> {
    let year = |y: Option<i64>| y.map(year_label).unwrap_or_default();
    let mut d = c
        .query_row(
            "SELECT slug, kind, name, verses, descr, also, type, born, died, lat, lon, precision FROM thing WHERE slug = ?",
            [id],
            |r| {
                Ok(Detail {
                    thing: Thing {
                        id: r.get(0)?,
                        kind: r.get(1)?,
                        name: r.get(2)?,
                        about: String::new(),
                        verses: r.get(3)?,
                    },
                    description: r.get(4)?,
                    also_called: r.get(5)?,
                    kind_of: r.get(6)?,
                    born: year(r.get(7)?),
                    died: year(r.get(8)?),
                    latitude: r.get(9)?,
                    longitude: r.get(10)?,
                    precision: r.get(11)?,
                    family: Vec::new(),
                    refs: Vec::new(),
                    events: Vec::new(),
                })
            },
        )
        .optional()?
        .ok_or(Error::NotFound)?;
    d.family = c
        .prepare("SELECT f.relation, t.slug, t.name FROM family f JOIN thing t ON t.slug = f.other WHERE f.person = ? ORDER BY f.rowid")?
        .query_map([id], |r| {
            Ok(Relative {
                relation: r.get(0)?,
                id: r.get(1)?,
                name: r.get(2)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let verses: Vec<i64> = c
        .prepare("SELECT verse FROM verse WHERE kind = ? AND ref = ? ORDER BY verse")?
        .query_map([d.thing.kind.as_str(), id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    d.refs = verses
        .into_iter()
        .filter_map(|v| book_of(v).map(|b| format!("{}.{}.{}", b.osis, v / 1000 % 1000, v % 1000)))
        .collect();
    d.events = events(
        c,
        &EventsQuery {
            of: id.into(),
            limit: 600,
            ..Default::default()
        },
    )?
    .events;
    Ok(d)
}

/// Downloads one file of the data to path, and keeps it only when its size and SHA-256 are the ones
/// expected (internal/atlas knows them).
pub(crate) async fn download(
    host: Host,
    url: String,
    path: PathBuf,
    size: i64,
    sha: String,
) -> Result<Vec<u8>, Fault> {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let agent = ("User-Agent".to_string(), "Glossa".to_string());
    let most = usize::try_from(size).unwrap_or_default();
    let got = host.fetch_at_most(url, vec![agent], most).await?;
    if got.status != 200 {
        return Err(Fault::new(
            "net",
            format!("download {name}: the server answered {}", got.status),
        ));
    }
    let sum: String = Sha256::digest(&got.body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if i64::try_from(got.body.len()) != Ok(size) || sum != sha {
        return Err(Fault::new(
            "net",
            format!("download {name}: not the expected file; nothing was kept"),
        ));
    }
    std::fs::write(path, got.body).map_err(Fault::io)?;
    Ok(Vec::new())
}
