//! Disambiguation, subsequent-author-substitute and citation collapsing.
use super::chars::atoi_or;
use super::eval::{CiteCtx, Renderer};
use super::item::{Item, Name};
use super::names::name_key;
use super::processor::{Processor, RenderedCite};
use super::rich::{Rich, leaf, plain_of};
use super::style::opt_bool;
use std::collections::{BTreeMap, HashMap, HashSet};

/// How far disambiguation has gone for one item.
#[derive(Clone, Default)]
pub struct DisState {
    /// names added beyond et-al-use-first
    pub extra_names: usize,
    /// per name: 1 initials (or full when the style has no initials), 2 full given name
    pub given: HashMap<String, u8>,
    pub year_suffix: String,
    /// how many cs:if disambiguate="true" tests are satisfied
    pub cond_level: usize,
}

/// The list of names an item is compared on: its author, or else the first names variable it has.
fn first_name_list(it: &Item) -> &[Name] {
    let author = it.names("author");
    if !author.is_empty() {
        return author;
    }
    it.names
        .values()
        .find(|l| !l.is_empty())
        .map_or(&[], Vec::as_slice)
}

fn initial_of(g: &str) -> String {
    g.trim().chars().take(1).collect()
}

impl Processor {
    fn dis_mut(&mut self, id: &str) -> &mut DisState {
        self.dis.entry(id.to_string()).or_default()
    }

    /// How an item reads as a cite, for comparing with others: its first cite, no locator, in the
    /// current disambiguation state. With names_only it is just the first names.
    fn dis_key(&self, id: &str, names_only: bool) -> String {
        let (Some(sec), Some(item)) = (&self.style.citation, self.items.get(id)) else {
            return String::new();
        };
        let mut r = Renderer::new(self, sec, false, item);
        r.cite = Some(CiteCtx {
            label: "page".into(),
            ..CiteCtx::default()
        });
        r.dis = self.dis_for(id);
        let nodes = r.layout();
        if names_only {
            return first_names_text(&nodes, r.first_names.as_ref());
        }
        plain_of(&nodes).trim().into()
    }

    /// The items grouped by how they read now, in order of first appearance.
    fn grouped(&self, names_only: bool) -> Vec<(String, Vec<String>)> {
        let mut by: Vec<(String, Vec<String>)> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        for id in &self.order {
            let k = self.dis_key(id, names_only);
            let i = *at.entry(k.clone()).or_insert_with(|| {
                by.push((k, Vec::new()));
                by.len() - 1
            });
            by[i].1.push(id.clone());
        }
        by
    }

    /// The groups of different items whose cites (or names) read the same.
    fn ambiguous(&self, names_only: bool) -> Vec<Vec<String>> {
        self.grouped(names_only)
            .into_iter()
            .filter(|(k, ids)| !k.is_empty() && ids.len() > 1)
            .map(|(_, ids)| ids)
            .collect()
    }

    pub fn disambiguate(&mut self) {
        self.dis = self
            .order
            .iter()
            .map(|id| (id.clone(), DisState::default()))
            .collect();
        let add_names = opt_bool(self.c_opt("disambiguate-add-names"), false);
        let add_given = opt_bool(self.c_opt("disambiguate-add-givenname"), false);
        let add_suffix = opt_bool(self.c_opt("disambiguate-add-year-suffix"), false);
        if !(add_names || add_given || add_suffix || self.style.uses_disamb) {
            return;
        }
        if add_names || add_given {
            // Each group of items whose names read the same: show one more name at a time, and
            // try the given names of the names shown.
            let rule = self.disamb_rule().to_string();
            let primary = rule.starts_with("primary-name");
            let with_init = rule.ends_with("with-initials");
            for g in self.ambiguous(true) {
                self.resolve_group(&g, add_names, add_given, primary, with_init);
            }
        }
        if self.style.uses_disamb {
            self.phase_condition();
        }
        if add_suffix {
            self.phase_suffix();
        }
    }

    /// The sets of items, grouped by what they read like now, that include one of ids.
    fn key_classes(&self, ids: &[String]) -> Vec<Vec<String>> {
        let wanted: HashSet<&String> = ids.iter().collect();
        self.grouped(true)
            .into_iter()
            .map(|(_, list)| list)
            .filter(|list| list.iter().any(|id| wanted.contains(id)))
            .collect()
    }

    /// The sets of group items that still read like each other (or like an item outside it).
    fn colliding(&self, ids: &[String]) -> Vec<Vec<String>> {
        let mut out = self.key_classes(ids);
        out.retain(|l| l.len() > 1);
        out
    }

    fn shown_count(&self, id: &str, extra: usize) -> usize {
        let n = self.items.get(id).map_or(0, |it| first_name_list(it).len());
        let min = atoi_or(self.c_opt("et-al-min"), 0);
        if min == 0 || (n as i64) < min {
            return n;
        }
        let first = atoi_or(self.c_opt("et-al-use-first"), 1).max(0) as usize;
        first.saturating_add(extra).min(n)
    }

    fn resolve_group(
        &mut self,
        g: &[String],
        add_names: bool,
        add_given: bool,
        primary: bool,
        with_init: bool,
    ) {
        let max_n = g
            .iter()
            .filter_map(|id| self.items.get(id))
            .flat_map(|it| it.names.values().map(Vec::len))
            .max()
            .unwrap_or(0);
        let mut last_gain = 0;
        let mut classes = self.key_classes(g).len();
        let mut snap: HashMap<String, HashMap<String, u8>> = HashMap::new();
        for extra in 0..=max_n {
            if extra > 0 && !add_names {
                break;
            }
            for id in self.colliding(g).concat() {
                let d = self.dis_mut(&id);
                d.extra_names = extra;
                d.given.clear();
            }
            if self.colliding(g).is_empty() {
                return;
            }
            if add_given {
                let before = self.key_classes(g).len();
                for pass in 1..=2 {
                    if pass == 2 && with_init {
                        break;
                    }
                    for set in self.colliding(g) {
                        let initials_ok = self.style.uses_init_with || with_init;
                        self.expand_given(&set, primary, initials_ok, pass, extra);
                    }
                    if self.colliding(g).is_empty() {
                        return;
                    }
                }
                if self.key_classes(g).len() <= before {
                    for id in self.colliding(g).concat() {
                        self.dis_mut(&id).given.clear();
                    }
                }
            }
            let n = self.key_classes(g).len();
            if n > classes {
                classes = n;
                last_gain = extra;
                for id in g {
                    snap.insert(id.clone(), self.dis_mut(id).given.clone());
                }
            }
        }
        // Items that cannot be told apart go back to the state that separated most of the group.
        for id in self.colliding(g).concat() {
            let given = snap.get(&id).cloned().unwrap_or_default();
            let d = self.dis_mut(&id);
            d.extra_names = last_gain;
            d.given = given;
        }
    }

    /// Adds given names to the names shown that differ between the items of a set of colliding
    /// items: initials at level 1 (when the style has them), full given names at level 2.
    fn expand_given(
        &mut self,
        set: &[String],
        primary: bool,
        initials_ok: bool,
        pass: i32,
        extra: usize,
    ) {
        let max_len = set
            .iter()
            .map(|id| self.shown_count(id, extra))
            .max()
            .unwrap_or(0);
        for i in 0..max_len {
            if primary && i > 0 {
                break;
            }
            let mut shown: Vec<(String, String)> = Vec::new(); // item id, name key
            let mut distinct = HashSet::new();
            let mut inits = HashSet::new();
            for id in set {
                let Some(it) = self.items.get(id) else {
                    continue;
                };
                let l = first_name_list(it);
                if i < l.len() && i < self.shown_count(id, extra) {
                    distinct.insert(name_key(&l[i]));
                    inits.insert(format!("{}|{}", l[i].family, initial_of(&l[i].given)));
                    shown.push((id.clone(), name_key(&l[i])));
                }
            }
            if distinct.len() < 2 {
                continue;
            }
            let level = if pass == 1 && initials_ok && inits.len() == distinct.len() {
                1
            } else {
                2
            };
            for (id, key) in shown {
                self.dis_mut(&id).given.insert(key, level);
            }
        }
    }

    fn phase_condition(&mut self) {
        for level in 1..=self.style.cond_count {
            let amb = self.ambiguous(false).concat();
            if amb.is_empty() {
                return;
            }
            for id in amb {
                self.dis_mut(&id).cond_level = level;
            }
        }
        for id in self.ambiguous(false).concat() {
            self.dis_mut(&id).cond_level = 0;
        }
    }

    fn phase_suffix(&mut self) {
        let groups = self.ambiguous(false);
        if groups.is_empty() {
            return;
        }
        let pos: BTreeMap<String, usize> = self.bib_order().into_iter().zip(0..).collect();
        for mut ids in groups {
            ids.sort_by_key(|id| pos.get(id).copied().unwrap_or(0));
            for (n, id) in ids.iter().enumerate() {
                self.dis_mut(id).year_suffix = suffix_letters(n);
            }
        }
    }

    // ---- collapsing ----

    pub fn collapse(&self, ci: usize, cites: &[RenderedCite]) -> Vec<Vec<Rich>> {
        match self.c_opt("collapse") {
            "citation-number" => collapse_numbers(cites),
            mode @ ("year" | "year-suffix" | "year-suffix-ranged") => {
                self.collapse_years(ci, cites, mode)
            }
            _ => cites.iter().map(|c| c.nodes.clone()).collect(),
        }
    }

    fn collapse_years(&self, ci: usize, cites: &[RenderedCite], mode: &str) -> Vec<Vec<Rich>> {
        let Some(sec) = &self.style.citation else {
            return Vec::new();
        };
        let group_delim = sec
            .node
            .attr
            .get("cite-group-delimiter")
            .map_or(", ", String::as_str);
        let mut suffix_delim = sec.node.a("year-suffix-delimiter");
        if suffix_delim.is_empty() {
            suffix_delim = sec.layout.as_ref().map_or("", |l| l.a("delimiter"));
        }
        let mut units = Vec::new();
        let mut i = 0;
        while i < cites.len() {
            let mut j = i;
            while j + 1 < cites.len()
                && !cites[i].auth_key.is_empty()
                && cites[j + 1].auth_key == cites[i].auth_key
            {
                j += 1;
            }
            if j == i {
                units.push(cites[i].nodes.clone());
                i += 1;
                continue;
            }
            let mut parts = vec![cites[i].nodes.clone()];
            for k in i + 1..=j {
                if mode != "year"
                    && self.same_year(&cites[k - 1].id, &cites[k].id)
                    && !cites[k].suffix.is_empty()
                {
                    parts.push(vec![leaf(&cites[k].suffix)]);
                    continue;
                }
                parts.push(self.render_cite(ci, cites[k].idx, true).nodes);
            }
            units.push(self.join_group(&parts, group_delim, suffix_delim, mode, &cites[i..=j]));
            i = j + 1;
        }
        units
    }

    fn same_year(&self, a: &str, b: &str) -> bool {
        let year = |id: &str| {
            self.items
                .get(id)
                .and_then(|it| it.dates.get("issued"))
                .map(|d| d.y)
        };
        matches!((year(a), year(b)), (Some(x), Some(y)) if x == y)
    }

    fn join_group(
        &self,
        parts: &[Vec<Rich>],
        group_delim: &str,
        suffix_delim: &str,
        mode: &str,
        cs: &[RenderedCite],
    ) -> Vec<Rich> {
        let suffix_only = |k: usize| {
            k > 0
                && parts[k].len() == 1
                && !cs[k].suffix.is_empty()
                && parts[k][0].text == cs[k].suffix
                && self.same_year(&cs[k - 1].id, &cs[k].id)
        };
        let mut out = Vec::new();
        let mut i = 0;
        while i < parts.len() {
            if i > 0 {
                let mut d = group_delim;
                if suffix_only(i) && !suffix_delim.is_empty() {
                    d = suffix_delim;
                }
                out.push(leaf(d));
            }
            if mode == "year-suffix-ranged" && suffix_only(i) {
                let mut j = i;
                while j + 1 < parts.len()
                    && suffix_only(j + 1)
                    && next_letter(&cs[j].suffix, &cs[j + 1].suffix)
                {
                    j += 1;
                }
                if j - i >= 2 {
                    out.extend(parts[i].clone());
                    out.push(leaf("–"));
                    out.extend(parts[j].clone());
                    i = j + 1;
                    continue;
                }
            }
            out.extend(parts[i].clone());
            i += 1;
        }
        out
    }
}

/// The trimmed text of the first names in a rendered item.
pub fn first_names_text(nodes: &[Rich], as_rendered: Option<&Rich>) -> String {
    let found = nodes.iter().find_map(find_first_names);
    found
        .or(as_rendered)
        .map_or(String::new(), |n| n.plain().trim().into())
}

fn find_first_names(n: &Rich) -> Option<&Rich> {
    if n.first_names {
        return Some(n);
    }
    n.kids.iter().find_map(find_first_names)
}

pub fn find_first_names_mut(n: &mut Rich) -> Option<&mut Rich> {
    if n.first_names {
        return Some(n);
    }
    n.kids.iter_mut().find_map(find_first_names_mut)
}

fn suffix_letters(n: usize) -> String {
    let letter = |i: usize| char::from(b'a' + (i % 26) as u8);
    if n < 26 {
        letter(n).to_string()
    } else {
        [letter(n / 26 - 1), letter(n % 26)].iter().collect()
    }
}

fn collapse_numbers(cites: &[RenderedCite]) -> Vec<Vec<Rich>> {
    let mut units = Vec::new();
    let mut i = 0;
    while i < cites.len() {
        let mut j = i;
        while j + 1 < cites.len()
            && cites[j].number > 0
            && cites[j + 1].number == cites[j].number + 1
            && !cites[j].has_affix
            && !cites[j + 1].has_affix
        {
            j += 1;
        }
        let mut u = cites[i].nodes.clone();
        if j - i >= 2 {
            u.push(leaf("–"));
            u.extend(cites[j].nodes.clone());
            i = j + 1;
        } else {
            i += 1;
        }
        units.push(u);
    }
    units
}

fn next_letter(a: &str, b: &str) -> bool {
    a.len() == 1 && b.len() == 1 && b.as_bytes()[0] == a.as_bytes()[0] + 1
}

// ---- subsequent-author-substitute ----

pub struct NamesSnapshot {
    all: String,
    parts: Vec<String>,
}

fn find_holder(n: &Rich) -> Option<&Rich> {
    if !n.name_parts.is_empty() {
        return Some(n);
    }
    n.kids.iter().find_map(find_holder)
}

fn find_holder_mut(n: &mut Rich) -> Option<&mut Rich> {
    if !n.name_parts.is_empty() {
        return Some(n);
    }
    n.kids.iter_mut().find_map(find_holder_mut)
}

pub fn snapshot(n: &Rich) -> NamesSnapshot {
    match find_holder(n) {
        Some(h) => NamesSnapshot {
            all: h.plain(),
            parts: h.name_parts.iter().map(|&i| h.kids[i].plain()).collect(),
        },
        None => NamesSnapshot {
            all: n.plain(),
            parts: Vec::new(),
        },
    }
}

pub fn substitute(
    cur: &mut Rich,
    now: &NamesSnapshot,
    prev: &NamesSnapshot,
    sub: &str,
    rule: &str,
) {
    let set = |n: &mut Rich| {
        n.text = sub.into();
        n.kids.clear();
        n.name_parts.clear();
    };
    let Some(h) = find_holder_mut(cur) else {
        if now.all == prev.all {
            set(cur);
        }
        return;
    };
    let replace = match rule {
        "complete-all" => {
            if now.all == prev.all {
                set(h);
            }
            0
        }
        "complete-each" if now.parts == prev.parts => h.name_parts.len(),
        "partial-each" => now
            .parts
            .iter()
            .zip(&prev.parts)
            .take_while(|(a, b)| a == b)
            .count(),
        "partial-first" => usize::from(
            !now.parts.is_empty() && !prev.parts.is_empty() && now.parts[0] == prev.parts[0],
        ),
        _ => 0,
    };
    for i in h.name_parts.clone().into_iter().take(replace) {
        h.kids[i].text = sub.into();
        h.kids[i].kids.clear();
    }
}
