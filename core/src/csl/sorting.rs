use super::chars::{atoi_or, is_digit, is_letter};
use super::dates::sort_date;
use super::eval::{CiteCtx, Renderer, pad_num, sort_number};
use super::item::Item;
use super::processor::{Cluster, Processor, label_default};
use super::rich::{parse_markup, plain_of};
use super::style::Section;
use super::xml::Node;
use icu_collator::{Collator, CollatorBorrowed, options::CollatorOptions};
use std::cmp::Ordering;

/// English text sorts in the Unicode root order.
pub fn new_collator() -> Result<CollatorBorrowed<'static>, String> {
    Collator::try_new(Default::default(), CollatorOptions::default())
        .map_err(|e| format!("csl: cannot sort: {e}"))
}

/// One evaluated cs:key.
pub struct SortKey {
    val: String,
    desc: bool,
}

/// A key ready for comparison: markup, punctuation and repeated spaces do not count.
fn sort_text(s: &str) -> String {
    let stripped;
    let s = if s.contains('<') {
        stripped = plain_of(&parse_markup(s));
        &stripped
    } else {
        s
    };
    let mut b = String::new();
    let mut space = false;
    for r in s.chars() {
        if is_letter(r) || is_digit(r) {
            if space && !b.is_empty() {
                b.push(' ');
            }
            space = false;
            b.push(r);
        } else if r.is_whitespace() {
            space = true;
        }
    }
    b
}

impl Processor {
    /// The sort keys of a section for an item.
    fn keys_for(&self, sec: &Section, id: &str, cite: Option<CiteCtx>, bib: bool) -> Vec<SortKey> {
        let (Some(sort), Some(it)) = (&sec.sort, self.items.get(id)) else {
            return Vec::new();
        };
        sort.children("key")
            .map(|k| SortKey {
                val: self.key_value(sec, k, it, cite.clone(), bib),
                desc: k.a("sort") == "descending",
            })
            .collect()
    }

    fn key_value<'a>(
        &'a self,
        sec: &'a Section,
        k: &'a Node,
        it: &'a Item,
        cite: Option<CiteCtx>,
        bib: bool,
    ) -> String {
        let mut r = Renderer::new(self, sec, bib, it);
        r.sort_mode = true;
        r.cite = cite;
        r.dis = self.dis_for(&it.id);
        r.key_el = Some(k);
        let m = k.a("macro");
        if !m.is_empty() {
            return plain_of(&r.macro_(m)).trim().into();
        }
        let v = k.a("variable");
        if v == "citation-number" {
            let s = self.citation_number(&it.id);
            let n = atoi_or(&s, -1);
            return if n >= 0 { pad_num(n) } else { s };
        }
        if !it.names(v).is_empty() {
            return plain_of(&r.sort_names(it.names(v))).trim().into();
        }
        if let Some(d) = it.dates.get(v).filter(|d| !d.is_empty()) {
            return sort_date(d);
        }
        sort_number(it.var(v))
    }

    fn compare_keys(&self, a: &[SortKey], b: &[SortKey]) -> Ordering {
        for (x, y) in a.iter().zip(b) {
            let c = match (x.val.is_empty(), y.val.is_empty()) {
                (true, true) => continue,
                (true, false) => return Ordering::Greater,
                (false, true) => return Ordering::Less,
                _ => self
                    .collator
                    .compare(&sort_text(&x.val), &sort_text(&y.val)),
            };
            let c = if x.desc { c.reverse() } else { c };
            if c != Ordering::Equal {
                return c;
            }
        }
        Ordering::Equal
    }

    /// The bibliography order of the registry.
    pub fn bib_order(&self) -> Vec<String> {
        let Some(sec) = self
            .style
            .bibliography
            .as_ref()
            .filter(|s| s.sort.is_some())
        else {
            return self.order.clone();
        };
        let mut keyed: Vec<(Vec<SortKey>, &String)> = self
            .order
            .iter()
            .map(|id| (self.keys_for(sec, id, None, true), id))
            .collect();
        keyed.sort_by(|a, b| self.compare_keys(&a.0, &b.0));
        keyed.into_iter().map(|(_, id)| id.clone()).collect()
    }

    /// The order in which a cluster's cites are shown.
    pub fn sort_cites(&self, ci: usize, cl: &Cluster) -> Vec<usize> {
        let mut idx: Vec<usize> = (0..cl.items.len()).collect();
        let Some(sec) = self.style.citation.as_ref().filter(|s| s.sort.is_some()) else {
            return idx;
        };
        let keys: Vec<Vec<SortKey>> = cl
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| {
                let cc = CiteCtx {
                    locator: it.locator.clone(),
                    label: label_default(&it.locator, &it.label),
                    position: self.positions[ci][i].position,
                    ..CiteCtx::default()
                };
                self.keys_for(sec, &it.id, Some(cc), false)
            })
            .collect();
        idx.sort_by(|&a, &b| self.compare_keys(&keys[a], &keys[b]));
        idx
    }
}
