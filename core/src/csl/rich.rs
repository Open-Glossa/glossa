//! The rendered-text tree the engine builds (text with font styling, quotes and display blocks)
//! and the three output forms made from it.
use super::punct::{self, Quotes};
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Default)]
pub struct Rich {
    pub text: String,
    pub kids: Vec<Rich>,
    /// font-style, font-weight, font-variant, text-decoration, vertical-align
    pub style: String,
    pub weight: String,
    pub variant: String,
    pub deco: String,
    pub valign: String,
    pub quote: bool,
    /// block, left-margin, right-inline, indent
    pub display: String,
    pub no_case: bool,
    pub no_decor: bool,
    /// internal marker: "names", "term", "affix"
    pub tag: &'static str,
    /// The first names rendered for an item (for subsequent-author-substitute).
    pub first_names: bool,
    /// On the holder of a name list: which of its kids are the names.
    pub name_parts: Vec<usize>,
}

pub fn leaf(s: impl Into<String>) -> Rich {
    Rich {
        text: s.into(),
        ..Rich::default()
    }
}

pub fn affix_leaf(s: &str) -> Rich {
    Rich {
        tag: "affix",
        ..leaf(s)
    }
}

pub fn node(kids: Vec<Rich>) -> Rich {
    Rich {
        kids,
        ..Rich::default()
    }
}

impl Rich {
    pub fn styled(&self) -> bool {
        !self.style.is_empty()
            || !self.weight.is_empty()
            || !self.variant.is_empty()
            || !self.deco.is_empty()
            || !self.valign.is_empty()
            || !self.display.is_empty()
            || self.no_decor
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.kids.iter().all(Rich::is_empty)
    }

    /// The text of a subtree with no quotes added.
    pub fn plain(&self) -> String {
        let mut b = String::new();
        self.write_plain(&mut b);
        b
    }

    pub fn write_plain(&self, b: &mut String) {
        b.push_str(&self.text);
        for k in &self.kids {
            k.write_plain(b);
        }
    }
}

pub fn all_empty(ns: &[Rich]) -> bool {
    ns.iter().all(Rich::is_empty)
}

pub fn plain_of(ns: &[Rich]) -> String {
    let mut b = String::new();
    for n in ns {
        n.write_plain(&mut b);
    }
    b
}

/// A stretch of text with one set of styling, the form exporters map from.
#[derive(Default, PartialEq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Run {
    pub text: String,
    pub italic: bool,
    pub bold: bool,
    pub small_caps: bool,
    pub underline: bool,
    #[serde(rename = "Super")]
    pub sup: bool,
    pub sub: bool,
    pub display: String,
}

/// Rendered text in the three forms callers need.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Output {
    pub text: String,
    #[serde(rename = "HTML")]
    pub html: String,
    pub runs: Vec<Run>,
}

impl Output {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct EffStyle {
    pub style: String,
    pub weight: String,
    pub variant: String,
    pub deco: String,
    pub valign: String,
}

#[derive(Default)]
pub struct Tok {
    /// 't' text, 'o' open, 'c' close
    pub kind: u8,
    pub s: String,
    pub quote_close: bool,
    pub quote_open: bool,
    pub affix: bool,
    pub eff: EffStyle,
    /// The display block an 'o' token opens.
    pub display: String,
}

pub fn text_tok(s: impl Into<String>) -> Tok {
    Tok {
        kind: b't',
        s: s.into(),
        ..Tok::default()
    }
}

struct Flattener<'a> {
    q: &'a Quotes,
    depth: usize,
    toks: Vec<Tok>,
    stack: Vec<EffStyle>,
}

impl Flattener<'_> {
    fn walk(&mut self, n: &Rich) {
        if n.quote {
            self.depth += 1;
            let open = if self.depth % 2 == 1 {
                &self.q.open
            } else {
                &self.q.open_inner
            };
            self.toks.push(Tok {
                quote_open: true,
                ..text_tok(open.clone())
            });
        }
        let mut closers = None;
        if n.styled() {
            let parent = self.stack.last().cloned().unwrap_or_default();
            let mut e = parent.clone();
            e.style = toggle(&n.style, &parent.style, "italic");
            e.weight = toggle(&n.weight, &parent.weight, "bold");
            e.variant = toggle(&n.variant, &parent.variant, "small-caps");
            if !n.deco.is_empty() {
                e.deco = n.deco.clone();
            }
            if !n.valign.is_empty() {
                e.valign = n.valign.clone();
            }
            self.stack.push(e.clone());
            let (open, close) = tags_for(n, &parent, &e);
            closers = Some(close);
            self.toks.push(Tok {
                kind: b'o',
                s: open,
                eff: e,
                display: n.display.clone(),
                ..Tok::default()
            });
        }
        if !n.text.is_empty() {
            self.toks.push(Tok {
                affix: n.tag == "affix",
                ..text_tok(n.text.clone())
            });
        }
        for k in &n.kids {
            self.walk(k);
        }
        if let Some(close) = closers {
            let e = self.stack.pop().unwrap_or_default();
            self.toks.push(Tok {
                kind: b'c',
                s: close,
                eff: e,
                ..Tok::default()
            });
        }
        if n.quote {
            let close = if self.depth % 2 == 1 {
                &self.q.close
            } else {
                &self.q.close_inner
            };
            self.toks.push(Tok {
                quote_close: true,
                ..text_tok(close.clone())
            });
            self.depth -= 1;
        }
    }
}

/// Applies a font value: setting the style that is already active turns it off.
fn toggle(v: &str, inherited: &str, on: &str) -> String {
    match v {
        "" => inherited,
        "normal" if inherited == on => "normal",
        "normal" => inherited,
        _ if v == on && inherited == on => "normal",
        _ => v,
    }
    .to_string()
}

pub fn finalize(root: &[Rich], q: &Quotes, punct_in_quote: bool) -> Output {
    let mut f = Flattener {
        q,
        depth: 0,
        toks: Vec::new(),
        stack: Vec::new(),
    };
    for n in root {
        f.walk(n);
    }
    let toks = punct::tidy(f.toks, q, punct_in_quote);
    Output {
        text: toks
            .iter()
            .filter(|t| t.kind == b't')
            .map(|t| t.s.as_str())
            .collect(),
        html: html_of(&toks),
        runs: runs_of(&toks),
    }
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&#38;")
        .replace('<', "&#60;")
        .replace('>', "&#62;")
}

/// The HTML that opens and closes a styled node. A font value only produces markup when it
/// changes what the surrounding text already has.
fn tags_for(n: &Rich, parent: &EffStyle, e: &EffStyle) -> (String, String) {
    let mut open = String::new();
    let mut close = String::new();
    let mut add = |o: String, c: &str| {
        open.push_str(&o);
        close.insert_str(0, c);
    };
    let span = |prop: &str, v: &str| format!("<span style=\"{prop}:{v};\">");
    if !n.display.is_empty() {
        add(format!("<div class=\"csl-{}\">", n.display), "</div>");
    }
    if e.style != parent.style {
        match e.style.as_str() {
            "italic" => add("<i>".into(), "</i>"),
            v @ ("oblique" | "normal") => add(span("font-style", v), "</span>"),
            _ => {}
        }
    }
    if e.weight != parent.weight {
        match e.weight.as_str() {
            "bold" => add("<b>".into(), "</b>"),
            v @ ("normal" | "light") => add(span("font-weight", v), "</span>"),
            _ => {}
        }
    }
    if e.variant != parent.variant {
        add(span("font-variant", &e.variant), "</span>");
    }
    if n.deco == "underline" {
        add(span("text-decoration", "underline"), "</span>");
    }
    match n.valign.as_str() {
        "sup" => add("<sup>".into(), "</sup>"),
        "sub" => add("<sub>".into(), "</sub>"),
        _ => {}
    }
    (open, close)
}

fn html_of(toks: &[Tok]) -> String {
    let mut b = String::new();
    for t in toks {
        match t.kind {
            b't' => sup_html(&esc_html(&t.s), &mut b),
            _ => b.push_str(&t.s),
        }
    }
    b
}

/// Turns superscript and subscript characters into <sup> and <sub> tags.
fn sup_html(s: &str, b: &mut String) {
    for r in s.chars() {
        if let Some(base) = script_base(r) {
            let tag = if ('\u{2080}'..='\u{209C}').contains(&r) {
                "sub"
            } else {
                "sup"
            };
            b.push_str(&format!("<{tag}>{base}</{tag}>"));
            continue;
        }
        b.push(r);
    }
}

/// The plain letter or digit behind a superscript or subscript character.
fn script_base(r: char) -> Option<String> {
    let script = matches!(r,
        '\u{AA}' | '\u{B2}' | '\u{B3}' | '\u{B9}' | '\u{BA}'
        | '\u{2B0}'..='\u{2B8}' | '\u{2E0}'..='\u{2E4}' | '\u{1D2C}'..='\u{1D6A}'
        | '\u{2070}'..='\u{209C}');
    if !script {
        return None;
    }
    let d: String = std::iter::once(r).nfkd().collect();
    (d != r.to_string()).then_some(d)
}

fn runs_of(toks: &[Tok]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut stack: Vec<&Tok> = Vec::new();
    for t in toks {
        match t.kind {
            b'o' => stack.push(t),
            b'c' => {
                stack.pop();
            }
            _ => {
                if t.s.is_empty() {
                    continue;
                }
                let e = stack.last().map(|t| t.eff.clone()).unwrap_or_default();
                let display = stack
                    .iter()
                    .rev()
                    .find(|t| !t.display.is_empty())
                    .map_or(String::new(), |t| t.display.clone());
                let r = Run {
                    text: t.s.clone(),
                    italic: e.style == "italic" || e.style == "oblique",
                    bold: e.weight == "bold",
                    small_caps: e.variant == "small-caps",
                    underline: e.deco == "underline",
                    sup: e.valign == "sup",
                    sub: e.valign == "sub",
                    display,
                };
                if let Some(p) = runs.last_mut()
                    && (
                        p.italic,
                        p.bold,
                        p.small_caps,
                        p.underline,
                        p.sup,
                        p.sub,
                        &p.display,
                    ) == (
                        r.italic,
                        r.bold,
                        r.small_caps,
                        r.underline,
                        r.sup,
                        r.sub,
                        &r.display,
                    )
                {
                    p.text.push_str(&r.text);
                    continue;
                }
                runs.push(r);
            }
        }
    }
    runs
}

/// Turns the inline HTML a field may carry (<i>, <b>, <sup>, <sub>, small-caps and no-case
/// spans) into nodes. Anything else is kept as text.
pub fn parse_markup(s: &str) -> Vec<Rich> {
    if !s.contains('<') {
        return vec![leaf(s)];
    }
    // The open nodes; the first is the root.
    let mut stack = vec![Rich::default()];
    let push = |stack: &mut Vec<Rich>, n: Rich| {
        if let Some(top) = stack.last_mut() {
            top.kids.push(n);
        }
    };
    let pop = |stack: &mut Vec<Rich>| {
        if let Some(n) = stack.pop() {
            push(stack, n);
        }
    };
    let mut s = s;
    while !s.is_empty() {
        let Some(i) = s.find('<') else {
            push(&mut stack, leaf(s));
            break;
        };
        if i > 0 {
            push(&mut stack, leaf(&s[..i]));
            s = &s[i..];
        }
        let Some(j) = s.find('>') else {
            push(&mut stack, leaf(s));
            break;
        };
        match markup_tag(&s[1..j]) {
            Some(Some(n)) => stack.push(n),
            Some(None) if stack.len() > 1 => pop(&mut stack),
            _ => push(&mut stack, leaf(&s[..=j])),
        }
        s = &s[j + 1..];
    }
    while stack.len() > 1 {
        pop(&mut stack);
    }
    stack.pop().map(|r| r.kids).unwrap_or_default()
}

/// None: not markup. Some(None): a closing tag. Some(Some(n)): an opening tag.
fn markup_tag(tag: &str) -> Option<Option<Rich>> {
    let t = tag.trim().to_lowercase();
    if let Some(rest) = t.strip_prefix('/') {
        return matches!(rest.trim(), "i" | "b" | "sup" | "sub" | "span" | "u" | "sc")
            .then_some(None);
    }
    let mut n = Rich::default();
    match t.as_str() {
        "i" => n.style = "italic".into(),
        "b" => n.weight = "bold".into(),
        "sup" => n.valign = "sup".into(),
        "sub" => n.valign = "sub".into(),
        "u" => n.deco = "underline".into(),
        "sc" => n.variant = "small-caps".into(),
        _ if t.starts_with("span") => {
            if t.contains("nocase") {
                n.no_case = true;
            } else if t.contains("nodecor") {
                n.style = "normal".into();
                n.weight = "normal".into();
                n.variant = "normal".into();
                n.no_case = true;
            } else if t.contains("small-caps") {
                n.variant = "small-caps".into();
            }
        }
        _ => return None,
    }
    Some(Some(n))
}
