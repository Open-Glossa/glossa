//! Commentaries, cross-references, lexicons and word studies over the installed modules:
//! reference.for_passage, lexicon.lookup and word.study.
use super::dict::{self, Headword};
use super::library::{Failure, get, list, parse_ref};
use super::module::{self, Opened};
use super::{builder, numbering, study};
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::LazyLock;

fn bad_params(message: &str) -> Failure {
    Failure {
        code: "bad_params",
        message: message.into(),
    }
}

fn failed(m: &Opened, e: String) -> Failure {
    Failure {
        code: "failed",
        message: format!("{}: {e}", m.meta.id),
    }
}

/// The installed modules of the given kinds, or the named ones.
fn modules_of(dir: &str, ids: &[String], kinds: &[&str]) -> Result<Vec<Opened>, Failure> {
    let ids: Vec<String> = if ids.is_empty() {
        list(dir, "all")?
            .into_iter()
            .filter(|m| kinds.contains(&m.kind.as_str()))
            .map(|m| m.id)
            .collect()
    } else {
        ids.to_vec()
    };
    ids.iter().map(|id| get(dir, id)).collect()
}

fn base(versification: &str) -> String {
    match versification {
        "" => "english".into(),
        v => v.to_lowercase(),
    }
}

/// Converts verses into a module's numbering (into_module) or out of it.
fn convert(m: &Opened, ids: &[i64], base: &str, into_module: bool) -> Result<Vec<i64>, String> {
    module::map(m.handle, ids, base, &m.meta.versification, into_module)
}

/// The verses from start to end of a passage given in the base numbering.
fn read_in(m: &Opened, start: i64, end: i64, base: &str) -> Result<Vec<module::Verse>, String> {
    let ends = convert(m, &[start, end], base, true)?;
    module::read(m.handle, ends[0], ends[1])
}

fn name(id: i64, end: i64) -> String {
    if end == 0 || end == id {
        numbering::format(id)
    } else {
        numbering::format_range(id, end)
    }
}

fn is_zero(v: &i64) -> bool {
    *v == 0
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct ForPassage {
    pub r#ref: String,
    /// The numbering of ref: english (default) or hebrew.
    pub versification: String,
    /// Commentaries and cross-reference sets to use; all installed ones when empty.
    pub modules: Vec<String>,
    /// Whether the cross-references in installed Bibles' notes are included (default true).
    pub bible_notes: Option<bool>,
}

#[derive(Serialize)]
pub struct Entry {
    id: i64,
    #[serde(skip_serializing_if = "is_zero")]
    end: i64,
    #[serde(rename = "ref")]
    reference: String,
    text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    markup: String,
}

#[derive(Serialize)]
pub struct Commentary {
    module: String,
    name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    attribution: String,
    entries: Vec<Entry>,
}

#[derive(Serialize)]
pub struct CrossRef {
    /// The verse of the passage, in the requested numbering.
    from: i64,
    from_ref: String,
    /// The target's OSIS reference.
    to: String,
    to_ref: String,
    sources: Vec<String>,
}

#[derive(Serialize)]
pub struct Passage {
    #[serde(rename = "ref")]
    reference: String,
    commentaries: Vec<Commentary>,
    cross_references: Vec<CrossRef>,
}

static NOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<x>(.*?)</x>").expect("pattern"));
static TARGET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"<r o="([^"]+)">([^<]*)</r>"#).expect("pattern"));
static ENTITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("&(amp|lt|gt|quot);").expect("pattern"));

fn unescape(s: &str) -> String {
    ENTITY
        .replace_all(s, |m: &Captures| match &m[1] {
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            _ => "\"",
        })
        .into_owned()
}

/// The verse an OSIS reference such as "Bible:Rom.8.28" names.
fn osis_verse(r: &str) -> Option<i64> {
    let r = r.split_once(':').map_or(r, |(_, after)| after);
    let mut p = r.split('.');
    let (book, c, v) = (p.next()?, p.next()?, p.next()?);
    let b = crate::verse::lookup(book)?;
    let v = v.trim_end_matches(|c| "abcdefgh!".contains(c));
    crate::verse::make(b, c.parse().ok()?, v.parse().ok()?)
}

#[derive(Default)]
struct CrossRefs {
    by_key: HashMap<(i64, String), usize>,
    items: Vec<CrossRef>,
}

impl CrossRefs {
    /// Collects the <r> targets of markup: all of them for a cross-reference set, those inside
    /// cross-reference notes for a Bible.
    fn add(&mut self, from: i64, markup: &str, module: &str, notes_only: bool) {
        let parts: Vec<&str> = if notes_only {
            NOTE.captures_iter(markup)
                .map(|m| m.get(1).map_or("", |g| g.as_str()))
                .collect()
        } else {
            vec![markup]
        };
        for m in parts.iter().flat_map(|p| TARGET.captures_iter(p)) {
            let to = m[1].to_string();
            if let Some(&i) = self.by_key.get(&(from, to.clone())) {
                let sources = &mut self.items[i].sources;
                if !sources.iter().any(|s| s == module) {
                    sources.push(module.into());
                }
                continue;
            }
            let mut to_ref = unescape(&m[2]).trim().to_string();
            if let Some(id) = osis_verse(&to)
                && (to_ref.is_empty() || to_ref.contains(['<', '>']))
            {
                to_ref = numbering::format(id);
            }
            self.by_key.insert((from, to.clone()), self.items.len());
            self.items.push(CrossRef {
                from,
                from_ref: numbering::format(from),
                to,
                to_ref,
                sources: vec![module.into()],
            });
        }
    }

    /// In the passage's order; for one verse, those most modules give first.
    fn list(mut self) -> Vec<CrossRef> {
        self.items
            .sort_by(|a, b| (a.from.cmp(&b.from)).then(b.sources.len().cmp(&a.sources.len())));
        self.items
    }
}

/// Every installed commentary entry and cross-reference for a passage.
pub fn for_passage(dir: &str, q: &ForPassage) -> Result<Passage, Failure> {
    let r = parse_ref(&q.r#ref)?;
    let base = base(&q.versification);
    let mut commentaries = Vec::new();
    let mut refs = CrossRefs::default();
    for m in modules_of(dir, &q.modules, &["commentary", "crossref"])? {
        let verses = read_in(&m, r.start, r.end, &base)?;
        if m.meta.kind == "crossref" {
            for v in verses {
                let from = convert(&m, &[v.id], &base, false)?[0];
                refs.add(from, &v.markup, &m.meta.id, false);
            }
            continue;
        }
        let entries: Vec<Entry> = verses
            .into_iter()
            .map(|v| Entry {
                id: v.id,
                end: if v.end == v.id { 0 } else { v.end },
                reference: name(v.id, v.end),
                text: v.text,
                markup: v.markup,
            })
            .collect();
        if !entries.is_empty() {
            commentaries.push(Commentary {
                module: m.meta.id.clone(),
                name: m.meta.name.clone(),
                attribution: m.meta.licence.attribution_line(),
                entries,
            });
        }
    }
    if q.bible_notes.unwrap_or(true) {
        for m in modules_of(dir, &[], &["bible"])? {
            for v in read_in(&m, r.start, r.end, &base)? {
                let from = convert(&m, &[v.id], &base, false)?[0];
                refs.add(from, &v.markup, &m.meta.id, true);
            }
        }
    }
    Ok(Passage {
        reference: numbering::format_range(r.start, r.end),
        commentaries,
        cross_references: refs.list(),
    })
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Lookup {
    /// A Strong's number.
    pub strong: String,
    /// An original-language word or a headword; accents and vowel points are ignored.
    pub word: String,
    /// An English meaning or a transliteration.
    pub english: String,
    /// Lexicons and dictionaries to use; all installed ones when empty.
    pub modules: Vec<String>,
    /// Most entries per module (default 20).
    pub limit: i64,
    /// With word, headwords that begin with it are found too.
    pub prefix: bool,
}

#[derive(Serialize)]
pub struct Found {
    module: String,
    kind: String,
    name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    attribution: String,
    #[serde(flatten)]
    headword: Headword,
}

fn found(m: &Opened, headword: Headword) -> Found {
    Found {
        module: m.meta.id.clone(),
        kind: m.meta.kind.clone(),
        name: m.meta.name.clone(),
        attribution: m.meta.licence.attribution_line(),
        headword,
    }
}

/// Only dictionaries and lexicons have headwords.
fn headwords(
    m: &Opened,
    strong: &str,
    word: &str,
    prefix: bool,
    limit: i64,
) -> Result<Vec<Headword>, String> {
    if !["dictionary", "lexicon"].contains(&m.meta.kind.as_str()) {
        return Ok(Vec::new());
    }
    dict::lookup(m.handle, strong, &study::fold(word), prefix, limit)
}

/// Looks up a Strong's number or a word in the installed lexicons and dictionaries.
pub fn lookup(dir: &str, q: &Lookup) -> Result<Vec<Found>, Failure> {
    let mut strong = String::new();
    if !q.strong.is_empty() {
        strong = builder::norm_strong(&q.strong)
            .ok_or_else(|| bad_params("strong must look like H7225 or G26"))?;
    } else if q.word.trim().is_empty() && q.english.trim().is_empty() {
        return Err(bad_params(
            "lexicon.lookup: strong, word or english is required",
        ));
    }
    let limit = if q.limit <= 0 { 20 } else { q.limit };
    let mut modules = modules_of(dir, &q.modules, &["lexicon", "dictionary"])?;
    modules.sort_by_key(|m| m.meta.kind != "lexicon");
    let english = strong.is_empty() && q.word.trim().is_empty();
    let mut out = Vec::new();
    for m in &modules {
        if (!strong.is_empty() || english) && m.meta.kind != "lexicon" {
            continue;
        }
        let hits = if english {
            let limit = usize::try_from(limit).unwrap_or_default();
            dict::english(m.handle, &q.english, limit)
        } else {
            let prefix = q.prefix && strong.is_empty();
            headwords(m, &strong, &q.word, prefix, limit)
        }
        .map_err(|e| failed(m, e))?;
        out.extend(hits.into_iter().map(|h| found(m, h)));
    }
    for entry in &mut out {
        follow_link(&modules, entry)?;
    }
    Ok(out)
}

/// Resolves an entry that only points to a headword ("@LINK ἀγαπάω"). Some SWORD lexicons are just
/// such an index from Strong's numbers into a companion lexicon, so the headword is looked up in
/// every lexicon and dictionary asked. Without a match the entry reads "See ἀγαπάω".
fn follow_link(modules: &[Opened], entry: &mut Found) -> Result<(), Failure> {
    let Some(target) = entry.headword.text.trim().strip_prefix("@LINK") else {
        return Ok(());
    };
    let target = target.trim().to_string();
    for m in modules {
        let mut hits = headwords(m, "", &target, false, 1).map_err(|e| failed(m, e))?;
        if hits.len() == 1 && !hits[0].text.trim().starts_with("@LINK") {
            let mut headword = hits.remove(0);
            headword.strong = std::mem::take(&mut entry.headword.strong);
            *entry = found(m, headword);
            return Ok(());
        }
    }
    let see = format!("See {target}.");
    entry.headword.lemma = target;
    entry.headword.text = see.clone();
    entry.headword.markup = see;
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WordStudy {
    pub strong: String,
    /// Bibles to search; all installed ones when empty.
    pub modules: Vec<String>,
    pub r#ref: String,
    /// The numbering of ref: english (default) or hebrew.
    pub versification: String,
    /// Most verses listed per rendering (default 50).
    pub limit: i64,
}

#[derive(Serialize)]
pub struct Rendering {
    /// The words tagged with the number, lower-cased.
    text: String,
    count: i64,
    /// The first verses, in the requested numbering.
    refs: Vec<String>,
    ids: Vec<i64>,
}

#[derive(Serialize)]
pub struct StudiedBible {
    module: String,
    name: String,
    occurrences: i64,
    verses: i64,
    renderings: Vec<Rendering>,
}

#[derive(Serialize)]
pub struct Study {
    strong: String,
    occurrences: i64,
    bibles: Vec<StudiedBible>,
}

/// Where a Strong's number occurs in the tagged Bibles, grouped by how each renders it.
pub fn word_study(dir: &str, q: &WordStudy) -> Result<Study, Failure> {
    let number = builder::norm_strong(&q.strong)
        .ok_or_else(|| bad_params("strong must look like H7225 or G26"))?;
    let limit = usize::try_from(q.limit).unwrap_or_default();
    let limit = if limit == 0 { 50 } else { limit };
    let range = match q.r#ref.as_str() {
        "" => None,
        r => Some(parse_ref(r)?),
    };
    let base = base(&q.versification);
    let mut out = Study {
        strong: number.clone(),
        occurrences: 0,
        bibles: Vec::new(),
    };
    for m in modules_of(dir, &q.modules, &["bible"])? {
        let (start, end) = match range {
            None => (0, 999_999_999),
            Some(r) => {
                let ends = convert(&m, &[r.start, r.end], &base, true)?;
                (ends[0], ends[1])
            }
        };
        let bible =
            study_module(&m, &number, start, end, &base, limit).map_err(|e| failed(&m, e))?;
        if bible.verses > 0 {
            out.occurrences += bible.occurrences;
            out.bibles.push(bible);
        }
    }
    Ok(out)
}

fn study_module(
    m: &Opened,
    number: &str,
    start: i64,
    end: i64,
    base: &str,
    limit: usize,
) -> Result<StudiedBible, String> {
    let mut out = StudiedBible {
        module: m.meta.id.clone(),
        name: m.meta.name.clone(),
        occurrences: 0,
        verses: 0,
        renderings: Vec::new(),
    };
    let mut by_text: HashMap<String, usize> = HashMap::new();
    for v in study::renderings(m.handle, number, start, end)? {
        out.verses += 1;
        for text in v.texts {
            let text = if text.is_empty() {
                "(untranslated)".into()
            } else {
                text
            };
            out.occurrences += 1;
            let i = *by_text.entry(text).or_insert_with_key(|text| {
                out.renderings.push(Rendering {
                    text: text.clone(),
                    count: 0,
                    refs: Vec::new(),
                    ids: Vec::new(),
                });
                out.renderings.len() - 1
            });
            let rendering = &mut out.renderings[i];
            rendering.count += 1;
            if rendering.refs.len() < limit && rendering.ids.last() != Some(&v.id) {
                let there = convert(m, &[v.id], base, false)?[0];
                rendering.refs.push(numbering::format(there));
                rendering.ids.push(there);
            }
        }
    }
    out.renderings
        .sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.text.cmp(&b.text)));
    Ok(out)
}
