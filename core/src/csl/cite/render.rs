//! A document's citations, in order, and its bibliography. Sources the CSL style formats go to the
//! processor; a Bible version is written as the SBL Handbook does (sbl.rs).

use super::super::ffi::Document;
use super::super::item::parse_item;
use super::super::processor::{CiteItem, Cluster, Processor};
use super::super::rich::Output;
use super::markdown::Cite;
use super::sbl::passage;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

/// A source as internal/cite found it: its CSL-JSON, a Bible version, or why it is gone.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Source {
    csl: Option<Value>,
    bible: Option<Bible>,
    gone: String,
}

#[derive(Deserialize)]
pub struct Bible {
    abbreviation: String,
}

#[derive(Deserialize)]
pub struct Request {
    /// The style and locales, as for any other processor request.
    #[serde(flatten)]
    document: Document,
    /// A note style: citations are footnotes.
    note: bool,
    sources: BTreeMap<String, Source>,
    cites: Option<Vec<Cite>>,
}

fn locator_passage(c: &Cite) -> String {
    passage(&c.locator).unwrap_or_else(|| c.locator.trim().to_string())
}

fn with_affixes(c: &Cite, mut s: String) -> String {
    if !c.prefix.is_empty() {
        s = format!("{} {s}", c.prefix);
    }
    if !c.suffix.is_empty() {
        if !c.suffix.starts_with([',', ';', ':', '.', ')']) {
            s.push(' ');
        }
        s.push_str(&c.suffix);
    }
    s
}

/// A note style gives the passage with the version in parentheses when it is the first Bible cite
/// or the version changed, ending with a full stop ("Gen 1:1 (NRSV)."); an in-text style gives
/// "(NRSV, Gen 1:1)".
fn bible_text(c: &Cite, version: &str, previous: &str, note: bool) -> String {
    let p = locator_passage(c);
    if note {
        let mut s = p;
        if s.is_empty() {
            s = version.to_string();
        } else if previous != version {
            s = format!("{s} ({version})");
        }
        return with_affixes(c, s) + ".";
    }
    if p.is_empty() {
        return with_affixes(c, format!("({version})"));
    }
    format!("({})", with_affixes(c, format!("{version}, {p}")))
}

fn bible_short(c: &Cite, version: &str) -> String {
    let p = locator_passage(c);
    if p.is_empty() {
        version.to_string()
    } else {
        format!("{p} ({version})")
    }
}

fn cite_item(c: &Cite) -> CiteItem {
    let mut label = c.label.clone();
    if label.is_empty() && !c.locator.is_empty() {
        label = "page".into();
    }
    CiteItem {
        id: c.key.clone(),
        locator: c.locator.clone(),
        label,
        prefix: c.prefix.clone(),
        suffix: c.suffix.clone(),
        suppress_author: c.suppress_author,
        ..CiteItem::default()
    }
}

/// The footnote number of the i-th citation: the one the document gave it, else one footnote each.
fn note_of(c: &Cite, i: usize) -> i64 {
    if c.note > 0 { c.note } else { i as i64 + 1 }
}

fn cluster(id: String, note_index: i64, c: &Cite) -> Cluster {
    Cluster {
        id,
        note_index,
        items: vec![cite_item(c)],
    }
}

/// The styled text, in the shape cite.Out has.
fn out(o: &Output) -> Value {
    let runs: Vec<Value> = o
        .runs
        .iter()
        .map(|r| {
            json!({"text": r.text, "italic": r.italic, "bold": r.bold, "small_caps": r.small_caps,
                "underline": r.underline, "super": r.sup, "sub": r.sub})
        })
        .collect();
    json!({"text": o.text, "html": o.html, "runs": runs})
}

fn plain(s: &str) -> Value {
    let html = s
        .replace('&', "&amp;")
        .replace('\'', "&#39;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&#34;");
    json!({"text": s, "html": html, "runs": [{"text": s}]})
}

fn object(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

impl Request {
    /// The processor, holding every source that has CSL-JSON it can read.
    fn processor(
        document: Document,
        sources: &BTreeMap<String, Source>,
    ) -> Result<Processor, String> {
        let mut document = document;
        for (key, source) in sources {
            let Some(csl) = &source.csl else { continue };
            if let Ok(mut item) = parse_item(csl) {
                item.id = key.clone();
                document.items.push(item);
            }
        }
        Ok(document.processor()?.0)
    }

    pub fn render(self) -> Result<Value, String> {
        let mut processor = Self::processor(self.document, &self.sources)?;
        let cites = self.cites.unwrap_or_default();
        let gone = Source {
            gone: "unknown source".into(),
            ..Source::default()
        };
        let mut citations: Vec<Map<String, Value>> = Vec::with_capacity(cites.len());
        let mut added = Vec::new();
        let mut version = String::new();
        for (i, c) in cites.iter().enumerate() {
            let source = self.sources.get(&c.key).unwrap_or(&gone);
            let mut entry = Map::new();
            if !source.gone.is_empty() {
                entry = object(plain(&format!("[missing source: {}]", source.gone)));
                entry.insert("missing".into(), source.gone.as_str().into());
            } else if let Some(bible) = &source.bible {
                entry = object(plain(&bible_text(
                    c,
                    &bible.abbreviation,
                    &version,
                    self.note,
                )));
                version.clone_from(&bible.abbreviation);
            } else {
                let note = if self.note { note_of(c, i) } else { 0 };
                processor.add_cluster(cluster(format!("c{i}"), note, c))?;
                added.push(i);
            }
            entry.insert("key".into(), c.key.as_str().into());
            if self.note {
                entry.insert("note_number".into(), note_of(c, i).into());
            }
            citations.push(entry);
        }
        let rendered = processor.citations();
        let by_id: HashMap<&str, _> = rendered
            .iter()
            .map(|c| (c.cluster_id.as_str(), c))
            .collect();
        for i in added {
            if let Some(c) = by_id.get(format!("c{i}").as_str()) {
                citations[i].extend(object(out(&c.output)));
                if let Some(position) = c.positions.first() {
                    citations[i].insert("position".into(), (*position).into());
                }
            }
        }
        let bibliography: Vec<Value> = processor
            .bibliography(None)
            .iter()
            .map(|e| {
                let mut entry = object(out(&e.output));
                entry.insert("key".into(), e.id.as_str().into());
                Value::Object(entry)
            })
            .collect();
        Ok(json!({"citations": citations, "bibliography": bibliography}))
    }

    /// Each citation as a short label for a chip in the editor: a note style's short form (as in a
    /// later note), an author-date style's citation, a Bible's passage and version.
    pub fn short(self) -> Result<Value, String> {
        let mut processor = Self::processor(self.document, &self.sources)?;
        let cites = self.cites.unwrap_or_default();
        let mut labels = vec![String::new(); cites.len()];
        let mut asked = Vec::new();
        for (i, c) in cites.iter().enumerate() {
            let Some(source) = self.sources.get(&c.key) else {
                continue;
            };
            if !source.gone.is_empty() {
                labels[i] = "Missing source".into();
                continue;
            }
            if let Some(bible) = &source.bible {
                let short = bible_short(c, &bible.abbreviation);
                labels[i] = short.strip_suffix('.').unwrap_or(&short).to_string();
                continue;
            }
            // In a note style the same source is cited twice, far apart, so that the second is
            // in its short form. A source the processor could not read is left blank.
            let n = i as i64;
            if self.note {
                let _ = processor.add_cluster(cluster(format!("a{i}"), 10 * n + 1, c));
                let _ = processor.add_cluster(cluster(format!("b{i}"), 10 * n + 5, c));
            } else {
                let _ = processor.add_cluster(cluster(format!("b{i}"), 0, c));
            }
            asked.push(i);
        }
        let rendered = processor.citations();
        for i in asked {
            let id = format!("b{i}");
            let text = rendered
                .iter()
                .find(|c| c.cluster_id == id)
                .map_or("", |c| c.output.text.trim());
            labels[i] = text.strip_suffix('.').unwrap_or(text).trim().to_string();
        }
        Ok(json!(labels))
    }
}
