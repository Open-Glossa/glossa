//! Installing what an importer read as a module: checking what it is called, filling in what the
//! source does not say, and writing the file.
use super::builder::{Doc, Verse};
use super::library::valid_id;
use super::{numbering, write};
use crate::licence::Licence;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// The module to make. The licence is the one the user stated.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Options {
    /// The folder of installed modules.
    pub dir: String,
    /// bible (default), commentary, crossref, dictionary or lexicon.
    pub kind: String,
    /// Where the source came from, to name in an error.
    pub path: String,
    pub id: String,
    pub name: String,
    pub abbreviation: String,
    pub language: String,
    pub versification: String,
    pub source: String,
    pub version: String,
    pub licence: Licence,
    /// An optional full versification table.
    pub mapping_file: String,
    /// Versification rows supplied by the importer, such as a SWORD numbering's.
    pub mappings: Option<Vec<write::Mapping>>,
    pub replace: bool,
}

#[derive(Serialize)]
pub struct Meta {
    id: String,
    kind: String,
    name: String,
    abbreviation: String,
    language: String,
    versification: String,
    licence: Licence,
    source: String,
    version: String,
    books: Vec<String>,
    verse_count: i64,
    created_at: i64,
}

#[derive(Serialize)]
pub struct Installed {
    /// The module, written beside its place; the caller moves it there once nothing reads the old one.
    meta: Meta,
    written: String,
    warnings: Vec<String>,
}

static LANGUAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z]{2,8}(-[A-Za-z0-9]{1,8})*$").expect("pattern"));

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        match c {
            'a'..='z' | '0'..='9' => out.push(c),
            ' ' | '-' | '_' if !out.is_empty() => out.push('-'),
            _ => {}
        }
    }
    out.trim_matches('-').into()
}

fn first<'a>(a: &'a str, b: &'a str) -> &'a str {
    if a.is_empty() { b } else { a }
}

fn books_of(verses: &[Verse]) -> Vec<String> {
    let mut out = Vec::new();
    let mut last = 0;
    for v in verses {
        let n = v.id / 1_000_000;
        if n != last {
            out.push(numbering::book(n).map_or_else(String::new, |b| b.osis.to_string()));
            last = n;
        }
    }
    out
}

/// Makes one entry of consecutive verses with the same text, as commentaries store a note on
/// several verses once per verse.
fn join_repeats(verses: Vec<Verse>) -> Vec<Verse> {
    let mut out: Vec<Verse> = Vec::new();
    for v in verses {
        if let Some(last) = out.last_mut()
            && last.markup == v.markup
            && v.id / 1_000_000 == last.id / 1_000_000
            && v.id / 1000 % 1000 == last.end / 1000 % 1000
            && v.id % 1000 == last.end % 1000 + 1
        {
            last.end = v.end;
            continue;
        }
        out.push(v);
    }
    out
}

fn describe(o: &Options, doc: &Doc) -> Result<Meta, String> {
    let mut name = first(&o.name, &doc.name).to_string();
    if name.is_empty() {
        return Err("bible: the source has no title; give the module a name".into());
    }
    let language = first(first(&o.language, &doc.language), "und").to_string();
    if !LANGUAGE.is_match(&language) {
        return Err(format!("bible: {language:?} is not a BCP 47 language tag"));
    }
    let versification = first(&o.versification.to_lowercase(), "english").to_string();
    let mut abbreviation = o.abbreviation.clone();
    let id = match o.id.as_str() {
        "" => slug(first(&abbreviation, &name)),
        id => id.into(),
    };
    if !valid_id(&id) {
        return Err(format!(
            "bible: module ID {id:?} must be lowercase letters, digits, - or _"
        ));
    }
    if abbreviation.is_empty() {
        abbreviation = id.to_uppercase();
    }
    name.shrink_to_fit();
    let created_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or_default());
    Ok(Meta {
        id,
        kind: first(&o.kind, "bible").into(),
        name,
        abbreviation,
        language,
        versification,
        licence: o.licence.clone(),
        source: o.source.clone(),
        version: o.version.clone(),
        books: books_of(&doc.verses),
        verse_count: i64::try_from(doc.verses.len()).unwrap_or_default(),
        created_at,
    })
}

/// The verse an OSIS reference such as "Bible:Gen.1.1" names.
fn osis_verse(r: &str) -> Result<i64, String> {
    let r = r.split_once(':').map_or(r, |(_, after)| after);
    let p: Vec<&str> = r.split('.').collect();
    if p.len() < 3 {
        return Err("not a verse reference".into());
    }
    let b = crate::verse::lookup(p[0]).ok_or_else(|| format!("unknown book {:?}", p[0]))?;
    let verse = p[2].trim_end_matches(|c| "abcdefgh!".contains(c));
    match (p[1].parse(), verse.parse()) {
        (Ok(c), Ok(v)) => numbering::make(b.number, c, v),
        _ => Err("bad numbers".into()),
    }
}

/// A versification table: lines "system<TAB>module ref<TAB>system ref", with OSIS references. Blank
/// lines and lines starting with # are ignored.
fn read_mapping(path: &str) -> Result<Vec<write::Mapping>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("open {path}: {e}"))?;
    let file = Path::new(path)
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut out = Vec::new();
    for (n, line) in (1..).zip(text.lines()) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let p: Vec<&str> = line.split('\t').collect();
        if p.len() != 3 {
            return Err(format!(
                "bible: {file} line {n}: want 3 tab-separated fields"
            ));
        }
        let fail = |e: String| format!("bible: {file} line {n}: {e}");
        out.push(write::Mapping {
            system: p[0].to_lowercase(),
            module: osis_verse(p[1]).map_err(fail)?,
            system_id: osis_verse(p[2]).map_err(fail)?,
        });
    }
    Ok(out)
}

/// Writes what an importer collected as a module file, beside where it goes.
pub fn install(mut o: Options, mut doc: Doc) -> Result<Installed, String> {
    if o.kind == "commentary" || o.kind == "crossref" {
        doc.verses = join_repeats(doc.verses);
    }
    if doc.verses.is_empty() {
        return Err(format!("bible: no verses found in {}", o.path));
    }
    let meta = describe(&o, &doc)?;
    let mut maps = o.mappings.take().unwrap_or_default();
    if !o.mapping_file.is_empty() {
        maps.extend(read_mapping(&o.mapping_file)?);
    }
    std::fs::create_dir_all(&o.dir).map_err(|e| format!("mkdir {}: {e}", o.dir))?;
    let place = Path::new(&o.dir).join(format!("{}.db", meta.id));
    if !o.replace && place.exists() {
        return Err(format!("bible: module {:?} is already installed", meta.id));
    }
    let written = format!("{}.tmp", place.to_string_lossy());
    let _ = std::fs::remove_file(&written);
    let row = write::Meta {
        id: meta.id.clone(),
        kind: meta.kind.clone(),
        name: meta.name.clone(),
        abbreviation: meta.abbreviation.clone(),
        language: meta.language.clone(),
        versification: meta.versification.clone(),
        licence: serde_json::to_string(&meta.licence).map_err(|e| e.to_string())?,
        source: meta.source.clone(),
        version: meta.version.clone(),
        books: meta.books.join(" "),
        verse_count: meta.verse_count,
        created_at: meta.created_at,
    };
    if let Err(e) = write::create(&written, row, doc.verses, maps) {
        let _ = std::fs::remove_file(&written);
        return Err(e);
    }
    Ok(Installed {
        meta,
        written,
        warnings: doc.warnings,
    })
}
