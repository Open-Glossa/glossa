//! What a book file says about itself: title, people, year, publisher, subjects, rights. PDF files
//! are still read by the app, which hands what it found here to be tidied.

use crate::commands::{Res, params};
use crate::extract::clean;
use crate::reader::{pieces_text, zip_entry};
use crate::xmltree::{self, Element};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::LazyLock;

/// The start of a text file that is read for its details.
const HEAD: u64 = 64 << 10;

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Person {
    pub(crate) name: String,
    pub(crate) sort_name: String,
    /// author, editor or translator
    pub(crate) role: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Meta {
    pub(crate) title: String,
    pub(crate) subtitle: String,
    pub(crate) language: String,
    pub(crate) year: i64,
    pub(crate) publisher: String,
    #[serde(rename = "ISBN")]
    pub(crate) isbn: String,
    pub(crate) series: String,
    pub(crate) series_no: String,
    pub(crate) rights: String,
    #[serde(deserialize_with = "list")]
    pub(crate) people: Vec<Person>,
    #[serde(deserialize_with = "list")]
    pub(crate) subjects: Vec<String>,
}

/// The app writes an empty list as null.
fn list<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

fn person(name: &str) -> Person {
    Person {
        name: name.into(),
        ..Person::default()
    }
}

/// "John Calvin" as "Calvin, John". Names that already have a comma are kept.
pub(crate) fn sort_name(name: &str) -> String {
    let parts: Vec<&str> = name.split_whitespace().collect();
    match parts.split_last() {
        Some((last, rest)) if !rest.is_empty() && !name.contains(',') => {
            format!("{last}, {}", rest.join(" "))
        }
        _ => name.to_string(),
    }
}

impl Meta {
    fn tidy(&mut self) {
        for field in [
            &mut self.title,
            &mut self.subtitle,
            &mut self.language,
            &mut self.publisher,
            &mut self.isbn,
            &mut self.rights,
            &mut self.series,
            &mut self.series_no,
        ] {
            *field = clean(field);
        }
        let mut seen = HashSet::new();
        self.people.retain_mut(|p| {
            p.name = clean(&p.name);
            if p.role.is_empty() {
                p.role = "author".into();
            }
            if p.name.is_empty() || !seen.insert((p.role.clone(), p.name.clone())) {
                return false;
            }
            p.sort_name = clean(&p.sort_name);
            if p.sort_name.is_empty() {
                p.sort_name = sort_name(&p.name);
            }
            true
        });
        let mut seen = HashSet::new();
        self.subjects = std::mem::take(&mut self.subjects)
            .iter()
            .map(|s| clean(s))
            .filter(|s| !s.is_empty() && seen.insert(s.to_lowercase()))
            .collect();
    }

    fn add_rights(&mut self, words: &str) {
        let words = words.trim();
        if words.is_empty() || self.rights.contains(words) {
            return;
        }
        if !self.rights.is_empty() {
            self.rights += "; ";
        }
        self.rights += words;
    }
}

static YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^0-9])([0-9]{4})").expect("pattern"));

fn year_of(date: &str) -> i64 {
    YEAR.captures(date)
        .and_then(|m| m[1].parse().ok())
        .unwrap_or(0)
}

/// The ISBN in an identifier, or nothing.
fn isbn_of(id: &str, scheme: &str) -> String {
    let s = id.trim().to_uppercase();
    let s = s.strip_prefix("URN:ISBN:").unwrap_or(&s);
    let s = s.strip_prefix("ISBN:").unwrap_or(s);
    let s = s.trim().replace(['-', ' '], "");
    let digits = s.as_bytes();
    let shaped = |b: &[u8]| {
        b.len() == 10
            && b[..9].iter().all(u8::is_ascii_digit)
            && (b[9].is_ascii_digit() || b[9] == b'X')
    };
    let isbn = shaped(digits)
        || digits.len() == 13
            && (digits.starts_with(b"978") || digits.starts_with(b"979"))
            && shaped(&digits[3..]);
    if isbn || (scheme.eq_ignore_ascii_case("isbn") && !s.is_empty()) {
        s
    } else {
        String::new()
    }
}

fn split_list(s: &str) -> impl Iterator<Item = &str> {
    s.split([',', ';']).filter(|part| !part.is_empty())
}

// EPUB (OCF container, OPF package metadata)

const LICENCE_PROPS: &[&str] = &[
    "dcterms:license",
    "dcterms:rights",
    "cc:license",
    "xmp:rights",
];

fn epub(path: &str) -> Result<Meta, String> {
    let container = xmltree::parse(&zip_entry(path, "META-INF/container.xml")?)
        .map_err(|_| "epub container: no package document")?;
    let package = container
        .named("rootfiles")
        .flat_map(|r| r.named("rootfile"))
        .next()
        .map(|r| r.attr("full-path").to_string())
        .ok_or("epub container: no package document")?;
    let package = package.trim_start_matches("./");
    opf(&zip_entry(path, package)?)
}

fn opf(bytes: &[u8]) -> Result<Meta, String> {
    let root = xmltree::parse(bytes).map_err(|e| format!("epub package: {e}"))?;
    let elements: Vec<&Element> = root
        .named("metadata")
        .flat_map(|m| m.children.iter())
        .collect();
    // EPUB 3: <meta refines="#id" property="role">
    let mut refines: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    for e in &elements {
        let target = e.attr("refines");
        if e.name == "meta" && !target.is_empty() {
            let id = target.strip_prefix('#').unwrap_or(target);
            let properties = refines.entry(id).or_default();
            properties.insert(e.attr("property"), e.text.trim());
        }
    }
    let refined = |id: &str, property: &str| {
        refines
            .get(id)
            .and_then(|r| r.get(property))
            .copied()
            .unwrap_or("")
    };
    let mut m = Meta::default();
    for e in &elements {
        let id = e.attr("id");
        let v = e.text.trim();
        match e.name.as_str() {
            "title" => {
                if refined(id, "title-type") == "subtitle" {
                    m.subtitle = v.into();
                } else if m.title.is_empty() {
                    m.title = v.into();
                }
            }
            "creator" | "contributor" => {
                let role = match e.attr("role") {
                    "" => refined(id, "role"),
                    role => role,
                };
                let known = match role {
                    "aut" => "author",
                    "edt" => "editor",
                    "trl" => "translator",
                    _ => "",
                };
                if known.is_empty() && e.name == "contributor" {
                    continue;
                }
                let sort = match e.attr("file-as") {
                    "" => refined(id, "file-as"),
                    sort => sort,
                };
                m.people.push(Person {
                    name: v.into(),
                    sort_name: sort.into(),
                    role: known.into(),
                });
            }
            "language" if m.language.is_empty() => m.language = v.into(),
            "date" if m.year == 0 => m.year = year_of(v),
            "publisher" => m.publisher = v.into(),
            "identifier" if m.isbn.is_empty() => {
                let scheme = format!("{}{}", e.attr("scheme"), refined(id, "identifier-type"));
                m.isbn = isbn_of(v, &scheme);
            }
            "subject" => m.subjects.push(v.into()),
            "rights" => m.add_rights(v),
            "link" if e.attr("rel").contains("license") => m.add_rights(e.attr("href")),
            // Series information: EPUB 3 collections and the widely used calibre:series.
            "meta" => {
                let (property, name) = (e.attr("property"), e.attr("name"));
                let own = e.attr("refines").is_empty();
                if property == "belongs-to-collection" && own {
                    m.series = v.into();
                    m.series_no = refined(id, "group-position").into();
                } else if name == "calibre:series" {
                    m.series = e.attr("content").into();
                } else if name == "calibre:series_index" {
                    let index = e.attr("content");
                    m.series_no = index.strip_suffix(".0").unwrap_or(index).into();
                } else if own && LICENCE_PROPS.contains(&format!("{property}{name}").as_str()) {
                    m.add_rights(&format!("{v}{}", e.attr("content")));
                }
            }
            _ => {}
        }
    }
    Ok(m)
}

// DOCX (OOXML core properties)

fn docx(path: &str) -> Result<Meta, String> {
    // The archive must open; its core properties are optional.
    crate::reader::zip_check(path)?;
    let Ok(bytes) = zip_entry(path, "docProps/core.xml") else {
        return Ok(Meta::default());
    };
    let root = xmltree::parse(&bytes).map_err(|e| format!("docx core properties: {e}"))?;
    let field = |name: &str| {
        let found = root.children.iter().rev().find(|c| c.name == name);
        found.map_or("", |c| c.text.as_str())
    };
    let mut m = Meta {
        title: field("title").into(),
        language: field("language").into(),
        year: year_of(field("created")),
        ..Meta::default()
    };
    m.people = field("creator").split(';').map(person).collect();
    m.subjects = split_list(field("subject"))
        .chain(split_list(field("keywords")))
        .map(String::from)
        .collect();
    Ok(m)
}

// Text formats

static TITLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").expect("pattern"));
static META: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<meta[\t\n\x0c\r ][^>]*>").expect("pattern"));
static ATTR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)([a-z][0-9A-Za-z_.:-]*)[\t\n\x0c\r ]*=[\t\n\x0c\r ]*("[^"]*"|'[^']*'|[^\t\n\x0c\r >]+)"#)
        .expect("pattern")
});
static LANG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<html[^>]*?(?-u:\b)lang[\t\n\x0c\r ]*=[\t\n\x0c\r ]*["']?([0-9A-Za-z_-]+)"#)
        .expect("pattern")
});
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").expect("pattern"));

fn html(text: &str) -> Meta {
    let mut m = Meta::default();
    if let Some(t) = TITLE.captures(text) {
        m.title = pieces_text(&TAG.replace_all(&t[1], ""));
    }
    if let Some(l) = LANG.captures(text) {
        m.language = l[1].into();
    }
    for tag in META.find_iter(text) {
        let attrs: HashMap<String, String> = ATTR
            .captures_iter(tag.as_str())
            .map(|a| {
                let value = a[2].trim_matches(['"', '\'']);
                (a[1].to_lowercase(), pieces_text(value))
            })
            .collect();
        let get = |k: &str| attrs.get(k).map_or("", String::as_str);
        let content = get("content");
        match get("name").to_lowercase().as_str() {
            "author" | "dc.creator" | "dcterms.creator" => m.people.push(person(content)),
            "keywords" | "dc.subject" | "dcterms.subject" => {
                m.subjects.extend(split_list(content).map(String::from));
            }
            "dc.rights" | "dcterms.rights" => m.rights = content.into(),
            "dc.date" | "dcterms.date" | "dcterms.issued" => m.year = year_of(content),
            "dc.publisher" | "dcterms.publisher" => m.publisher = content.into(),
            _ => {}
        }
    }
    m
}

fn quotes(s: &str) -> &str {
    s.trim_matches(['"', '\''])
}

/// YAML front matter (title, subtitle, author, date, lang), or else the first heading.
fn markdown(text: &str) -> Meta {
    let mut m = Meta::default();
    let (mut first, mut front) = (true, false);
    for line in text.lines() {
        let line = line.trim();
        if first && line == "---" {
            front = true;
        } else if front && (line == "---" || line == "...") {
            front = false;
        } else if front {
            if let Some((k, v)) = line.split_once(':') {
                front_field(&mut m, &k.trim().to_lowercase(), quotes(v.trim()));
            }
        } else if m.title.is_empty() {
            if let Some(heading) = line.strip_prefix("# ") {
                m.title = heading.trim_matches('#').trim().into();
            }
        }
        first = false;
        if !front && !m.title.is_empty() {
            break;
        }
    }
    m
}

fn front_field(m: &mut Meta, key: &str, value: &str) {
    match key {
        "title" => m.title = value.into(),
        "subtitle" => m.subtitle = value.into(),
        "author" | "authors" => {
            for name in split_list(value.trim_matches(['[', ']'])) {
                m.people.push(person(quotes(name.trim())));
            }
        }
        "date" | "year" => m.year = year_of(value),
        "lang" | "language" => m.language = value.into(),
        "rights" | "license" | "licence" => m.rights = value.into(),
        _ => {}
    }
}

/// "Title:", "Author:" and "Language:" header lines, as plain-text ebooks often have.
fn plain(text: &str) -> Meta {
    let mut m = Meta::default();
    for line in text.lines().take(200) {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let v = v.trim();
        match k.to_lowercase().trim() {
            "title" if m.title.is_empty() => m.title = v.into(),
            "author" => m.people.push(person(v)),
            "language" => m.language = v.into(),
            _ => {}
        }
    }
    m
}

fn head(path: &str, read: fn(&str) -> Meta) -> Result<Meta, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(HEAD)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    Ok(read(&String::from_utf8_lossy(bytes)))
}

fn title_from_name(path: &str) -> String {
    let path = std::path::Path::new(path);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    stem.replace('_', " ").trim().to_string()
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Params {
    path: String,
    format: String,
    /// What the app read itself, from a PDF.
    meta: Option<Meta>,
}

/// A file's details, tidied. There is always a title, from the file's name if nothing else; what
/// went wrong reading it is given beside them.
pub fn run(name: &str, p: Json) -> Res {
    let p: Params = params(p)?;
    if name != "meta.extract" {
        return Err(format!("core: no command {name}").into());
    }
    let read = match (p.meta, p.format.as_str()) {
        (Some(m), _) => Ok(m),
        (None, "epub") => epub(&p.path),
        (None, "docx") => docx(&p.path),
        (None, "html") => head(&p.path, html),
        (None, "md") => head(&p.path, markdown),
        (None, "txt") => head(&p.path, plain),
        _ => Ok(Meta::default()),
    };
    let (mut m, error) = match read {
        Ok(m) => (m, String::new()),
        Err(e) => (Meta::default(), e),
    };
    m.tidy();
    if m.title.is_empty() {
        m.title = title_from_name(&p.path);
    }
    Ok(serde_json::json!({"meta": m, "error": error}))
}
