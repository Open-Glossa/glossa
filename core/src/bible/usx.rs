//! USX 3 import, as internal/bible/usx.go. Its elements carry USFM styles, so it shares the USFM
//! handler.
use super::builder::Builder;
use super::usfm::Handler;
use super::xml::{self, Start, Token};
use std::collections::HashMap;

enum Action {
    None,
    Skip,
    Para,
    Note,
    Char(String),
}

pub fn read(src: &[u8], b: &mut Builder) -> Result<(), String> {
    let mut h = Handler::new(b);
    let mut stack: Vec<Action> = vec![];
    let mut skip = 0;
    xml::tokens(src, |t| match t {
        Token::Start(s) => {
            let a = start(&mut h, &s);
            if matches!(a, Action::Skip) {
                skip += 1;
            }
            stack.push(a);
        }
        Token::End(_) => match stack.pop() {
            Some(Action::Skip) => skip -= 1,
            Some(Action::Para) => h.end_para(),
            Some(Action::Note) => h.note_close(),
            Some(Action::Char(style)) => h.char_close(&style),
            _ => {}
        },
        Token::Text(s) => {
            if skip == 0 {
                h.text(&s);
            }
        }
    })
    .map_err(|e| format!("usx: {e}"))?;
    h.end_para();
    h.b.end_verse();
    h.b.close_all();
    Ok(())
}

fn start(h: &mut Handler, t: &Start) -> Action {
    let style = t.last("style");
    match t.name.as_str() {
        "usx" | "table" | "row" | "cell" | "ref" | "optbreak" | "ms" | "sidebar" => {}
        "book" => {
            h.set_book(t.last("code"));
            return Action::Skip;
        }
        "chapter" => {
            if t.last("eid").is_empty() {
                h.set_chapter(t.last("number"));
            }
        }
        "verse" => {
            if t.last("eid").is_empty() {
                h.start_verse(t.last("number"));
            } else {
                h.b.end_verse();
            }
        }
        "para" => {
            if !h.para(style) {
                h.b.warn(format!(
                    "unknown USX paragraph style {style:?} kept as plain text"
                ));
            }
            return Action::Para;
        }
        "note" => {
            h.note_open(style);
            return Action::Note;
        }
        "char" => {
            let attrs: HashMap<String, String> = ["strong", "x-morph"]
                .iter()
                .map(|k| (k.to_string(), t.last(k).to_string()))
                .collect();
            if !h.char_open(style, &attrs) {
                h.b.warn(format!(
                    "unknown USX character style {style:?} kept as plain text"
                ));
                return Action::None;
            }
            return Action::Char(style.to_string());
        }
        "figure" | "periph" => return Action::Skip,
        name => {
            h.b.warn(format!("unknown USX element <{name}> kept as plain text"));
        }
    }
    Action::None
}
