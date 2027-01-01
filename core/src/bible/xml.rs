//! XML tokens as Go's decoder gives them with Strict off and HTML entities, which the importers were
//! written against: local names only, one run of character data per stretch of text, and an end tag
//! that closes whatever was left open inside it.
use quick_xml::Reader;
use quick_xml::escape::resolve_html5_entity;
use quick_xml::events::{BytesStart, Event};

pub struct Start {
    pub name: String,
    attrs: Vec<(String, String)>,
}

impl Start {
    /// The first attribute with this local name, or "".
    pub fn get(&self, name: &str) -> &str {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map_or("", |(_, v)| v)
    }

    /// The last attribute with this local name, or "".
    pub fn last(&self, name: &str) -> &str {
        self.attrs
            .iter()
            .rfind(|(k, _)| k == name)
            .map_or("", |(_, v)| v)
    }
}

pub enum Token {
    Start(Start),
    End(String),
    Text(String),
}

fn utf8(b: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(b).map_err(|_| "invalid UTF-8".to_string())
}

fn newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// The character an entity reference stands for; None keeps the reference as written.
fn entity(name: &str) -> Option<String> {
    if let Some(n) = name.strip_prefix('#') {
        let code = match n.strip_prefix('x') {
            Some(h) => u32::from_str_radix(h, 16).ok()?,
            None => n.parse().ok()?,
        };
        return char::from_u32(code).map(String::from);
    }
    resolve_html5_entity(name).map(str::to_string)
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[1..].find([';', '&']).map(|j| j + 1);
        match end.filter(|&j| rest.as_bytes()[j] == b';') {
            Some(j) if entity(&rest[1..j]).is_some() => {
                out.push_str(&entity(&rest[1..j]).unwrap_or_default());
                rest = &rest[j + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn start(e: &BytesStart) -> Result<Start, String> {
    let mut attrs = vec![];
    for a in e.html_attributes().with_checks(false) {
        let a = a.map_err(|e| e.to_string())?;
        attrs.push((
            utf8(a.key.local_name().as_ref())?.to_string(),
            unescape(&newlines(utf8(&a.value)?)),
        ));
    }
    Ok(Start {
        name: utf8(e.local_name().as_ref())?.to_string(),
        attrs,
    })
}

/// HTML's empty elements, which need no end tag in ThML and TEI.
const HTML_EMPTY: [&str; 13] = [
    "basefont", "br", "area", "link", "img", "param", "hr", "input", "col", "frame", "isindex",
    "base", "meta",
];

/// Calls f with each token of src. Errors name the line.
pub fn tokens(src: &[u8], f: impl FnMut(Token)) -> Result<(), String> {
    read(src, false, f)
}

/// As tokens, closing HTML's empty elements where they start.
pub fn html_tokens(src: &[u8], f: impl FnMut(Token)) -> Result<(), String> {
    read(src, true, f)
}

fn read(src: &[u8], html: bool, mut f: impl FnMut(Token)) -> Result<(), String> {
    let mut r = Reader::from_reader(src);
    r.config_mut().check_end_names = false;
    r.config_mut().allow_unmatched_ends = true;
    r.config_mut().allow_dangling_amp = true;
    let mut open: Vec<String> = vec![];
    let mut text = String::new();
    // An empty element just closed, whose own end tag may follow.
    let mut closed: Option<String> = None;
    loop {
        let event = r.read_event();
        let line = || {
            let at = (r.buffer_position() as usize).min(src.len());
            1 + src[..at].iter().filter(|&&b| b == b'\n').count()
        };
        let fail = |e: &dyn std::fmt::Display| format!("line {}: {e}", line());
        let event = event.map_err(|e| fail(&e))?;
        match &event {
            Event::Text(t) => {
                closed = None;
                text.push_str(&newlines(utf8(t).map_err(|e| fail(&e))?));
                continue;
            }
            Event::GeneralRef(g) => {
                closed = None;
                let name = utf8(g).map_err(|e| fail(&e))?;
                match entity(name) {
                    Some(s) => text.push_str(&s),
                    None => {
                        text.push('&');
                        text.push_str(name);
                        text.push(';');
                    }
                }
                continue;
            }
            _ => {}
        }
        if !text.is_empty() {
            f(Token::Text(std::mem::take(&mut text)));
        }
        let was_closed = closed.take();
        match event {
            Event::Start(e) => {
                let s = start(&e).map_err(|e| fail(&e))?;
                if html && HTML_EMPTY.iter().any(|n| s.name.eq_ignore_ascii_case(n)) {
                    let name = s.name.clone();
                    f(Token::Start(s));
                    f(Token::End(name.clone()));
                    closed = Some(name);
                } else {
                    open.push(s.name.clone());
                    f(Token::Start(s));
                }
            }
            Event::Empty(e) => {
                let s = start(&e).map_err(|e| fail(&e))?;
                let name = s.name.clone();
                f(Token::Start(s));
                f(Token::End(name));
            }
            Event::End(e) => {
                let local = e.local_name();
                let name = utf8(local.as_ref()).map_err(|e| fail(&e))?;
                if was_closed.is_some_and(|c| c.eq_ignore_ascii_case(name)) {
                    continue;
                }
                loop {
                    let Some(top) = open.pop() else {
                        return Err(fail(&format!("unexpected end element </{name}>")));
                    };
                    let done = top == name;
                    f(Token::End(top));
                    if done {
                        break;
                    }
                }
            }
            Event::CData(c) => {
                let s = newlines(utf8(&c).map_err(|e| fail(&e))?);
                f(Token::Text(s));
            }
            Event::Decl(d) => {
                if let Some(Ok(enc)) = d.encoding()
                    && !enc.eq_ignore_ascii_case(b"utf-8")
                {
                    return Err(fail(&format!(
                        "unsupported encoding {:?}",
                        String::from_utf8_lossy(&enc)
                    )));
                }
            }
            Event::Eof => {
                return match open.last() {
                    Some(_) => Err(fail(&"unexpected EOF")),
                    None => Ok(()),
                };
            }
            _ => {}
        }
    }
}
