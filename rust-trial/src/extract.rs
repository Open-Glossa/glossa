//! Book text as passages, as internal/search/{extract,epub,docx,html,pdf}.go.
use crate::util::*;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Locator {
    #[serde(skip_serializing_if = "zero")] pub spine: i64,
    #[serde(skip_serializing_if = "String::is_empty")] pub href: String,
    #[serde(skip_serializing_if = "String::is_empty")] pub cfi: String,
    #[serde(skip_serializing_if = "zero")] pub page: i64,
    #[serde(skip_serializing_if = "zero")] pub para: i64,
    #[serde(skip_serializing_if = "zero")] pub offset: i64,
}
fn zero(v: &i64) -> bool { *v == 0 }

struct Block { text: String, heading: bool }
struct Section { loc: Locator, blocks: Vec<Block> }
pub struct Passage { pub heading: String, pub text: String, pub loc: Locator }

const MIN_PASSAGE: usize = 300;
const MAX_PASSAGE: usize = 1500;

pub fn read_book(path: &Path, format: &str) -> Res<Vec<Passage>> {
    // A file an extractor cannot cope with is an error, not a crash.
    std::panic::catch_unwind(|| sections(path, format).map(chunk))
        .unwrap_or_else(|_| Err(Error::new("internal", "cannot read this file")))
}

fn sections(path: &Path, format: &str) -> Res<Vec<Section>> {
    let whole = |blocks| vec![Section { loc: Locator::default(), blocks }];
    Ok(match format {
        "epub" => epub(path)?,
        "docx" => whole(docx(&zip_bytes(&mut open(path)?, "word/document.xml")?)?),
        "pdf" => pdf(path)?,
        "html" => whole(html(&std::fs::read(path)?)),
        // Markdown is read as plain text in the trial.
        "md" | "txt" => whole(paragraphs(&String::from_utf8_lossy(&std::fs::read(path)?)).map(|text| Block { text, heading: false }).collect()),
        _ => return Err(Error::new("internal", format!("cannot read {format} files"))),
    })
}

fn paragraphs(s: &str) -> impl Iterator<Item = String> {
    static BLANK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n[ \t]*\n").unwrap());
    let s = s.replace("\r\n", "\n");
    BLANK.split(&s).map(clean).filter(|p| !p.is_empty()).collect::<Vec<_>>().into_iter()
}

type Zip = zip::ZipArchive<std::io::BufReader<std::fs::File>>;
fn open(p: &Path) -> Res<Zip> { Ok(zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(p)?))?) }
fn zip_bytes(z: &mut Zip, name: &str) -> Res<Vec<u8>> {
    let mut out = vec![];
    z.by_name(name)?.take(256 << 20).read_to_end(&mut out)?;
    Ok(out)
}

fn epub(path: &Path) -> Res<Vec<Section>> {
    let mut z = open(path)?;
    let c = String::from_utf8(zip_bytes(&mut z, "META-INF/container.xml")?)?;
    let opf = roxmltree::Document::parse(&c)?.descendants().find(|n| n.tag_name().name() == "rootfile")
        .and_then(|n| n.attribute("full-path")).ok_or_else(|| Error::new("internal", "epub: no package document"))?.to_string();
    let x = String::from_utf8(zip_bytes(&mut z, &opf)?)?;
    let d = roxmltree::Document::parse(&x)?;
    let hrefs: std::collections::HashMap<&str, &str> = d.descendants()
        .filter(|n| n.tag_name().name() == "item" && n.attribute("media-type").is_some_and(|m| m.contains("html")))
        .filter_map(|n| Some((n.attribute("id")?, n.attribute("href")?))).collect();
    let dir = opf.rsplit_once('/').map_or("", |x| x.0);
    let mut out = vec![];
    for (i, r) in d.descendants().filter(|n| n.tag_name().name() == "itemref").enumerate() {
        let idref = r.attribute("idref").unwrap_or("");
        let Some(href) = hrefs.get(idref) else { continue };
        let name = href.split('#').next().unwrap_or("").replace("%20", " ");
        let name = if dir.is_empty() { name } else { format!("{dir}/{name}") };
        let n = i as i64 + 1;
        let loc = Locator { spine: n, href: href.to_string(), cfi: format!("epubcfi(/6/{}[{idref}]!)", 2 * n), ..Default::default() };
        out.push(Section { loc, blocks: html(&zip_bytes(&mut z, &name)?) });
    }
    Ok(out)
}

fn docx(x: &[u8]) -> Res<Vec<Block>> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_reader(x);
    let mut buf = vec![];
    let (mut out, mut text, mut in_text, mut heading, mut depth) = (vec![], String::new(), false, false, 0);
    loop {
        buf.clear();
        match r.read_event_into(&mut buf)? {
            Event::Eof => return Ok(out),
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                b"p" => { if depth == 0 { text.clear(); heading = false } depth += 1 }
                b"pStyle" => for a in e.attributes().flatten() {
                    if a.key.local_name().as_ref() == b"val" {
                        let v = String::from_utf8_lossy(&a.value).to_lowercase();
                        heading |= v == "title" || v.starts_with("heading");
                    }
                },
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
                        if !s.is_empty() { out.push(Block { text: s, heading }) }
                    }
                }
                _ => {}
            },
            Event::Text(t) if in_text => text.push_str(&t.decode()?),
            Event::GeneralRef(g) if in_text => match &*g.decode()? { "amp" => text.push('&'), "lt" => text.push('<'), "gt" => text.push('>'), "quot" => text.push('"'), "apos" => text.push('\''), _ => {} },
            _ => {}
        }
    }
}

fn html(b: &[u8]) -> Vec<Block> {
    use html5gum::{Token, Tokenizer};
    let (mut out, mut buf, mut skip, mut heading) = (vec![], Vec::<u8>::new(), 0i32, false);
    fn flush(out: &mut Vec<Block>, buf: &mut Vec<u8>, heading: bool) {
        let t = clean(&String::from_utf8_lossy(buf));
        if !t.is_empty() { out.push(Block { text: t, heading }) }
        buf.clear();
    }
    for tok in Tokenizer::new(b).flatten() {
        let (name, start, end, empty) = match tok {
            Token::String(s) => { if skip == 0 { buf.extend_from_slice(&s) } continue }
            Token::StartTag(t) => (t.name.to_vec(), !t.self_closing, false, t.self_closing),
            Token::EndTag(t) => (t.name.to_vec(), false, true, false),
            _ => continue,
        };
        match name.as_slice() {
            b"head" | b"script" | b"style" | b"noscript" | b"template" | b"svg" if !empty => {
                skip = if start { skip + 1 } else { (skip - 1).max(0) }
            }
            b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6" => { flush(&mut out, &mut buf, heading); heading = start }
            b"p" | b"div" | b"li" | b"blockquote" | b"pre" | b"tr" | b"td" | b"th" | b"dd" | b"dt" | b"section" | b"article" | b"aside"
            | b"header" | b"footer" | b"figcaption" | b"table" | b"ul" | b"ol" | b"dl" | b"br" | b"hr" | b"body" => flush(&mut out, &mut buf, heading),
            b"img" | b"wbr" if !end => buf.push(b' '),
            _ => {}
        }
    }
    flush(&mut out, &mut buf, heading);
    out
}

fn pdf(path: &Path) -> Res<Vec<Section>> {
    let pages = pdf_extract::extract_text_by_pages(path).map_err(|e| Error::new("internal", format!("pdf: {e}")))?;
    Ok(pages.iter().enumerate().filter_map(|(i, p)| {
        let blocks: Vec<Block> = paragraphs(p).map(|text| Block { text, heading: false }).collect();
        (!blocks.is_empty()).then(|| Section { loc: Locator { page: i as i64 + 1, ..Default::default() }, blocks })
    }).collect())
}

fn chunk(sections: Vec<Section>) -> Vec<Passage> {
    let mut out = vec![];
    let mut heading = String::new();
    for s in sections {
        let mut cur: Vec<&str> = vec![];
        let (mut chars, mut para, mut at_off, mut off) = (0, 0, 0, 0);
        macro_rules! flush { () => { if !cur.is_empty() {
            let mut loc = s.loc.clone();
            (loc.para, loc.offset) = (para, at_off);
            out.push(Passage { heading: heading.clone(), text: cur.join("\n\n"), loc });
            cur.clear();
            chars = 0;
        } } }
        for (i, b) in s.blocks.iter().enumerate() {
            if b.heading {
                flush!();
                heading = b.text.clone();
            } else {
                let mut pos = 0;
                for piece in split_long(&b.text) {
                    let at = pos + b.text[pos..].find(piece).unwrap_or(0);
                    if cur.is_empty() { (para, at_off) = (i as i64 + 1, off + b.text[..at].chars().count() as i64) }
                    pos = at + piece.len();
                    cur.push(piece);
                    chars += piece.chars().count();
                    if cur.len() >= 2 || chars >= MIN_PASSAGE { flush!(); }
                }
            }
            off += b.text.chars().count() as i64 + 2;
        }
        flush!();
    }
    out
}

fn split_long(mut s: &str) -> Vec<&str> {
    static END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"[.!?;]["'”’)\]]*[ \t\n\r]+"#).unwrap());
    let mut out = vec![];
    while s.len() > MAX_PASSAGE {
        let limit = s.floor_char_boundary(MAX_PASSAGE);
        let cut = END.find_iter(&s[..limit]).map(|m| m.end()).filter(|e| *e >= MIN_PASSAGE).last()
            .or_else(|| s[..limit].rfind(' ').map(|p| p + 1).filter(|p| *p > 0))
            .unwrap_or_else(|| s.ceil_char_boundary(MAX_PASSAGE));
        out.push(s[..cut].trim());
        s = s[cut..].trim();
    }
    if !s.is_empty() { out.push(s) }
    out
}
