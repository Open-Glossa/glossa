use super::chars::{atoi_or, fields, is_letter, is_lower};
use super::eval::{POS_SUBSEQUENT, Renderer, font_value, join};
use super::item::Name;
use super::rich::{Rich, all_empty, leaf, node};
use super::xml::Node;

/// The cs:name, cs:et-al and cs:label a cs:names element uses; a cs:names inside cs:substitute
/// inherits them from the cs:names it stands in for.
#[derive(Clone, Copy, Default)]
pub struct NamesCfg<'a> {
    name: Option<&'a Node>,
    etal: Option<&'a Node>,
    label: Option<&'a Node>,
    label_first: bool,
}

struct NameOpts<'a> {
    form: String,
    and: String,
    delim: String,
    prec_last: String,
    prec_et_al: String,
    init_with: String,
    has_init_with: bool,
    initialize: bool,
    hyphen: bool,
    sort_order: String,
    sort_sep: String,
    demote: bool,
    given_el: Option<&'a Node>,
    family_el: Option<&'a Node>,
}

/// Identifies a person's name for disambiguation.
pub fn name_key(n: &Name) -> String {
    format!("{}|{}|{}", n.family, n.given, n.non_dropping)
}

fn names_wrapper(kids: Vec<Rich>) -> Rich {
    Rich {
        tag: "names",
        ..node(kids)
    }
}

impl<'a> Renderer<'a> {
    /// An attribute from cs:name, else inherited from the section or the style.
    fn name_attr(&self, c: &NamesCfg, key: &str) -> String {
        if let Some(n) = c.name.filter(|n| n.has(key)) {
            return n.a(key).into();
        }
        let alias = match key {
            "delimiter" => "name-delimiter",
            "form" => "name-form",
            k => k,
        };
        match self.sec.node.attr.get(alias) {
            Some(v) => v.clone(),
            None => self.p.style.opt(alias).into(),
        }
    }

    fn etal_attr(&self, c: &NamesCfg, key: &str) -> String {
        if let Some(n) = c.name.filter(|n| n.has(key)) {
            return n.a(key).into();
        }
        match self.sec.node.attr.get(key) {
            Some(v) => v.clone(),
            None => self.p.style.opt(key).into(),
        }
    }

    fn has_attr(&self, c: &NamesCfg, key: &str) -> bool {
        c.name.is_some_and(|n| n.has(key))
            || self.sec.node.has(key)
            || self.p.style.root_attr.contains_key(key)
    }

    /// Marks the outermost node as the item's first names if none was rendered before.
    fn claim_first_names(&mut self, mut wrapper: Rich) -> Vec<Rich> {
        if self.first_names.is_none() {
            wrapper.first_names = true;
            self.first_names = Some(wrapper.clone());
        }
        vec![wrapper]
    }

    pub fn names(&mut self, n: &'a Node, inherited: Option<NamesCfg<'a>>) -> Vec<Rich> {
        let mut cfg = inherited.unwrap_or_default();
        cfg.name = n.child("name").or(cfg.name);
        cfg.etal = n.child("et-al").or(cfg.etal);
        if let Some(l) = n.child("label") {
            cfg.label = Some(l);
            cfg.label_first = n
                .kids
                .iter()
                .find(|k| k.name == "name" || k.name == "label")
                .is_some_and(|k| k.name == "label");
        }
        let vars = fields(n.a("variable"));
        self.called += 1;
        if self.cite.as_ref().is_some_and(|c| c.suppress_author) && vars.contains(&"author") {
            return Vec::new();
        }
        let sub = n.child("substitute");
        if sub.is_some() && vars.is_empty() {
            return Vec::new();
        }
        let units = self.name_variables(&vars, cfg);
        if units.iter().all(|u| all_empty(u)) {
            return match sub {
                Some(sub) => self.substitute(sub, cfg),
                None => Vec::new(),
            };
        }
        self.non_empty += 1;
        for v in vars {
            self.note(v);
        }
        self.finish_names(n, units)
    }

    fn finish_names(&mut self, n: &Node, units: Vec<Vec<Rich>>) -> Vec<Rich> {
        let mut delim = n.a("delimiter").to_string();
        if !n.has("delimiter") {
            delim = match self.sec.node.attr.get("names-delimiter") {
                Some(v) => v.clone(),
                None => self.p.style.opt("names-delimiter").into(),
            };
        }
        let out = self.wrap(n, join(units, &delim));
        if out.is_empty() {
            return out;
        }
        self.claim_first_names(names_wrapper(out))
    }

    fn substitute(&mut self, sub: &'a Node, cfg: NamesCfg<'a>) -> Vec<Rich> {
        let saved_cfg = self.sub_cfg.replace(cfg);
        let mut result = Vec::new();
        for k in &sub.kids {
            let saved = self.track.replace(Vec::new());
            let out = if k.name == "names" {
                self.names(k, Some(cfg))
            } else {
                self.render(k)
            };
            let rendered = std::mem::replace(&mut self.track, saved).unwrap_or_default();
            if all_empty(&out) {
                continue;
            }
            for v in rendered {
                self.note(&v);
                self.suppressed.insert(v);
            }
            self.non_empty += 1;
            result = self.claim_first_names(names_wrapper(out));
            break;
        }
        self.sub_cfg = saved_cfg;
        result
    }

    /// Each variable's names (with its label) as one unit.
    fn name_variables(&mut self, vars: &[&str], cfg: NamesCfg<'a>) -> Vec<Vec<Rich>> {
        let item = self.item;
        let mut units = Vec::new();
        let mut live = Vec::new();
        for &v in vars {
            if v == "editor-translator" {
                units.push(self.editor_translator(cfg));
                continue;
            }
            if !self.suppressed.contains(v) && !item.names(v).is_empty() {
                live.push(v);
            }
        }
        if live == ["editor", "translator"] && item.names("editor") == item.names("translator") {
            units.push(self.name_list("editor", "editortranslator", cfg));
            return units;
        }
        for v in live {
            units.push(self.name_list(v, v, cfg));
        }
        units
    }

    /// The editor-translator pseudo-variable some styles use: it renders the names once, with the
    /// combined label, when the editors and translators are the same people.
    fn editor_translator(&mut self, cfg: NamesCfg<'a>) -> Vec<Rich> {
        let (ed, tr) = (self.item.names("editor"), self.item.names("translator"));
        if ed.is_empty()
            || ed != tr
            || self.suppressed.contains("editor")
            || self.suppressed.contains("translator")
        {
            return Vec::new();
        }
        let out = self.name_list("editor", "editor-translator", cfg);
        if !all_empty(&out) {
            self.suppressed.insert("editor".into());
            self.suppressed.insert("translator".into());
        }
        out
    }

    /// One variable's list: the names, then or before them the label.
    fn name_list(&mut self, v: &str, label_term: &str, cfg: NamesCfg<'a>) -> Vec<Rich> {
        let list = self.item.names(v);
        let mut body = if self.sort_mode {
            self.sort_names(list)
        } else {
            self.render_names(list, cfg)
        };
        if self.name_attr(&cfg, "form") == "count" {
            return body;
        }
        let mut lab = self.name_label(label_term, list.len(), cfg);
        if lab.is_empty() {
            body
        } else if cfg.label_first {
            lab.extend(body);
            lab
        } else {
            body.extend(lab);
            body
        }
    }

    fn name_label(&self, term: &str, count: usize, cfg: NamesCfg) -> Vec<Rich> {
        let Some(l) = cfg.label.filter(|_| !self.sort_mode) else {
            return Vec::new();
        };
        let plural = match l.a("plural") {
            "always" => true,
            "never" => false,
            _ => count > 1,
        };
        match self.p.loc.lookup(term, l.a("form"), plural) {
            Some(s) if !s.is_empty() => self.wrap(l, vec![leaf(s)]),
            _ => Vec::new(),
        }
    }

    // ---- et al. and the list ----

    fn options(&self, cfg: NamesCfg<'a>) -> NameOpts<'a> {
        let c = &cfg;
        let mut o = NameOpts {
            form: self.name_attr(c, "form"),
            and: self.name_attr(c, "and"),
            delim: ", ".into(),
            prec_last: self.name_attr(c, "delimiter-precedes-last"),
            prec_et_al: self.name_attr(c, "delimiter-precedes-et-al"),
            init_with: String::new(),
            has_init_with: false,
            initialize: true,
            hyphen: true,
            sort_order: self.name_attr(c, "name-as-sort-order"),
            sort_sep: ", ".into(),
            demote: false,
            given_el: None,
            family_el: None,
        };
        if o.form.is_empty() {
            o.form = "long".into();
        }
        if let Some(n) = c.name.filter(|n| n.has("delimiter")) {
            o.delim = n.a("delimiter").into();
        } else if let Some(v) = self.sec.node.attr.get("name-delimiter") {
            o.delim = v.clone();
        } else if let Some(v) = self.p.style.opts.get("name-delimiter") {
            o.delim = v.clone();
        }
        let sep = self.name_attr(c, "sort-separator");
        if !sep.is_empty() || self.has_attr(c, "sort-separator") {
            o.sort_sep = sep;
        }
        if self.has_attr(c, "initialize-with") {
            o.init_with = self.name_attr(c, "initialize-with");
            o.has_init_with = true;
        }
        if self.name_attr(c, "initialize") == "false" {
            o.initialize = false;
        }
        if self.p.style.opt("initialize-with-hyphen") == "false" {
            o.hyphen = false;
        }
        let dem = self.p.style.opt("demote-non-dropping-particle");
        o.demote = dem.is_empty() || dem == "display-and-sort";
        if let Some(n) = cfg.name {
            for k in n.children("name-part") {
                match k.a("name") {
                    "given" => o.given_el = Some(k),
                    "family" => o.family_el = Some(k),
                    _ => {}
                }
            }
        }
        o
    }

    /// How many names to show (all of them means no et al.), and whether to add the last.
    fn et_al_limits(&self, cfg: &NamesCfg, n: usize) -> (usize, bool) {
        let (mut min_key, mut first_key) = ("et-al-min", "et-al-use-first");
        if self
            .cite
            .as_ref()
            .is_some_and(|c| c.position >= POS_SUBSEQUENT)
        {
            if self.has_attr(cfg, "et-al-subsequent-min") {
                min_key = "et-al-subsequent-min";
            }
            if self.has_attr(cfg, "et-al-subsequent-use-first") {
                first_key = "et-al-subsequent-use-first";
            }
        }
        let n_i = n as i64;
        let min = atoi_or(&self.etal_attr(cfg, min_key), 0);
        if min == 0 || n_i < min {
            return (n, false);
        }
        let first = atoi_or(&self.etal_attr(cfg, first_key), 1).max(1);
        let shown = first.saturating_add(self.dis.extra_names as i64);
        if shown >= n_i {
            return (n, false);
        }
        let shown = shown as usize;
        let mut use_last = self.etal_attr(cfg, "et-al-use-last") == "true" && n - shown >= 2;
        if use_last && shown >= n - 1 {
            use_last = false;
        }
        (shown, use_last)
    }

    fn render_names(&mut self, list: &[Name], cfg: NamesCfg<'a>) -> Vec<Rich> {
        let o = self.options(cfg);
        let n = list.len();
        let (shown, use_last) = self.et_al_limits(&cfg, n);
        if o.form == "count" {
            let cnt = shown + usize::from(use_last);
            if cnt == 0 {
                return Vec::new();
            }
            return vec![leaf(cnt.to_string())];
        }
        let mut wanted: Vec<&Name> = list[..shown].iter().collect();
        if use_last {
            wanted.extend(list.last());
        }
        let mut items = Vec::new();
        let mut inverted = Vec::new();
        for (i, nm) in wanted.into_iter().enumerate() {
            let inv = o.sort_order == "all" || (o.sort_order == "first" && i == 0);
            let it = self.render_name(nm, &o, inv);
            if it.is_empty() {
                continue;
            }
            items.push(name_font(cfg, it));
            inverted.push(inv && nm.literal.is_empty());
        }
        if items.is_empty() {
            return Vec::new();
        }
        let truncated = shown < n;
        let count = items.len();
        let mut holder = Rich::default();
        for (i, it) in items.into_iter().enumerate() {
            if i > 0 {
                let sep = self.separator(&o, i, count, &inverted, truncated, use_last);
                holder.kids.push(leaf(sep));
                if use_last && i == count - 1 {
                    holder.kids.push(leaf("… "));
                }
            }
            holder.name_parts.push(holder.kids.len());
            holder.kids.push(it);
        }
        if truncated && !use_last {
            holder.kids.extend(self.et_al(cfg, &o, count, &inverted));
        }
        let mut res = vec![holder];
        if let Some(name) = cfg.name {
            if !name.a("prefix").is_empty() {
                res.insert(0, leaf(name.a("prefix")));
            }
            if !name.a("suffix").is_empty() {
                res.push(leaf(name.a("suffix")));
            }
        }
        res
    }

    /// The text before the i-th name (i >= 1) of count rendered names.
    fn separator(
        &self,
        o: &NameOpts,
        i: usize,
        count: usize,
        inverted: &[bool],
        truncated: bool,
        use_last: bool,
    ) -> String {
        let last = i == count - 1;
        if use_last && last {
            return o.delim.clone();
        }
        if !o.and.is_empty() && last && !truncated {
            let and = if o.and == "symbol" {
                "&".to_string()
            } else {
                self.term("and", "long", false)
            };
            let precede = match o.prec_last.as_str() {
                "always" => true,
                "never" => false,
                "after-inverted-name" => inverted[i - 1],
                _ => count > 2,
            };
            if precede {
                return format!("{}{and} ", o.delim);
            }
            return format!(" {and} ");
        }
        o.delim.clone()
    }

    fn et_al(&self, cfg: NamesCfg, o: &NameOpts, count: usize, inverted: &[bool]) -> Vec<Rich> {
        let term = match cfg.etal.map_or("", |e| e.a("term")) {
            "" => "et-al",
            t => t,
        };
        let s = self.term(term, "long", false);
        if s.is_empty() {
            return Vec::new();
        }
        let precede = match o.prec_et_al.as_str() {
            "always" => true,
            "never" => false,
            "after-inverted-name" => inverted.last().copied().unwrap_or(false),
            _ => count >= 2,
        };
        let mut out = vec![leaf(if precede { o.delim.as_str() } else { " " })];
        match cfg.etal {
            Some(e) => out.extend(self.wrap(e, vec![leaf(s)])),
            None => out.push(leaf(s)),
        }
        out
    }

    // ---- one name ----

    fn render_name(&self, nm: &Name, o: &NameOpts, inverted: bool) -> Rich {
        if !nm.literal.is_empty() {
            return leaf(&nm.literal);
        }
        let mut short = o.form == "short";
        let (mut has_init, mut initialize) = (o.has_init_with, o.initialize);
        let g = self.dis.given.get(&name_key(nm)).copied().unwrap_or(0);
        if g > 0 {
            short = false;
            if g == 2 || !has_init {
                initialize = false;
                has_init = false;
            }
        }
        if short {
            let family = join_particle(&nm.non_dropping, &nm.family);
            return self.part_wrap(o.family_el, leaf(family));
        }
        let given = if !nm.given.is_empty() && has_init && !nm.family.is_empty() {
            initials(&nm.given, &o.init_with, initialize, o.hyphen)
        } else {
            nm.given.clone()
        };
        self.assemble(nm, &given, o, inverted)
    }

    fn part_wrap(&self, el: Option<&Node>, n: Rich) -> Rich {
        let Some(el) = el.filter(|_| !n.is_empty()) else {
            return n;
        };
        let mut out = self.wrap(el, vec![n]);
        if out.len() == 1 {
            out.swap_remove(0)
        } else {
            node(out)
        }
    }

    fn assemble(&self, nm: &Name, given: &str, o: &NameOpts, inverted: bool) -> Rich {
        let family = if !nm.non_dropping.is_empty() && !(inverted && o.demote) {
            join_particle(&nm.non_dropping, &nm.family)
        } else {
            nm.family.clone()
        };
        let fam = self.part_wrap(o.family_el, leaf(family));
        if inverted {
            return self.assemble_inverted(nm, given, fam, o);
        }
        let mut given_full = given.to_string();
        if !nm.dropping_particle.is_empty() {
            given_full = format!("{given} {}", nm.dropping_particle).trim().into();
        }
        let mut kids = Vec::new();
        let given_node = self.part_wrap(o.given_el, leaf(given_full.trim_end_matches(' ')));
        if !given_node.is_empty() {
            kids.push(given_node);
            if !fam.is_empty() {
                kids.push(leaf(if given_full.ends_with(' ') { "" } else { " " }));
            }
        }
        kids.push(fam);
        if !nm.suffix.is_empty() {
            let sep = if nm.comma_suffix { ", " } else { " " };
            kids.push(leaf(format!("{sep}{}", nm.suffix)));
        }
        node(kids)
    }

    fn assemble_inverted(&self, nm: &Name, given: &str, fam: Rich, o: &NameOpts) -> Rich {
        let mut tail = given.to_string();
        if !nm.dropping_particle.is_empty() {
            tail = format!("{tail} {}", nm.dropping_particle).trim().into();
        }
        if o.demote && !nm.non_dropping.is_empty() {
            tail = format!("{tail} {}", nm.non_dropping).trim().into();
        }
        let tail = tail.trim_end_matches(' ');
        let mut kids = vec![fam];
        if !tail.is_empty() {
            kids.push(leaf(&o.sort_sep));
            kids.push(self.part_wrap(o.given_el, leaf(tail)));
        }
        if !nm.suffix.is_empty() {
            kids.push(leaf(format!("{}{}", o.sort_sep, nm.suffix)));
        }
        node(kids)
    }

    // ---- names in sort keys ----

    /// Names for use as a sort key: "family given" for each, with et-al rules left to the sort
    /// key's own names-min settings.
    pub fn sort_names(&self, mut list: &[Name]) -> Vec<Rich> {
        if let Some(k) = self.key_el {
            let min = atoi_or(k.a("names-min"), 0);
            if min > 0 && list.len() as i64 >= min {
                let first = atoi_or(k.a("names-use-first"), 1).max(0) as usize;
                list = &list[..first.min(list.len())];
            }
        }
        let demote = self.p.style.opt("demote-non-dropping-particle") != "never";
        let parts: Vec<String> = list
            .iter()
            .map(|nm| {
                if !nm.literal.is_empty() {
                    return nm.literal.clone();
                }
                let demoted = demote && !nm.non_dropping.is_empty();
                let mut s = if demoted {
                    nm.family.clone()
                } else {
                    join_particle(&nm.non_dropping, &nm.family)
                };
                s.push(' ');
                s.push_str(&nm.given);
                if !nm.dropping_particle.is_empty() {
                    s.push(' ');
                    s.push_str(&nm.dropping_particle);
                }
                if demoted {
                    s.push(' ');
                    s.push_str(&nm.non_dropping);
                }
                if !nm.suffix.is_empty() {
                    s.push(' ');
                    s.push_str(&nm.suffix);
                }
                s.trim().to_string()
            })
            .collect();
        vec![leaf(parts.join("   "))]
    }
}

/// The font attributes of cs:name applied to one rendered name.
fn name_font(cfg: NamesCfg, it: Rich) -> Rich {
    const ATTRS: [&str; 5] = [
        "font-style",
        "font-weight",
        "font-variant",
        "text-decoration",
        "vertical-align",
    ];
    let Some(el) = cfg.name.filter(|el| ATTRS.iter().any(|a| el.has(a))) else {
        return it;
    };
    Rich {
        style: font_value(el.a("font-style")),
        weight: font_value(el.a("font-weight")),
        variant: font_value(el.a("font-variant")),
        deco: font_value(el.a("text-decoration")),
        valign: font_value(el.a("vertical-align")),
        ..node(vec![it])
    }
}

fn join_particle(p: &str, rest: &str) -> String {
    if p.is_empty() {
        rest.into()
    } else if rest.is_empty() {
        p.into()
    } else if p.ends_with(['\'', '’', '-']) {
        format!("{p}{rest}")
    } else {
        format!("{p} {rest}")
    }
}

struct Piece {
    text: String,
    initial: bool,
    hyphen: bool,
}

/// Given names reduced to initials followed by `with` ("." gives J.P., ". " gives J. P.). With
/// initialize false, only parts that already are initials are normalised.
fn initials(given: &str, with: &str, initialize: bool, hyphen: bool) -> String {
    let mut ps = Vec::new();
    let mut cur = String::new();
    let mut prev_hyphen = false;
    for c in given.chars().chain([' ']) {
        match c {
            ' ' | '\u{a0}' | '-' | '.' => {
                if !cur.is_empty() {
                    let w = std::mem::take(&mut cur);
                    ps.push(make_piece(w, initialize, c == '.', prev_hyphen));
                    prev_hyphen = false;
                }
                if c == '-' {
                    prev_hyphen = true;
                }
            }
            _ => cur.push(c),
        }
    }
    let mut b = String::new();
    for (i, p) in ps.iter().enumerate() {
        if i > 0 {
            let both = ps[i - 1].initial && p.initial;
            if p.hyphen && both && hyphen {
                b.truncate(b.trim_end_matches(' ').len());
                b.push('-');
            } else if p.hyphen && both {
                if !b.ends_with(' ') && with.ends_with(' ') {
                    b.push(' ');
                }
            } else if !b.ends_with(' ') && !(both && !with.ends_with(' ')) {
                b.push(' ');
            }
        }
        b.push_str(&p.text);
        if p.initial {
            b.push_str(with);
        }
    }
    b.trim_end_matches(' ').into()
}

fn make_piece(w: String, initialize: bool, had_period: bool, hyphen: bool) -> Piece {
    let r = w.chars().next().unwrap_or(' ');
    let piece = |text, initial, hyphen| Piece {
        text,
        initial,
        hyphen,
    };
    if had_period || (w.chars().count() == 1 && !is_lower(r)) {
        piece(w, true, hyphen)
    } else if initialize && is_letter(r) && !is_lower(r) {
        piece(r.to_string(), true, hyphen)
    } else if initialize && hyphen && is_lower(r) {
        piece(String::new(), false, true) // a lowercase part after a hyphen adds nothing
    } else {
        piece(w, false, hyphen)
    }
}
