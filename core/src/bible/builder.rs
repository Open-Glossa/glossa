//! Collects verses from an importer's stream of events, and writes the
//! verse markup the app draws.
use super::numbering;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, btree_map::Entry};

#[derive(Serialize, Clone, Default, Debug)]
pub struct Verse {
    pub id: i64,
    /// The last verse of a combined verse such as "1-2"; the same as id otherwise.
    pub end: i64,
    pub text: String,
    pub markup: String,
    pub strongs: Vec<String>,
}

/// What an importer reads from source files.
#[derive(Serialize, Default, Debug)]
pub struct Doc {
    pub name: String,
    pub language: String,
    pub verses: Vec<Verse>,
    pub warnings: Vec<String>,
}

/// An open markup element. Hidden spans (notes, headings) appear in the markup only; pending spans
/// (USFM headings) belong before the next verse.
struct Span {
    tag: &'static str,
    attrs: String,
    hidden: bool,
    pending: bool,
    emitted: bool,
}

#[derive(Default)]
pub struct Builder {
    verses: BTreeMap<i64, Verse>,
    cur: Option<Verse>,
    text: String,
    markup: String,
    /// Markup that goes before the next verse.
    pending: String,
    /// A paragraph starts before the next text.
    para: bool,
    open: Vec<Span>,
    warnings: HashMap<String, usize>,
    order: Vec<String>,
    /// Current location, for warnings.
    at: String,
    /// Reading an introduction entry, whose text outside headings is dropped quietly.
    pub intro: bool,
}

impl Builder {
    pub fn warn(&mut self, msg: String) {
        let n = self.warnings.entry(msg.clone()).or_insert(0);
        if *n == 0 {
            self.order.push(msg);
        }
        *n += 1;
    }

    pub fn start_verse(&mut self, id: i64, end: i64) {
        self.end_verse();
        self.cur = Some(Verse {
            id,
            end: end.max(id),
            ..Default::default()
        });
        self.at = numbering::format(id);
        self.markup.push_str(&self.pending);
        self.pending.clear();
        if self.para {
            self.markup.push_str("<p/>");
            self.para = false;
        }
        for i in 0..self.open.len() {
            if !self.open[i].hidden && !self.open[i].pending {
                self.emit_open(i);
            }
        }
    }

    pub fn end_verse(&mut self) {
        let Some(mut v) = self.cur.take() else { return };
        for s in self.open.iter_mut().rev() {
            if s.emitted && !s.pending {
                self.markup.push_str(&format!("</{}>", s.tag));
                s.emitted = false;
            }
        }
        v.text = squeeze(&self.text);
        v.markup = tidy(&squeeze(&self.markup));
        self.text.clear();
        self.markup.clear();
        self.store(v);
    }

    fn store(&mut self, v: Verse) {
        match self.verses.entry(v.id) {
            Entry::Vacant(e) => {
                e.insert(v);
            }
            Entry::Occupied(mut e) => {
                let old = e.get_mut();
                old.text = squeeze(&format!("{} {}", old.text, v.text));
                old.markup = squeeze(&format!("{} {}", old.markup, v.markup));
                old.strongs.extend(v.strongs);
                old.end = old.end.max(v.end);
                let msg = format!(
                    "{} appears more than once; texts joined",
                    numbering::format(v.id)
                );
                self.warn(msg);
            }
        }
    }

    /// Where markup goes now.
    fn out(&mut self) -> &mut String {
        if self.open.iter().any(|s| s.pending) || self.cur.is_none() {
            &mut self.pending
        } else {
            &mut self.markup
        }
    }

    fn hidden(&self) -> bool {
        self.open.iter().any(|s| s.hidden)
    }

    /// Starts a markup element. Visible elements outside a verse wait until one starts.
    pub fn open_span(&mut self, tag: &'static str, attrs: String, hidden: bool, pending: bool) {
        let span = Span {
            tag,
            attrs,
            hidden,
            pending,
            emitted: false,
        };
        if self.cur.is_some() || hidden || pending {
            if !hidden && !pending {
                self.flush_para();
            }
            let s = format!("<{}{}>", span.tag, span.attrs);
            // The span is not on the open list yet, so it does not decide where it goes, except
            // that a pending one always waits for the next verse.
            if pending {
                self.pending.push_str(&s);
            } else {
                self.out().push_str(&s);
            }
            self.open.push(Span {
                emitted: true,
                ..span
            });
        } else {
            self.open.push(span);
        }
    }

    fn emit_open(&mut self, i: usize) {
        let s = format!("<{}{}>", self.open[i].tag, self.open[i].attrs);
        if self.open[i].pending {
            self.pending.push_str(&s);
        } else {
            self.out().push_str(&s);
        }
        self.open[i].emitted = true;
    }

    /// Ends the innermost open element with this tag.
    pub fn close_span(&mut self, tag: &str) {
        let Some(i) = self.open.iter().rposition(|s| s.tag == tag) else {
            return;
        };
        if self.open[i].emitted {
            let end = format!("</{tag}>");
            if self.open[i].pending {
                self.pending.push_str(&end);
            } else {
                self.out().push_str(&end);
            }
        }
        self.open.remove(i);
    }

    /// Ends every open element, as at the end of a book.
    pub fn close_all(&mut self) {
        while let Some(tag) = self.open.last().map(|s| s.tag) {
            self.close_span(tag);
        }
    }

    pub fn paragraph(&mut self) {
        self.para = true;
    }

    fn flush_para(&mut self) {
        if self.para && self.cur.is_some() && !self.markup.is_empty() {
            self.markup.push_str("<p/>");
            self.para = false;
        }
    }

    /// Adds source text to the current verse, or to the open note or heading.
    pub fn add_text(&mut self, s: &str) {
        if self.hidden() {
            let e = esc(s);
            self.out().push_str(&e);
            return;
        }
        if self.cur.is_none() {
            if !s.trim().is_empty() && !self.intro {
                let at = if self.at.is_empty() {
                    "the start"
                } else {
                    &self.at
                };
                let msg = format!("text outside a verse after {at} dropped");
                self.warn(msg);
            }
            return;
        }
        if !s.trim().is_empty() {
            self.flush_para();
        }
        self.text.push_str(s);
        self.markup.push_str(&esc(s));
    }

    pub fn strong(&mut self, nums: &[String]) {
        if let Some(v) = &mut self.cur {
            v.strongs.extend_from_slice(nums);
        }
    }

    /// Finishes the import and returns the verses in canonical order.
    pub fn doc(&mut self) -> Doc {
        self.end_verse();
        if !strip_tags(&self.pending).trim().is_empty() {
            self.warn("heading or note after the last verse dropped".to_string());
        }
        let verses: Vec<Verse> = std::mem::take(&mut self.verses).into_values().collect();
        for w in verses.windows(2) {
            if w[1].id <= w[0].end {
                let msg = format!(
                    "{} overlaps the combined verse {}",
                    numbering::format(w[1].id),
                    numbering::format(w[0].id)
                );
                self.warn(msg);
            }
        }
        let warnings = self
            .order
            .iter()
            .map(|m| match self.warnings[m] {
                1 => m.clone(),
                n => format!("{m} ({n} times)"),
            })
            .collect();
        Doc {
            verses,
            warnings,
            ..Default::default()
        }
    }
}

/// Collapses runs of white space and trims the ends.
pub fn squeeze(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for w in s.split([' ', '\n', '\t', '\r']).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    out
}

/// Drops spaces just inside headings and notes, whose text is not part of the verse. One pass, so
/// that it matches Go's strings.Replacer.
fn tidy(s: &str) -> String {
    const PAIRS: [(&str, &str); 6] = [
        (" </h>", "</h>"),
        (" </f>", "</f>"),
        (" </x>", "</x>"),
        ("<h> ", "<h>"),
        ("<f> ", "<f>"),
        ("<x> ", "<x>"),
    ];
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if let Some((old, new)) = PAIRS.iter().find(|(old, _)| s[i..].starts_with(old)) {
            out.push_str(new);
            i += old.len();
        } else if let Some(c) = s[i..].chars().next() {
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn attr(name: &str, value: &str) -> String {
    if value.is_empty() {
        String::new()
    } else {
        format!(" {name}=\"{}\"", esc(value))
    }
}

/// Removes markup elements, leaving their text.
pub fn strip_tags(m: &str) -> String {
    let mut inside = false;
    m.chars()
        .filter(|&c| {
            if c == '<' {
                inside = true;
            } else if c == '>' {
                inside = false;
            } else {
                return !inside;
            }
            false
        })
        .collect()
}

/// "strong:H07225" or "h7225" to "H7225"; None for other values.
pub fn norm_strong(s: &str) -> Option<String> {
    let s = s.trim();
    let s = s.strip_prefix("strong:").unwrap_or(s);
    let p = s.chars().next()?.to_ascii_uppercase();
    if s.len() < 2 || (p != 'H' && p != 'G') {
        return None;
    }
    let n = s[1..].trim_start_matches('0');
    n.starts_with(|c: char| c.is_ascii_digit())
        .then(|| format!("{p}{n}"))
}
