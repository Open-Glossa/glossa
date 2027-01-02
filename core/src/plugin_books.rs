//! glossa.books.add, glossa.text and glossa.ui.open: what a plugin may ask, and the shape of what it gets back.
//! Go copies the file, runs each command and passes Bible and book text through the licence gate.

use crate::plugin_items::{Stop, Work, refused, text};
use base64::Engine;
use serde_json::{Map, Value as Json, json};

/// The most text one call gives a plugin, whatever the licence allows.
const MAX_TEXT: usize = 60000;

/// The details a plugin gave about a book, with what cannot be used left out.
pub fn new_book(given: &Json) -> Json {
    let mut out = Map::new();
    for key in [
        "name",
        "title",
        "subtitle",
        "publisher",
        "isbn",
        "series",
        "seriesNo",
        "language",
    ] {
        out.insert(key.into(), text(&given[key]).into());
    }
    let year = given["year"]
        .as_f64()
        .filter(|y| (1.0..=3000.0).contains(y));
    out.insert("year".into(), (year.unwrap_or(0.0) as i64).into());
    let authors: Vec<&str> = given["authors"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| text(a).trim())
        .filter(|a| !a.is_empty())
        .take(20)
        .collect();
    out.insert("authors".into(), authors.into());
    out.into()
}

/// A plain file name (no folders, nothing a file system refuses, up to 120 characters before the extension) and the
/// format its extension names.
fn clean_name(name: &str) -> Option<(String, &'static str)> {
    let name = name.trim();
    let name = name.rfind(['/', '\\']).map_or(name, |i| &name[i + 1..]);
    let dot = name.rfind('.')?;
    let ext = name[dot..].to_lowercase();
    let format = match ext.as_str() {
        ".epub" => "epub",
        ".pdf" => "pdf",
        ".docx" => "docx",
        ".html" | ".htm" | ".xhtml" => "html",
        ".md" | ".markdown" => "md",
        ".txt" => "txt",
        _ => return None,
    };
    let spaced: String = name[..dot]
        .chars()
        .map(|c| {
            if c < ' ' || "<>:\"/\\|?*".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let mut stem = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((i, _)) = stem.char_indices().nth(120) {
        stem = stem[..i].trim().to_string();
    }
    let stem = stem.trim_matches(['.', ' ']);
    let stem = if stem.is_empty() { "book" } else { stem };
    Some((format!("{stem}{ext}"), format))
}

/// Whether the file's first bytes are what its format says: a zip for EPUB and Word, "%PDF-" for PDF, text for
/// the rest. size is the whole file's.
fn looks_like(format: &str, head: &[u8], size: usize) -> bool {
    match format {
        "epub" | "docx" => head.starts_with(b"PK\x03\x04"),
        "pdf" => head[..head.len().min(1024)]
            .windows(5)
            .any(|w| w == b"%PDF-"),
        // A character cut in two where the head ends is no fault of the file's.
        _ => {
            !head.contains(&0)
                && std::str::from_utf8(head)
                    .map_or_else(|e| e.error_len().is_none() && size > head.len(), |_| true)
        }
    }
}

/// The name to save a plugin's book under, or why it cannot be added. head is the file's first 4096 bytes.
pub fn check_book(name: &str, head: &str, size: i64, max: i64) -> Result<Json, Stop> {
    let Some((name, format)) = clean_name(name) else {
        return refused(
            "that is not a kind of book OpenGlossa can read (EPUB, PDF, Word, HTML, Markdown or plain text)",
        );
    };
    let head = base64::engine::general_purpose::STANDARD
        .decode(head)
        .unwrap_or_default();
    if size == 0 {
        return refused("that file is empty");
    }
    if size > max {
        return refused(format!(
            "that book is bigger than {} MB, which is the most a plugin can add",
            max >> 20
        ));
    }
    if !looks_like(format, &head, size as usize) {
        return refused(format!("that file is not really {}", format.to_uppercase()));
    }
    Ok(name.into())
}

/// What to set on the book this call added: null when the plugin gave nothing to set.
pub fn describe(id: &str, book: &Json) -> Json {
    let mut p = Map::new();
    p.insert("id".into(), id.into());
    for (from, to) in [
        ("title", "title"),
        ("subtitle", "subtitle"),
        ("publisher", "publisher"),
        ("isbn", "isbn"),
        ("series", "series"),
        ("seriesNo", "series_no"),
        ("language", "language"),
    ] {
        let v = text(&book[from]).trim();
        if !v.is_empty() && v.len() <= 300 {
            p.insert(to.into(), v.into());
        }
    }
    if book["year"].as_i64().unwrap_or(0) > 0 {
        p.insert("year".into(), book["year"].clone());
    }
    if book["authors"].as_array().is_some_and(|a| !a.is_empty()) {
        p.insert("authors".into(), book["authors"].clone());
    }
    if p.len() > 1 { p.into() } else { Json::Null }
}

fn first<'a>(a: &'a str, b: &'a str) -> &'a str {
    if a.is_empty() { b } else { a }
}

fn items(v: &Json) -> impl Iterator<Item = &Json> {
    v.as_array().into_iter().flatten()
}

/// Shortens texts to MAX_TEXT characters together, saying so in the notice.
struct Allowance<'a> {
    left: usize,
    notice: &'a mut String,
}

impl Allowance<'_> {
    fn cut(&mut self, s: &str) -> String {
        let n = s.chars().count();
        if n <= self.left {
            self.left -= n;
            return s.to_string();
        }
        if self.notice.is_empty() {
            *self.notice = "Shortened: a plugin gets up to 60,000 characters at a time.".into();
        }
        let end = s.char_indices().nth(self.left).map_or(s.len(), |(i, _)| i);
        self.left = 0;
        format!("{} …", s[..end].trim())
    }
}

/// Sets the notice, and shortens the text and the verses (each with its own allowance, as they repeat the text), or
/// the hits' text together.
fn cap(mut out: Json, notice: &str) -> Json {
    let mut notice = notice.to_string();
    let n = &mut notice;
    if let Some(s) = out["text"].as_str() {
        out["text"] = Allowance {
            left: MAX_TEXT,
            notice: n,
        }
        .cut(s)
        .into();
    }
    for key in ["verses", "hits"] {
        let mut all = Allowance {
            left: MAX_TEXT,
            notice: n,
        };
        for v in out
            .get_mut(key)
            .and_then(Json::as_array_mut)
            .into_iter()
            .flatten()
        {
            v["text"] = all.cut(text(&v["text"])).into();
        }
    }
    if !notice.is_empty() {
        out["notice"] = notice.into();
    }
    out
}

/// glossa.text.passage: from the Bible asked for (by id or abbreviation), or else the first one a copy may be kept
/// of, as the MCP server's default is.
pub fn passage(w: &mut Work, reference: &str, bible: &str) -> Result<Json, Stop> {
    let reference = reference.trim();
    if reference.is_empty() || reference.len() > 200 {
        return refused("a passage needs a reference such as \"John 3:16\"");
    }
    if bible.len() > 80 {
        return refused("that is not the name of a Bible");
    }
    let modules = w.call("bible.modules", json!({"kind": "bible"}))?;
    let named = |m: &&Json, key: &str| text(&m[key]).to_lowercase() == bible.to_lowercase();
    let found = if bible.is_empty() {
        items(modules)
            .find(|m| m["licence"]["store_allowed"] == true)
            .or_else(|| items(modules).next())
    } else {
        items(modules).find(|m| named(m, "id") || named(m, "abbreviation"))
    };
    let Some(m) = found else {
        return if bible.is_empty() {
            refused("no Bibles are installed")
        } else {
            refused(format!(
                "you have no Bible called {}",
                crate::manifest::quote(bible)
            ))
        };
    };
    let (id, abbreviation) = (
        text(&m["id"]).to_string(),
        text(&m["abbreviation"]).to_string(),
    );
    let tree = w.call("bible.read", json!({"module": id, "ref": reference}))?;
    let verses: Vec<Json> = items(&tree["verses"])
        .filter_map(|v| {
            let s = text(&v["text"]).trim();
            (!s.is_empty()).then(|| json!({"ref": text(&v["ref"]), "text": s}))
        })
        .collect();
    let all = verses
        .iter()
        .map(|v| text(&v["text"]))
        .collect::<Vec<_>>()
        .join("\n");
    let notice = text(&tree["notice"]);
    if all.is_empty() && !notice.is_empty() {
        return refused(notice);
    }
    let mut out = json!({"ref": first(text(&tree["ref"]), reference), "bible": first(&abbreviation, &id),
        "text": all, "verses": verses});
    if !text(&tree["attribution"]).is_empty() {
        out["attribution"] = tree["attribution"].clone();
    }
    Ok(cap(out, notice))
}

/// glossa.text.book: one section of a book (counted from 1), or the best matches for a query inside it.
pub fn book(w: &mut Work, id: &str, section: i64, query: &str) -> Result<Json, Stop> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
    if id.is_empty() || id.len() > 80 || !id.chars().all(plain) {
        return refused("that is not a book id");
    }
    let query = query.trim();
    if query.is_empty() {
        let tree = w.call(
            "book.section",
            json!({"item_id": id, "section": section.max(1)}),
        )?;
        let (body, notice) = (text(&tree["text"]).trim(), text(&tree["notice"]));
        if body.is_empty() && !notice.is_empty() {
            return refused(notice);
        }
        let out = json!({"bookId": id, "title": text(&tree["title"]), "section": tree["section"],
            "sections": tree["sections"], "text": body});
        return Ok(cap(out, notice));
    }
    if query.len() > 300 {
        return refused("a search is up to 300 characters");
    }
    let tree = w.call(
        "search.query",
        json!({"query": query, "item_ids": [id], "limit": 5}),
    )?;
    // The search answers with an object; a bare list would reach here wrapped, without hits.
    let mut notice = "";
    let mut hits = vec![];
    for h in items(&tree["hits"]) {
        notice = first(notice, text(&h["notice"]));
        let snippet = text(&h["snippet"]).trim();
        if !snippet.is_empty() {
            hits.push(json!({"heading": text(&h["heading"]), "text": snippet}));
        }
    }
    if hits.is_empty() && !notice.is_empty() {
        return refused(notice);
    }
    Ok(cap(json!({"bookId": id, "hits": hits}), notice))
}

/// The section or query glossa.text.book's options ask for.
pub fn book_options(opts: &Json) -> Result<Json, Stop> {
    let mut section = 0;
    if let Some(v) = opts.get("section") {
        match v.as_f64() {
            Some(n) if (1.0..=1e6).contains(&n) && n.fract() == 0.0 => section = n as i64,
            _ => return refused("the section is a whole number from 1"),
        }
    }
    let query = text(&opts["query"]);
    if section > 0 && !query.trim().is_empty() {
        return refused("give a section or a query, not both");
    }
    Ok(json!({"section": section, "query": query}))
}

/// A plugin's target as the request the local API's open takes (/v1/open), which checks references and ids.
pub fn open_request(target: &Json) -> Result<Json, Stop> {
    let kind = text(&target["kind"]);
    let mut req = json!({"kind": kind});
    match kind {
        "passage" => {
            req["ref"] = target["ref"].clone();
            if let Some(b) = target.get("bible")
                && b.as_str().is_none_or(|b| b.len() > 80)
            {
                return refused("bible is the name of one of your Bibles");
            }
        }
        "book" => {
            req["item"] = target["bookId"].clone();
            let place = &target["place"];
            if !place.is_null() {
                let Some(place) = place.as_object() else {
                    return refused("place is an object such as { page: 12 }");
                };
                for (k, v) in place {
                    if !["file", "spine", "page", "para", "offset"].contains(&k.as_str()) {
                        return refused(format!(
                            "place can hold file, spine, page, para or offset, not {}",
                            crate::manifest::quote(k)
                        ));
                    }
                    req[k] = v.clone();
                }
            }
        }
        "note" | "sermon" => req["id"] = target["id"].clone(),
        "search" => req["query"] = target["query"].clone(),
        _ => return refused("kind is one of passage, book, note, sermon, search"),
    }
    Ok(req)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_file_may_have_a_character_across_the_end_of_its_head() {
        let mut head = vec![b'a'; 4095];
        head.push("é".as_bytes()[0]);
        assert!(looks_like("md", &head, 5000));
        assert!(!looks_like("md", &head, head.len()));
    }
}
