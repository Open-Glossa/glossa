//! Sanitised HTML keeps a fixed set of text elements and attributes; everything else is dropped,
//! keeping its text. Nothing that can run code or fetch a resource survives: no scripts, styles,
//! forms, frames, objects or remote URLs. Each paragraph starts with an empty marker,
//! <span class="bp" id="bp-N" data-p="N">, numbered as search numbers paragraphs, so a search
//! locator's para and a highlight's position name the same place. Bible references in the text
//! become links (<a class="vref" data-ref="OSIS">).

use super::cfipath::{Run, Tracker, utf16_len};
use super::tokens::{Piece, attr, pieces};
use crate::store::{base64, unbase64};
use crate::{refs, verse};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::LazyLock;

const KEEP_TAGS: &[&str] = &[
    "p",
    "div",
    "span",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "em",
    "i",
    "strong",
    "b",
    "u",
    "s",
    "sub",
    "sup",
    "small",
    "br",
    "hr",
    "blockquote",
    "pre",
    "code",
    "ul",
    "ol",
    "li",
    "dl",
    "dt",
    "dd",
    "table",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "td",
    "th",
    "caption",
    "figure",
    "figcaption",
    "img",
    "a",
    "section",
    "article",
    "aside",
    "header",
    "footer",
    "nav",
    "abbr",
    "cite",
    "q",
    "mark",
    "ruby",
    "rt",
    "rp",
    "bdi",
    "bdo",
    "del",
    "ins",
    "var",
    "kbd",
    "samp",
    "dfn",
    "main",
    "address",
    "wbr",
];

const VOID_TAGS: &[&str] = &["br", "hr", "img", "wbr"];

/// Attributes kept as they are; id, href and src are rewritten.
const KEEP_ATTRS: &[&str] = &[
    "lang", "dir", "title", "alt", "colspan", "rowspan", "start", "reversed", "abbr", "scope",
];

pub const IMAGE_TYPES: &[(&str, &str)] = &[
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("svg", "image/svg+xml"),
    ("bmp", "image/bmp"),
    ("avif", "image/avif"),
];

pub const MAX_IMAGE: u64 = 16 << 20;

// Elements whose start or end begins a new paragraph, and elements whose content is not text to
// read: the same ones search has (extract.rs).
fn is_block(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "div"
            | "li"
            | "blockquote"
            | "pre"
            | "tr"
            | "td"
            | "th"
            | "dd"
            | "dt"
            | "section"
            | "article"
            | "aside"
            | "header"
            | "footer"
            | "figcaption"
            | "table"
            | "ul"
            | "ol"
            | "dl"
            | "br"
            | "hr"
            | "body"
    )
}

fn is_heading(tag: &str) -> bool {
    matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

fn is_skipped(tag: &str) -> bool {
    matches!(
        tag,
        "head" | "script" | "style" | "noscript" | "template" | "svg"
    )
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn percent_decoded(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .into_owned()
}

/// Turns an id or fragment from a book into one that cannot clash with the interface's own.
pub fn book_id(id: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
    let cleaned: String = percent_decoded(id)
        .chars()
        .map(|c| if safe(c) { c } else { '_' })
        .collect();
    format!("bk-{cleaned}")
}

pub fn has_scheme(href: &str) -> bool {
    href.starts_with("//")
        || href
            .find([':', '/', '?', '#'])
            .is_some_and(|i| i > 0 && href.as_bytes()[i] == b':')
}

/// An image inside the book, as its media type and bytes.
pub type Image = (String, Vec<u8>);

/// What a document refers to: images inside the book and links to its sections.
pub trait Resources {
    fn image(&mut self, src: &str) -> Option<Image>;
    fn link(&self, href: &str) -> Option<(usize, String)>;
}

/// A single-file document: only images already inside it as data URIs, and links within it.
pub struct Document;

impl Resources for Document {
    fn image(&mut self, src: &str) -> Option<Image> {
        data_image(src)
    }

    fn link(&self, href: &str) -> Option<(usize, String)> {
        let frag = href.strip_prefix('#').filter(|f| !f.is_empty())?;
        Some((1, book_id(frag)))
    }
}

/// An image embedded in the document as a base64 data URI.
pub fn data_image(src: &str) -> Option<Image> {
    let (meta, payload) = src.strip_prefix("data:")?.split_once(',')?;
    let (media, encoding) = meta.split_once(';').unwrap_or((meta, ""));
    let known = IMAGE_TYPES
        .iter()
        .any(|(_, m)| m.eq_ignore_ascii_case(media));
    if !known || encoding != "base64" || payload.len() as u64 > MAX_IMAGE * 4 / 3 {
        return None;
    }
    let packed: String = payload
        .chars()
        .filter(|c| !matches!(c, '\r' | '\n'))
        .collect();
    let body = packed.trim_end_matches('=');
    let whole = packed.len() % 4 == 0 && packed.len() - body.len() <= 2;
    let alphabet = body
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/');
    (whole && alphabet).then(|| (media.to_lowercase(), unbase64(body)))
}

/// Where a verse number starts (see note_text).
#[derive(Serialize, Deserialize, Clone, Copy)]
pub struct Mark {
    pub n: i64,
    pub para: i64,
    pub offset: usize,
    /// Units of the number and the space after it, which are not verse text.
    pub skip: usize,
    /// Class, id or a number alone in a span; superscripts and leading digits are weaker.
    pub strong: bool,
}

/// A sanitised section.
#[derive(Serialize, Default)]
pub struct Rendered {
    pub html: String,
    /// Paragraphs numbered.
    pub paras: i64,
    /// The first heading's text.
    pub heading: String,
    pub marks: Vec<Mark>,
    /// The paragraph each element id falls in.
    pub ids: BTreeMap<String, i64>,
    /// Only when asked for.
    pub runs: Vec<Run>,
    /// The text of each numbered paragraph.
    pub texts: Vec<String>,
}

static VERSE_CLASS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(^|[\t\n\x0c\r _-])(verse|verses|versenum|versenumber|vnum|vn|vs|v-num|versenumbers?)($|[\t\n\x0c\r _-])")
        .expect("pattern")
});
static VERSE_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:v|vs|ver|verse)[-_.]?([0-9]{1,3})$").expect("pattern"));
static NUMBER_ONLY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^[\t\n\x0c\r \u{a0}]*([0-9]{1,3})[a-c]?(?:[-\u{2013}][0-9]{1,3})?[\t\n\x0c\r \u{a0}]*$",
    )
    .expect("pattern")
});
static LEAD_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^[\t\n\x0c\r ]*([0-9]{1,3})(?:[-\u{2013}][0-9]{1,3})?[\t\n\x0c\r \u{a0}]+[^\t\n\x0c\r ]",
    )
    .expect("pattern")
});

/// How much of t is a verse number: all of a lone number, or the digits and the space after them
/// when text follows.
fn number_skip(t: &str) -> usize {
    if NUMBER_ONLY.is_match(t) {
        return utf16_len(t);
    }
    LEAD_NUMBER.find(t).map_or(0, |m| {
        let head = m.as_str();
        let last = head.chars().next_back().map_or(0, char::len_utf8);
        utf16_len(&head[..head.len() - last])
    })
}

struct Sanitizer<'a> {
    res: &'a mut dyn Resources,
    out: Rendered,
    /// Elements written and not yet closed.
    open: Vec<String>,
    skip: usize,
    /// Whether the current paragraph has text, so it has its marker.
    started: bool,
    heading: bool,
    first: String,
    /// Open <a> elements.
    links: usize,
    /// UTF-16 units of text since the paragraph marker.
    off: usize,
    /// A verse number given by an element id, for the next text.
    pending: i64,
    /// Inside a possible verse number element, and how deep it is.
    mark: Option<(bool, usize)>,
    tracker: Option<Tracker>,
}

/// Renders an HTML or XHTML document's body; with runs, also where each piece of text sits in the
/// document's own element tree.
pub fn sanitize(doc: &[u8], res: &mut dyn Resources, runs: bool) -> Rendered {
    let mut s = Sanitizer {
        res,
        out: Rendered::default(),
        open: Vec::new(),
        skip: 0,
        started: false,
        heading: false,
        first: String::new(),
        links: 0,
        off: 0,
        pending: 0,
        mark: None,
        tracker: runs.then(|| Tracker::new(doc)),
    };
    for piece in pieces(doc) {
        if let Some(t) = &mut s.tracker {
            t.track(&piece);
        }
        match &piece {
            Piece::Text(text) => {
                if s.skip == 0 {
                    s.text(text);
                }
            }
            Piece::Start {
                name,
                attrs,
                self_closing,
            } => s.start(name, attrs, *self_closing),
            Piece::End(name) => s.end(name),
        }
    }
    for tag in s.open.iter().rev() {
        let _ = write!(s.out.html, "</{tag}>");
    }
    let mut out = s.out;
    out.heading = s.first.split_whitespace().collect::<Vec<_>>().join(" ");
    out.runs = s.tracker.map(|t| t.found).unwrap_or_default();
    out.texts = paragraph_texts(&out.html, out.paras);
    out
}

/// The text of each numbered paragraph of rendered HTML.
fn paragraph_texts(html: &str, paras: i64) -> Vec<String> {
    let mut out = vec![String::new(); paras.max(0) as usize];
    let mut para = 0usize;
    for piece in pieces(html.as_bytes()) {
        match piece {
            Piece::Start { name, attrs, .. } if name == "span" && attr(&attrs, "class") == "bp" => {
                para = attr(&attrs, "data-p").parse().unwrap_or(0);
            }
            Piece::Text(t) if para > 0 && para <= out.len() => out[para - 1].push_str(&t),
            _ => {}
        }
    }
    out
}

impl Sanitizer<'_> {
    /// Mirrors search's paragraph rules and writes the element if it is kept.
    fn start(&mut self, tag: &str, attrs: &[(String, String)], self_closing: bool) {
        if is_skipped(tag) {
            if !self_closing {
                self.skip += 1;
                return;
            }
        } else if is_heading(tag) {
            self.started = false;
            self.heading = !self_closing;
        } else if is_block(tag) {
            self.started = false;
        }
        if self.skip > 0 || !KEEP_TAGS.contains(&tag) {
            return;
        }
        let Some(written) = self.attrs(tag, attrs) else {
            return;
        };
        let _ = write!(self.out.html, "<{tag}{written}>");
        let void = VOID_TAGS.contains(&tag);
        if !void {
            if self_closing {
                let _ = write!(self.out.html, "</{tag}>");
            } else {
                self.open.push(tag.to_string());
                if tag == "a" {
                    self.links += 1;
                }
            }
        }
        self.note_tag(tag, attrs, !void && !self_closing);
    }

    fn end(&mut self, tag: &str) {
        if is_skipped(tag) {
            self.skip = self.skip.saturating_sub(1);
            return;
        }
        if is_heading(tag) {
            self.started = false;
            self.heading = false;
        } else if is_block(tag) {
            self.started = false;
        }
        if self.skip > 0 || !KEEP_TAGS.contains(&tag) {
            return;
        }
        // Ends the innermost open element of this name, and any opened inside it.
        let Some(i) = self.open.iter().rposition(|t| t == tag) else {
            return;
        };
        for t in self.open.drain(i..).rev() {
            let _ = write!(self.out.html, "</{t}>");
            if t == "a" {
                self.links = self.links.saturating_sub(1);
            }
        }
        if self.mark.is_some_and(|(_, depth)| self.open.len() < depth) {
            self.mark = None;
        }
    }

    fn attrs(&mut self, tag: &str, attrs: &[(String, String)]) -> Option<String> {
        let mut b = String::new();
        let mut put = |k: &str, v: &str| {
            let _ = write!(b, " {k}=\"{}\"", escape(v));
        };
        for (k, v) in attrs {
            if k == "id" {
                put("id", &book_id(v));
            } else if k == "lang" || k == "xml:lang" {
                put("lang", v);
            } else if KEEP_ATTRS.contains(&k.as_str()) {
                put(k, v);
            }
        }
        if tag == "img" {
            let (media, data) = self.res.image(attr(attrs, "src"))?;
            put("src", &format!("data:{media};base64,{}", base64(&data)));
        } else if tag == "a" {
            let href = attr(attrs, "href");
            if href.is_empty() {
            } else if has_scheme(href) {
                put("class", "external");
                let low = href.to_lowercase();
                if ["http:", "https:", "mailto:"]
                    .iter()
                    .any(|p| low.starts_with(p))
                {
                    put("data-url", href);
                }
            } else if let Some((section, anchor)) = self.res.link(href) {
                put("href", "#");
                put("data-section", &section.to_string());
                if !anchor.is_empty() {
                    put("data-anchor", &anchor);
                }
            }
        }
        Some(b)
    }

    /// Looks at a kept start tag for a verse marker or an anchor; pushed when it is now open.
    fn note_tag(&mut self, tag: &str, attrs: &[(String, String)], pushed: bool) {
        let id = attr(attrs, "id");
        if !id.is_empty() {
            let para = self.out.paras + i64::from(!self.started);
            self.out.ids.entry(book_id(id)).or_insert(para);
            if let Some(m) = VERSE_ID.captures(id) {
                self.pending = m[1].parse().unwrap_or(0);
            }
        }
        if !pushed {
            return;
        }
        let strong = VERSE_CLASS.is_match(attr(attrs, "class"))
            || VERSE_CLASS.is_match(attr(attrs, "epub:type"));
        if !strong && tag != "sup" {
            return;
        }
        match &mut self.mark {
            None => self.mark = Some((strong, self.open.len())),
            Some((s, _)) => *s |= strong,
        }
    }

    /// Records a verse start in a run of text written inside a numbered paragraph.
    fn note_text(&mut self, t: &str) {
        if !self.started {
            return;
        }
        let lone = NUMBER_ONLY
            .captures(t)
            .map(|m| m[1].parse::<i64>().unwrap_or(0));
        let marked = self
            .mark
            .filter(|(strong, _)| lone.is_some() && (self.links == 0 || *strong));
        let inline = self
            .open
            .last()
            .is_some_and(|t| matches!(t.as_str(), "span" | "b" | "strong" | "small"));
        let (mut n, mut strong) = (0, false);
        if self.pending > 0 {
            (n, strong) = (std::mem::take(&mut self.pending), true);
        } else if let Some((s, _)) = marked {
            (n, strong) = (lone.unwrap_or(0), s);
        } else if let Some(v) = lone.filter(|_| inline) {
            n = v;
        } else if self.off == 0 {
            if let Some(m) = LEAD_NUMBER.captures(t) {
                n = m[1].parse().unwrap_or(0);
            }
        }
        if n > 0 {
            self.out.marks.push(Mark {
                n,
                para: self.out.paras,
                offset: self.off,
                strong,
                skip: number_skip(t),
            });
        }
    }

    /// Writes a run of text: the paragraph's marker first, then the text with references linked.
    fn text(&mut self, t: &str) {
        if !self.started && !t.trim().is_empty() {
            self.out.paras += 1;
            self.started = true;
            marker(&mut self.out.html, self.out.paras);
            self.off = 0;
        }
        let n = utf16_len(t);
        if self.out.paras > 0 {
            if let Some(tracker) = &mut self.tracker {
                tracker.keep(self.out.paras, self.off, n);
            }
        }
        self.note_text(t);
        if self.heading && self.first.len() < 200 && self.out.paras > 0 {
            self.first.push_str(t);
        }
        if self.links > 0 {
            self.out.html.push_str(&escape(t));
        } else {
            self.out.html.push_str(&link_refs(t));
        }
        self.off += n;
    }
}

fn marker(html: &mut String, n: i64) {
    let _ = write!(
        html,
        "<span class=\"bp\" id=\"bp-{n}\" data-p=\"{n}\"></span>"
    );
}

/// "Rom.8.28" or "Rom.8.28-Rom.8.30".
pub fn osis(r: verse::Range) -> String {
    let start = crate::commands::reference::osis(r.start);
    if r.end == r.start {
        start
    } else {
        format!("{start}-{}", crate::commands::reference::osis(r.end))
    }
}

/// Escapes text and wraps each Bible reference in a link to it.
fn link_refs(t: &str) -> String {
    let mut b = String::new();
    let mut pos = 0;
    for c in refs::find(t) {
        if c.start < pos {
            continue; // a further reference in a list already linked
        }
        b.push_str(&escape(&t[pos..c.start]));
        let _ = write!(
            b,
            "<a href=\"#\" class=\"vref\" data-ref=\"{}\">{}</a>",
            osis(c.range),
            escape(&t[c.start..c.end])
        );
        pos = c.end;
    }
    b.push_str(&escape(&t[pos..]));
    b
}

/// Renders extracted paragraphs and headings (DOCX, Markdown and plain text).
pub fn blocks(blocks: Vec<crate::extract::Block>) -> Rendered {
    let mut out = Rendered {
        paras: blocks.len() as i64,
        ..Rendered::default()
    };
    for (i, block) in blocks.into_iter().enumerate() {
        let tag = if block.heading { "h2" } else { "p" };
        if block.heading && out.heading.is_empty() {
            out.heading = block.text.clone();
        }
        let _ = write!(out.html, "<{tag}>");
        marker(&mut out.html, i as i64 + 1);
        let _ = write!(out.html, "{}</{tag}>", link_refs(&block.text));
    }
    out.texts = paragraph_texts(&out.html, out.paras);
    out
}
