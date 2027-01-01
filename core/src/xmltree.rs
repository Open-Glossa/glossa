//! A small tree of an XML document. It takes names by their local part and does not ask that a
//! namespace prefix be declared, because books in the world often forget to.

use quick_xml::events::{BytesStart, Event};

#[derive(Default)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    /// The element's own character data, without its children's.
    pub text: String,
    pub children: Vec<Element>,
}

impl Element {
    /// The first attribute with this local name, or nothing.
    pub fn attr(&self, name: &str) -> &str {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map_or("", |(_, v)| v.as_str())
    }

    pub fn named<'a>(&'a self, name: &'static str) -> impl Iterator<Item = &'a Element> {
        self.children.iter().filter(move |c| c.name == name)
    }
}

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn element(start: &BytesStart) -> Result<Element, String> {
    let mut attrs = Vec::new();
    for a in start.attributes() {
        let a = a.map_err(|e| e.to_string())?;
        let value = a.unescape_value().map_err(|e| e.to_string())?;
        if a.key.as_ref() != b"xmlns" && a.key.prefix().is_none_or(|p| p.as_ref() != b"xmlns") {
            attrs.push((lossy(a.key.local_name().as_ref()), value.into_owned()));
        }
    }
    Ok(Element {
        name: lossy(start.local_name().as_ref()),
        attrs,
        ..Element::default()
    })
}

/// The root element of a document.
pub fn parse(bytes: &[u8]) -> Result<Element, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let mut reader = quick_xml::Reader::from_str(text.trim_start_matches('\u{feff}'));
    reader.config_mut().expand_empty_elements = true;
    // The first stands for the document.
    let mut open = vec![Element::default()];
    loop {
        match reader.read_event().map_err(|e| e.to_string())? {
            Event::Start(s) => open.push(element(&s)?),
            Event::End(_) => {
                let done = open.pop().ok_or("unexpected end of an element")?;
                open.last_mut()
                    .ok_or("unexpected end of an element")?
                    .children
                    .push(done);
            }
            Event::Text(t) => {
                let t = t.decode().map_err(|e| e.to_string())?;
                let top = open.last_mut().expect("the document");
                top.text.push_str(&t.replace("\r\n", "\n"));
            }
            Event::CData(t) => {
                let top = open.last_mut().expect("the document");
                top.text.push_str(&lossy(&t));
            }
            Event::GeneralRef(r) => {
                let name = lossy(&r);
                let c = r
                    .resolve_char_ref()
                    .map_err(|e| e.to_string())?
                    .or(match name.as_str() {
                        "amp" => Some('&'),
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        _ => None,
                    })
                    .ok_or_else(|| format!("unknown entity &{name};"))?;
                open.last_mut().expect("the document").text.push(c);
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if open.len() != 1 {
        return Err("unexpected end of the document".into());
    }
    let document = open.pop().expect("the document");
    let root = document.children.into_iter().next();
    root.ok_or_else(|| "the document has no element".into())
}
