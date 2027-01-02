//! Renders a layout for one item.
use super::chars::{atoi_or, contains_any, fields};
use super::disambig::DisState;
use super::item::Item;
use super::names::NamesCfg;
use super::processor::Processor;
use super::rich::{Rich, affix_leaf, all_empty, leaf, node, parse_markup};
use super::style::Section;
use super::text::{
    apply_case, format_number, format_pages, is_numeric, is_roman, split_range, strip_periods_node,
};
use super::xml::Node;
use std::collections::HashSet;

pub const POS_FIRST: i64 = 0;
pub const POS_SUBSEQUENT: i64 = 1;
pub const POS_IBID: i64 = 2;
pub const POS_IBID_LOCATOR: i64 = 3;

/// What a cite adds to rendering: locator, position and the like.
#[derive(Clone, Default)]
pub struct CiteCtx {
    pub locator: String,
    pub label: String,
    pub suppress_author: bool,
    pub position: i64,
    pub near_note: bool,
}

pub struct Renderer<'a> {
    pub p: &'a Processor,
    pub sec: &'a Section,
    pub bib: bool,
    pub item: &'a Item,
    pub cite: Option<CiteCtx>,
    pub dis: DisState,

    pub sort_mode: bool,
    pub suppressed: HashSet<String>,
    /// variables rendered, recorded for substitute
    pub track: Option<Vec<String>>,
    pub depth: usize,

    /// group suppression counters
    pub called: usize,
    pub non_empty: usize,
    pub cond_seen: usize,
    /// the year suffix has been put after a year
    pub suffix_done: bool,
    /// names settings a cs:names inside cs:substitute inherits
    pub sub_cfg: Option<NamesCfg<'a>>,

    /// the first names node rendered, as it was then
    pub first_names: Option<Rich>,
    /// the sort key being evaluated
    pub key_el: Option<&'a Node>,
}

/// Puts delim between the non-empty units.
pub fn join(units: Vec<Vec<Rich>>, delim: &str) -> Vec<Rich> {
    let mut out = Vec::new();
    let mut first = true;
    for u in units {
        if all_empty(&u) {
            continue;
        }
        if !first && !delim.is_empty() {
            out.push(leaf(delim));
        }
        out.extend(u);
        first = false;
    }
    out
}

pub fn font_value(v: &str) -> String {
    match v {
        "none" | "baseline" => String::new(),
        v => v.to_string(),
    }
}

/// Pads numeric values so they sort as numbers.
pub fn sort_number(val: &str) -> String {
    if is_numeric(val) && !contains_any(val, ",&-–") {
        let digits = val.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        if let Ok(n) = digits.parse::<i64>() {
            return pad_num(n);
        }
    }
    val.to_string()
}

pub fn pad_num(n: i64) -> String {
    let s = n.to_string();
    format!("{}{s}", "0".repeat(12usize.saturating_sub(s.len())))
}

fn first_page(s: &str) -> &str {
    s.split(['-', '–', ',', '&']).next().unwrap_or("").trim()
}

impl<'a> Renderer<'a> {
    pub fn new(p: &'a Processor, sec: &'a Section, bib: bool, item: &'a Item) -> Self {
        Renderer {
            p,
            sec,
            bib,
            item,
            cite: None,
            dis: DisState::default(),
            sort_mode: false,
            suppressed: HashSet::new(),
            track: None,
            depth: 0,
            called: 0,
            non_empty: 0,
            cond_seen: 0,
            suffix_done: false,
            sub_cfg: None,
            first_names: None,
            key_el: None,
        }
    }

    pub fn term(&self, name: &str, form: &str, plural: bool) -> String {
        self.p.loc.lookup(name, form, plural).unwrap_or("").into()
    }

    /// The section's layout children.
    pub fn layout(&mut self) -> Vec<Rich> {
        let sec: &'a Section = self.sec;
        sec.layout
            .as_ref()
            .map_or_else(Vec::new, |l| self.children(l))
    }

    pub fn children(&mut self, n: &'a Node) -> Vec<Rich> {
        let mut out = Vec::new();
        for k in &n.kids {
            out.extend(self.render(k));
        }
        out
    }

    pub fn render(&mut self, n: &'a Node) -> Vec<Rich> {
        match n.name.as_str() {
            "text" => self.text(n),
            "number" => self.number(n),
            "label" => self.label(n),
            "date" => self.date(n),
            "names" => {
                let inherited = self.sub_cfg;
                self.names(n, inherited)
            }
            "group" => self.group(n),
            "choose" => self.choose(n),
            _ => Vec::new(),
        }
    }

    /// Runs f with fresh group counters. None when it asked for variables and all were empty.
    fn counted<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> Option<T> {
        let (c0, n0) = (self.called, self.non_empty);
        (self.called, self.non_empty) = (0, 0);
        let out = f(self);
        let (called, non) = (self.called, self.non_empty);
        (self.called, self.non_empty) = (c0 + called, n0);
        if called > 0 && non == 0 {
            return None;
        }
        self.non_empty += non;
        Some(out)
    }

    fn group(&mut self, n: &'a Node) -> Vec<Rich> {
        let units = self.counted(|r| {
            let mut units = Vec::new();
            for k in &n.kids {
                units.extend(r.units(k));
            }
            units
        });
        match units {
            Some(u) => self.wrap(n, join(u, n.a("delimiter"))),
            None => Vec::new(),
        }
    }

    /// Applies text-case, font, quotes, display and affixes of element n to its content.
    pub fn wrap(&self, n: &Node, content: Vec<Rich>) -> Vec<Rich> {
        if all_empty(&content) {
            return Vec::new();
        }
        let mut wrapped = node(content);
        let tc = n.a("text-case");
        if !tc.is_empty() && !self.sort_mode {
            apply_case(&mut wrapped, tc, self.english());
        }
        if n.a("strip-periods") == "true" {
            strip_periods_node(&mut wrapped);
        }
        wrapped.style = font_value(n.a("font-style"));
        wrapped.weight = font_value(n.a("font-weight"));
        wrapped.variant = font_value(n.a("font-variant"));
        wrapped.deco = font_value(n.a("text-decoration"));
        wrapped.valign = font_value(n.a("vertical-align"));
        wrapped.quote = n.a("quotes") == "true";
        wrapped.display = n.a("display").into();
        let (pre, suf) = (n.a("prefix"), n.a("suffix"));
        if !wrapped.styled() && !wrapped.quote && pre.is_empty() && suf.is_empty() {
            return wrapped.kids;
        }
        let mut out = Vec::new();
        if !pre.is_empty() {
            out.push(affix_leaf(pre));
        }
        out.push(wrapped);
        if !suf.is_empty() {
            out.push(affix_leaf(suf));
        }
        out
    }

    fn english(&self) -> bool {
        let mut lang = self.item.var("language");
        if lang.is_empty() {
            lang = &self.p.loc.lang;
        }
        lang.is_empty() || lang.to_lowercase().starts_with("en")
    }

    // ---- text ----

    fn text(&mut self, n: &'a Node) -> Vec<Rich> {
        let content = if n.has("variable") {
            self.text_variable(n)
        } else if n.has("macro") {
            self.macro_(n.a("macro"))
        } else if n.has("term") {
            self.term_text(n)
        } else if n.has("value") {
            parse_markup(n.a("value"))
        } else {
            Vec::new()
        };
        self.wrap(n, content)
    }

    pub fn macro_(&mut self, name: &str) -> Vec<Rich> {
        let p: &'a Processor = self.p;
        let Some(m) = p.style.macros.get(name) else {
            return Vec::new();
        };
        // The second limit stops a style whose macros call each other many times each.
        if self.depth > 40 {
            return Vec::new();
        }
        self.depth += 1;
        let out = self.counted(|r| r.children(m));
        self.depth -= 1;
        out.unwrap_or_default()
    }

    fn term_text(&self, n: &Node) -> Vec<Rich> {
        let plural = n.a("plural") == "true";
        let Some(s) = self.p.loc.lookup(n.a("term"), n.a("form"), plural) else {
            return Vec::new();
        };
        if s.contains('<') {
            return parse_markup(s);
        }
        vec![Rich {
            tag: "term",
            ..leaf(s)
        }]
    }

    pub fn note(&mut self, v: &str) {
        if let Some(t) = &mut self.track {
            t.push(v.to_string());
        }
    }

    /// cs:text variable=
    fn text_variable(&mut self, n: &Node) -> Vec<Rich> {
        let v = n.a("variable");
        self.called += 1;
        if self.suppressed.contains(v) {
            return Vec::new();
        }
        let val = self.variable(v, n.a("form"));
        if val.is_empty() {
            return Vec::new();
        }
        self.non_empty += 1;
        self.note(v);
        if self.sort_mode {
            return vec![leaf(sort_number(&val))];
        }
        match v {
            "page" | "locator" => {
                let delim = self.term("page-range-delimiter", "long", false);
                vec![leaf(format_pages(&val, self.range_format(), &delim))]
            }
            "citation-number"
            | "year-suffix"
            | "page-first"
            | "first-reference-note-number"
            | "citation-label" => vec![leaf(val)],
            _ => parse_markup(&val),
        }
    }

    fn range_format(&self) -> &str {
        match self.sec.node.a("page-range-format") {
            "" => self.p.style.opt("page-range-format"),
            v => v,
        }
    }

    /// The text of a text or number variable, including the special ones.
    pub fn variable(&self, v: &str, form: &str) -> String {
        match v {
            "locator" => self
                .cite
                .as_ref()
                .map_or(String::new(), |c| c.locator.clone()),
            "citation-number" => self.p.citation_number(&self.item.id),
            "year-suffix" => self.dis.year_suffix.clone(),
            "first-reference-note-number" => {
                if self.cite.as_ref().is_some_and(|c| c.position == POS_FIRST) {
                    String::new()
                } else {
                    self.p.first_note_str(&self.item.id)
                }
            }
            "citation-label" => self.p.citation_label(self.item) + &self.dis.year_suffix,
            "page-first" => first_page(self.item.var("page")).into(),
            _ => {
                if matches!(v, "title" | "container-title") && form == "short" {
                    let s = self.item.var(&format!("{v}-short"));
                    if !s.is_empty() {
                        return s.into();
                    }
                }
                self.item.var(v).into()
            }
        }
    }

    // ---- number and label ----

    fn number(&mut self, n: &Node) -> Vec<Rich> {
        let v = n.a("variable");
        self.called += 1;
        if self.suppressed.contains(v) {
            return Vec::new();
        }
        let mut val = self.variable(v, "");
        if val.is_empty() {
            return Vec::new();
        }
        self.non_empty += 1;
        self.note(v);
        if self.sort_mode {
            return vec![leaf(sort_number(&val))];
        }
        if v == "page" {
            let delim = self.term("page-range-delimiter", "long", false);
            val = format_pages(&val, self.range_format(), &delim);
        }
        let loc = &self.p.loc;
        let out = format_number(loc, &val, n.a("form"), loc.gender_of(v));
        self.wrap(n, vec![leaf(out)])
    }

    fn label(&mut self, n: &Node) -> Vec<Rich> {
        let v = n.a("variable");
        let (name, val) = if v == "locator" {
            match &self.cite {
                Some(c) if !c.locator.is_empty() => (label_of(c).to_string(), c.locator.clone()),
                _ => return Vec::new(),
            }
        } else {
            let val = self.variable(v, "");
            if val.is_empty() || self.suppressed.contains(v) {
                return Vec::new();
            }
            (v.to_string(), val)
        };
        self.called += 1;
        self.non_empty += 1;
        if self.sort_mode {
            return Vec::new();
        }
        let plural = label_plural(n.a("plural"), v, &val);
        match self.p.loc.lookup(&name, n.a("form"), plural) {
            Some(s) if !s.is_empty() => self.wrap(n, vec![leaf(s)]),
            _ => Vec::new(),
        }
    }

    // ---- choose ----

    fn choose(&mut self, n: &'a Node) -> Vec<Rich> {
        match self.pick(n) {
            Some(b) => self.children(b),
            None => Vec::new(),
        }
    }

    /// The branch of a cs:choose to render.
    fn pick(&mut self, n: &'a Node) -> Option<&'a Node> {
        for b in &n.kids {
            match b.name.as_str() {
                "if" | "else-if" if self.test(b) => return Some(b),
                "else" => return Some(b),
                _ => {}
            }
        }
        None
    }

    /// An element as the units a group delimits. A cs:choose is transparent: what its chosen
    /// branch renders counts as the group's own children.
    pub fn units(&mut self, n: &'a Node) -> Vec<Vec<Rich>> {
        if n.name != "choose" {
            return vec![self.render(n)];
        }
        let mut out = Vec::new();
        if let Some(b) = self.pick(n) {
            for k in &b.kids {
                out.extend(self.units(k));
            }
        }
        out
    }

    fn test(&mut self, b: &Node) -> bool {
        let mut results = Vec::new();
        for v in fields(b.a("type")) {
            results.push(self.item.kind == v);
        }
        for v in fields(b.a("variable")) {
            results.push(self.has_variable(v));
        }
        for v in fields(b.a("is-numeric")) {
            results.push(is_numeric(&self.variable(v, "")));
        }
        for v in fields(b.a("is-uncertain-date")) {
            results.push(self.item.dates.get(v).is_some_and(|d| d.circa));
        }
        for v in fields(b.a("locator")) {
            results.push(
                self.cite
                    .as_ref()
                    .is_some_and(|c| !c.locator.is_empty() && label_of(c) == v),
            );
        }
        for v in fields(b.a("position")) {
            results.push(self.has_position(v));
        }
        for v in fields(b.a("disambiguate")) {
            let sat = self.cond_seen < self.dis.cond_level;
            self.cond_seen += 1;
            results.push((v == "true") == sat);
        }
        if results.is_empty() {
            return true;
        }
        match b.a("match") {
            "any" => results.contains(&true),
            "none" => !results.contains(&true),
            _ => !results.contains(&false),
        }
    }

    fn has_position(&self, v: &str) -> bool {
        let Some(c) = &self.cite else { return false };
        if self.bib {
            return false;
        }
        match v {
            "first" => c.position == POS_FIRST,
            "subsequent" => c.position >= POS_SUBSEQUENT,
            "ibid" => c.position >= POS_IBID,
            "ibid-with-locator" => c.position == POS_IBID_LOCATOR,
            "near-note" => c.near_note,
            _ => false,
        }
    }

    fn has_variable(&self, v: &str) -> bool {
        match v {
            "locator" => self.cite.as_ref().is_some_and(|c| !c.locator.is_empty()),
            "citation-number"
            | "year-suffix"
            | "first-reference-note-number"
            | "page-first"
            | "citation-label" => !self.variable(v, "").is_empty(),
            _ => {
                if let Some(ns) = self.item.names.get(v) {
                    !ns.is_empty()
                } else if let Some(d) = self.item.dates.get(v) {
                    !d.is_empty()
                } else {
                    !self.item.var(v).is_empty()
                }
            }
        }
    }
}

fn label_of(c: &CiteCtx) -> &str {
    if c.label.is_empty() { "page" } else { &c.label }
}

fn label_plural(mode: &str, v: &str, val: &str) -> bool {
    match mode {
        "always" => return true,
        "never" => return false,
        _ => {}
    }
    if matches!(v, "number-of-pages" | "number-of-volumes") {
        return atoi_or(val, 0) > 1;
    }
    let words = val.contains(" and ") || val.contains(" et ");
    if !contains_any(val, "-–,&") && !words {
        return false;
    }
    if words {
        return true;
    }
    if let Some((a, b)) = split_range(val)
        && is_roman(a)
        && is_roman(b)
    {
        return true;
    }
    is_numeric(val)
}
