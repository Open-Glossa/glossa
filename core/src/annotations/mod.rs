//! Readium Annotations (ADR 0018; docs/sources/readium-annotations.md): the file's shape, the
//! selectors OpenGlossa writes and reads, and finding quoted words. It knows nothing about the
//! library. Every object keeps the fields and selectors it does not know, and writes them back.

mod cfi;
mod quote;
#[cfg(test)]
mod tests;
pub(crate) mod time;

pub use cfi::{CfiRange, Point, Step, parse_cfi};
pub use quote::{CONTEXT_CHARS, Doc, Found, Hit, Quote, choose, squash};

use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json, json};
use sha2::{Digest, Sha256};
use time::{parse_rfc3339, stamp};

pub const EXTENSION: &str = ".annotation";
const CONTEXT: &str = "http://www.w3.org/ns/anno.jsonld";

const TEXT_QUOTE: &str = "TextQuoteSelector";
const CFI: &str = "EPUBCFISelector";
const FRAGMENT: &str = "FragmentSelector";
const PROGRESSION: &str = "ProgressionSelector";
const SPATIAL: &str = "SpatialSelector";
pub const VERSE: &str = "glossa:VerseSelector";
const CHAPTER: &str = "glossa:ChapterSelector";
const PAGE: &str = "glossa:PageSelector";

pub type Selector = Map<String, Json>;

/// A null is the same as the field being left out.
fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// Other apps write a single string where the format says an array.
fn one_or_many<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    match Json::deserialize(d)? {
        Json::Null => Ok(Vec::new()),
        Json::String(s) => Ok(vec![s]),
        v => serde_json::from_value(v).map_err(serde::de::Error::custom),
    }
}

/// A string that some apps write as a number.
fn text_or_number<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match Json::deserialize(d)? {
        Json::Null => String::new(),
        Json::String(s) => s,
        v => v.to_string(),
    })
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Set {
    #[serde(rename = "@context", skip_serializing_if = "Option::is_none")]
    pub context: Option<Json>,
    #[serde(
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub id: String,
    #[serde(rename = "type", deserialize_with = "nullable")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generator: Option<Json>,
    #[serde(
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub generated: String,
    #[serde(
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub title: String,
    #[serde(deserialize_with = "nullable")]
    pub about: About,
    #[serde(deserialize_with = "nullable")]
    pub items: Vec<Annotation>,
    #[serde(flatten)]
    pub extra: Map<String, Json>,
}

/// What a set says about the publication it is for, in Dublin Core terms.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct About {
    #[serde(
        rename = "dc:identifier",
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub identifier: Vec<String>,
    #[serde(
        rename = "dc:title",
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub title: String,
    #[serde(
        rename = "dc:format",
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub format: String,
    #[serde(
        rename = "dc:publisher",
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub publisher: String,
    #[serde(
        rename = "dc:creator",
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub creator: Vec<String>,
    #[serde(
        rename = "dc:date",
        deserialize_with = "text_or_number",
        skip_serializing_if = "String::is_empty"
    )]
    pub date: String,
    #[serde(flatten)]
    pub extra: Map<String, Json>,
}

/// One highlight, note or bookmark.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Annotation {
    #[serde(rename = "@context", skip_serializing_if = "Option::is_none")]
    pub context: Option<Json>,
    #[serde(
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub id: String,
    #[serde(rename = "type", deserialize_with = "nullable")]
    pub kind: String,
    #[serde(
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub motivation: String,
    #[serde(
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub created: String,
    #[serde(
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub modified: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creator: Option<Json>,
    #[serde(deserialize_with = "nullable")]
    pub target: Target,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<Body>,
    #[serde(flatten)]
    pub extra: Map<String, Json>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Target {
    #[serde(
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub source: String,
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Vec::is_empty")]
    pub selector: Vec<Selector>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(flatten)]
    pub extra: Map<String, Json>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Meta {
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Vec::is_empty")]
    pub headings: Vec<Heading>,
    #[serde(
        deserialize_with = "text_or_number",
        skip_serializing_if = "String::is_empty"
    )]
    pub page: String,
    #[serde(flatten)]
    pub extra: Map<String, Json>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Heading {
    #[serde(deserialize_with = "nullable")]
    pub level: i64,
    #[serde(
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub txt: String,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Body {
    #[serde(
        rename = "type",
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub kind: String,
    #[serde(deserialize_with = "nullable")]
    pub value: String,
    #[serde(
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub format: String,
    #[serde(
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub color: String,
    #[serde(
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub highlight: String,
    #[serde(
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub language: String,
    #[serde(
        rename = "textDirection",
        deserialize_with = "nullable",
        skip_serializing_if = "String::is_empty"
    )]
    pub text_direction: String,
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(flatten)]
    pub extra: Map<String, Json>,
}

/// Reads a whole AnnotationSet, one Annotation, or a list of annotations (the last two have an
/// empty about).
pub fn parse_any(data: &str) -> Result<Set, String> {
    let set_of = |items| Set {
        kind: "AnnotationSet".into(),
        items,
        ..Set::default()
    };
    let not = |what: &str, e: serde_json::Error| format!("{what}: {e}");
    match data.trim_start().chars().next() {
        Some('[') => serde_json::from_str(data)
            .map(set_of)
            .map_err(|e| not("those are not annotations", e)),
        Some('{') => {
            let v: Json =
                serde_json::from_str(data).map_err(|e| not("that is not an annotation", e))?;
            if v["type"] == "Annotation" {
                let a =
                    serde_json::from_value(v).map_err(|e| not("that is not an annotation", e))?;
                return Ok(set_of(vec![a]));
            }
            let set: Set =
                serde_json::from_value(v).map_err(|e| not("that is not an annotation file", e))?;
            if set.kind != "AnnotationSet" {
                return Err("that is not an annotation file (it is not an AnnotationSet)".into());
            }
            Ok(set)
        }
        _ => Err("give an annotation file, an annotation, or a list of annotations".into()),
    }
}

// Colours and looks ------------------------------------------------------------------------------

/// The six colours the format allows.
const COLOURS: [(&str, [f64; 3]); 6] = [
    ("pink", [229.0, 110.0, 238.0]),
    ("orange", [241.0, 152.0, 55.0]),
    ("yellow", [255.0, 212.0, 0.0]),
    ("green", [95.0, 178.0, 54.0]),
    ("blue", [46.0, 168.0, 229.0]),
    ("purple", [162.0, 138.0, 229.0]),
];
const LOOKS: [&str; 4] = ["solid", "underline", "strikethrough", "outline"];

/// Maps any colour, a name or "#rrggbb", to one of the six; yellow when it cannot be read.
pub fn nearest_colour(s: &str) -> &'static str {
    let s = s.trim().to_lowercase();
    if let Some((c, _)) = COLOURS.iter().find(|(c, _)| *c == s) {
        return c;
    }
    let hex = match s.as_str() {
        "red" => "#ff6666",
        "magenta" => "#e56eee",
        "violet" => "#a28ae5",
        "cyan" => "#2ea8e5",
        "lime" => "#5fb236",
        "gold" => "#ffd400",
        "brown" => "#f19837",
        "grey" | "gray" => "#aaaaaa",
        "black" => "#000000",
        "white" => "#ffffff",
        other => other,
    };
    let mut h = hex.strip_prefix('#').unwrap_or(hex).to_string();
    if h.len() == 3 {
        h = h.chars().flat_map(|c| [c, c]).collect();
    }
    let digits = h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit());
    let Some(v) = digits.then(|| u32::from_str_radix(&h, 16).ok()).flatten() else {
        return "yellow";
    };
    let rgb = [(v >> 16) & 255, (v >> 8) & 255, v & 255].map(f64::from);
    let far = |p: &[f64; 3]| (0..3).map(|i| (p[i] - rgb[i]).powi(2)).sum::<f64>();
    let mut best = ("yellow", f64::MAX);
    for (c, p) in &COLOURS {
        if far(p) < best.1 {
            best = (c, far(p));
        }
    }
    best.0
}

/// A highlight style from a file as one of the four looks; anything else is solid.
fn look(s: &str) -> &'static str {
    LOOKS.iter().find(|l| **l == s).copied().unwrap_or("solid")
}

/// The stored style for a colour and a look: "green", "green-underline" and so on.
pub fn style_name(colour: &str, look: &str) -> String {
    if look.is_empty() || look == "solid" {
        colour.into()
    } else {
        format!("{colour}-{look}")
    }
}

/// The colour and look of a stored style. The older plain "underline" is a yellow underline.
pub fn split_style(style: &str) -> (&'static str, &'static str) {
    if style == "underline" {
        return ("yellow", "underline");
    }
    for l in &LOOKS[1..] {
        if let Some(c) = style.strip_suffix(l).and_then(|s| s.strip_suffix('-')) {
            return (nearest_colour(c), l);
        }
    }
    (nearest_colour(style), "solid")
}

// Boxes on a page --------------------------------------------------------------------------------

/// A rectangle on a page, in percentages of the page ("percent:...") or in points.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct PageBox {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub percent: bool,
}

/// A SpatialSelector's value, "x,y,width,height".
fn parse_box(value: &str) -> Option<PageBox> {
    let v = value.trim();
    let mut v = v.strip_prefix("xywh=").unwrap_or(v);
    let mut percent = false;
    if let Some(rest) = v.strip_prefix("percent:") {
        (percent, v) = (true, rest);
    } else if let Some(rest) = v.strip_prefix("pixel:") {
        v = rest;
    }
    let n: Vec<f64> = v
        .split(',')
        .map(|p| {
            p.trim()
                .parse()
                .ok()
                .filter(|f: &f64| f.is_finite() && *f >= 0.0)
        })
        .collect::<Option<_>>()?;
    let [x, y, w, h] = n[..] else { return None };
    (w > 0.0 && h > 0.0).then_some(PageBox {
        x,
        y,
        w,
        h,
        percent,
    })
}

impl PageBox {
    /// A box from [x, y, width, height] fractions of the page, to four decimals of a percent.
    pub fn fractions(r: [f64; 4]) -> Self {
        let [x, y, w, h] = r.map(|v| (v * 1e6 + 0.5).trunc() / 1e4);
        PageBox {
            x,
            y,
            w,
            h,
            percent: true,
        }
    }

    /// The box as fractions of a page of this size in points.
    pub fn fractions_of(&self, page_w: f64, page_h: f64) -> Option<[f64; 4]> {
        if self.percent {
            return Some([self.x, self.y, self.w, self.h].map(|v| v / 100.0));
        }
        (page_w > 0.0 && page_h > 0.0).then(|| {
            [
                self.x / page_w,
                self.y / page_h,
                self.w / page_w,
                self.h / page_h,
            ]
        })
    }

    fn value(&self) -> String {
        let p = if self.percent { "percent:" } else { "" };
        format!("{p}{},{},{},{}", self.x, self.y, self.w, self.h)
    }
}

fn six(v: f64) -> f64 {
    (v * 1e6 + 0.5).trunc() / 1e6
}

/// A PageSelector's boxes: [left, top, right, bottom], each a fraction of the page.
fn corners(boxes: &[PageBox]) -> Vec<[f64; 4]> {
    boxes
        .iter()
        .filter(|b| b.percent)
        .map(|b| [b.x, b.y, b.x + b.w, b.y + b.h].map(|v| six(v / 100.0)))
        .collect()
}

fn boxes_from_corners(v: Option<&Json>) -> Vec<PageBox> {
    let list: Vec<Vec<f64>> = v
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    list.iter()
        .filter_map(|c| {
            let [l, t, r, b] = c[..] else { return None };
            let bad = l < 0.0 || t < 0.0 || r > 1.01 || b > 1.01 || r <= l || b <= t;
            (!bad).then(|| PageBox {
                x: l * 100.0,
                y: t * 100.0,
                w: (r - l) * 100.0,
                h: (b - t) * 100.0,
                percent: true,
            })
        })
        .collect()
}

// Writing ----------------------------------------------------------------------------------------

/// glossa:ChapterSelector: the chapter's place in the reading order (0-based) and the words in
/// it, as UTF-16 units into the text under <body>.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct ChapterRef {
    pub spine: i64,
    pub start: i64,
    pub end: i64,
}

/// glossa:VerseSelector, with OSIS references such as Isa.64.1.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VerseRef {
    pub start: String,
    pub end: String,
    pub versification: String,
    pub offsets: Option<(i64, i64)>,
}

/// A highlight with everything the format can say about it.
#[derive(Default)]
pub struct Mark {
    /// The highlight's id, and the id it had in a file it came from, which it keeps.
    pub id: String,
    pub annotation_id: String,
    /// Milliseconds.
    pub created: i64,
    pub colour: &'static str,
    pub look: &'static str,
    pub note: String,
    pub tags: Vec<String>,
    pub quote: Quote,
    /// The chapter's path inside the book, or the page.
    pub source: String,
    pub cfi: Option<CfiRange>,
    pub progression: Option<f64>,
    pub boxes: Vec<PageBox>,
    pub page: String,
    pub heading: String,
    pub chapter: Option<ChapterRef>,
    /// 0-based.
    pub page_index: Option<i64>,
    pub verse: Option<VerseRef>,
    /// The annotation as a file gave it, when the highlight came from one.
    pub original: String,
}

/// A urn:uuid from 16 bytes, marked as a version 5 one.
fn urn(hash: &[u8]) -> String {
    let mut h = [0u8; 16];
    h.copy_from_slice(&hash[..16]);
    h[6] = h[6] & 0x0f | 0x50;
    h[8] = h[8] & 0x3f | 0x80;
    let x: String = h.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &x[..8],
        &x[8..12],
        &x[12..16],
        &x[16..20],
        &x[20..]
    )
}

/// The id an annotation gets for a highlight, so that exporting twice gives the same ids.
pub(crate) fn new_id(highlight_id: &str) -> String {
    urn(&Sha256::digest(format!("glossa-highlight:{highlight_id}")))
}

fn selector(kind: &str, fields: Json) -> Selector {
    let mut s = match fields {
        Json::Object(m) => m,
        _ => Map::new(),
    };
    s.insert("type".into(), kind.into());
    s
}

fn selectors(m: &Mark) -> Vec<Selector> {
    let mut out = Vec::new();
    let q = &m.quote;
    if !q.exact.is_empty() {
        let v = json!({"exact": q.exact, "prefix": q.prefix, "suffix": q.suffix});
        out.push(selector(TEXT_QUOTE, v));
    }
    if let Some(c) = &m.cfi {
        out.push(selector(CFI, json!({"value": c.value()})));
    }
    if let Some(p) = m.progression {
        out.push(selector(PROGRESSION, json!({"value": six(p)})));
    }
    for b in &m.boxes {
        out.push(selector(SPATIAL, json!({"value": b.value()})));
    }
    if let Some(c) = m.chapter {
        let v = json!({"spine": c.spine, "startOffset": c.start, "endOffset": c.end});
        out.push(selector(CHAPTER, v));
    }
    if let Some(page) = m.page_index {
        let v = json!({"page": page, "boxes": corners(&m.boxes)});
        out.push(selector(PAGE, v));
    }
    if let Some(v) = &m.verse {
        let mut s = selector(
            VERSE,
            json!({"start": v.start, "end": v.end, "versification": v.versification}),
        );
        if let Some((a, b)) = v.offsets {
            s.insert("startOffset".into(), a.into());
            s.insert("endOffset".into(), b.into());
        }
        out.push(s);
    }
    out
}

fn kind_of(s: &Selector) -> &str {
    s.get("type").and_then(Json::as_str).unwrap_or_default()
}

/// A highlight as an annotation, over the annotation it came from: selectors OpenGlossa writes
/// are replaced, and everything it does not know stays.
pub fn to_annotation(m: &Mark) -> Annotation {
    let mut a: Annotation = serde_json::from_str(&m.original).unwrap_or_default();
    a.context = Some(CONTEXT.into());
    a.kind = "Annotation".into();
    a.id = if m.annotation_id.is_empty() {
        new_id(&m.id)
    } else {
        m.annotation_id.clone()
    };
    a.created = stamp(m.created);
    a.motivation = if m.note.trim().is_empty() {
        "highlighting".into()
    } else {
        "commenting".into()
    };
    a.target.source = m.source.clone();
    let mine = selectors(m);
    let written = [TEXT_QUOTE, CFI, PROGRESSION, SPATIAL, VERSE, CHAPTER, PAGE];
    let old = std::mem::take(&mut a.target.selector);
    a.target.selector = mine;
    a.target
        .selector
        .extend(old.into_iter().filter(|s| !written.contains(&kind_of(s))));
    if !m.page.is_empty() || !m.heading.is_empty() {
        let meta = a.target.meta.get_or_insert_default();
        if !m.page.is_empty() {
            meta.page = m.page.clone();
        }
        if !m.heading.is_empty() {
            meta.headings = vec![Heading {
                level: 1,
                txt: m.heading.clone(),
            }];
        }
    }
    let b = a.body.get_or_insert_default();
    b.kind = "TextualBody".into();
    b.value = m.note.clone();
    b.format = if m.note.is_empty() {
        String::new()
    } else {
        "text/markdown".into()
    };
    b.color = nearest_colour(m.colour).into();
    b.highlight = look(m.look).into();
    b.tags = m.tags.clone();
    a
}

/// Annotations as a file.
pub fn new_set(about: About, items: Vec<Annotation>, app_version: &str, now: i64) -> Set {
    let home = "https://github.com/Perlsowisdom/glossa";
    let seed = format!("{}{:?}{now}", about.title, about.identifier);
    Set {
        context: Some(CONTEXT.into()),
        id: urn(&Sha256::digest(seed)),
        kind: "AnnotationSet".into(),
        generator: Some(json!({"id": home, "type": "Software",
            "name": format!("OpenGlossa {app_version}"), "homepage": home})),
        generated: stamp(now),
        about,
        items,
        ..Set::default()
    }
}

// Reading ----------------------------------------------------------------------------------------

/// What an annotation says, read for placing it.
pub struct Place {
    pub id: String,
    /// Milliseconds, when the file gives a time.
    pub created: Option<i64>,
    pub colour: &'static str,
    pub look: &'static str,
    pub note: String,
    pub tags: Vec<String>,
    pub source: String,
    pub page: String,
    pub verse: Option<VerseRef>,
    pub cfi: Option<CfiRange>,
    pub boxes: Vec<PageBox>,
    pub chapter: Option<ChapterRef>,
    pub page_index: Option<i64>,
    /// The corners of a PageSelector, for when there is no SpatialSelector.
    pub page_boxes: Vec<PageBox>,
    pub quote: Quote,
    pub has_quote: bool,
    pub progression: Option<f64>,
    /// Selects no words, so it is not a highlight.
    pub bookmark: bool,
    pub original: String,
}

pub fn read(a: &Annotation) -> Place {
    let mut p = Place {
        id: a.id.clone(),
        created: parse_rfc3339(&a.created),
        colour: "yellow",
        look: "solid",
        note: String::new(),
        tags: Vec::new(),
        source: a.target.source.clone(),
        page: a
            .target
            .meta
            .as_ref()
            .map(|m| m.page.clone())
            .unwrap_or_default(),
        verse: None,
        cfi: None,
        boxes: Vec::new(),
        chapter: None,
        page_index: None,
        page_boxes: Vec::new(),
        quote: Quote::default(),
        has_quote: false,
        progression: None,
        bookmark: false,
        original: serde_json::to_string(a).unwrap_or_default(),
    };
    if let Some(b) = &a.body {
        p.note = b.value.clone();
        p.tags = b.tags.clone();
        if !b.color.is_empty() {
            p.colour = nearest_colour(&b.color);
        }
        p.look = look(&b.highlight);
    }
    for s in &a.target.selector {
        let text = |k: &str| {
            s.get(k)
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let num = |k: &str| s.get(k).and_then(Json::as_f64);
        match kind_of(s) {
            TEXT_QUOTE if !text("exact").is_empty() => {
                p.quote = Quote {
                    prefix: text("prefix"),
                    exact: text("exact"),
                    suffix: text("suffix"),
                };
                p.has_quote = true;
            }
            CFI => p.cfi = parse_cfi(&text("value")).ok().or(p.cfi),
            FRAGMENT if text("conformsTo").contains("epub-cfi") && p.cfi.is_none() => {
                p.cfi = parse_cfi(&text("value")).ok();
            }
            PROGRESSION => {
                if let Some(v) = num("value").filter(|v| (0.0..=1.0).contains(v)) {
                    p.progression = Some(v);
                }
            }
            SPATIAL => p.boxes.extend(parse_box(&text("value"))),
            CHAPTER => {
                let (sp, from, to) = (num("spine"), num("startOffset"), num("endOffset"));
                if let (Some(sp), Some(from), Some(to)) = (sp, from, to) {
                    if sp >= 0.0 && from >= 0.0 && to > from {
                        p.chapter = Some(ChapterRef {
                            spine: sp as i64,
                            start: from as i64,
                            end: to as i64,
                        });
                    }
                }
            }
            PAGE => {
                if let Some(n) = num("page").filter(|n| *n >= 0.0) {
                    p.page_index = Some(n as i64);
                }
                p.page_boxes.extend(boxes_from_corners(s.get("boxes")));
            }
            VERSE => {
                let offsets = match (num("startOffset"), num("endOffset")) {
                    (Some(a), Some(b)) if a >= 0.0 && b >= 0.0 => Some((a as i64, b as i64)),
                    _ => None,
                };
                p.verse = Some(VerseRef {
                    start: text("start"),
                    end: text("end"),
                    versification: text("versification"),
                    offsets,
                });
            }
            _ => {}
        }
    }
    p.bookmark = !p.has_quote
        && p.cfi.is_none()
        && p.boxes.is_empty()
        && p.verse.is_none()
        && p.chapter.is_none()
        && p.page_boxes.is_empty();
    p
}
