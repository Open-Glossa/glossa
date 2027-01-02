//! Verse entries and dictionary entries in OSIS, ThML, GBF, TEI or plain text.
use super::builder::{Builder, Doc, attr, norm_strong, strip_tags};
use super::numbering;
use super::osis;
use super::xml::{self, Start, Token};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// One entry of a verse-keyed source such as a SWORD module: a verse's markup, or an introduction
/// (module, testament, book or chapter) that comes before the next verse.
#[derive(Deserialize)]
pub struct Entry {
    id: i64,
    intro: bool,
    markup: String,
}

#[derive(Clone, Copy)]
enum Markup {
    Osis,
    Thml,
    Gbf,
    Plain,
}

fn read(kind: Markup, s: &str, b: &mut Builder) -> Result<(), String> {
    match kind {
        Markup::Osis => return osis::read_fragment(s, b),
        Markup::Thml => return thml(s, b),
        Markup::Gbf => gbf(s, b),
        Markup::Plain => b.add_text(s),
    }
    Ok(())
}

/// Verses from entries in canonical order. Headings in introductions are kept before the next
/// verse; other introduction text is dropped.
pub fn verses(markup: &str, entries: &[Entry]) -> Result<Doc, String> {
    let kind = match markup.to_lowercase().as_str() {
        "osis" => Markup::Osis,
        "thml" => Markup::Thml,
        "gbf" => Markup::Gbf,
        "plaintext" | "" => Markup::Plain,
        _ => {
            return Err(format!(
                "bible: entries in {markup:?} markup cannot be read"
            ));
        }
    };
    let mut b = Builder::default();
    for e in entries {
        if e.intro {
            b.end_verse();
            b.intro = true;
        } else {
            b.start_verse(e.id, e.id);
        }
        if let Err(err) = read(kind, &e.markup, &mut b) {
            b.warn(format!(
                "{}: markup could not be read, kept as plain text ({err})",
                numbering::format(e.id)
            ));
            b.add_text(&strip_tags(&e.markup));
        }
        b.intro = false;
    }
    b.end_verse();
    b.close_all();
    Ok(b.doc())
}

/// ThML (Theological Markup Language, CCEL) as used in verse entries: notes, scripture references,
/// Strong's numbers as <sync type="Strongs" value="H1234"/>, section headings and paragraphs.
/// Other elements keep their text.
fn thml(s: &str, b: &mut Builder) -> Result<(), String> {
    let mut stack: Vec<Option<&'static str>> = vec![];
    xml::html_tokens(format!("<entry>{s}</entry>").as_bytes(), |t| match t {
        Token::Start(s) => {
            let tag = thml_start(&s, b);
            stack.push(tag);
        }
        Token::End(_) => {
            if let Some(Some(tag)) = stack.pop() {
                b.close_span(tag);
            }
        }
        Token::Text(s) => b.add_text(&s),
    })
}

fn thml_start(t: &Start, b: &mut Builder) -> Option<&'static str> {
    let heading = |b: &mut Builder| {
        b.open_span("h", String::new(), true, false);
        Some("h")
    };
    match t.name.to_lowercase().as_str() {
        "note" => {
            b.open_span("f", String::new(), true, false);
            return Some("f");
        }
        "scripref" => {
            let r = numbering::parse_start(t.get("passage")).map(numbering::osis);
            b.open_span("r", attr("o", &r.unwrap_or_default()), false, false);
            return Some("r");
        }
        "sync" => {
            if t.get("type").eq_ignore_ascii_case("Strongs")
                && let Some(n) = norm_strong(t.get("value"))
            {
                b.strong(&[n]);
            }
        }
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => return heading(b),
        "div" => {
            if matches!(t.get("class"), "sechead" | "title") {
                return heading(b);
            }
        }
        "p" | "br" => b.paragraph(),
        _ => {}
    }
    None
}

/// GBF (General Bible Format) is a legacy markup of angle-bracket tokens such as <FR>…<Fr> and
/// <WH1234>. Strong's numbers are kept; other tokens are dropped and their text kept.
fn gbf(s: &str, b: &mut Builder) {
    static TOKEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<([A-Z][A-Za-z]?)([^>]*)>").unwrap());
    let mut last = 0;
    for m in TOKEN.captures_iter(s) {
        let all = m.get(0).map_or(0..0, |x| x.range());
        b.add_text(&s[last..all.start]);
        last = all.end;
        let (tag, arg) = (&m[1], &m[2]);
        match tag {
            "WH" | "WG" => {
                if let Some(n) = norm_strong(&format!("{}{arg}", &tag[1..])) {
                    b.strong(&[n]);
                }
            }
            "RF" => b.open_span("f", String::new(), true, false),
            "Rf" => b.close_span("f"),
            "CM" | "CL" => b.paragraph(),
            _ => {}
        }
    }
    b.add_text(&s[last..]);
}

/// A dictionary entry's markup, and the headword fields TEI gives.
#[derive(Serialize, Default)]
pub struct Definition {
    lemma: String,
    translit: String,
    text: String,
    markup: String,
}

/// Converts dictionary entries in TEI, ThML, OSIS or plain text.
pub fn definitions(source_type: &str, entries: &[String]) -> Vec<Definition> {
    entries.iter().map(|s| definition(source_type, s)).collect()
}

fn definition(source_type: &str, src: &str) -> Definition {
    let mut d = Definition::default();
    let mut b = Builder::default();
    b.start_verse(1_001_001, 1_001_001);
    let kind = if src.contains("<entryFree") || src.contains("<orth") {
        "tei".to_string()
    } else {
        source_type.to_lowercase()
    };
    let read = match kind.as_str() {
        "tei" => tei(src, &mut b, &mut d),
        "thml" => thml(src, &mut b),
        "osis" => osis::read_fragment(src, &mut b),
        _ => {
            for (i, para) in src.replace('\r', "").split("\n\n").enumerate() {
                if i > 0 {
                    b.paragraph();
                }
                b.add_text(para);
            }
            Ok(())
        }
    };
    if read.is_err() {
        b.add_text(&strip_tags(src));
    }
    b.close_all();
    if let Some(v) = b.doc().verses.into_iter().next() {
        (d.text, d.markup) = (v.text, v.markup);
    }
    d
}

#[derive(Clone, Copy)]
enum Field {
    Body,
    Orth,
    Translit,
    Skip,
}

/// The TEI used in dictionary entries: orth (the word; type="trans" is a transliteration), pron,
/// def, ref and lb.
fn tei(s: &str, b: &mut Builder, d: &mut Definition) -> Result<(), String> {
    let mut stack: Vec<bool> = vec![];
    let mut field = Field::Body;
    xml::html_tokens(format!("<entry>{s}</entry>").as_bytes(), |t| match t {
        Token::Start(t) => {
            let mut span = false;
            match t.name.to_lowercase().as_str() {
                "orth" => {
                    field = match t.get("type") {
                        "" => Field::Orth,
                        "trans" => Field::Translit,
                        _ => Field::Skip,
                    }
                }
                "pron" => field = Field::Skip,
                "ref" => {
                    let r = osis::osis_verse(t.get("osisRef")).map(numbering::osis);
                    b.open_span("r", attr("o", &r.unwrap_or_default()), false, false);
                    span = true;
                }
                "lb" | "p" => b.paragraph(),
                _ => {}
            }
            stack.push(span);
        }
        Token::End(name) => {
            if matches!(name.to_lowercase().as_str(), "orth" | "pron") {
                field = Field::Body;
            }
            if stack.pop() == Some(true) {
                b.close_span("r");
            }
        }
        Token::Text(text) => match field {
            Field::Orth if d.lemma.is_empty() => d.lemma = text.trim().to_string(),
            Field::Translit if d.translit.is_empty() => d.translit = text.trim().to_string(),
            Field::Body => b.add_text(&text),
            _ => {}
        },
    })
}
