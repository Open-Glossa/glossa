use super::locale::Locale;
use super::xml::{self, Node};
use std::collections::HashMap;

/// The citation or the bibliography part of a style.
#[derive(Clone)]
pub struct Section {
    pub node: Node,
    pub layout: Option<Node>,
    pub sort: Option<Node>,
}

#[derive(Clone)]
pub struct Style {
    pub id: String,
    pub title: String,
    /// "in-text" or "note"
    pub class: String,
    pub version: String,
    /// Dependent styles hold only metadata and a link to the independent parent style.
    pub dependent: bool,
    pub parent_link: String,
    /// Attributes of the root element.
    pub opts: HashMap<String, String>,
    /// opts before a dependent style's default-locale was laid over them.
    pub root_attr: HashMap<String, String>,
    pub macros: HashMap<String, Node>,
    pub citation: Option<Section>,
    pub bibliography: Option<Section>,
    pub locales: Vec<Locale>,
    /// The style renders year-suffix itself.
    pub uses_suffix: bool,
    /// The style has an if disambiguate="true" branch, and how many such tests.
    pub uses_disamb: bool,
    pub cond_count: usize,
    /// Some name uses initialize-with.
    pub uses_init_with: bool,
}

fn section_of(n: Option<&Node>) -> Option<Section> {
    n.map(|n| Section {
        node: n.clone(),
        layout: n.child("layout").cloned(),
        sort: n.child("sort").cloned(),
    })
}

impl Style {
    /// Reads a CSL style (independent or dependent).
    pub fn load(src: &str) -> Result<Style, String> {
        let root = xml::parse(src)?;
        if root.name != "style" {
            return Err(format!("csl: root element is {:?}, not style", root.name));
        }
        let mut s = Style {
            id: String::new(),
            title: String::new(),
            class: root.a("class").into(),
            version: root.a("version").into(),
            dependent: false,
            parent_link: String::new(),
            opts: root.attr.clone(),
            root_attr: root.attr.clone(),
            macros: HashMap::new(),
            citation: section_of(root.child("citation")),
            bibliography: section_of(root.child("bibliography")),
            locales: root.children("locale").map(Locale::from_node).collect(),
            uses_suffix: false,
            uses_disamb: false,
            cond_count: 0,
            uses_init_with: false,
        };
        if let Some(info) = root.child("info") {
            s.id = info.child("id").map_or("", Node::trimmed).into();
            s.title = info.child("title").map_or("", Node::trimmed).into();
            for l in info.children("link") {
                if l.a("rel") == "independent-parent" {
                    s.dependent = true;
                    s.parent_link = l.a("href").into();
                }
            }
        }
        for m in root.children("macro") {
            s.macros.insert(m.a("name").into(), m.clone());
        }
        if !s.dependent && s.citation.as_ref().is_none_or(|c| c.layout.is_none()) {
            return Err("csl: style has no citation layout".into());
        }
        s.scan(&root);
        Ok(s)
    }

    fn scan(&mut self, n: &Node) {
        if n.name == "text" && n.a("variable") == "year-suffix" {
            self.uses_suffix = true;
        }
        if n.has("disambiguate") {
            self.uses_disamb = true;
            self.cond_count += 1;
        }
        if n.has("initialize-with") {
            self.uses_init_with = true;
        }
        for k in &n.kids {
            self.scan(k);
        }
    }

    /// Makes a dependent style render with its parent's rules, keeping the dependent's own title
    /// and default locale.
    pub fn with_parent(self, parent: Style) -> Style {
        if !self.dependent {
            return self;
        }
        let mut c = parent;
        c.id = self.id;
        c.title = self.title;
        c.dependent = false;
        c.parent_link = String::new();
        if let Some(dl) = self.opts.get("default-locale").filter(|d| !d.is_empty()) {
            c.opts.insert("default-locale".into(), dl.clone());
        }
        c
    }

    /// The style's default-locale (en-US when unset).
    pub fn default_locale(&self) -> &str {
        match self.opts.get("default-locale") {
            Some(d) if !d.is_empty() => d,
            _ => "en-US",
        }
    }

    pub fn is_note(&self) -> bool {
        self.class == "note"
    }

    pub fn has_bibliography(&self) -> bool {
        self.bibliography
            .as_ref()
            .is_some_and(|b| b.layout.is_some())
    }

    pub fn opt(&self, k: &str) -> &str {
        self.opts.get(k).map_or("", String::as_str)
    }
}

/// Reads a boolean-ish style option.
pub fn opt_bool(v: &str, def: bool) -> bool {
    match v.to_ascii_lowercase().as_str() {
        "true" => true,
        "false" => false,
        _ => def,
    }
}
