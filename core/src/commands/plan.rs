//! Reading plans: ready-made ones built from simple rules, plans of the user's own, and the
//! day-by-day record of what has been read (the plan.* commands, docs/plans.md).

use super::reference::{self, book, display, parts};
use super::tx::{Tx, by_id, int, nullable, row, string, text};
use super::{Res, bad_params, not_found, params};
use crate::store::Val;
use crate::verse::{self, END_OF_CHAPTER, Range};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// A mistyped end date must not make a plan of thousands of days.
const MAX_DAYS: i64 = 3660;
/// How many verses one section of a library book counts for when a plan is balanced: about the
/// length of an average Bible chapter.
const SECTION_WEIGHT: i64 = 30;
/// Marks a plan whose days are fixed to dates, so it is never rescheduled.
const DATED: &str = "dated";

const WEEKDAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

// Dates ---------------------------------------------------------------------------------------

/// A calendar day as days since 1970-01-01.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Date(i64);

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

impl Date {
    fn parse(s: &str) -> Res<Date> {
        let bad = || bad_params(format!("{s:?} is not a date; use YYYY-MM-DD"));
        let b = s.as_bytes();
        let shaped = b.len() == 10
            && b.iter().enumerate().all(|(i, c)| {
                if i == 4 || i == 7 {
                    *c == b'-'
                } else {
                    c.is_ascii_digit()
                }
            });
        if !shaped {
            return Err(bad());
        }
        let n = |r: std::ops::Range<usize>| s[r].parse::<i64>().unwrap_or(0);
        let (y, m, d) = (n(0..4), n(5..7), n(8..10));
        let date = Date(days_from_civil(y, m, d));
        if !(1..=12).contains(&m) || d < 1 || date.civil() != (y, m, d) {
            return Err(bad());
        }
        Ok(date)
    }

    fn civil(self) -> (i64, i64, i64) {
        let z = self.0 + 719468;
        let era = z.div_euclid(146097);
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        (yoe + era * 400 + i64::from(m <= 2), m, d)
    }

    fn format(self) -> String {
        let (y, m, d) = self.civil();
        format!("{y:04}-{m:02}-{d:02}")
    }

    /// Whether the mask (bit 0 for Monday) includes this day's weekday.
    fn read_on(self, mask: i64) -> bool {
        // 1970-01-01 was a Thursday.
        mask & (1 << (self.0 + 3).rem_euclid(7)) != 0
    }
}

/// A mask from names such as "mon" or "Monday". No names means every day.
fn weekday_mask(names: &[String]) -> Res<i64> {
    if names.is_empty() {
        return Ok(127);
    }
    let mut mask = 0;
    for name in names {
        let name = name.trim().to_lowercase();
        let found = WEEKDAYS
            .iter()
            .position(|w| name.len() >= 3 && name.starts_with(w));
        match found {
            Some(i) => mask |= 1 << i,
            None => {
                return Err(bad_params(format!(
                    "{name:?} is not a day of the week; use mon, tue, wed, thu, fri, sat or sun"
                )));
            }
        }
    }
    Ok(mask)
}

fn mask_names(mask: i64) -> Vec<&'static str> {
    (0..7)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| WEEKDAYS[i])
        .collect()
}

/// The first n reading days on or after from.
fn next_dates(from: Date, mask: i64, n: usize) -> Vec<String> {
    if mask & 127 == 0 {
        return Vec::new();
    }
    (from.0..)
        .map(Date)
        .filter(|d| d.read_on(mask))
        .take(n)
        .map(Date::format)
        .collect()
}

/// The reading days from from to end, both included.
fn count_dates(from: Date, end: Date, mask: i64) -> Res<i64> {
    if end < from {
        return Err(bad_params("the end date is before the start date"));
    }
    if end.0 - from.0 > MAX_DAYS {
        return Err(bad_params(format!(
            "a plan can run for at most {MAX_DAYS} days"
        )));
    }
    let n = (from.0..=end.0).filter(|&d| Date(d).read_on(mask)).count() as i64;
    if n == 0 {
        return Err(bad_params(
            "none of the chosen weekdays falls between the start and end dates",
        ));
    }
    Ok(n)
}

// Units of reading ----------------------------------------------------------------------------

/// The verse count of every chapter, from the KJV numbering that references use.
static CHAPTERS: LazyLock<HashMap<i64, Vec<i64>>> = LazyLock::new(|| {
    include_str!("../../../internal/bible/sword/kjv.txt")
        .lines()
        .filter(|l| !l.starts_with('#') && !l.starts_with('['))
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let book = verse::lookup(fields.next()?)?;
            Some((book.number, fields.filter_map(|n| n.parse().ok()).collect()))
        })
        .collect()
});

#[derive(Clone)]
struct BookSection {
    item: String,
    title: String,
    section: i64,
}

/// The smallest piece a plan is cut into: some verses of one chapter, or one book section.
#[derive(Clone)]
enum Unit {
    Bible {
        book: i64,
        chapter: i64,
        from: i64,
        to: i64,
    },
    Book(BookSection),
}

impl Unit {
    fn weight(&self) -> i64 {
        match self {
            Unit::Bible { from, to, .. } => to - from + 1,
            Unit::Book(_) => SECTION_WEIGHT,
        }
    }
}

fn verse_id(book: i64, chapter: i64, v: i64) -> i64 {
    book * 1_000_000 + chapter * 1000 + v
}

fn book_name(n: i64) -> &'static str {
    book(n).map_or("", |b| b.name)
}

fn counts(b: i64) -> Res<&'static [i64]> {
    CHAPTERS
        .get(&b)
        .map(Vec::as_slice)
        .ok_or_else(|| bad_params(format!("plans cannot include book {b}")))
}

/// The verses from start to end as one unit per chapter.
fn range_units(start: i64, end: i64) -> Res<Vec<Unit>> {
    let ((sb, sc, sv), (eb, ec, ev)) = (parts(start), parts(end));
    let mut out = Vec::new();
    for b in sb..=eb {
        let counts = counts(b)?;
        let chapters = counts.len() as i64;
        let (mut first, mut verse_from) = (1, 1);
        let (mut last, mut verse_to) = (chapters, counts[counts.len() - 1]);
        if b == sb {
            (first, verse_from) = (sc, sv.max(1));
        }
        if b == eb {
            (last, verse_to) = (ec, ev);
        }
        if first > chapters || last > chapters {
            return Err(bad_params(format!(
                "{} has only {chapters} chapters",
                book_name(b)
            )));
        }
        for c in first..=last {
            let most = counts[(c - 1) as usize];
            let from = if c == first { verse_from } else { 1 };
            let to = if c == last { verse_to.min(most) } else { most };
            if from > to {
                return Err(bad_params(format!(
                    "{} {c} has only {most} verses",
                    book_name(b)
                )));
            }
            out.push(Unit::Bible {
                book: b,
                chapter: c,
                from,
                to,
            });
        }
    }
    Ok(out)
}

fn last_verse(b: i64) -> Res<i64> {
    let counts = counts(b)?;
    Ok(verse_id(b, counts.len() as i64, counts[counts.len() - 1]))
}

/// "Genesis", "Gen-Deut" or a reference such as "Rom 1-8" or "John 3:16-21".
fn parse_range(s: &str) -> Res<(i64, i64)> {
    let s = s.trim().replace('–', "-");
    if let Some(b) = verse::lookup(&s) {
        return Ok((verse_id(b.number, 1, 1), last_verse(b.number)?));
    }
    if let Some((a, z)) = s.split_once('-')
        && let (Some(a), Some(z)) = (verse::lookup(a.trim()), verse::lookup(z.trim()))
        && a.number <= z.number
    {
        return Ok((verse_id(a.number, 1, 1), last_verse(z.number)?));
    }
    let r = reference::parse(&s).map_err(bad_params)?;
    Ok((r.start, r.end))
}

/// Cuts units into n runs of consecutive units, each with about the same weight and at least one
/// unit.
fn split(units: &[Unit], n: i64) -> Res<Vec<&[Unit]>> {
    if n < 1 {
        return Err(bad_params("a plan needs at least one day"));
    }
    let n = n as usize;
    if n > units.len() {
        return Err(bad_params(format!(
            "there are only {} chapters or sections to read; use at most that many days",
            units.len()
        )));
    }
    let total: i64 = units.iter().map(Unit::weight).sum();
    let mut out = Vec::with_capacity(n);
    let (mut index, mut sum) = (0, 0);
    for i in 0..n {
        let start = index;
        if i == n - 1 {
            index = units.len();
        } else {
            let target = total * (i as i64 + 1) / n as i64;
            index += 1;
            sum += units[start].weight();
            while index < units.len() - (n - 1 - i)
                && (sum + units[index].weight() - target).abs() < (sum - target).abs()
            {
                sum += units[index].weight();
                index += 1;
            }
        }
        out.push(&units[start..index]);
    }
    Ok(out)
}

// Readings ------------------------------------------------------------------------------------

/// One thing to read on one day: a passage of the Bible or a section of a library book.
#[derive(Serialize, Clone, Default)]
struct Reading {
    #[serde(rename = "ref")]
    reference: String,
    osis: String,
    start: i64,
    end: i64,
    item_id: String,
    section: i64,
    title: String,
    verses: i64,
}

fn bible_reading(start: i64, end: i64) -> Reading {
    let (b, c, v) = parts(end);
    let mut shown = end;
    // Whole chapters read as "Genesis 1-3".
    if CHAPTERS
        .get(&b)
        .and_then(|n| n.get((c - 1).max(0) as usize))
        == Some(&v)
    {
        shown = verse_id(b, c, END_OF_CHAPTER);
    }
    let units = range_units(start, end).unwrap_or_default();
    Reading {
        reference: display(Range { start, end: shown }),
        osis: format!("{}-{}", reference::osis(start), reference::osis(end)),
        start,
        end,
        verses: units.iter().map(Unit::weight).sum(),
        ..Reading::default()
    }
}

fn book_reading(s: BookSection, title: &str) -> Reading {
    Reading {
        reference: format!("{title}, section {}", s.section),
        item_id: s.item,
        section: s.section,
        title: s.title,
        ..Reading::default()
    }
}

/// A day's units as readings, joining neighbouring chapters of one book.
fn readings(units: &[Unit]) -> Vec<Reading> {
    let mut out = Vec::new();
    // book, first chapter, first verse, last chapter, last verse
    let mut current: Option<(i64, i64, i64, i64, i64)> = None;
    let close = |span: &mut Option<(i64, i64, i64, i64, i64)>, out: &mut Vec<Reading>| {
        if let Some((b, c1, v1, c2, v2)) = span.take() {
            out.push(bible_reading(verse_id(b, c1, v1), verse_id(b, c2, v2)));
        }
    };
    for unit in units {
        match unit {
            Unit::Book(s) => {
                close(&mut current, &mut out);
                out.push(book_reading(s.clone(), &s.title));
            }
            &Unit::Bible {
                book,
                chapter,
                from,
                to,
            } => {
                if let Some(span) = &mut current
                    && span.0 == book
                    && span.4 == CHAPTERS[&book][(span.3 - 1) as usize]
                    && chapter == span.3 + 1
                    && from == 1
                {
                    (span.3, span.4) = (chapter, to);
                    continue;
                }
                close(&mut current, &mut out);
                current = Some((book, chapter, from, chapter, to));
            }
        }
    }
    close(&mut current, &mut out);
    out
}

// Templates -----------------------------------------------------------------------------------

/// A ready-made plan. Each is built from a simple rule over the books of the Bible, not copied
/// from any published plan.
#[derive(Serialize)]
struct Template {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    days: i64,
    rule: &'static str,
    #[serde(skip)]
    books: &'static [(i64, i64)],
}

const TEMPLATES: &[Template] = &[
    Template {
        id: "bible-year",
        name: "Whole Bible in a year",
        days: 365,
        description: "Every chapter of the Bible, in the order of the books, one portion a day for a year.",
        rule: "Genesis to Revelation, chapters in order, cut into 365 days of about the same number of verses.",
        books: &[(1, 66)],
    },
    Template {
        id: "nt-90",
        name: "New Testament in 90 days",
        days: 90,
        description: "Matthew to Revelation in three months.",
        rule: "The 27 New Testament books, chapters in order, cut into 90 days of about the same number of verses.",
        books: &[(40, 66)],
    },
    Template {
        id: "psalms-proverbs-30",
        name: "Psalms and Proverbs in a month",
        days: 30,
        description: "All of Psalms, then all of Proverbs, in thirty days.",
        rule: "Psalms 1-150 then Proverbs 1-31, cut into 30 days of about the same number of verses.",
        books: &[(19, 20)],
    },
    Template {
        id: "gospels-30",
        name: "Gospels in 30 days",
        days: 30,
        description: "Matthew, Mark, Luke and John in a month.",
        rule: "The four Gospels, chapters in order, cut into 30 days of about the same number of verses.",
        books: &[(40, 43)],
    },
];

// Building a new plan -------------------------------------------------------------------------

/// Some sections of a library book. The app fills in the last section when it is left out.
#[derive(Deserialize, Default)]
#[serde(default)]
struct BookPart {
    item_id: String,
    from: i64,
    to: i64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ManualDay {
    date: String,
    refs: Option<Vec<String>>,
    books: Option<Vec<BookPart>>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Create {
    template: String,
    name: String,
    start: String,
    ranges: Option<Vec<String>>,
    books: Option<Vec<BookPart>>,
    manual: Option<Vec<ManualDay>>,
    days: i64,
    end: String,
    weekdays: Option<Vec<String>>,
    /// Today, from the app.
    today: String,
}

fn ranges_units(ranges: &[String]) -> Res<Vec<Unit>> {
    let mut out = Vec::new();
    for r in ranges {
        let (a, z) = parse_range(r)?;
        out.extend(range_units(a, z)?);
    }
    Ok(out)
}

/// One unit per section of the given library books.
fn book_units(tx: &Tx, books: &[BookPart]) -> Res<Vec<Unit>> {
    let mut out = Vec::new();
    for part in books {
        let title = tx
            .first(
                "SELECT title FROM items WHERE id = ? AND deleted_at IS NULL",
                &[text(&part.item_id)],
            )?
            .map(|r| string(&r, "title"))
            .ok_or_else(|| not_found(format!("no library book {}", part.item_id)))?;
        let (from, to) = (part.from.max(1), part.to);
        if to < from {
            return Err(bad_params(format!(
                "{title:?} has no sections {from} to {to}"
            )));
        }
        if to - from >= 100_000 {
            return Err(bad_params(format!(
                "a plan can run for at most {MAX_DAYS} days"
            )));
        }
        out.extend((from..=to).map(|section| {
            Unit::Book(BookSection {
                item: part.item_id.clone(),
                title: title.clone(),
                section,
            })
        }));
    }
    Ok(out)
}

/// Cuts units over the number of days that days or end ask for, or def.
fn spread(units: &[Unit], def: i64, p: &Create, from: Date, mask: i64) -> Res<Vec<Vec<Reading>>> {
    let mut n = def;
    match (p.days > 0, !p.end.is_empty()) {
        (true, true) => {
            return Err(bad_params("give a number of days or an end date, not both"));
        }
        (true, false) => n = p.days,
        (false, true) => n = count_dates(from, Date::parse(&p.end)?, mask)?,
        _ => {}
    }
    if n > MAX_DAYS {
        return Err(bad_params(format!(
            "a plan can run for at most {MAX_DAYS} days"
        )));
    }
    Ok(split(units, n)?.into_iter().map(readings).collect())
}

fn manual_days(tx: &Tx, list: &[ManualDay]) -> Res<Vec<Vec<Reading>>> {
    if list.len() as i64 > MAX_DAYS {
        return Err(bad_params(format!(
            "a plan can run for at most {MAX_DAYS} days"
        )));
    }
    let mut days = Vec::with_capacity(list.len());
    for (i, day) in list.iter().enumerate() {
        let mut units = ranges_units(day.refs.as_deref().unwrap_or_default())?;
        units.extend(book_units(tx, day.books.as_deref().unwrap_or_default())?);
        if units.is_empty() {
            return Err(bad_params(format!("day {} has nothing to read", i + 1)));
        }
        // A passage listed twice in one day would collide in storage.
        let mut seen = HashSet::new();
        let mut day = readings(&units);
        day.retain(|r| seen.insert((r.start, r.item_id.clone(), r.section)));
        days.push(day);
    }
    Ok(days)
}

/// The readings of every day, and a name for the plan.
fn build(tx: &Tx, p: &Create, from: Date, mask: i64) -> Res<(Vec<Vec<Reading>>, String)> {
    let ranges = p.ranges.as_deref().unwrap_or_default();
    let books = p.books.as_deref().unwrap_or_default();
    let manual = p.manual.as_deref().unwrap_or_default();
    let own = !ranges.is_empty() || !books.is_empty();
    if !p.template.is_empty() {
        if own || !manual.is_empty() {
            return Err(bad_params(
                "a ready-made plan cannot be mixed with readings of your own",
            ));
        }
        let t = TEMPLATES
            .iter()
            .find(|t| t.id == p.template)
            .ok_or_else(|| {
                bad_params(format!(
                    "no ready-made plan {:?}; plan.templates lists them",
                    p.template
                ))
            })?;
        let mut units = Vec::new();
        for &(a, z) in t.books {
            units.extend(range_units(verse_id(a, 1, 1), last_verse(z)?)?);
        }
        return Ok((spread(&units, t.days, p, from, mask)?, t.name.into()));
    }
    if !manual.is_empty() {
        if own || p.days > 0 || !p.end.is_empty() {
            return Err(bad_params(
                "a plan listed by hand has the days you list; leave out ranges, books, days and end",
            ));
        }
        return Ok((manual_days(tx, manual)?, "My reading plan".into()));
    }
    if own {
        let mut units = ranges_units(ranges)?;
        units.extend(book_units(tx, books)?);
        let days = spread(&units, units.len() as i64, p, from, mask)?;
        let name = match (ranges, books.is_empty()) {
            ([only], true) => only.clone(),
            _ => "My reading plan".into(),
        };
        return Ok((days, name));
    }
    Err(bad_params(
        "choose a ready-made plan, give ranges or books to read, or list the days by hand",
    ))
}

/// The dates given with the days of a plan, or None when there are none.
fn set_dates(list: &[ManualDay]) -> Res<Option<Vec<String>>> {
    let mut out: Vec<String> = Vec::new();
    for (i, day) in list.iter().enumerate() {
        if day.date.is_empty() && out.is_empty() {
            continue;
        }
        if Date::parse(&day.date).is_err()
            || out.len() != i
            || out.last().is_some_and(|last| day.date < *last)
        {
            return Err(bad_params(
                "give every day a date, in order, or none of them",
            ));
        }
        out.push(day.date.clone());
    }
    Ok((!out.is_empty()).then_some(out))
}

fn create(tx: &mut Tx, p: Create) -> Res {
    let mut start = if p.start.is_empty() {
        p.today.clone()
    } else {
        p.start.clone()
    };
    let from = Date::parse(&start)?;
    let mask = weekday_mask(p.weekdays.as_deref().unwrap_or_default())?;
    let (days, mut name) = build(tx, &p, from, mask)?;
    if !p.name.is_empty() {
        name = p.name.clone();
    }
    let mut dates = next_dates(from, mask, days.len());
    let mut template = p.template.clone();
    let manual = p.manual.as_deref().unwrap_or_default();
    if !manual.is_empty()
        && days.len() == manual.len()
        && let Some(set) = set_dates(manual)?
    {
        start = set[0].clone();
        dates = set;
        template = DATED.into();
    }
    let id = tx.new_id()?;
    let new = row([
        ("id", text(&id)),
        ("name", text(name)),
        ("start_date", text(start)),
        ("weekdays", Val::Int(mask)),
        ("template", nullable(&template)),
        ("created_at", Val::Int(tx.ctx.now)),
    ]);
    tx.create("reading_plans", &new)?;
    for (i, (day, date)) in days.iter().zip(dates).enumerate() {
        let no = Val::Int(i as i64 + 1);
        let scheduled = row([
            ("plan_id", text(&id)),
            ("day_no", no.clone()),
            ("day_date", text(date)),
        ]);
        tx.create("plan_schedule", &scheduled)?;
        for (j, r) in day.iter().enumerate() {
            let mut reading = row([("plan_id", text(&id)), ("day_no", no.clone())]);
            if r.item_id.is_empty() {
                reading.set("verse_start", Val::Int(r.start));
                reading.set("verse_end", Val::Int(r.end));
            } else {
                // A book reading has no verses; its position in the day keeps the key unique.
                reading.set("verse_start", Val::Int(j as i64 + 1));
                reading.set("item_id", text(&r.item_id));
                reading.set(
                    "locator_json",
                    text(format!("{{\"section\":{}}}", r.section)),
                );
            }
            tx.create("plan_days", &reading)?;
        }
    }
    load_plan(tx, &id, &p.today)?.json()
}

// Following a plan ----------------------------------------------------------------------------

#[derive(Serialize)]
struct Plan {
    id: String,
    name: String,
    template: String,
    start_date: String,
    weekdays: Vec<&'static str>,
    days: i64,
    days_done: i64,
    days_left: i64,
    behind: i64,
    finish: String,
    finished: bool,
}

impl Plan {
    fn json(&self) -> Res {
        Ok(serde_json::to_value(self)?)
    }
}

#[derive(Serialize, Clone)]
struct Day {
    day: i64,
    date: String,
    readings: Vec<Reading>,
    done: bool,
    completed_at: i64,
}

/// The scheduled date of the last unread day or, for a plan that has fallen behind, the date
/// reading would end if the days left were read on the plan's weekdays starting today.
fn finish(last: String, behind: i64, left: i64, mask: i64, today: &str) -> String {
    if left == 0 {
        return String::new();
    }
    if behind == 0 {
        return last;
    }
    let Ok(today) = Date::parse(today) else {
        return last;
    };
    next_dates(today, mask, left.max(0) as usize)
        .pop()
        .unwrap_or(last)
}

/// One plan (id given) or all of them, newest first.
fn plans(tx: &Tx, id: &str, today: &str) -> Res<Vec<Plan>> {
    let mut sql = "SELECT p.id, p.name, COALESCE(p.template, '') AS template, COALESCE(p.start_date, '') AS start_date, p.weekdays,
		(SELECT COUNT(*) FROM plan_schedule WHERE plan_id = p.id) AS days,
		(SELECT COUNT(*) FROM plan_progress WHERE plan_id = p.id) AS done,
		(SELECT COUNT(*) FROM plan_schedule s WHERE s.plan_id = p.id AND s.day_date < ?
			AND NOT EXISTS (SELECT 1 FROM plan_progress g WHERE g.plan_id = s.plan_id AND g.day_no = s.day_no)) AS behind,
		COALESCE((SELECT MAX(s.day_date) FROM plan_schedule s WHERE s.plan_id = p.id
			AND NOT EXISTS (SELECT 1 FROM plan_progress g WHERE g.plan_id = s.plan_id AND g.day_no = s.day_no)), '') AS last
		FROM reading_plans p WHERE p.deleted_at IS NULL"
        .to_string();
    let mut args = vec![text(today)];
    if !id.is_empty() {
        sql.push_str(" AND p.id = ?");
        args.push(text(id));
    }
    sql.push_str(" ORDER BY p.created_at DESC, p.id DESC");
    let mut out = Vec::new();
    for r in tx.query(&sql, &args)? {
        let mask = int(&r, "weekdays");
        let (days, done, behind) = (int(&r, "days"), int(&r, "done"), int(&r, "behind"));
        out.push(Plan {
            id: string(&r, "id"),
            name: string(&r, "name"),
            template: string(&r, "template"),
            start_date: string(&r, "start_date"),
            weekdays: mask_names(mask),
            days,
            days_done: done,
            days_left: days - done,
            behind,
            finish: finish(string(&r, "last"), behind, days - done, mask, today),
            finished: days == done,
        });
    }
    Ok(out)
}

fn load_plan(tx: &Tx, id: &str, today: &str) -> Res<Plan> {
    plans(tx, id, today)?
        .into_iter()
        .next()
        .ok_or_else(|| not_found(format!("no reading plan {id}")))
}

fn load_days(tx: &Tx, plan: &str) -> Res<Vec<Day>> {
    let rows = tx.query(
        "SELECT s.day_no, s.day_date, g.completed_at, d.verse_start, d.verse_end,
		d.item_id, i.title, d.locator_json
		FROM plan_schedule s
		LEFT JOIN plan_progress g ON g.plan_id = s.plan_id AND g.day_no = s.day_no
		LEFT JOIN plan_days d ON d.plan_id = s.plan_id AND d.day_no = s.day_no
		LEFT JOIN items i ON i.id = d.item_id
		WHERE s.plan_id = ? ORDER BY s.day_no, (d.item_id IS NOT NULL), d.verse_start",
        &[text(plan)],
    )?;
    let mut days: Vec<Day> = Vec::new();
    for r in rows {
        let no = int(&r, "day_no");
        if days.last().is_none_or(|d| d.day != no) {
            days.push(Day {
                day: no,
                date: string(&r, "day_date"),
                readings: Vec::new(),
                done: r.value("completed_at") != Val::Null,
                completed_at: int(&r, "completed_at"),
            });
        }
        let Some(day) = days.last_mut() else { continue };
        if r.value("item_id") != Val::Null {
            let section = serde_json::from_str::<Json>(&string(&r, "locator_json"))
                .ok()
                .and_then(|l| l["section"].as_i64())
                .filter(|&s| s >= 1)
                .unwrap_or(1);
            let title = string(&r, "title");
            let shown = if title.is_empty() { "a book" } else { &title };
            let part = BookSection {
                item: string(&r, "item_id"),
                title: title.clone(),
                section,
            };
            day.readings.push(book_reading(part, shown));
        } else if r.value("verse_start") != Val::Null && r.value("verse_end") != Val::Null {
            day.readings
                .push(bible_reading(int(&r, "verse_start"), int(&r, "verse_end")));
        }
    }
    Ok(days)
}

/// Where one plan stands on a day.
fn where_it_stands(plan: Plan, days: &[Day], date: &str) -> Res {
    let today = days.iter().rfind(|d| d.date == date);
    let missed: Vec<&Day> = days
        .iter()
        .filter(|d| !d.done && d.date.as_str() < date)
        .collect();
    let next = days.iter().find(|d| !d.done && d.date.as_str() > date);
    let status = if plan.finished {
        "finished"
    } else if !missed.is_empty() {
        "behind"
    } else if today.is_some_and(|d| !d.done) {
        "today"
    } else if today.is_some() {
        "done_for_today"
    } else if plan.start_date.as_str() > date {
        "upcoming"
    } else {
        "rest"
    };
    let next = next.filter(|_| today.is_none_or(|d| d.done));
    Ok(
        json!({"plan": plan.json()?, "date": date, "status": status, "today": today,
        "next": next, "missed": missed}),
    )
}

/// Refuses a plan that does not exist or is in the bin, before anything is written.
fn live_plan(tx: &Tx, id: &str) -> Res<()> {
    let found = tx
        .first(
            "SELECT deleted_at FROM reading_plans WHERE id = ?",
            &[text(id)],
        )?
        .ok_or_else(|| not_found(format!("no reading plan {id}")))?;
    if found.value("deleted_at") != Val::Null {
        return Err(not_found(
            "that reading plan is in the bin; restore it first",
        ));
    }
    Ok(())
}

/// The date a command counts from: the one asked for, or today.
fn as_of<'a>(date: &'a str, today: &'a str) -> Res<&'a str> {
    if date.is_empty() {
        return Ok(today);
    }
    Date::parse(date)?;
    Ok(date)
}

/// The parameters of the commands that follow a plan, with today from the app.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Follow {
    plan_id: String,
    id: String,
    date: String,
    from: String,
    days: Option<Vec<i64>>,
    day: i64,
    today: String,
}

fn progress(plan: &str, day: i64) -> crate::store::Row {
    row([("plan_id", text(plan)), ("day_no", Val::Int(day))])
}

fn mark(tx: &mut Tx, p: Follow) -> Res {
    let date = as_of(&p.date, &p.today)?;
    live_plan(tx, &p.plan_id)?;
    let days = load_days(tx, &p.plan_id)?;
    if days.is_empty() {
        return Err(not_found(format!("no reading plan {}", p.plan_id)));
    }
    let mut numbers = p.days.clone().unwrap_or_default();
    if numbers.is_empty() {
        // Today's day if it is unread, otherwise the first unread day.
        let unread = || days.iter().filter(|d| !d.done);
        let day = unread()
            .find(|d| d.date == date)
            .or_else(|| unread().next())
            .ok_or_else(|| bad_params("every day of this plan is already read"))?;
        numbers.push(day.day);
    }
    for &n in &numbers {
        if n < 1 || n > days.len() as i64 {
            return Err(bad_params(format!(
                "this plan has days 1 to {}, not {n}",
                days.len()
            )));
        }
    }
    for n in numbers {
        let mut done = progress(&p.plan_id, n);
        if tx.get("plan_progress", &done)?.is_some() {
            continue;
        }
        done.set("completed_at", Val::Int(tx.ctx.now));
        tx.create("plan_progress", &done)?;
    }
    load_plan(tx, &p.plan_id, date)?.json()
}

fn reschedule(tx: &mut Tx, p: Follow) -> Res {
    let from = as_of(&p.from, &p.today)?;
    let start = Date::parse(from)?;
    let found = tx
        .first(
            "SELECT weekdays, COALESCE(template, '') AS template FROM reading_plans WHERE id = ? AND deleted_at IS NULL",
            &[text(&p.plan_id)],
        )?
        .ok_or_else(|| not_found(format!("no reading plan {}", p.plan_id)))?;
    if string(&found, "template") == DATED {
        return Err(bad_params(
            "this plan's readings belong to their dates, so it can't be rescheduled",
        ));
    }
    let mut left: Vec<i64> = load_days(tx, &p.plan_id)?
        .iter()
        .filter(|d| !d.done)
        .map(|d| d.day)
        .collect();
    left.sort_unstable();
    let dates = next_dates(start, int(&found, "weekdays"), left.len());
    for (n, date) in left.into_iter().zip(dates) {
        tx.update(
            "plan_schedule",
            &progress(&p.plan_id, n),
            &row([("day_date", text(date))]),
        )?;
    }
    load_plan(tx, &p.plan_id, from)?.json()
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "plan.templates" => Ok(serde_json::to_value(TEMPLATES)?),
        "plan.create" => create(tx, params(p)?),
        _ => follow(tx, name, params(p)?),
    }
}

fn follow(tx: &mut Tx, name: &str, p: Follow) -> Res {
    match name {
        "plan.list" => {
            let date = as_of(&p.date, &p.today)?;
            Ok(serde_json::to_value(plans(tx, "", date)?)?)
        }
        "plan.days" => {
            load_plan(tx, &p.plan_id, &p.today)?;
            Ok(serde_json::to_value(load_days(tx, &p.plan_id)?)?)
        }
        "plan.today" => {
            let date = as_of(&p.date, &p.today)?;
            let found = plans(tx, &p.plan_id, date)?;
            if !p.plan_id.is_empty() && found.is_empty() {
                return Err(not_found(format!("no reading plan {}", p.plan_id)));
            }
            let mut out = Vec::new();
            for plan in found {
                if p.plan_id.is_empty() && plan.finished {
                    continue;
                }
                let days = load_days(tx, &plan.id)?;
                out.push(where_it_stands(plan, &days, date)?);
            }
            Ok(out.into())
        }
        "plan.mark" => mark(tx, p),
        "plan.unmark" => {
            live_plan(tx, &p.plan_id)?;
            let done = progress(&p.plan_id, p.day);
            if tx.get("plan_progress", &done)?.is_some() {
                tx.delete("plan_progress", &done)?;
            }
            load_plan(tx, &p.plan_id, &p.today)?.json()
        }
        "plan.reschedule" => reschedule(tx, p),
        "plan.delete" => {
            live_plan(tx, &p.id)?;
            tx.delete("reading_plans", &by_id(&p.id))?;
            Ok(json!({}))
        }
        _ => Err(format!("core: no command {name}").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_is_balanced_and_complete() {
        let units = range_units(verse_id(19, 1, 1), last_verse(19).unwrap()).unwrap();
        for n in [1, 7, 30, 150] {
            let runs = split(&units, n).unwrap();
            assert_eq!(runs.len() as i64, n);
            assert!(runs.iter().all(|r| !r.is_empty()));
            assert_eq!(runs.iter().map(|r| r.len()).sum::<usize>(), 150);
        }
        assert!(split(&units, 151).is_err());
    }

    #[test]
    fn dates() {
        for bad in ["2027-02-29", "2027-13-01", "2027-1-01", "x"] {
            assert!(Date::parse(bad).is_err(), "{bad}");
        }
        let day = Date::parse("2028-02-28").unwrap();
        // A Monday, through a leap day.
        assert!(day.read_on(1));
        assert_eq!(
            next_dates(day, 127, 3),
            ["2028-02-28", "2028-02-29", "2028-03-01"]
        );
    }
}
