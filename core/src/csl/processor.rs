use super::chars::atoi_or;
use super::disambig::{self, DisState, find_first_names_mut};
use super::eval::{
    CiteCtx, POS_IBID, POS_IBID_LOCATOR, POS_SUBSEQUENT, Renderer, font_value, join,
};
use super::item::Item;
use super::locale::Locales;
use super::punct::Quotes;
use super::rich::{Output, Rich, affix_leaf, all_empty, finalize, leaf, node, parse_markup};
use super::style::{Section, Style};
use super::text::upper_first;
use super::xml::Node;
use icu_collator::CollatorBorrowed;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// One cited source inside a cluster.
#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct CiteItem {
    #[serde(rename = "ID")]
    pub id: String,
    pub locator: String,
    /// a locator term: page, chapter, verse, section ...
    pub label: String,
    pub prefix: String,
    pub suffix: String,
    pub suppress_author: bool,
    /// Forces a position (0 first, 1 subsequent, 2 ibid, 3 ibid-with-locator).
    pub position: Option<i64>,
    pub near_note: Option<bool>,
}

/// One citation: the cites that appear together (in one footnote or one pair of brackets).
#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Cluster {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(deserialize_with = "null_as_empty")]
    pub items: Vec<CiteItem>,
    /// The footnote number of a note style. Zero means the next number in order.
    pub note_index: i64,
}

fn null_as_empty<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<CiteItem>, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

/// A rendered cluster.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Citation {
    #[serde(rename = "ClusterID")]
    pub cluster_id: String,
    /// zero for in-text styles
    pub note_number: i64,
    pub output: Output,
    /// first, subsequent, ibid, ibid-with-locator, one per cite
    pub positions: Vec<&'static str>,
}

/// One rendered bibliography entry.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Entry {
    #[serde(rename = "ID")]
    pub id: String,
    pub output: Output,
}

#[derive(Clone, Copy, Default)]
pub struct CiteState {
    pub position: i64,
    near: bool,
}

pub struct RenderedCite {
    /// where the cite is in its cluster
    pub idx: usize,
    pub nodes: Vec<Rich>,
    pub id: String,
    pub number: i64,
    pub has_affix: bool,
    pub auth_key: String,
    pub suffix: String,
    prefix_text: String,
    suffix_text: String,
}

/// Renders citations and a bibliography for a style, locales and a set of items.
pub struct Processor {
    pub style: Arc<Style>,
    pub loc: super::locale::Locale,
    pub items: HashMap<String, Item>,
    /// registered without citing
    extra: Vec<String>,
    clusters: Vec<Cluster>,
    no_positions: bool,

    // computed by prepare
    /// registry order: citation order, then registered
    pub order: Vec<String>,
    numbers: HashMap<String, usize>,
    first_note: HashMap<String, i64>,
    notes: Vec<i64>,
    pub positions: Vec<Vec<CiteState>>,
    pub dis: HashMap<String, DisState>,
    pub collator: CollatorBorrowed<'static>,
}

pub fn label_default(loc: &str, label: &str) -> String {
    if !loc.is_empty() && label.is_empty() {
        "page".into()
    } else {
        label.into()
    }
}

impl Processor {
    /// style must be independent (a dependent one takes its parent with Style::with_parent).
    /// lang, when empty, is the style's default locale. no_positions makes every cite "first"
    /// unless it says otherwise, for the CSL test suite's CITATION-ITEMS fixtures.
    pub fn new(
        style: Arc<Style>,
        locales: &Locales,
        items: Vec<Item>,
        lang: &str,
        no_positions: bool,
    ) -> Result<Processor, String> {
        if style.dependent {
            return Err(
                "csl: need an independent style (resolve the parent with WithParent)".into(),
            );
        }
        let lang = if lang.is_empty() {
            style.default_locale()
        } else {
            lang
        };
        Ok(Processor {
            loc: locales.resolve(lang, &style.locales),
            style,
            items: items.into_iter().map(|i| (i.id.clone(), i)).collect(),
            extra: Vec::new(),
            clusters: Vec::new(),
            no_positions,
            order: Vec::new(),
            numbers: HashMap::new(),
            first_note: HashMap::new(),
            notes: Vec::new(),
            positions: Vec::new(),
            dis: HashMap::new(),
            collator: super::sorting::new_collator()?,
        })
    }

    /// Puts items in the bibliography (and in disambiguation) without citing them.
    pub fn register(&mut self, ids: impl IntoIterator<Item = String>) {
        self.extra.extend(ids);
    }

    /// Appends a cluster in document order.
    pub fn add_cluster(&mut self, c: Cluster) -> Result<(), String> {
        for ci in &c.items {
            if !self.items.contains_key(&ci.id) {
                return Err(format!("csl: cite of unknown item {:?}", ci.id));
            }
        }
        self.clusters.push(c);
        Ok(())
    }

    /// Renders every cluster in document order.
    pub fn citations(&mut self) -> Vec<Citation> {
        self.prepare();
        (0..self.clusters.len())
            .map(|i| self.render_cluster(i))
            .collect()
    }

    /// The bibliography of every cited and registered item, limited to `only` when given.
    pub fn bibliography(&mut self, only: Option<&HashSet<String>>) -> Vec<Entry> {
        if !self.style.has_bibliography() {
            return Vec::new();
        }
        self.prepare();
        let Some(sec) = &self.style.bibliography else {
            return Vec::new();
        };
        let mut ids = Vec::new();
        let mut nodes = Vec::new();
        for id in self.bib_order() {
            let Some(item) = self.items.get(&id) else {
                continue;
            };
            if only.is_some_and(|o| !o.contains(&id)) {
                continue;
            }
            let mut r = Renderer::new(self, sec, true, item);
            r.dis = self.dis_for(&id);
            let mut n = self.bib_entry_node(&mut r);
            // A first-names node that did not reach the entry still counts as the previous names.
            let lost = match find_first_names_mut(&mut n) {
                Some(_) => None,
                None => r.first_names.take(),
            };
            nodes.push((n, lost));
            ids.push(id);
        }
        substitute_authors(sec, &mut nodes);
        let aligned = sec.node.has("second-field-align");
        let mut out = Vec::new();
        for (id, (n, _)) in ids.into_iter().zip(nodes) {
            let mut output = self.finish(&[n]);
            if output.is_empty() {
                continue;
            }
            if aligned {
                output.html = format!("\n    {}\n  ", output.html);
            }
            out.push(Entry { id, output });
        }
        out
    }

    /// Tidies quotes and punctuation and produces the three output forms.
    fn finish(&self, root: &[Rich]) -> Output {
        let term = |n: &str| self.loc.term(n).to_string();
        let q = Quotes {
            open: term("open-quote"),
            close: term("close-quote"),
            open_inner: term("open-inner-quote"),
            close_inner: term("close-inner-quote"),
        };
        finalize(root, &q, self.loc.option("punctuation-in-quote") == "true")
    }

    // ---- preparation: order, numbers, positions, disambiguation ----

    fn prepare(&mut self) {
        let mut seen = HashSet::new();
        let cited = self.clusters.iter().flat_map(|c| &c.items).map(|c| &c.id);
        self.order = cited
            .chain(&self.extra)
            .filter(|id| self.items.contains_key(*id) && seen.insert(*id))
            .cloned()
            .collect();
        self.compute_notes();
        self.compute_positions();
        // A sort key may ask for the numbers of the run before.
        self.numbers = HashMap::new();
        self.dis = HashMap::new();
        self.numbers = self.bib_order().into_iter().zip(1..).collect();
        self.disambiguate();
    }

    fn compute_notes(&mut self) {
        let note = self.style.is_note();
        let mut next = 0;
        self.notes = self
            .clusters
            .iter()
            .map(|c| {
                if !note {
                    0
                } else if c.note_index > 0 {
                    next = next.max(c.note_index);
                    c.note_index
                } else {
                    next += 1;
                    next
                }
            })
            .collect();
    }

    fn near_distance(&self) -> i64 {
        let v = self
            .style
            .citation
            .as_ref()
            .map_or("", |c| c.node.a("near-note-distance"));
        atoi_or(v, 5)
    }

    fn compute_positions(&mut self) {
        struct Prev<'a> {
            id: &'a str,
            locator: &'a str,
            label: String,
            cluster: usize,
            note: i64,
            cluster_size: usize,
        }
        let near = self.near_distance();
        let is_note = self.style.is_note();
        let mut first_note = HashMap::new();
        let mut last_note: HashMap<&str, i64> = HashMap::new();
        let mut positions = Vec::with_capacity(self.clusters.len());
        let mut prev: Option<Prev> = None;
        for (ci, c) in self.clusters.iter().enumerate() {
            let note = self.notes[ci];
            let mut states = Vec::with_capacity(c.items.len());
            for it in &c.items {
                let mut st = CiteState::default();
                if let Some(&d) = last_note.get(it.id.as_str())
                    && !self.no_positions
                {
                    st.position = POS_SUBSEQUENT;
                    if let Some(p) = prev.as_ref().filter(|p| {
                        p.id == it.id
                            && self.ibid_eligible(p.cluster == ci, p.cluster_size, p.note, note)
                    }) {
                        st.position = ibid_position(it, p.locator, &p.label);
                    }
                    st.near = is_note && note.saturating_sub(d) <= near;
                }
                if let Some(p) = it.position {
                    st.position = p;
                }
                if let Some(n) = it.near_note {
                    st.near = n;
                }
                states.push(st);
                last_note.insert(&it.id, note);
                first_note.entry(it.id.clone()).or_insert(note);
                prev = Some(Prev {
                    id: &it.id,
                    locator: &it.locator,
                    label: label_default(&it.locator, &it.label),
                    cluster: ci,
                    note,
                    cluster_size: c.items.len(),
                });
            }
            positions.push(states);
        }
        self.positions = positions;
        self.first_note = first_note;
    }

    fn ibid_eligible(
        &self,
        same_cluster: bool,
        prev_size: usize,
        prev_note: i64,
        note: i64,
    ) -> bool {
        if same_cluster {
            return true;
        }
        if prev_size != 1 {
            return false;
        }
        !(self.style.is_note() && note != prev_note && note != prev_note.saturating_add(1))
    }

    pub fn citation_number(&self, id: &str) -> String {
        self.numbers.get(id).map_or(String::new(), usize::to_string)
    }

    pub fn first_note_str(&self, id: &str) -> String {
        match self.first_note.get(id) {
            Some(&n) if n > 0 => n.to_string(),
            _ => String::new(),
        }
    }

    pub fn dis_for(&self, id: &str) -> DisState {
        self.dis.get(id).cloned().unwrap_or_default()
    }

    // ---- rendering a cluster ----

    pub fn render_cite(&self, ci: usize, ii: usize, suppress_author: bool) -> RenderedCite {
        let it = &self.clusters[ci].items[ii];
        let mut rc = RenderedCite {
            idx: ii,
            nodes: Vec::new(),
            id: it.id.clone(),
            number: atoi_or(&self.citation_number(&it.id), 0),
            has_affix: !it.prefix.is_empty() || !it.suffix.is_empty() || !it.locator.is_empty(),
            auth_key: String::new(),
            suffix: String::new(),
            prefix_text: it.prefix.clone(),
            suffix_text: it.suffix.clone(),
        };
        let (Some(sec), Some(item)) = (&self.style.citation, self.items.get(&it.id)) else {
            return rc;
        };
        let mut r = Renderer::new(self, sec, false, item);
        let st = self.positions[ci][ii];
        r.cite = Some(CiteCtx {
            locator: it.locator.clone(),
            label: label_default(&it.locator, &it.label),
            suppress_author: it.suppress_author || suppress_author,
            position: st.position,
            near_note: st.near,
        });
        r.dis = self.dis_for(&it.id);
        let mut nodes = r.layout();
        if self.style.is_note() && (ii == 0 || !it.prefix.trim().is_empty()) {
            capitalize_leading_term(&mut nodes, &it.prefix);
        }
        rc.auth_key = first_names_text_untrimmed(&nodes, r.first_names.as_ref());
        rc.suffix = r.dis.year_suffix.clone();
        if !nodes.is_empty() && !all_empty(&nodes) {
            let mut u = Vec::new();
            if !it.prefix.is_empty() {
                u.extend(tag_affix(parse_markup(&spaced_prefix(&it.prefix))));
            }
            u.append(&mut nodes);
            if !it.suffix.is_empty() {
                u.extend(tag_affix(parse_markup(&spaced_suffix(&it.suffix))));
            }
            nodes = u;
        }
        if all_empty(&nodes) {
            nodes = vec![leaf("[CSL STYLE ERROR: reference with no printed form.]")];
        }
        rc.nodes = nodes;
        rc
    }

    fn render_cluster(&self, ci: usize) -> Citation {
        let cl = &self.clusters[ci];
        let lay = self.style.citation.as_ref().and_then(|c| c.layout.as_ref());
        let mut cites: Vec<Option<RenderedCite>> = (0..cl.items.len())
            .map(|i| Some(self.render_cite(ci, i, false)))
            .collect();
        let sorted: Vec<RenderedCite> = self
            .sort_cites(ci, cl)
            .into_iter()
            .filter_map(|i| cites[i].take())
            .filter(|c| !all_empty(&c.nodes))
            .collect();
        let units = self.collapse(ci, &sorted);
        let delim = lay.map_or("", |l| l.a("delimiter"));
        let body = if units.len() == sorted.len() {
            join_cites(units, delim, &sorted)
        } else {
            join(units, delim)
        };
        let wrapped = lay.map_or_else(Vec::new, |l| wrap_layout(l, node(body)));
        Citation {
            cluster_id: cl.id.clone(),
            note_number: self.notes[ci],
            output: self.finish(&wrapped),
            positions: self.positions[ci]
                .iter()
                .map(|st| position_name(st.position))
                .collect(),
        }
    }

    /// One bibliography entry. With second-field-align the first field goes in a left-margin
    /// block and the rest in a right-inline block.
    fn bib_entry_node<'a>(&'a self, r: &mut Renderer<'a>) -> Rich {
        let sec: &'a Section = r.sec;
        let Some(layout) = &sec.layout else {
            return Rich::default();
        };
        if !sec.node.has("second-field-align") {
            let body = r.layout();
            return node(wrap_layout(layout, node(body)));
        }
        let mut first = Vec::new();
        let mut rest = Vec::new();
        let mut found = false;
        for k in &layout.kids {
            for u in r.units(k) {
                if !found && !all_empty(&u) {
                    first = u;
                    found = true;
                    continue;
                }
                rest.push(u);
            }
        }
        let left = Rich {
            display: "left-margin".into(),
            ..node(first)
        };
        let right = Rich {
            display: "right-inline".into(),
            ..node(wrap_layout(layout, node(join(rest, ""))))
        };
        node(vec![left, right])
    }

    pub fn c_opt(&self, key: &str) -> &str {
        match self
            .style
            .citation
            .as_ref()
            .and_then(|c| c.node.attr.get(key))
        {
            Some(v) => v,
            None => self.style.opt(key),
        }
    }

    pub fn disamb_rule(&self) -> &str {
        match self.c_opt("givenname-disambiguation-rule") {
            "" => "all-names-with-initials",
            v => v,
        }
    }

    pub fn citation_label(&self, it: &Item) -> String {
        let label = it.var("citation-label");
        if !label.is_empty() {
            return label.into();
        }
        let names = ["author", "editor", "translator"]
            .iter()
            .map(|v| it.names(v))
            .find(|n| !n.is_empty())
            .unwrap_or(&[]);
        let each = match names.len() {
            0 => 0,
            1 => 4,
            2 => 2,
            _ => 1,
        };
        let mut s: String = names
            .iter()
            .take(4)
            .flat_map(|n| n.family.chars().take(each))
            .collect();
        if let Some(d) = it.dates.get("issued").filter(|d| d.y != 0) {
            s.push_str(&format!("{:02}", d.y.rem_euclid(100)));
        }
        s
    }
}

fn first_names_text_untrimmed(nodes: &[Rich], as_rendered: Option<&Rich>) -> String {
    fn find(n: &Rich) -> Option<&Rich> {
        if n.first_names {
            return Some(n);
        }
        n.kids.iter().find_map(find)
    }
    nodes
        .iter()
        .find_map(find)
        .or(as_rendered)
        .map_or(String::new(), Rich::plain)
}

/// subsequent-author-substitute, on each entry's first names.
fn substitute_authors(sec: &Section, nodes: &mut [(Rich, Option<Rich>)]) {
    let Some(sub) = sec.node.attr.get("subsequent-author-substitute") else {
        return;
    };
    let rule = match sec.node.a("subsequent-author-substitute-rule") {
        "" => "complete-all",
        r => r,
    };
    let mut prev = None;
    for (n, lost) in nodes {
        let Some(cur) = find_first_names_mut(n).or(lost.as_mut()) else {
            prev = None;
            continue;
        };
        let snap = disambig::snapshot(cur);
        if let Some(p) = &prev {
            disambig::substitute(cur, &snap, p, sub, rule);
        }
        prev = Some(snap);
    }
}

fn ibid_position(it: &CiteItem, prev_locator: &str, prev_label: &str) -> i64 {
    let label = label_default(&it.locator, &it.label);
    if it.locator.is_empty() && prev_locator.is_empty() {
        POS_IBID
    } else if it.locator.is_empty() {
        POS_SUBSEQUENT
    } else if prev_locator.is_empty() || prev_locator != it.locator || prev_label != label {
        POS_IBID_LOCATOR
    } else {
        POS_IBID
    }
}

fn position_name(n: i64) -> &'static str {
    match n {
        1 => "subsequent",
        2 => "ibid",
        3 => "ibid-with-locator",
        _ => "first",
    }
}

/// A cite prefix ends in a space unless it already does.
fn spaced_prefix(s: &str) -> String {
    if s.ends_with([' ', '\u{a0}']) {
        s.into()
    } else {
        format!("{s} ")
    }
}

/// A cite suffix starts with a space unless the punctuation does not need one.
fn spaced_suffix(s: &str) -> String {
    if s.is_empty() || s.starts_with([' ', ',', '.', ';', ':', '!', '?', ')', ']']) {
        s.into()
    } else {
        format!(" {s}")
    }
}

/// Applies the layout element's own affixes and font to the whole citation.
fn wrap_layout(lay: &Node, mut n: Rich) -> Vec<Rich> {
    if n.is_empty() {
        return Vec::new();
    }
    let (pre, suf) = (lay.a("prefix"), lay.a("suffix"));
    if !pre.is_empty() {
        n.kids.insert(0, affix_leaf(pre));
    }
    if !suf.is_empty() {
        n.kids.push(affix_leaf(suf));
    }
    n.style = font_value(lay.a("font-style"));
    n.weight = font_value(lay.a("font-weight"));
    n.variant = font_value(lay.a("font-variant"));
    n.deco = font_value(lay.a("text-decoration"));
    n.valign = font_value(lay.a("vertical-align"));
    vec![n]
}

/// Marks the text of a cite prefix or suffix, which is the writer's own punctuation.
fn tag_affix(mut ns: Vec<Rich>) -> Vec<Rich> {
    fn mark(n: &mut Rich) {
        if !n.text.is_empty() {
            n.tag = "affix";
        }
        n.kids.iter_mut().for_each(mark);
    }
    ns.iter_mut().for_each(mark);
    ns
}

/// Capitalises a term that starts a cite, or follows a prefix that ends a sentence
/// ("Ibid." not "ibid.").
fn capitalize_leading_term(nodes: &mut [Rich], prefix: &str) {
    fn first_leaf(nodes: &mut [Rich]) -> Option<&mut Rich> {
        for n in nodes {
            if !n.text.is_empty() {
                return Some(n);
            }
            if let Some(l) = first_leaf(&mut n.kids) {
                return Some(l);
            }
        }
        None
    }
    let s = prefix.trim_end_matches([' ', '\u{a0}', '"', '\'', '”', '’', ')', ']']);
    if !(s.is_empty() || s.ends_with(['.', '!', '?'])) {
        return;
    }
    if let Some(l) = first_leaf(nodes).filter(|l| l.tag == "term") {
        l.text = upper_first(&l.text);
    }
}

/// Joins the cites with the layout delimiter, leaving the delimiter out where a cite's own prefix
/// or suffix punctuation already separates it from its neighbour.
fn join_cites(units: Vec<Vec<Rich>>, delim: &str, cites: &[RenderedCite]) -> Vec<Rich> {
    let mut out = Vec::new();
    let mut first = true;
    let mut prev_suffix = "";
    for (u, c) in units.into_iter().zip(cites) {
        if all_empty(&u) {
            continue;
        }
        if !first && !delim.is_empty() {
            let mut d = delim;
            if c.prefix_text.trim().starts_with([',', ';', ':', '.']) {
                d = "";
            } else if prev_suffix.ends_with([',', ';', ':', '.', '!', '?']) {
                d = d.trim_start_matches([',', ';', ':', '.']);
            }
            if !d.is_empty() {
                out.push(leaf(d));
            }
        }
        out.extend(u);
        first = false;
        prev_suffix = c.suffix_text.trim();
    }
    out
}
