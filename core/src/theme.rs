//! The check on a theme's stylesheet (internal/plugin/themes.go). A theme may set only the design
//! tokens, inside :root and its light, dark and high-contrast versions, plus @font-face for fonts it
//! brings. Everything else is dropped, and what was dropped is said. There is no CSS parser library:
//! the grammar accepted here is small, and it fails closed.
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::LazyLock;

const SELECTORS: &[&str] = &[
    r#":root"#,
    r#":root[data-theme="light"]"#,
    r#":root[data-theme="dark"]"#,
    r#":root:not([data-theme="light"])"#,
    r#":root[data-contrast="more"]"#,
    r#":root[data-theme="light"][data-contrast="more"]"#,
    r#":root[data-theme="dark"][data-contrast="more"]"#,
    r#":root:not([data-theme="light"])[data-contrast="more"]"#,
];

const MEDIA: &[&str] = &[
    "(prefers-color-scheme: dark)",
    "(prefers-color-scheme: light)",
    "(prefers-contrast: more)",
];

const MAX_FONTS: usize = 6;

fn pattern(p: &str) -> Regex {
    Regex::new(p).expect("a fixed pattern")
}

static UNSAFE_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)url[\t\n\f\r ]*\(|image-set|image[\t\n\f\r ]*\(|element[\t\n\f\r ]*\(|expression|javascript:|@|\\|<|>|\{|\}",
    )
});
static SPACE: LazyLock<Regex> = LazyLock::new(|| pattern(r"[\t\n\f\r ]+"));
static URL: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"(?i)^url\([\t\n\f\r ]*(?:"([^"]*)"|'([^']*)'|([^)\t\n\f\r ]*))[\t\n\f\r ]*\)([\t\n\f\r ]*format\([\t\n\f\r ]*(?:"[a-z0-9-]+"|'[a-z0-9-]+')[\t\n\f\r ]*\))?$"#,
    )
});
static FAMILY: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r#"^("[^"{};<>\\]{1,60}"|'[^'{};<>\\]{1,60}'|[A-Za-z0-9 _-]{1,60})$"#)
});
static UNICODE_RANGE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"^[Uu]\+[0-9A-Fa-f?-]+([\t\n\f\r ]*,[\t\n\f\r ]*[Uu]\+[0-9A-Fa-f?-]+)*$")
});

#[derive(Deserialize)]
pub struct Request {
    css: String,
    /// The tokens a theme may set.
    tokens: Vec<String>,
    /// The font files the theme may use, of those asked about before.
    #[serde(default)]
    fonts: HashSet<String>,
}

#[derive(Serialize)]
pub struct Filtered {
    css: String,
    dropped: Vec<String>,
    /// The font files the stylesheet names, for the caller to say which the theme brings.
    asked: Vec<String>,
}

struct Node {
    /// The at-rule's name without the @, or "".
    at: String,
    prelude: String,
    body: String,
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start + 2..].find("*/") else {
            return out;
        };
        out.push(' ');
        rest = &rest[start + 2 + end + 2..];
    }
    out.push_str(rest);
    out
}

/// Where the text stops being inside a string, and how deep in brackets it is, byte by byte.
#[derive(Default)]
struct Scan {
    quote: u8,
    depth: usize,
}

impl Scan {
    /// Reads the byte at `i`, and gives how far to move on.
    fn read(&mut self, c: u8, open: u8, close: u8) -> usize {
        if self.quote != 0 {
            if c == b'\\' {
                return 2;
            }
            if c == self.quote {
                self.quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            self.quote = c;
        } else if c == open {
            self.depth += 1;
        } else if c == close && self.depth > 0 {
            self.depth -= 1;
        }
        1
    }
}

/// Reads CSS into top-level nodes. Comments are removed; strings, parentheses and braces nest.
fn split_top(css: &str) -> Vec<Node> {
    let css = strip_comments(css);
    let b = css.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        let mut scan = Scan::default();
        while i < b.len() {
            if scan.quote == 0 && scan.depth == 0 && (b[i] == b';' || b[i] == b'{') {
                break;
            }
            i += scan.read(b[i], b'(', b')');
        }
        let mut node = Node {
            at: String::new(),
            prelude: css[start..i.min(b.len())].trim().to_string(),
            body: String::new(),
        };
        if i < b.len() && b[i] == b'{' {
            let from = i + 1;
            let mut scan = Scan {
                depth: 1,
                ..Scan::default()
            };
            i += 1;
            while i < b.len() && scan.depth > 0 {
                i += scan.read(b[i], b'{', b'}');
            }
            let end = if scan.depth == 0 { i - 1 } else { b.len() };
            node.body = css[from..end.min(b.len()).max(from)].to_string();
        } else {
            i += 1; // the ';'
        }
        if let Some(rule) = node.prelude.strip_prefix('@') {
            let (name, rest) = rule.split_once(' ').unwrap_or((rule, ""));
            let (name, rest) = (name.to_lowercase(), rest.trim().to_string());
            node.at = name;
            node.prelude = rest;
        }
        if !node.at.is_empty() || !node.prelude.is_empty() || !node.body.trim().is_empty() {
            out.push(node);
        }
    }
    out
}

/// Splits at `at` outside strings and parentheses.
fn split_outside(text: &str, at: u8) -> Vec<&str> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let (mut start, mut i) = (0, 0);
    let mut scan = Scan::default();
    while i < b.len() {
        if scan.quote == 0 && scan.depth == 0 && b[i] == at {
            out.push(&text[start..i]);
            start = i + 1;
        }
        // Only a declaration's strings have escapes; a list of sources is split as written.
        i += match scan.read(b[i], b'(', b')') {
            2 if at == b',' => 1,
            n => n,
        };
    }
    out.push(&text[start..]);
    out
}

/// A declaration block's (property, value) pairs.
fn declarations(body: &str) -> Vec<(String, String)> {
    split_outside(body, b';')
        .into_iter()
        .filter_map(|d| {
            let d = d.trim();
            match d.split_once(':') {
                Some((name, value)) => Some((name.trim().to_lowercase(), value.trim().to_string())),
                None if !d.is_empty() => Some((d.to_string(), String::new())),
                None => None,
            }
        })
        .collect()
}

fn selector(s: &str) -> String {
    SPACE
        .replace_all(s.trim(), " ")
        .replace('\'', "\"")
        .replace(" [", "[")
}

fn short(s: &str) -> String {
    let s = SPACE.replace_all(s.trim(), " ");
    match s.char_indices().nth(40) {
        Some((end, _)) => format!("{}…", &s[..end]),
        None => s.into_owned(),
    }
}

struct Filter<'a> {
    request: &'a Request,
    dropped: Vec<String>,
    seen: HashSet<String>,
    asked: Vec<String>,
    fonts: usize,
}

impl Filter<'_> {
    fn drop(&mut self, message: String) {
        if !self.seen.contains(&message) && self.dropped.len() < 40 {
            self.seen.insert(message.clone());
            self.dropped.push(message);
        }
    }

    fn rules(&mut self, nodes: Vec<Node>, in_media: bool, out: &mut String) {
        for node in nodes {
            match node.at.as_str() {
                "import" => self.drop("An @import (a theme cannot load other files)".into()),
                "font-face" if !in_media => self.font_face(&node, out),
                "media" if !in_media => {
                    let condition = selector(&node.prelude);
                    if !MEDIA.contains(&condition.as_str()) {
                        self.drop(format!("The condition @media {}", short(&condition)));
                        continue;
                    }
                    let mut inner = String::new();
                    self.rules(split_top(&node.body), true, &mut inner);
                    let inner = inner.trim();
                    if !inner.is_empty() {
                        out.push_str(&format!("@media {condition} {{\n{inner}\n}}\n"));
                    }
                }
                "" => self.qualified(&node, out),
                at => {
                    let message = format!("The rule @{at}");
                    self.drop(message);
                }
            }
        }
    }

    fn qualified(&mut self, node: &Node, out: &mut String) {
        let mut keep = Vec::new();
        for one in node.prelude.split(',') {
            let s = selector(one);
            if SELECTORS.contains(&s.as_str()) {
                keep.push(s);
            } else {
                self.drop(format!(
                    "The selector {} (a theme may only style :root and its light, dark and high-contrast versions)",
                    short(&s)
                ));
            }
        }
        if keep.is_empty() {
            return;
        }
        let mut lines = Vec::new();
        for (name, value) in declarations(&node.body) {
            if name == "color-scheme" {
                let v = value.to_lowercase();
                if v == "light" || v == "dark" {
                    lines.push(format!("  color-scheme: {v};"));
                } else {
                    self.drop("The value of color-scheme (use light or dark)".into());
                }
            } else if !self.request.tokens.contains(&name) {
                self.drop(format!(
                    "The property {} (a theme may only set design tokens)",
                    short(&name)
                ));
            } else if value.is_empty() || value.len() > 400 || UNSAFE_VALUE.is_match(&value) {
                self.drop(format!(
                    "The value of {name} (it has something other than a colour, size or font name)"
                ));
            } else {
                lines.push(format!("  {name}: {value};"));
            }
        }
        if !lines.is_empty() {
            out.push_str(&format!(
                "{} {{\n{}\n}}\n",
                keep.join(",\n"),
                lines.join("\n")
            ));
        }
    }

    fn font_face(&mut self, node: &Node, out: &mut String) {
        let mut family = String::new();
        let mut sources: Vec<String> = Vec::new();
        let mut other = Vec::new();
        for (name, value) in declarations(&node.body) {
            match name.as_str() {
                "font-family" => {
                    if !FAMILY.is_match(&value) {
                        self.drop("An @font-face with a font name OpenGlossa cannot use".into());
                        return;
                    }
                    family = value;
                }
                "src" => {
                    for part in split_outside(&value, b',') {
                        let p = part.trim();
                        if let Some(m) = URL.captures(p) {
                            let file = (1..=3)
                                .filter_map(|n| m.get(n))
                                .map(|g| g.as_str())
                                .find(|s| !s.is_empty())
                                .unwrap_or("");
                            self.asked.push(file.to_string());
                            if !self.request.fonts.contains(file) {
                                self.drop(format!(
                                    "A font file {} (only font files bundled in the theme may be used)",
                                    short(file)
                                ));
                                return;
                            }
                            sources.push(p.to_string());
                        } else if p.to_lowercase().starts_with("local(")
                            && !UNSAFE_VALUE.is_match(p)
                        {
                            sources.push(p.to_string());
                        } else {
                            self.drop(format!(
                                "A font source {} (only font files bundled in the theme may be used)",
                                short(p)
                            ));
                            return;
                        }
                    }
                }
                "font-weight" | "font-style" | "font-display" | "font-stretch" => {
                    if !UNSAFE_VALUE.is_match(&value) && value.len() < 40 {
                        other.push(format!("  {name}: {value};"));
                    }
                }
                "unicode-range" => {
                    if UNICODE_RANGE.is_match(&value) {
                        other.push(format!("  unicode-range: {value};"));
                    }
                }
                _ => self.drop(format!("The property {} in @font-face", short(&name))),
            }
        }
        if family.is_empty() || sources.is_empty() {
            self.drop("An @font-face with no font name or no file".into());
            return;
        }
        self.fonts += 1;
        if self.fonts > MAX_FONTS {
            self.drop(format!("More than {MAX_FONTS} fonts"));
            return;
        }
        out.push_str(&format!(
            "@font-face {{\n  font-family: {family};\n  src: {};\n{}\n}}\n",
            sources.join(", "),
            other.join("\n")
        ));
    }
}

/// Keeps only what a theme may do.
pub fn filter(request: &Request) -> Filtered {
    let mut f = Filter {
        request,
        dropped: Vec::new(),
        seen: HashSet::new(),
        asked: Vec::new(),
        fonts: 0,
    };
    let mut css = String::new();
    f.rules(split_top(&request.css), false, &mut css);
    Filtered {
        css: css.trim().to_string(),
        dropped: f.dropped,
        asked: f.asked,
    }
}
