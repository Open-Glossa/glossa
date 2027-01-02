//! An EPUB CFI names a place by steps down the document's own elements. The sanitiser drops
//! elements and numbers paragraphs, so the path of each piece of text is followed here, from the
//! same pieces, and kept next to the paragraph position the reader uses.

use super::tokens::Piece;
use serde::Serialize;

/// One run of text: where it is in the paragraph numbering, and where in the element tree.
#[derive(Serialize)]
pub struct Run {
    /// The paragraph, and the UTF-16 units into it where the run starts.
    pub para: i64,
    pub off: usize,
    /// UTF-16 units.
    pub len: usize,
    /// The steps down from the chapter's root element's children, the last one the text's own.
    pub path: Vec<usize>,
    /// UTF-16 units into that text where the run starts (a CFI counts text between elements as one).
    pub chunk: usize,
    /// UTF-16 units into the chapter's body text where the run starts, or -1 when it is not in it.
    pub raw: i64,
}

#[derive(Default)]
struct Frame {
    step: usize,
    elems: usize,
    last_text: bool,
    text_step: usize,
    chunk: usize,
}

pub struct Tracker {
    /// The document first, then the open elements.
    frames: Vec<Frame>,
    names: Vec<String>,
    pub found: Vec<Run>,
    step: usize,
    chunk: usize,
    // The chapter's body text, counted as other reading apps count it: every piece of text under
    // <body> in document order, in UTF-16 units. A document with no <body> counts all its text
    // outside script, style, head and title.
    in_body: bool,
    raw_skip: usize,
    raw_len: usize,
    raw_start: i64,
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

fn not_body_text(name: &str) -> bool {
    matches!(name, "script" | "style" | "head" | "title")
}

pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

impl Tracker {
    pub fn new(doc: &[u8]) -> Self {
        let has_body = doc.windows(5).any(|w| w.eq_ignore_ascii_case(b"<body"));
        Tracker {
            frames: vec![Frame::default()],
            names: Vec::new(),
            found: Vec::new(),
            step: 0,
            chunk: 0,
            in_body: !has_body,
            raw_skip: 0,
            raw_len: 0,
            raw_start: 0,
        }
    }

    pub fn track(&mut self, piece: &Piece) {
        let top = self.frames.last_mut().expect("the document's own frame");
        match piece {
            Piece::Start {
                name, self_closing, ..
            } => {
                if !self_closing {
                    if name == "body" {
                        self.in_body = true;
                    } else if not_body_text(name) {
                        self.raw_skip += 1;
                    }
                }
                top.elems += 1;
                top.last_text = false;
                if !self_closing && !VOID.contains(&name.as_str()) {
                    let step = 2 * top.elems;
                    self.frames.push(Frame {
                        step,
                        ..Frame::default()
                    });
                    self.names.push(name.clone());
                }
            }
            Piece::End(name) => {
                if name == "body" {
                    self.in_body = false;
                } else if not_body_text(name) {
                    self.raw_skip = self.raw_skip.saturating_sub(1);
                }
                if let Some(i) = self.names.iter().rposition(|n| n == name) {
                    self.frames.truncate(i + 1);
                    self.names.truncate(i);
                }
            }
            Piece::Text(text) => {
                let n = utf16_len(text);
                self.raw_start = -1;
                if self.in_body && self.raw_skip == 0 {
                    self.raw_start = self.raw_len as i64;
                    self.raw_len += n;
                }
                if !top.last_text {
                    top.last_text = true;
                    top.text_step = 2 * top.elems + 1;
                    top.chunk = 0;
                }
                (self.step, self.chunk) = (top.text_step, top.chunk);
                top.chunk += n;
            }
        }
    }

    /// Records the text just tracked, which the sanitiser has placed at para, off.
    pub fn keep(&mut self, para: i64, off: usize, len: usize) {
        // The root element's own step is not part of the CFI inside the chapter.
        let from = if self.names.first().is_some_and(|n| n == "html") {
            2
        } else {
            1
        };
        let mut path: Vec<usize> = self.frames.iter().skip(from).map(|f| f.step).collect();
        path.push(self.step);
        self.found.push(Run {
            para,
            off,
            len,
            path,
            chunk: self.chunk,
            raw: self.raw_start,
        });
    }
}
