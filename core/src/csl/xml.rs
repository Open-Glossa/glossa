//! Styles and locales are kept as trees of generic elements and interpreted while rendering, which
//! keeps the parser small and lets every attribute reach the renderer.
use std::collections::HashMap;

#[derive(Clone, Default)]
pub struct Node {
    pub name: String,
    pub attr: HashMap<String, String>,
    pub kids: Vec<Node>,
    /// Character data directly inside the element.
    pub text: String,
}

impl Node {
    /// The attribute's value, empty when absent.
    pub fn a(&self, k: &str) -> &str {
        self.attr.get(k).map_or("", String::as_str)
    }

    pub fn has(&self, k: &str) -> bool {
        self.attr.contains_key(k)
    }

    /// The first child with the given element name.
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find(|k| k.name == name)
    }

    pub fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.kids.iter().filter(move |k| k.name == name)
    }

    pub fn trimmed(&self) -> &str {
        self.text.trim()
    }
}

const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

fn convert(n: roxmltree::Node, depth: u32) -> Result<Node, String> {
    if depth > 200 {
        return Err("csl: bad XML: nested too deeply".into());
    }
    let mut out = Node {
        name: n.tag_name().name().to_string(),
        ..Node::default()
    };
    for a in n.attributes() {
        let key = if a.namespace() == Some(XML_NS) {
            format!("xml:{}", a.name())
        } else {
            a.name().to_string()
        };
        out.attr.insert(key, a.value().to_string());
    }
    for k in n.children() {
        if k.is_element() {
            out.kids.push(convert(k, depth + 1)?);
        } else if k.is_text() {
            out.text.push_str(k.text().unwrap_or(""));
        }
    }
    Ok(out)
}

pub fn parse(s: &str) -> Result<Node, String> {
    let opts = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(s.trim_start_matches('\u{feff}'), opts)
        .map_err(|e| format!("csl: bad XML: {e}"))?;
    convert(doc.root_element(), 0)
}
