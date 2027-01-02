//! Lexicons read from their sources: the Open Scriptures Hebrew Lexicon and STEPBible's brief
//! lexicons.
use super::builder::{attr, esc, norm_strong, squeeze};
use super::dict::Headword;
use super::numbering;
use super::tables::{step_book, unescape};
use regex::Regex;
use roxmltree::{Document, Node};
use std::collections::HashMap;
use std::sync::LazyLock;

/// The first verse a reference such as "Gen.1.1" names, ignoring a work prefix such as "KJV:".
fn osis_verse(r: &str) -> Option<i64> {
    let r = r.split_once(':').map_or(r, |x| x.1);
    let mut p = r.split('.');
    let (name, c, v) = (p.next()?, p.next()?, p.next()?);
    let book = crate::verse::lookup(name)?;
    let v = v.trim_end_matches(['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', '!']);
    numbering::make(book.number, c.parse().ok()?, v.parse().ok()?).ok()
}

/// A STEPBible reference such as "Jhn.13.35".
fn step_ref(s: &str) -> Option<i64> {
    let mut p: Vec<&str> = s.trim().split('.').collect();
    if p.len() < 3 {
        return None;
    }
    p[0] = step_book(p[0]);
    osis_verse(&p[..3].join("."))
}

static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([HG][0-9]{4}[A-Za-z]?)\t").unwrap());
static REF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<ref='([^']*)'>(.*?)</ref>").unwrap());
static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());
static BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<br[\t\n\f\r ]*/?>").unwrap());

fn clean(s: &str) -> String {
    unescape(&TAGS.replace_all(s, ""))
}

/// A definition's light HTML as text and markup: <br> becomes a paragraph, <ref='Jhn.13.35'> a
/// reference, and other tags are dropped.
fn meaning(s: &str) -> (String, String) {
    let s = s.trim().replace("__", "");
    let (mut text, mut markup) = (String::new(), String::new());
    for (i, p) in BREAK.split(&s).enumerate() {
        if p.trim().is_empty() {
            continue;
        }
        if i > 0 && !markup.is_empty() {
            markup.push_str("<p/>");
            text.push(' ');
        }
        let mut last = 0;
        for m in REF.captures_iter(p) {
            let (whole, target, label) = (m.get(0).unwrap(), &m[1], clean(&m[2]));
            let plain = clean(&p[last..whole.start()]);
            text.push_str(&plain);
            markup.push_str(&esc(&plain));
            let first = target.split(';').next().unwrap_or("").trim();
            let target =
                step_ref(first.trim_end_matches('.')).map_or(String::new(), numbering::osis);
            text.push_str(&label);
            markup.push_str(&format!("<r{}>{}</r>", attr("o", &target), esc(&label)));
            last = whole.end();
        }
        let plain = clean(&p[last..]);
        text.push_str(&plain);
        markup.push_str(&esc(&plain));
    }
    (squeeze(&text), squeeze(&markup))
}

/// A STEPBible brief lexicon (TBESH or TBESG): each line is an entry keyed by its Strong's number.
/// Without meanings only the gloss is kept, not the definition.
pub fn step(data: &str, meanings: bool) -> Vec<Headword> {
    data.lines()
        .filter(|line| LINE.is_match(line))
        .map(|line| {
            // eStrong, dStrong ("H0001G = …"), uStrong, word, transliteration, morphology, gloss,
            // meaning
            let mut f: Vec<&str> = line.split('\t').collect();
            f.resize(f.len().max(8), "");
            let key = f[1].split(' ').next().unwrap_or("").trim();
            let mut h = Headword {
                key: if key.is_empty() { f[0] } else { key }.into(),
                strong: norm_strong(f[0]).unwrap_or_default(),
                lemma: f[3].trim().into(),
                transliteration: f[4].trim().into(),
                morphology: f[5].trim().into(),
                gloss: f[6].trim().into(),
                ..Default::default()
            };
            if meanings {
                (h.text, h.markup) = meaning(f[7]);
            }
            if h.text.is_empty() {
                (h.text, h.markup) = (h.gloss.clone(), esc(&h.gloss));
            }
            h
        })
        .collect()
}

/// The English-numbered OSIS id of the first verse of a Hebrew-numbered reference, or "".
fn english_ref(r: &str) -> String {
    let first = r.split('-').next().unwrap_or("");
    osis_verse(first).map_or(String::new(), |id| {
        numbering::osis(numbering::convert(id, "hebrew", "english").unwrap_or(id))
    })
}

#[derive(Default)]
struct Bdb {
    id: String,
    text: String,
    markup: String,
    /// Each entry's text and markup, by id.
    entries: HashMap<String, (String, String)>,
}

impl Bdb {
    fn write(&mut self, s: &str) {
        self.text.push_str(s);
        self.markup.push_str(&esc(s));
    }

    /// A sense starts a paragraph with its number, and a verse reference points at the
    /// English-numbered verse. The page marks and the editors' status notes are left out.
    fn walk(&mut self, node: Node) {
        if node.is_text() {
            if !self.id.is_empty() {
                self.write(node.text().unwrap_or(""));
            }
            return;
        }
        let name = if node.is_element() {
            node.tag_name().name()
        } else {
            ""
        };
        match name {
            "entry" => {
                self.id = node.attribute("id").unwrap_or("").into();
                self.text.clear();
                self.markup.clear();
            }
            "status" | "page" => return,
            "sense" => {
                if !self.markup.is_empty() {
                    self.markup.push_str("<p/>");
                    self.text.push(' ');
                }
                if let Some(n) = node.attribute("n").filter(|n| !n.is_empty()) {
                    self.write(&format!("{n}. "));
                }
            }
            "ref" => {
                let to = english_ref(node.attribute("r").unwrap_or(""));
                self.markup.push_str(&format!("<r{}>", attr("o", &to)));
            }
            _ => {}
        }
        for child in node.children() {
            self.walk(child);
        }
        match name {
            "ref" => self.markup.push_str("</r>"),
            "entry" => {
                let read = (squeeze(&self.text), squeeze(&self.markup));
                self.entries.insert(std::mem::take(&mut self.id), read);
            }
            _ => {}
        }
    }
}

fn children<'a, 'i>(n: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children()
        .filter(move |c| c.is_element() && c.tag_name().name() == name)
}

/// An element's own text, without its children's.
fn own_text(n: Node) -> String {
    n.children()
        .filter(Node::is_text)
        .filter_map(|c| c.text())
        .collect()
}

/// The Open Scriptures Hebrew Lexicon: LexicalIndex.xml ties the entries of BrownDriverBriggs.xml
/// to words and Strong's numbers. One lexicon entry for each word of the index that has an entry in
/// BDB.
pub fn bdb(index: &str, lexicon: &str) -> Result<Vec<Headword>, String> {
    let lexicon = Document::parse(lexicon).map_err(|e| e.to_string())?;
    let mut read = Bdb::default();
    read.walk(lexicon.root_element());
    let index = Document::parse(index).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for part in children(index.root_element(), "part") {
        for e in children(part, "entry") {
            let w = children(e, "w").last();
            let xref = children(e, "xref").last();
            let of = |name| xref.and_then(|x| x.attribute(name)).unwrap_or("");
            let Some((text, markup)) = read.entries.get(of("bdb")).filter(|t| !t.0.is_empty())
            else {
                continue;
            };
            let lemma = w.map(own_text).unwrap_or_default().trim().to_string();
            let mut h = Headword {
                key: lemma.clone(),
                lemma,
                transliteration: w.and_then(|w| w.attribute("xlit")).unwrap_or("").into(),
                morphology: children(e, "pos").last().map(own_text).unwrap_or_default(),
                gloss: squeeze(&children(e, "def").last().map(own_text).unwrap_or_default()),
                text: text.clone(),
                markup: markup.clone(),
                ..Default::default()
            };
            if !of("strong").is_empty() {
                let number = format!("H{}{}", of("strong"), of("aug").to_uppercase());
                h.strong = norm_strong(&number).unwrap_or_default();
                h.key = h.strong.clone();
            }
            out.push(h);
        }
    }
    // The index is not in homonym order: sorted by number and letter, a lookup lists a word's senses
    // as BDB does.
    out.sort_by(|a, b| a.strong.cmp(&b.strong));
    if out.is_empty() {
        return Err("bible: no lexicon entries in the download".into());
    }
    Ok(out)
}
