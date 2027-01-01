//! HTML read as a run of tags and text, without building a document.

use html5gum::emitters::default::DefaultEmitter;
use html5gum::{Token, Tokenizer};

pub enum Piece {
    /// A start tag; names of tags and attributes are lowercase.
    Start {
        name: String,
        attrs: Vec<(String, String)>,
        self_closing: bool,
    },
    End(String),
    Text(String),
}

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// The value of an attribute, or nothing.
pub fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> &'a str {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map_or("", |(_, v)| v.as_str())
}

/// The pieces of a document in order. The content of script, style, title and the like is text.
pub fn pieces(doc: &[u8]) -> Vec<Piece> {
    let mut emitter = DefaultEmitter::default();
    emitter.naively_switch_states(true);
    let mut out = Vec::new();
    // Whether the text that follows belongs to the piece before it.
    let mut joined = false;
    for token in Tokenizer::new_with_emitter(doc, emitter).flatten() {
        match token {
            Token::String(s) => {
                match out.last_mut() {
                    Some(Piece::Text(t)) if joined => t.push_str(&lossy(&s)),
                    _ => out.push(Piece::Text(lossy(&s))),
                }
                joined = true;
                continue;
            }
            Token::StartTag(t) => out.push(Piece::Start {
                name: lossy(&t.name),
                attrs: t
                    .attributes
                    .iter()
                    .map(|(k, v)| (lossy(k), lossy(v)))
                    .collect(),
                self_closing: t.self_closing,
            }),
            Token::EndTag(t) => out.push(Piece::End(lossy(&t.name))),
            Token::Error(_) => continue,
            Token::Comment(_) | Token::Doctype(_) => {}
        }
        joined = false;
    }
    out
}
