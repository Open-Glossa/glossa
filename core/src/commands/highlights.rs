//! Highlights and PDF ink (the highlight.* and ink.page.* commands).
//!
//! A Bible highlight may cover exact words: a range from a character in one verse to a character in
//! the same or a later verse. Offsets count characters (code points) of the verse's plain text as the
//! app draws it, so they depend on the Bible the range was made in; it is kept with the range. A book
//! highlight is exact words too, from an offset in one paragraph of a section to an offset in the
//! same or a later one. A new highlight takes its part out of older ones, so two colours never
//! cover the same words. PDF highlights are boxes on a page and are left alone.

use super::reference::{self, book, display, parts};
use super::tx::{Tx, by_id, int, nullable, row, string, text};
use super::{Res, bad_params, not_found, params, stored};
use crate::store::{Row, Val};
use crate::verse::{self, Range};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json, json};
use std::collections::HashMap;

const INK: &str = "ink";
const MAX_QUOTE: usize = 20000;

// Bible ranges --------------------------------------------------------------------------------

/// A place in a verse's text.
#[derive(Serialize, Deserialize, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
#[serde(default)]
pub(super) struct Point {
    pub verse: i64,
    pub offset: i64,
}

/// From start up to, not including, end.
#[derive(Serialize, Deserialize, Clone, Copy, Default)]
#[serde(default)]
pub(super) struct Words {
    pub start: Point,
    pub end: Point,
}

impl Words {
    pub(super) fn is_empty(&self) -> bool {
        self.start >= self.end
    }

    pub(super) fn overlaps(&self, o: &Words) -> bool {
        self.start < o.end && o.start < self.end
    }

    /// What is left after taking away the part cut covers: nothing, one piece or two.
    fn cut(&self, cut: &Words) -> Vec<Words> {
        if !self.overlaps(cut) {
            return vec![*self];
        }
        let left = Words {
            start: self.start,
            end: cut.start,
        };
        let right = Words {
            start: cut.end,
            end: self.end,
        };
        [left, right]
            .into_iter()
            .filter(|w| !w.is_empty())
            .collect()
    }
}

/// The highlighted words of one verse.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub(super) struct Part {
    verse: i64,
    text: String,
}

/// What a ranged Bible highlight keeps in locator_json.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct VerseLocator {
    pub range: Words,
    pub module: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub quote: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
}

/// The verses' words with their spacing tidied.
fn join_parts(parts: &[Part]) -> String {
    parts
        .iter()
        .flat_map(|p| p.text.split_whitespace())
        .collect::<Vec<_>>()
        .join(" ")
}

fn real_verse(id: i64) -> bool {
    let (b, c, v) = parts(id);
    book(b).is_some_and(|b| reference::make(b, c, v).is_ok())
}

/// The parameters that give a Bible highlight exact words.
#[derive(Deserialize, Default)]
#[serde(default)]
struct RangeParams {
    range: Option<Words>,
    module: String,
    parts: Option<Vec<Part>>,
    quote: String,
}

impl RangeParams {
    fn extras(&self) -> bool {
        !self.module.is_empty()
            || self.parts.as_ref().is_some_and(|p| !p.is_empty())
            || !self.quote.is_empty()
    }

    /// Checks the range and gives what is stored for it.
    fn locator(&self, command: &str, r: Words) -> Res<VerseLocator> {
        let problem = if !real_verse(r.start.verse) || !real_verse(r.end.verse) {
            Some("the range needs verse IDs (BBCCCVVV)")
        } else if r.start.offset < 0 || r.end.offset < 0 {
            Some("a range's offsets cannot be negative")
        } else if r.is_empty() {
            Some("the range must end after it starts")
        } else if parts(r.start.verse).0 != parts(r.end.verse).0 {
            Some("a range stays within one book of the Bible")
        } else if self.module.is_empty() {
            Some("give the Bible (module) the range was made in")
        } else if self.quote.len() > MAX_QUOTE {
            Some("the quoted words are too long")
        } else {
            None
        };
        if let Some(p) = problem {
            return Err(bad_params(format!("{command}: {p}")));
        }
        let mut loc = VerseLocator {
            range: r,
            module: self.module.clone(),
            quote: self.quote.clone(),
            parts: Vec::new(),
        };
        let given = self.parts.as_deref().unwrap_or_default();
        for p in given {
            if p.verse < r.start.verse || p.verse > r.end.verse {
                return Err(bad_params(format!(
                    "{command}: the words of verse {} are outside the range",
                    p.verse
                )));
            }
        }
        if !given.is_empty() {
            loc.parts = given.to_vec();
            loc.quote = join_parts(given);
        }
        if loc.quote.len() > MAX_QUOTE {
            return Err(bad_params(format!(
                "{command}: the quoted words are too long"
            )));
        }
        Ok(loc)
    }
}

/// Cuts a piece's words out of the old highlight's words, verse by verse: each part starts at the
/// range's start offset in the first verse and at 0 in the others.
fn cut_parts(old: &VerseLocator, p: Words) -> Vec<Part> {
    let mut out = Vec::new();
    for w in &old.parts {
        if w.verse < p.start.verse || w.verse > p.end.verse {
            continue;
        }
        let from = if w.verse == old.range.start.verse {
            old.range.start.offset
        } else {
            0
        };
        let chars: Vec<char> = w.text.chars().collect();
        let n = chars.len() as i64;
        let mut a = 0;
        let mut b = n;
        if w.verse == p.start.verse {
            a = p.start.offset - from;
        }
        if w.verse == p.end.verse {
            b = p.end.offset - from;
        }
        let (a, b) = (a.clamp(0, n) as usize, b.clamp(0, n) as usize);
        if a < b {
            out.push(Part {
                verse: w.verse,
                text: chars[a..b].iter().collect(),
            });
        }
    }
    out
}

/// A highlight read for splitting.
struct Old<L> {
    id: String,
    anchor: String,
    style: String,
    created: i64,
    locator: L,
}

fn old<L>(r: &Row, locator: L) -> Old<L> {
    Old {
        id: string(r, "id"),
        anchor: string(r, "anchor_id"),
        style: string(r, "style"),
        created: int(r, "created_at"),
        locator,
    }
}

/// Takes the part r covers out of each ranged highlight made in the same Bible that shares words
/// with it; skip is left out.
fn split(tx: &mut Tx, r: Words, module: &str, skip: &str) -> Res<()> {
    let rows = tx.query(
        "SELECT h.id, h.anchor_id, h.style, h.created_at, a.locator_json FROM highlights h JOIN anchors a ON a.id = h.anchor_id
		WHERE h.deleted_at IS NULL AND a.item_id IS NULL AND a.verse_start <= ? AND a.verse_end >= ? AND a.locator_json IS NOT NULL AND h.id <> ?",
        &[Val::Int(r.end.verse), Val::Int(r.start.verse), text(skip)],
    )?;
    for x in rows {
        let Ok(loc) = serde_json::from_str::<VerseLocator>(&string(&x, "locator_json")) else {
            continue;
        };
        if loc.module != module || !loc.range.overlaps(&r) {
            continue;
        }
        let x = old(&x, loc);
        let pieces = x.locator.range.cut(&r);
        if pieces.is_empty() {
            tx.delete("highlights", &by_id(&x.id))?;
            continue;
        }
        for (i, p) in pieces.into_iter().enumerate() {
            let words = cut_parts(&x.locator, p);
            let loc = VerseLocator {
                range: p,
                module: x.locator.module.clone(),
                quote: join_parts(&words),
                parts: words,
            };
            let mut fields = row([
                ("verse_start", Val::Int(p.start.verse)),
                ("verse_end", Val::Int(p.end.verse)),
                ("locator_json", text(stored(&loc)?)),
            ]);
            if i == 0 {
                tx.update("anchors", &by_id(&x.anchor), &fields)?;
                continue;
            }
            let anchor = tx.new_id()?;
            fields.set("id", text(&anchor));
            fields.set("versification", text("english"));
            tx.create("anchors", &fields)?;
            create_highlight(tx, &tx.new_id()?, &anchor, &x.style, x.created)?;
        }
    }
    Ok(())
}

fn create_highlight(tx: &mut Tx, id: &str, anchor: &str, style: &str, created: i64) -> Res<()> {
    let new = row([
        ("id", text(id)),
        ("anchor_id", text(anchor)),
        ("style", text(style)),
        ("created_at", Val::Int(created)),
    ]);
    tx.create("highlights", &new)
}

// Book passages -------------------------------------------------------------------------------

/// A place in a book, stored as an anchor's locator_json. The fields are in the order the app
/// writes them.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct Anchor {
    pub section: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cfi: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub para: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub offset: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub end_para: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub end_offset: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub page: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rects: Vec<[f64; 4]>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing)]
    pub ink: Option<Json>,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

type Place = (i64, i64);
type Span = (Place, Place);

impl Anchor {
    fn valid(&self) -> bool {
        let counts = [self.para, self.offset, self.end_para, self.end_offset];
        if self.section < 1 || counts.iter().any(|&n| n < 0) || self.text.len() > MAX_QUOTE {
            return false;
        }
        let on_page = |v: &f64| (-0.01..=1.01).contains(v);
        self.rects.iter().all(|r| r.iter().all(on_page)) && (self.page > 0 || self.para > 0)
    }

    /// The words it covers; None for PDF boxes and for an anchor without an end.
    fn span(&self) -> Option<Span> {
        if self.page > 0 || self.para < 1 {
            return None;
        }
        let end_para = if self.end_para == 0 {
            self.para
        } else {
            self.end_para
        };
        let s = ((self.para, self.offset), (end_para, self.end_offset));
        (s.0 < s.1).then_some(s)
    }
}

/// Cuts a piece's words out of the old highlight's words and trims the piece to them. That is only
/// exact for words in one paragraph whose text was kept as it is; otherwise the piece keeps its
/// bounds and no text. None when the cut words are blank, so the piece shows nothing.
fn tighten(x: &Anchor, span: Span, p: Span) -> Option<(Span, String)> {
    let chars: Vec<char> = x.text.chars().collect();
    let ((from_para, base), (to_para, end)) = span;
    if from_para != to_para || chars.len() as i64 != end - base {
        return Some((p, String::new()));
    }
    let n = chars.len() as i64;
    let mut a = (p.0.1 - base).clamp(0, n) as usize;
    let mut b = (p.1.1 - base).clamp(0, n) as usize;
    while a < b && chars[a].is_whitespace() {
        a += 1;
    }
    while b > a && chars[b - 1].is_whitespace() {
        b -= 1;
    }
    (a < b).then(|| {
        let piece = ((p.0.0, base + a as i64), (p.1.0, base + b as i64));
        (piece, chars[a..b].iter().collect())
    })
}

/// Takes the words s covers out of each highlight of the same section of a book: one wholly inside
/// s is deleted, one s cuts is shortened, and one s falls inside becomes two.
fn split_book(tx: &mut Tx, item: &str, section: i64, s: Span) -> Res<()> {
    let rows = tx.query(
        "SELECT h.id, h.anchor_id, h.style, h.created_at, a.locator_json FROM highlights h JOIN anchors a ON a.id = h.anchor_id
		WHERE h.deleted_at IS NULL AND a.item_id = ? AND a.locator_json IS NOT NULL",
        &[text(item)],
    )?;
    for r in rows {
        let Ok(loc) = serde_json::from_str::<Anchor>(&string(&r, "locator_json")) else {
            continue;
        };
        let Some(span) = loc
            .span()
            .filter(|sp| loc.section == section && sp.0 < s.1 && s.0 < sp.1)
        else {
            continue;
        };
        let x = old(&r, loc);
        let left = (span.0 < s.0).then_some((span.0, s.0));
        let right = (s.1 < span.1).then_some((s.1, span.1));
        let mut kept = 0;
        for piece in left.into_iter().chain(right) {
            let Some((p, words)) = tighten(&x.locator, span, piece) else {
                continue;
            };
            let mut loc = x.locator.clone();
            (loc.para, loc.offset) = p.0;
            (loc.end_para, loc.end_offset) = p.1;
            loc.text = words;
            let raw = stored(&loc)?;
            if kept == 0 {
                tx.update(
                    "anchors",
                    &by_id(&x.anchor),
                    &row([("locator_json", text(raw))]),
                )?;
            } else {
                let anchor = tx.new_id()?;
                let new = row([
                    ("id", text(&anchor)),
                    ("item_id", text(item)),
                    ("locator_json", text(raw)),
                ]);
                tx.create("anchors", &new)?;
                create_highlight(tx, &tx.new_id()?, &anchor, &x.style, x.created)?;
            }
            kept += 1;
        }
        if kept == 0 {
            tx.delete("highlights", &by_id(&x.id))?;
        }
    }
    Ok(())
}

// Reading -------------------------------------------------------------------------------------

/// Live highlights. condition continues the WHERE clause and may end in an ORDER BY.
fn query(tx: &Tx, condition: &str, args: &[Val]) -> Res<Vec<Map<String, Json>>> {
    let mut sql = format!(
        "SELECT h.id, h.style, h.created_at, a.item_id, a.locator_json, a.verse_start, a.verse_end, COALESCE(i.title, '') AS title, COALESCE(x.note_md, '') AS note, COALESCE(x.tags_json, '[]') AS tags, COALESCE(x.annotation_id, '') AS annotation_id, COALESCE(x.updated_at, 0) AS updated_at
		FROM highlights h JOIN anchors a ON a.id = h.anchor_id LEFT JOIN items i ON i.id = a.item_id LEFT JOIN highlight_extras x ON x.highlight_id = h.id WHERE h.deleted_at IS NULL AND (h.style != 'ink' OR json_array_length(json_extract(a.locator_json, '$.ink.strokes')) > 0){condition}"
    );
    if !condition.contains("ORDER BY") {
        sql.push_str(" ORDER BY h.created_at, h.id");
    }
    let mut out = Vec::new();
    for r in tx.query(&sql, args)? {
        let mut h = Map::new();
        for (from, to) in [
            ("id", "id"),
            ("style", "style"),
            ("title", "item_title"),
            ("note", "note"),
            ("annotation_id", "annotation_id"),
            ("item_id", "item_id"),
        ] {
            h.insert(to.into(), string(&r, from).into());
        }
        h.insert("created_at".into(), int(&r, "created_at").into());
        h.insert("updated_at".into(), int(&r, "updated_at").into());
        if let Ok(tags @ Json::Array(_)) = serde_json::from_str(&string(&r, "tags")) {
            h.insert("tags".into(), tags);
        }
        let in_book = r.value("item_id") != Val::Null;
        if let Val::Text(raw) = r.value("locator_json") {
            if !in_book {
                if let Ok(v) = serde_json::from_str::<VerseLocator>(&raw)
                    && !v.range.is_empty()
                {
                    h.insert("range".into(), serde_json::to_value(v.range)?);
                    h.insert("module".into(), v.module.into());
                    h.insert("parts".into(), serde_json::to_value(v.parts)?);
                    h.insert("text".into(), v.quote.into());
                }
            } else if let Ok(a) = serde_json::from_str::<Anchor>(&raw) {
                let mut locator = serde_json::to_value(&a)?;
                // Listings say how many strokes a page has and leave them out.
                if let Some(ink) = &a.ink {
                    let count = ink["strokes"].as_array().map_or(0, Vec::len);
                    locator["ink"] = json!({"aspect": ink["aspect"], "count": count});
                }
                h.insert("locator".into(), locator);
                h.insert("text".into(), a.text.into());
            }
        }
        if let (Val::Int(start), Val::Int(end)) = (r.value("verse_start"), r.value("verse_end")) {
            h.insert("ref".into(), display(Range { start, end }).into());
            h.insert("verse_start".into(), start.into());
            h.insert("verse_end".into(), end.into());
        }
        out.push(h);
    }
    Ok(out)
}

fn one(tx: &Tx, id: &str) -> Res {
    let found = query(tx, " AND h.id = ?", &[text(id)])?;
    Ok(found.into_iter().next().map_or(Json::Null, Json::Object))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct List {
    item_id: String,
    section: i64,
    #[serde(rename = "ref")]
    reference: String,
    book: String,
    on: String,
    colour: String,
    query: String,
    newest: bool,
    limit: i64,
    /// Words the app read from a Bible, by reference, for highlights that have none of their own.
    texts: Option<HashMap<String, String>>,
}

fn select(tx: &Tx, p: &List) -> Res<Vec<Map<String, Json>>> {
    let mut condition = String::new();
    let mut args = Vec::new();
    if !p.item_id.is_empty() {
        condition.push_str(" AND a.item_id = ?");
        args.push(text(&p.item_id));
        if p.section > 0 {
            condition.push_str(" AND json_extract(a.locator_json, '$.section') = ?");
            args.push(Val::Int(p.section));
        }
    }
    if !p.reference.is_empty() {
        let r = reference::parse(&p.reference).map_err(bad_params)?;
        condition.push_str(" AND a.verse_start <= ? AND a.verse_end >= ?");
        args.extend([Val::Int(r.end), Val::Int(r.start)]);
    }
    if !p.book.is_empty() {
        let b = verse::lookup(&p.book).ok_or_else(|| {
            bad_params(format!(
                "highlight.list: unknown book of the Bible {:?}",
                p.book
            ))
        })?;
        condition.push_str(" AND a.verse_start BETWEEN ? AND ?");
        args.extend([
            Val::Int(b.number * 1_000_000),
            Val::Int((b.number + 1) * 1_000_000 - 1),
        ]);
    }
    match p.on.as_str() {
        "verses" => condition.push_str(" AND a.verse_start IS NOT NULL AND a.item_id IS NULL"),
        "books" => condition.push_str(" AND a.item_id IS NOT NULL"),
        _ => {}
    }
    if !p.colour.is_empty() {
        let c = &p.colour;
        let mut styles = vec![
            c.clone(),
            format!("{c}-underline"),
            format!("{c}-strikethrough"),
            format!("{c}-outline"),
        ];
        if c == "yellow" {
            styles.push("underline".into());
        }
        let marks = vec!["?"; styles.len()].join(", ");
        condition.push_str(&format!(" AND h.style IN ({marks})"));
        args.extend(styles.into_iter().map(Val::Text));
    }
    condition.push_str(if p.newest {
        " ORDER BY h.created_at DESC, h.rowid DESC"
    } else {
        " ORDER BY a.verse_start IS NULL, a.verse_start, json_extract(a.locator_json, '$.range.start.offset'), a.verse_end, i.title, json_extract(a.locator_json, '$.section'),
		json_extract(a.locator_json, '$.para'), json_extract(a.locator_json, '$.offset'), h.created_at, h.rowid"
    });
    query(tx, &condition, &args)
}

fn str_of<'a>(h: &'a Map<String, Json>, key: &str) -> &'a str {
    h.get(key).and_then(Json::as_str).unwrap_or_default()
}

fn list(tx: &Tx, p: List) -> Res {
    let mut found = select(tx, &p)?;
    if let Some(texts) = &p.texts {
        for h in &mut found {
            if str_of(h, "text").is_empty()
                && let Some(t) = texts.get(str_of(h, "ref"))
            {
                h.insert("text".into(), t.clone().into());
            }
        }
    }
    let wanted = p.query.to_lowercase();
    let words: Vec<&str> = wanted.split_whitespace().collect();
    if !words.is_empty() {
        found.retain(|h| {
            let hay = format!(
                "{} {} {}",
                str_of(h, "text"),
                str_of(h, "ref"),
                str_of(h, "item_title")
            )
            .to_lowercase();
            words.iter().all(|w| hay.contains(w))
        });
    }
    found.truncate(if p.limit <= 0 { 500 } else { p.limit as usize });
    Ok(found.into_iter().map(Json::Object).collect())
}

// Writing -------------------------------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(default)]
struct Create {
    item_id: String,
    /// The book passage as it is stored.
    locator_json: String,
    has_verses: bool,
    verse_start: i64,
    verse_end: i64,
    /// The verses a passage of a Bible-type book covers.
    book_start: i64,
    book_end: i64,
    versification: String,
    style: String,
    #[serde(flatten)]
    words: RangeParams,
}

fn item_exists(tx: &Tx, id: &str) -> Res<()> {
    let found = tx.first(
        "SELECT 1 AS x FROM items WHERE id = ? AND deleted_at IS NULL",
        &[text(id)],
    )?;
    found
        .map(drop)
        .ok_or_else(|| not_found(format!("no item {id}")))
}

fn create(tx: &mut Tx, mut p: Create) -> Res {
    let passage: Option<Anchor> = if p.locator_json.is_empty() {
        None
    } else {
        Some(serde_json::from_str(&p.locator_json)?)
    };
    let mut anchor = by_id(&tx.new_id()?);
    let mut bible = None;
    if let Some(r) = p.words.range {
        if !p.item_id.is_empty() || passage.is_some() {
            return Err(bad_params(
                "highlight.create: a range is for Bible verses; a book passage uses locator",
            ));
        }
        if !p.versification.is_empty() && p.versification != "english" {
            return Err(bad_params(
                "highlight.create: a range is given in English numbering",
            ));
        }
        let loc = p.words.locator("highlight.create", r)?;
        if p.has_verses && (p.verse_start != r.start.verse || p.verse_end != r.end.verse) {
            return Err(bad_params(
                "highlight.create: the verses do not match the range",
            ));
        }
        (p.verse_start, p.verse_end, p.has_verses) = (r.start.verse, r.end.verse, true);
        anchor.set("locator_json", text(stored(&loc)?));
        bible = Some(loc);
    } else if p.words.extras() {
        return Err(bad_params(
            "highlight.create: module, parts and quote go with range",
        ));
    }
    let mut in_book = None;
    match passage {
        Some(at) if !p.item_id.is_empty() && !p.has_verses => {
            if !at.valid() {
                return Err(bad_params(
                    "highlight.create: the locator needs a section and a paragraph or page",
                ));
            }
            item_exists(tx, &p.item_id)?;
            anchor.set("item_id", text(&p.item_id));
            anchor.set("locator_json", text(&p.locator_json));
            if p.book_start > 0 {
                anchor.set("verse_start", Val::Int(p.book_start));
                anchor.set("verse_end", Val::Int(p.book_end));
                anchor.set("versification", text("english"));
            }
            in_book = at.span().map(|s| (at.section, s));
        }
        None if p.has_verses && p.item_id.is_empty() => {
            anchor.set("verse_start", Val::Int(p.verse_start));
            anchor.set("verse_end", Val::Int(p.verse_end));
            anchor.set("versification", text("english"));
        }
        _ => {
            return Err(bad_params(
                "highlight.create: give item_id with locator, or ref",
            ));
        }
    }
    if let Some(loc) = bible {
        split(tx, loc.range, &loc.module, "")?;
    }
    if let Some((section, span)) = in_book {
        split_book(tx, &p.item_id, section, span)?;
    }
    tx.create("anchors", &anchor)?;
    let id = tx.new_id()?;
    let style = if p.style.is_empty() {
        "yellow"
    } else {
        &p.style
    };
    let now = tx.ctx.now;
    create_highlight(tx, &id, &string(&anchor, "id"), style, now)?;
    one(tx, &id)
}

/// A highlight that has not been deleted.
fn live(tx: &mut Tx, id: &str) -> Res<Row> {
    let current = tx
        .get("highlights", &by_id(id))?
        .ok_or_else(|| not_found(format!("no highlight {id}")))?;
    if current.value("deleted_at") != Val::Null {
        return Err(not_found(format!("highlight {id} is deleted")));
    }
    Ok(current)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Change {
    id: String,
    style: String,
    note: String,
    #[serde(flatten)]
    words: RangeParams,
}

fn update(tx: &mut Tx, p: Change) -> Res {
    if p.style.is_empty() && p.words.range.is_none() {
        return Err(bad_params("highlight.update: give style, or range"));
    }
    let loc = match p.words.range {
        Some(r) => Some(p.words.locator("highlight.update", r)?),
        None if p.words.extras() => {
            return Err(bad_params(
                "highlight.update: module, parts and quote go with range",
            ));
        }
        None => None,
    };
    let current = live(tx, &p.id)?;
    let style = string(&current, "style");
    if style == INK {
        return Err(bad_params(
            "highlight.update: ink is changed with ink.page.set",
        ));
    }
    if let Some(loc) = loc {
        let anchor = string(&current, "anchor_id");
        let a = tx
            .get("anchors", &by_id(&anchor))?
            .ok_or_else(|| not_found(format!("no anchor {anchor}")))?;
        if a.value("verse_start") == Val::Null {
            return Err(bad_params(
                "highlight.update: a range is for Bible highlights",
            ));
        }
        split(tx, loc.range, &loc.module, &p.id)?;
        let fields = row([
            ("verse_start", Val::Int(loc.range.start.verse)),
            ("verse_end", Val::Int(loc.range.end.verse)),
            ("locator_json", text(stored(&loc)?)),
        ]);
        tx.update("anchors", &by_id(&anchor), &fields)?;
    }
    if !p.style.is_empty() && p.style != style {
        tx.update(
            "highlights",
            &by_id(&p.id),
            &row([("style", text(&p.style))]),
        )?;
    }
    one(tx, &p.id)
}

fn set_note(tx: &mut Tx, p: Change) -> Res {
    if p.note.len() > 1 << 20 {
        return Err(bad_params("highlight.set_note: the note is too long"));
    }
    live(tx, &p.id)?;
    let key = row([("highlight_id", text(&p.id))]);
    let now = Val::Int(tx.ctx.now);
    match tx.get("highlight_extras", &key)? {
        None => {
            let new = row([
                ("highlight_id", text(&p.id)),
                ("annotation_id", text("")),
                ("note_md", text(&p.note)),
                ("tags_json", text("[]")),
                ("extra_json", text("{}")),
                ("updated_at", now),
            ]);
            tx.create("highlight_extras", &new)?;
        }
        Some(x) if string(&x, "note_md") == p.note => {}
        Some(_) => {
            let fields = row([("note_md", text(&p.note)), ("updated_at", now)]);
            tx.update("highlight_extras", &key, &fields)?;
        }
    }
    one(tx, &p.id)
}

// Ink -----------------------------------------------------------------------------------------

// Ink on a PDF page is one annotation per (book, page): a highlights row with the style "ink" whose
// anchor's locator_json holds the page and its strokes, so it is listed, backed up, exported and
// restored from history like any highlight. Points are fractions of the page box, so strokes line
// up at every zoom. The book file never changes.

#[derive(Deserialize, Default)]
#[serde(default)]
struct Stroke {
    t: String,
    c: String,
    w: i64,
    p: Option<Vec<[f64; 3]>>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Page {
    item_id: String,
    page: i64,
    aspect: f64,
    strokes: Option<Vec<Stroke>>,
    /// The page's anchor as it is stored.
    locator_json: String,
}

fn check_ink(aspect: f64, strokes: &[Stroke]) -> Res<()> {
    let bad = |m: String| Err(bad_params(format!("ink.page.set: {m}")));
    if !(0.2..=5.0).contains(&aspect) {
        return bad("aspect (page height over width) must be between 0.2 and 5".into());
    }
    if strokes.len() > 5000 {
        return bad("at most 5000 strokes on a page".into());
    }
    let mut total = 0;
    for (i, k) in strokes.iter().enumerate() {
        let points = k.p.as_deref().unwrap_or_default();
        let kind = matches!(k.t.as_str(), "pen" | "hl");
        let colour = matches!(
            k.c.as_str(),
            "ink" | "yellow" | "green" | "blue" | "pink" | "purple"
        );
        if !kind || !colour || !(1..=3).contains(&k.w) || points.is_empty() || points.len() > 20000
        {
            return bad(format!(
                "stroke {} is not a pen or highlighter line with a colour, a width of 1 to 3 and points",
                i + 1
            ));
        }
        total += points.len();
        let on_page = |q: &[f64; 3]| {
            (-0.05..=1.05).contains(&q[0])
                && (-0.05..=1.05).contains(&q[1])
                && (0.0..=1.0).contains(&q[2])
        };
        if !points.iter().all(on_page) {
            return bad(format!("stroke {} has a point off the page", i + 1));
        }
    }
    if total > 200_000 {
        return bad("too many points on one page".into());
    }
    Ok(())
}

/// A page's live ink annotation: its id, its anchor and what is stored there.
fn ink_row(tx: &Tx, item: &str, page: i64) -> Res<Option<(String, String, String)>> {
    let found = tx.first(
        "SELECT h.id, h.anchor_id, a.locator_json FROM highlights h JOIN anchors a ON a.id = h.anchor_id
		WHERE h.deleted_at IS NULL AND h.style = ? AND a.item_id = ? AND json_extract(a.locator_json, '$.page') = ?",
        &[text(INK), text(item), Val::Int(page)],
    )?;
    Ok(found.map(|r| {
        (
            string(&r, "id"),
            string(&r, "anchor_id"),
            string(&r, "locator_json"),
        )
    }))
}

/// Replaces a page's ink, and answers with the annotation's id.
fn ink_set(tx: &mut Tx, p: Page) -> Res {
    if p.page < 1 {
        return Err(bad_params("ink.page.set: page is 1 or more"));
    }
    let strokes = p.strokes.as_deref().unwrap_or_default();
    check_ink(p.aspect, strokes)?;
    item_exists(tx, &p.item_id)?;
    let locator = text(&p.locator_json);
    if let Some((id, anchor, _)) = ink_row(tx, &p.item_id, p.page)? {
        tx.update(
            "anchors",
            &by_id(&anchor),
            &row([("locator_json", locator)]),
        )?;
        return Ok(id.into());
    }
    if strokes.is_empty() {
        return Ok("".into());
    }
    let (id, anchor) = (tx.new_id()?, tx.new_id()?);
    let new = row([
        ("id", text(&anchor)),
        ("item_id", nullable(&p.item_id)),
        ("locator_json", locator),
    ]);
    tx.create("anchors", &new)?;
    let now = tx.ctx.now;
    create_highlight(tx, &id, &anchor, INK, now)?;
    Ok(id.into())
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "highlight.create" => create(tx, params(p)?),
        "highlight.list" => list(tx, params(p)?),
        // The references the app should read from a Bible before listing.
        "highlight.untexted" => {
            let found = select(tx, &params(p)?)?;
            let mut refs: Vec<&str> = found
                .iter()
                .filter(|h| str_of(h, "text").is_empty())
                .map(|h| str_of(h, "ref"))
                .filter(|r| !r.is_empty())
                .collect();
            refs.sort_unstable();
            refs.dedup();
            Ok(refs.into())
        }
        "highlight.update" => update(tx, params(p)?),
        "highlight.set_note" => set_note(tx, params(p)?),
        "highlight.delete" => {
            let p: Change = params(p)?;
            live(tx, &p.id)?;
            tx.delete("highlights", &by_id(&p.id))?;
            Ok(json!({}))
        }
        "ink.page.get" => {
            let p: Page = params(p)?;
            let found = ink_row(tx, &p.item_id, p.page)?;
            let (id, raw) = found.map_or_else(Default::default, |(id, _, raw)| (id, raw));
            let ink = serde_json::from_str::<Anchor>(&raw)
                .ok()
                .and_then(|a| a.ink);
            Ok(json!({"id": id, "ink": ink}))
        }
        "ink.page.set" => ink_set(tx, params(p)?),
        _ => Err(format!("core: no command {name}").into()),
    }
}
