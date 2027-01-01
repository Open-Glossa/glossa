//! Book text as passages, as internal/search/{extract,epub,docx,html,pdf}.go.
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

pub type Res<T> = Result<T, String>;
fn fail(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Runs of white space become one space, ends trimmed (as Go's `\s+` and TrimSpace).
pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for w in s
        .split(|c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c'))
        .filter(|w| !w.is_empty())
    {
        if !out.is_empty() {
            out.push(' ')
        }
        out.push_str(w);
    }
    let t = out.trim();
    if t.len() == out.len() {
        out
    } else {
        t.to_string()
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Locator {
    #[serde(skip_serializing_if = "zero")]
    pub spine: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub href: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cfi: String,
    #[serde(skip_serializing_if = "zero")]
    pub page: i64,
    #[serde(skip_serializing_if = "zero")]
    pub para: i64,
    #[serde(skip_serializing_if = "zero")]
    pub offset: i64,
}
fn zero(v: &i64) -> bool {
    *v == 0
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Block {
    pub text: String,
    pub heading: bool,
}
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Section {
    pub loc: Locator,
    pub blocks: Vec<Block>,
}
pub struct Passage {
    pub heading: String,
    pub text: String,
    pub loc: Locator,
}

const MIN_PASSAGE: usize = 300;
const MAX_PASSAGE: usize = 1500;

pub fn read_book(path: &Path, format: &str) -> Res<Vec<Passage>> {
    Ok(chunk(sections(path, format)?))
}

/// A file an extractor cannot cope with is an error, not a crash.
pub fn sections(path: &Path, format: &str) -> Res<Vec<Section>> {
    std::panic::catch_unwind(|| read(path, format)).unwrap_or_else(|_| {
        Err(format!(
            "cannot read {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ))
    })
}

fn read(path: &Path, format: &str) -> Res<Vec<Section>> {
    let whole = |blocks| {
        vec![Section {
            loc: Locator::default(),
            blocks,
        }]
    };
    let file = || std::fs::read(path).map_err(fail);
    Ok(match format {
        "epub" => epub(path)?,
        "docx" => whole(docx(&zip_bytes(&mut open(path)?, "word/document.xml")?)?),
        "html" => whole(html(&file()?)),
        "md" => whole(markdown(&String::from_utf8_lossy(&file()?))),
        "txt" => whole(
            paragraphs(&String::from_utf8_lossy(&file()?))
                .map(|text| Block {
                    text,
                    heading: false,
                })
                .collect(),
        ),
        _ => return Err(format!("cannot read {format} files")),
    })
}

/// Markdown, skipping front matter and dropping inline markup.
fn markdown(s: &str) -> Vec<Block> {
    static HEADING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^ {0,3}(#{1,6})[ \t]+(.*?)[ \t]*#*[ \t]*$").unwrap());
    static PREFIX: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[ \t]*(>[ \t]*)+|^[ \t]*([-*+]|[0-9]+[.)])[ \t]+").unwrap());
    let s = s.replace("\r\n", "\n");
    let mut body = s.as_str();
    if let Some(rest) = body.strip_prefix("---\n") {
        if let Some(end) = rest.find("\n---") {
            body = &rest[end + 4..]
        }
    }
    let (mut out, mut para) = (vec![], Vec::<String>::new());
    fn flush(out: &mut Vec<Block>, para: &mut Vec<String>) {
        let t = clean(&para.join(" "));
        if !t.is_empty() {
            out.push(Block {
                text: t,
                heading: false,
            })
        }
        para.clear();
    }
    for line in body.split('\n') {
        if let Some(m) = HEADING.captures(line) {
            flush(&mut out, &mut para);
            out.push(Block {
                text: md_inline(&m[2]),
                heading: true,
            });
        } else if line.trim().is_empty() || line.trim().starts_with("```") {
            flush(&mut out, &mut para);
        } else {
            para.push(md_inline(&PREFIX.replace_all(line, "")));
        }
    }
    flush(&mut out, &mut para);
    out
}

fn md_inline(s: &str) -> String {
    static IMAGE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"!\[([^\]]*)\]\([^)]*\)").unwrap());
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]*)\]\([^)]*\)").unwrap());
    static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\*\*|__|\*|`+|~~)").unwrap());
    let s = IMAGE.replace_all(s, "${1}");
    let s = LINK.replace_all(&s, "${1}");
    clean(&MARKS.replace_all(&s, ""))
}

fn paragraphs(s: &str) -> impl Iterator<Item = String> {
    static BLANK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n[ \t]*\n").unwrap());
    let s = s.replace("\r\n", "\n");
    BLANK
        .split(&s)
        .map(clean)
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .into_iter()
}

type Zip = zip::ZipArchive<std::io::BufReader<std::fs::File>>;
fn open(p: &Path) -> Res<Zip> {
    zip::ZipArchive::new(std::io::BufReader::new(
        std::fs::File::open(p).map_err(fail)?,
    ))
    .map_err(fail)
}

/// An entry by name, ignoring case as a last resort.
fn zip_bytes(z: &mut Zip, name: &str) -> Res<Vec<u8>> {
    let found = z
        .file_names()
        .find(|n| *n == name)
        .or_else(|| z.file_names().find(|n| n.eq_ignore_ascii_case(name)))
        .map(str::to_string)
        .ok_or_else(|| format!("missing {name}"))?;
    let mut out = vec![];
    z.by_name(&found)
        .map_err(fail)?
        .take(256 << 20)
        .read_to_end(&mut out)
        .map_err(fail)?;
    Ok(out)
}

fn xml(text: &str) -> Res<roxmltree::Document<'_>> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    roxmltree::Document::parse_with_options(text.trim_start_matches('\u{feff}'), options)
        .map_err(fail)
}

/// A manifest href, relative to the package document, as a path inside the zip.
fn resolve(opf: &str, href: &str) -> String {
    let href = percent_encoding::percent_decode_str(href).decode_utf8_lossy();
    let href = href.split('#').next().unwrap_or("");
    let dir = opf.rsplit_once('/').map_or("", |x| x.0);
    let mut parts = vec![];
    for p in dir.split('/').chain(href.split('/')) {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn epub(path: &Path) -> Res<Vec<Section>> {
    let mut z = open(path)?;
    let c = String::from_utf8(zip_bytes(&mut z, "META-INF/container.xml")?).map_err(fail)?;
    let opf = xml(&c)?
        .descendants()
        .find(|n| n.tag_name().name() == "rootfile")
        .and_then(|n| n.attribute("full-path"))
        .ok_or("epub: container.xml names no package document")?
        .to_string();
    let x = String::from_utf8(zip_bytes(&mut z, &opf)?).map_err(fail)?;
    let d = xml(&x)?;
    let hrefs: std::collections::HashMap<&str, &str> = d
        .descendants()
        .filter(|n| {
            n.tag_name().name() == "item"
                && n.attribute("media-type")
                    .is_some_and(|m| m.contains("html"))
        })
        .filter_map(|n| Some((n.attribute("id")?, n.attribute("href")?)))
        .collect();
    let mut out = vec![];
    for (i, r) in d
        .descendants()
        .filter(|n| n.tag_name().name() == "itemref")
        .enumerate()
    {
        let idref = r.attribute("idref").unwrap_or("");
        let Some(href) = hrefs.get(idref) else {
            continue;
        };
        let name = resolve(&opf, href);
        let n = i as i64 + 1;
        let loc = Locator {
            spine: n,
            href: href.to_string(),
            cfi: format!("epubcfi(/6/{}[{idref}]!)", 2 * n),
            ..Default::default()
        };
        out.push(Section {
            loc,
            blocks: html(&zip_bytes(&mut z, &name)?),
        });
    }
    Ok(out)
}

fn docx(x: &[u8]) -> Res<Vec<Block>> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_reader(x);
    let mut buf = vec![];
    let (mut out, mut text, mut in_text, mut heading, mut depth) =
        (vec![], String::new(), false, false, 0);
    loop {
        buf.clear();
        match r.read_event_into(&mut buf).map_err(fail)? {
            Event::Eof => return Ok(out),
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                b"p" => {
                    if depth == 0 {
                        text.clear();
                        heading = false
                    }
                    depth += 1
                }
                b"pStyle" => {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"val" {
                            let v = String::from_utf8_lossy(&a.value).to_lowercase();
                            heading |= v == "title" || v.starts_with("heading");
                        }
                    }
                }
                b"t" => in_text = true,
                b"tab" | b"br" | b"cr" => text.push(' '),
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                b"t" => in_text = false,
                b"p" => {
                    depth -= 1;
                    if depth == 0 {
                        let s = clean(&text);
                        if !s.is_empty() {
                            out.push(Block { text: s, heading })
                        }
                    }
                }
                _ => {}
            },
            Event::Text(t) if in_text => text.push_str(&t.decode().map_err(fail)?),
            Event::CData(t) if in_text => text.push_str(&t.decode().map_err(fail)?),
            Event::GeneralRef(g) if in_text => match g.resolve_char_ref().map_err(fail)? {
                Some(c) => text.push(c),
                None => match &*g.decode().map_err(fail)? {
                    "amp" => text.push('&'),
                    "lt" => text.push('<'),
                    "gt" => text.push('>'),
                    "quot" => text.push('"'),
                    "apos" => text.push('\''),
                    _ => {}
                },
            },
            _ => {}
        }
    }
}

fn html(b: &[u8]) -> Vec<Block> {
    use html5gum::{Token, Tokenizer};
    let (mut out, mut buf, mut skip, mut heading) = (vec![], Vec::<u8>::new(), 0i32, false);
    fn flush(out: &mut Vec<Block>, buf: &mut Vec<u8>, heading: bool) {
        let t = clean(&String::from_utf8_lossy(buf));
        if !t.is_empty() {
            out.push(Block { text: t, heading })
        }
        buf.clear();
    }
    for tok in Tokenizer::new(b).flatten() {
        let (name, start, end, empty) = match tok {
            Token::String(s) => {
                if skip == 0 {
                    buf.extend_from_slice(&s)
                }
                continue;
            }
            Token::StartTag(t) => (t.name.to_vec(), !t.self_closing, false, t.self_closing),
            Token::EndTag(t) => (t.name.to_vec(), false, true, false),
            _ => continue,
        };
        match name.as_slice() {
            b"head" | b"script" | b"style" | b"noscript" | b"template" | b"svg" if !empty => {
                skip = if start { skip + 1 } else { (skip - 1).max(0) }
            }
            b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6" => {
                flush(&mut out, &mut buf, heading);
                heading = start
            }
            b"p" | b"div" | b"li" | b"blockquote" | b"pre" | b"tr" | b"td" | b"th" | b"dd"
            | b"dt" | b"section" | b"article" | b"aside" | b"header" | b"footer"
            | b"figcaption" | b"table" | b"ul" | b"ol" | b"dl" | b"br" | b"hr" | b"body" => {
                flush(&mut out, &mut buf, heading)
            }
            b"img" | b"wbr" if !end => buf.push(b' '),
            _ => {}
        }
    }
    flush(&mut out, &mut buf, heading);
    out
}

pub fn chunk(sections: Vec<Section>) -> Vec<Passage> {
    let mut out = vec![];
    let mut heading = String::new();
    for s in sections {
        let mut cur: Vec<&str> = vec![];
        let (mut chars, mut para, mut at_off, mut off) = (0, 0, 0, 0);
        macro_rules! flush {
            () => {
                if !cur.is_empty() {
                    let mut loc = s.loc.clone();
                    (loc.para, loc.offset) = (para, at_off);
                    out.push(Passage {
                        heading: heading.clone(),
                        text: cur.join("\n\n"),
                        loc,
                    });
                    cur.clear();
                }
            };
        }
        for (i, b) in s.blocks.iter().enumerate() {
            if b.heading {
                flush!();
                heading = b.text.clone();
            } else {
                let mut pos = 0;
                for piece in split_long(&b.text) {
                    let at = pos + b.text[pos..].find(piece).unwrap_or(0);
                    if cur.is_empty() {
                        chars = 0;
                        (para, at_off) = (i as i64 + 1, off + b.text[..at].chars().count() as i64)
                    }
                    pos = at + piece.len();
                    cur.push(piece);
                    chars += piece.chars().count();
                    if cur.len() >= 2 || chars >= MIN_PASSAGE {
                        flush!();
                    }
                }
            }
            off += b.text.chars().count() as i64 + 2;
        }
        flush!();
    }
    out
}

fn split_long(mut s: &str) -> Vec<&str> {
    static END: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"[.!?;]["'”’)\]]*[ \t\n\r]+"#).unwrap());
    let mut out = vec![];
    while s.len() > MAX_PASSAGE {
        let limit = s.floor_char_boundary(MAX_PASSAGE);
        let cut = END
            .find_iter(&s[..limit])
            .map(|m| m.end())
            .filter(|e| *e >= MIN_PASSAGE)
            .last()
            .or_else(|| s[..limit].rfind(' ').map(|p| p + 1).filter(|p| *p > 0))
            .unwrap_or_else(|| s.ceil_char_boundary(MAX_PASSAGE));
        out.push(s[..cut].trim());
        s = s[cut..].trim();
    }
    if !s.is_empty() {
        out.push(s)
    }
    out
}
