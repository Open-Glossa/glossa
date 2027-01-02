//! Interleaf ".leaf" files: notes and cross-references tied to verses in the English numbering.
//! They are read by the format's own engine, which the Go side runs (internal/leafengine); this
//! turns what it read into a commentary and a cross-reference set. Highlights, reading logs,
//! chains, rules and drafts are counted and left out.
use super::builder::{esc, squeeze};
use super::numbering;
use crate::verse::{END_OF_CHAPTER, Range};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

const MARKS: &str = "highlights";
const READS: &str = "reading log entries";
const CHAINS: &str = "chains of passages";
const RULES: &str = "rules";
const DRAFTS: &str = "unfinished drafts";
const AI_REFS: &str = "cross-references made by AI or a tool and not checked by a person";
const REFS: &str = "references OpenGlossa cannot place";
const OTHER: &str = "lines OpenGlossa does not understand";

type Left = BTreeMap<&'static str, usize>;

#[derive(Deserialize, Default)]
#[serde(default)]
struct Header {
    title: Option<String>,
    by: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Blame {
    by: String,
    via: Option<String>,
    status: String,
    #[serde(rename = "verifiedBy")]
    verified_by: Option<String>,
}

/// One highlight, note, cross-reference or reading log entry.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Artifact {
    kind: String,
    id: String,
    #[serde(rename = "ref")]
    reference: String,
    from: String,
    to: String,
    bidirectional: bool,
    text: String,
    line: i64,
    blame: Blame,
}

impl Artifact {
    /// Whether AI or a tool made this and no person has checked it.
    fn proposed(&self) -> bool {
        self.blame.status == "proposed"
            || self.blame.by.starts_with("ai:") && self.blame.verified_by.is_none()
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Diagnostic {
    severity: String,
    code: String,
}

/// What the engine read.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Document {
    header: Header,
    artifacts: Option<Vec<Artifact>>,
    chains: Option<Vec<serde::de::IgnoredAny>>,
    rules: Option<Vec<serde::de::IgnoredAny>>,
    diagnostics: Option<Vec<Diagnostic>>,
}

#[derive(Deserialize)]
pub struct File {
    /// The file's name, without its folder.
    name: String,
    /// The text the engine was given.
    data: String,
    document: Document,
}

struct Note {
    at: Range,
    /// Source text, "[[REF]]" links still in it.
    paras: Vec<String>,
}

struct Xref {
    from: Range,
    to: Range,
    both: bool,
}

#[derive(Default)]
struct Parsed {
    title: String,
    by: String,
    source: String,
    upstream: String,
    licence: String,
    notes: Vec<Note>,
    xrefs: Vec<Xref>,
    left: Left,
}

fn chapter_verse(s: &str) -> Option<(i64, i64)> {
    let number = |s: &str| {
        (!s.is_empty() && s.len() <= 5 && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<i64>().ok())
            .flatten()
    };
    match s.split_once('.') {
        Some((c, v)) => Some((number(c)?, number(v)?)),
        None => Some((number(s)?, 0)),
    }
}

/// A reference in the forms verse.Parse knows, OSIS ones included.
fn plain_ref(s: &str) -> Option<Range> {
    if s.matches('.').count() < 2 || s.contains([' ', ':']) {
        return crate::verse::parse(s);
    }
    let one = |s: &str| {
        let p: Vec<&str> = s.split('.').collect();
        let [name, c, v] = p[..] else { return None };
        let b = crate::verse::lookup(name)?;
        numbering::make(b.number, c.parse().ok()?, v.parse().ok()?).ok()
    };
    let (a, z) = s.split_once('-').unwrap_or((s, s));
    let (start, end) = (one(a)?, one(z)?);
    (end >= start).then_some(Range { start, end })
}

/// "ROM", "ROM.8", "ROM.5-8", "ROM.8.1", "ROM.8.1-4" or "ISA.52.13-53.12", and the looser forms
/// such as "Rom 8:1-4".
fn leaf_ref(s: &str) -> Option<Range> {
    let s = s.replace('–', "-");
    let s = s.trim();
    let (code, numbers) = s.split_once('.').unwrap_or((s, ""));
    let n = super::usfm::book_code(&code.to_uppercase());
    if n == 0 {
        return plain_ref(s);
    }
    let make = |c, v| numbering::make(n, c, v).ok();
    if numbers.is_empty() {
        let chapters = numbering::book(n)?.chapters;
        return Some(Range {
            start: make(1, 1)?,
            end: make(chapters, END_OF_CHAPTER)?,
        });
    }
    let (from, to) = match numbers.split_once('-') {
        Some((a, z)) => (a, Some(z)),
        None => (numbers, None),
    };
    let (c1, mut v1) = chapter_verse(from)?;
    let has_verse = from.contains('.');
    let (mut c2, mut v2) = (c1, v1);
    if !has_verse {
        (v1, v2) = (1, END_OF_CHAPTER);
    }
    if let Some(to) = to {
        let (x, y) = chapter_verse(to)?;
        if to.contains('.') {
            (c2, v2) = (x, y);
        } else if has_verse {
            v2 = x;
        } else {
            c2 = x;
        }
    }
    let (start, end) = (make(c1, v1)?, make(c2, v2)?);
    (end >= start).then_some(Range { start, end })
}

/// Turns "source:john-chrysostom" into "John Chrysostom" and human:"Ann Lee" into "Ann Lee".
fn actor_name(actor: &str) -> String {
    let Some((kind, id)) = actor.split_once(':') else {
        return actor.into();
    };
    if id.starts_with('"') {
        return id.trim_matches('"').into();
    }
    if kind == "ai" || kind == "tool" {
        return id.into();
    }
    if id.len() <= 3 {
        return id.to_uppercase();
    }
    id.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(first) => first.to_uppercase().chain(c).collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Joins the lines of a note: a blank line ends a paragraph, and each "-" outline line is its own.
fn paragraphs<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut open = false;
    for l in lines {
        if l.is_empty() {
            open = false;
        } else if !open || l.starts_with("- ") {
            out.push(l.into());
            open = true;
        } else if let Some(last) = out.last_mut() {
            last.push(' ');
            last.push_str(l);
        }
    }
    out
}

/// Statements that cannot be used are counted, not refused, so that one bad line does not lose a
/// whole book; a file without the "by" header the format requires, or in another numbering, is
/// refused.
fn parse(file: &File) -> Result<Parsed, String> {
    let doc = &file.document;
    let mut f = Parsed::default();
    let mut left = |k, n: usize| *f.left.entry(k).or_default() += n;
    let mut bad_ref = false;
    for d in doc.diagnostics.iter().flatten() {
        match d.code.as_str() {
            "E007" => {
                return Err(
                    "uses another verse numbering; only \"v11n eng\" is part of the format".into(),
                );
            }
            "W007" => left(DRAFTS, 1),
            code if d.severity != "error" || code == "E001" => {}
            "E004" => {
                left(REFS, 1);
                bad_ref = true;
            }
            // The lines under a reference already counted.
            "E010" if bad_ref => {}
            _ => {
                left(OTHER, 1);
                bad_ref = false;
            }
        }
    }
    let by = doc.header.by.clone().unwrap_or_default();
    if by.is_empty() {
        return Err("has no \"by\" line saying who wrote it".into());
    }
    left(CHAINS, doc.chains.as_ref().map_or(0, Vec::len));
    left(RULES, doc.rules.as_ref().map_or(0, Vec::len));
    // Each target of one "xref" line is an artifact of its own.
    let mut last_line = -1;
    for a in doc.artifacts.iter().flatten() {
        // Cross-references the engine made from a chain are counted above and left out.
        if a.kind == "xref" && a.id.starts_with("chain:") {
            continue;
        }
        match a.kind.as_str() {
            "mark" => left(MARKS, 1),
            "read" => left(READS, 1),
            "note" => {
                let Some(at) = leaf_ref(&a.reference) else {
                    left(REFS, 1);
                    continue;
                };
                let mut paras = paragraphs(a.text.split('\n').map(str::trim));
                if paras.is_empty() {
                    continue;
                }
                let mut said = Vec::new();
                if a.blame.by != by {
                    said.push(actor_name(&a.blame.by));
                }
                if a.proposed() {
                    let mut who = a.blame.by.as_str();
                    let machine = who.starts_with("ai:") || who.starts_with("tool:");
                    if let (false, Some(via)) = (machine, &a.blame.via) {
                        who = via;
                    }
                    said.push(format!(
                        "Not checked by a person (added by {})",
                        actor_name(who)
                    ));
                }
                if !said.is_empty() {
                    paras.insert(0, format!("{}:", said.join(". ")));
                }
                f.notes.push(Note { at, paras });
            }
            "xref" => {
                if a.proposed() {
                    if a.line != last_line {
                        left(AI_REFS, 1);
                    }
                    last_line = a.line;
                    continue;
                }
                match (leaf_ref(&a.from), leaf_ref(&a.to)) {
                    (Some(from), Some(to)) => f.xrefs.push(Xref {
                        from,
                        to,
                        both: a.bidirectional,
                    }),
                    _ => left(REFS, 1),
                }
            }
            _ => left(OTHER, 1),
        }
    }
    f.title = doc.header.title.clone().unwrap_or_default();
    // The engine drops comments, so the ones saying where a file came from are read here.
    for line in file.data.split('\n') {
        for (key, value) in [
            ("# Source:", &mut f.source),
            ("# Upstream:", &mut f.upstream),
            ("# License:", &mut f.licence),
        ] {
            if let Some(v) = line.trim().strip_prefix(key) {
                if value.is_empty() {
                    *value = v.trim().into();
                }
            }
        }
    }
    f.by = by;
    Ok(f)
}

static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\[([^\[\]]+)\]\]").unwrap());

fn name_of(r: Range) -> String {
    if r.start == r.end {
        numbering::format(r.start)
    } else {
        numbering::format_range(r.start, r.end)
    }
}

fn link(r: Range) -> String {
    format!(
        "<r o=\"{}\">{}</r>",
        numbering::osis(r.start),
        esc(&name_of(r))
    )
}

/// Note paragraphs as module markup and plain text, linking "[[REF]]".
fn note_markup(paras: &[String]) -> (String, String) {
    let (mut markup, mut text) = (Vec::new(), Vec::new());
    for p in paras {
        let (mut m, mut t, mut last) = (String::new(), String::new(), 0);
        for found in LINK.captures_iter(p) {
            let Some(r) = leaf_ref(&found[1]) else {
                continue;
            };
            let whole = found.get(0).unwrap();
            m.push_str(&esc(&p[last..whole.start()]));
            t.push_str(&p[last..whole.start()]);
            m.push_str(&link(r));
            t.push_str(&name_of(r));
            last = whole.end();
        }
        m.push_str(&esc(&p[last..]));
        t.push_str(&p[last..]);
        markup.push(squeeze(&m));
        text.push(squeeze(&t));
    }
    (markup.join("<p/>"), text.join(" "))
}

#[derive(Serialize)]
pub struct Verse {
    id: i64,
    end: i64,
    text: String,
    markup: String,
}

/// One row for each first verse. Notes that start on the same verse share it, and when they cover
/// different passages each says which.
fn commentary(mut notes: Vec<&Note>) -> Vec<Verse> {
    notes.sort_by(|a, b| {
        a.at.start
            .cmp(&b.at.start)
            .then_with(|| b.at.end.cmp(&a.at.end))
    });
    notes
        .chunk_by(|a, b| a.at.start == b.at.start)
        .map(|group| {
            let first = group[0].at;
            let mixed = group.iter().any(|n| n.at.end != first.end);
            let (mut markups, mut texts): (Vec<String>, Vec<String>) = Default::default();
            for n in group {
                let mut paras = n.paras.clone();
                if mixed {
                    paras.insert(0, format!("On {}:", name_of(n.at)));
                }
                let (m, t) = note_markup(&paras);
                if !markups.contains(&m) {
                    markups.push(m);
                    texts.push(t);
                }
            }
            Verse {
                id: first.start,
                end: first.end,
                markup: markups.join("<p/>"),
                text: texts.join(" "),
            }
        })
        .collect()
}

/// One row for each verse. A passage within one chapter gives its references to each of its verses;
/// a longer one only to its first.
fn cross_references(xrefs: &[&Xref]) -> Vec<Verse> {
    let mut targets: BTreeMap<i64, Vec<Range>> = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut add = |from: Range, to: Range| {
        let within = from.end / 1000 == from.start / 1000 && from.end % 1000 != END_OF_CHAPTER;
        let last = if within { from.end } else { from.start };
        for id in from.start..=last {
            if seen.insert((id, to.start, to.end)) {
                targets.entry(id).or_default().push(to);
            }
        }
    };
    for x in xrefs {
        add(x.from, x.to);
        if x.both {
            add(x.to, x.from);
        }
    }
    targets
        .into_iter()
        .map(|(id, to)| Verse {
            id,
            end: id,
            markup: to.iter().map(|&r| link(r)).collect::<Vec<_>>().join("; "),
            text: to
                .iter()
                .map(|&r| name_of(r))
                .collect::<Vec<_>>()
                .join("; "),
        })
        .collect()
}

/// The files of one work, such as a commentary published one book to a file.
#[derive(Serialize)]
pub struct Work {
    /// The work's name: the one file's whole title, or the title the files share.
    name: String,
    /// Its author as the "by" line names them, in words.
    author: String,
    source: String,
    upstream: String,
    /// Each file's "# License:" comment.
    licences: Vec<String>,
    commentary: Vec<Verse>,
    cross_references: Vec<Verse>,
}

#[derive(Serialize)]
pub struct Converted {
    works: Vec<Work>,
    /// What was not imported, by plain description, in the order it is reported.
    left: Vec<(&'static str, usize)>,
}

/// Groups files that have the same author and, apart from a book name at the end, the same title.
pub fn convert(files: &[File]) -> Result<Converted, String> {
    struct Group {
        by: String,
        title: String,
        full_title: String,
        files: Vec<Parsed>,
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut left = Left::new();
    for file in files {
        let f = parse(file).map_err(|e| format!("bible: {} {e}", file.name))?;
        for (k, n) in &f.left {
            *left.entry(k).or_default() += n;
        }
        let stem = file
            .name
            .rsplit_once('.')
            .map_or(file.name.as_str(), |x| x.0);
        let full = if f.title.is_empty() { stem } else { &f.title }.to_string();
        let mut title = full.as_str();
        if let Some(i) = full.rfind(" — ").filter(|&i| i > 0) {
            let named = crate::verse::lookup(&full[i + " — ".len()..]).is_some();
            if named || super::usfm::book_code(&stem.to_uppercase()) != 0 {
                title = &full[..i];
            }
        }
        match groups.iter_mut().find(|g| g.by == f.by && g.title == title) {
            Some(g) => g.files.push(f),
            None => groups.push(Group {
                by: f.by.clone(),
                title: title.into(),
                full_title: full.clone(),
                files: vec![f],
            }),
        }
    }
    let works = groups
        .into_iter()
        .map(|g| Work {
            name: if g.files.len() == 1 {
                g.full_title
            } else {
                g.title
            },
            author: actor_name(&g.by),
            source: g.files[0].source.clone(),
            upstream: g.files[0].upstream.clone(),
            licences: g.files.iter().map(|f| f.licence.clone()).collect(),
            commentary: commentary(g.files.iter().flat_map(|f| &f.notes).collect()),
            cross_references: cross_references(
                &g.files.iter().flat_map(|f| &f.xrefs).collect::<Vec<_>>(),
            ),
        })
        .collect();
    let order = [MARKS, READS, CHAINS, RULES, DRAFTS, AI_REFS, REFS, OTHER];
    Ok(Converted {
        works,
        left: order
            .into_iter()
            .filter_map(|k| left.get(k).filter(|&&n| n > 0).map(|&n| (k, n)))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references() {
        for (input, want) in [
            ("ROM", "Romans 1-16"),
            ("PSA.51", "Psalms 51"),
            ("ROM.5-8", "Romans 5-8"),
            ("ROM.8.1-4", "Romans 8:1-4"),
            ("ISA.52.13-53.12", "Isaiah 52:13-53:12"),
            ("WIS.2.23", "Wisdom of Solomon 2:23"),
            ("Rom 8:15", "Romans 8:15"),
            ("XYZ.1", ""),
        ] {
            assert_eq!(
                leaf_ref(input).map_or(String::new(), name_of),
                want,
                "{input}"
            );
        }
    }
}
