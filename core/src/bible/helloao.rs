//! A translation as the Free Use Bible API (bible.helloao.org) serves it, one complete.json,
//! written out as USFM for the usual importer.
use super::usfm;
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::LazyLock;

/// Reads null as the empty value.
fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Complete {
    #[serde(deserialize_with = "nullable")]
    translation: Translation,
    #[serde(deserialize_with = "nullable")]
    books: Vec<Book>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Translation {
    #[serde(deserialize_with = "nullable")]
    id: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Book {
    #[serde(deserialize_with = "nullable")]
    id: String,
    #[serde(deserialize_with = "nullable")]
    chapters: Vec<Wrapper>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Wrapper {
    #[serde(deserialize_with = "nullable")]
    chapter: Chapter,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Chapter {
    #[serde(deserialize_with = "nullable")]
    number: i64,
    #[serde(deserialize_with = "nullable")]
    content: Vec<Content>,
    #[serde(deserialize_with = "nullable")]
    footnotes: Vec<Footnote>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Content {
    #[serde(rename = "type", deserialize_with = "nullable")]
    kind: String,
    #[serde(deserialize_with = "nullable")]
    number: i64,
    #[serde(deserialize_with = "nullable")]
    paragraph: String,
    content: Value,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Footnote {
    #[serde(rename = "noteId", deserialize_with = "nullable")]
    note_id: i64,
    #[serde(deserialize_with = "nullable")]
    text: String,
    caller: Option<String>,
}

/// An item of a verse's or subtitle's content: a string, formatted text, a heading, a line break or
/// a footnote reference.
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Inline {
    #[serde(deserialize_with = "nullable")]
    text: String,
    #[serde(deserialize_with = "nullable")]
    poem: i64,
    #[serde(rename = "wordsOfJesus", deserialize_with = "nullable")]
    words_of_jesus: bool,
    heading: Option<String>,
    #[serde(rename = "lineBreak", deserialize_with = "nullable")]
    line_break: bool,
    #[serde(deserialize_with = "nullable")]
    paragraph: String,
    #[serde(rename = "noteId")]
    note_id: Option<i64>,
}

fn inline_items(content: &Value) -> Result<Vec<Inline>, String> {
    let list = content.as_array().ok_or("a verse has no content")?;
    list.iter()
        .map(|v| match v {
            Value::String(s) => Ok(Inline {
                text: s.clone(),
                ..Default::default()
            }),
            v => Inline::deserialize(v).map_err(|e| e.to_string()),
        })
        .collect()
}

static LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\|[1-3]?[A-Za-z]{2,3} [0-9][0-9:,.\-–]*").unwrap());
static MARKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z]+[0-9]?$").unwrap());

/// Text made safe inside USFM: a backslash would start a marker.
fn text(s: &str) -> String {
    s.replace('\\', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Carries the words of Jesus on to where he stops speaking. helloao's BSB often stops marking them
/// partway through a sentence ("Come with Me privately to | a solitary place,"), so only the first
/// words print in red. A red piece that leaves a quotation or a sentence unfinished runs on to the
/// closing quote mark, or to the end of the verse.
fn finish_red(items: Vec<Inline>) -> Vec<Inline> {
    let mut out = Vec::new();
    // Quotations to close before the speech ends; 0 when nothing is running on.
    let mut depth = 0i64;
    for mut it in items {
        if it.words_of_jesus {
            let t = it.text.trim();
            depth = (t.matches('“').count() as i64 - t.matches('”').count() as i64).max(0);
            if depth == 0 && !t.is_empty() && !t.ends_with(['.', '?', '!', '”', '’']) {
                depth = 1; // mid-discourse: the quotation opened in an earlier verse
            }
        } else if depth > 0 && !it.text.is_empty() {
            it.words_of_jesus = true;
            let whole = it.text.clone();
            for (j, c) in whole.char_indices() {
                if c == '“' {
                    depth += 1;
                } else if c == '”' {
                    depth -= 1;
                    if depth == 0 {
                        let end = j + c.len_utf8();
                        let mut red = it.clone();
                        red.text = whole[..end].into();
                        out.push(red);
                        it.text = whole[end..].into();
                        it.poem = 0;
                        it.words_of_jesus = false;
                        break;
                    }
                }
            }
        }
        out.push(it);
    }
    out
}

/// The paragraph marker for a line break.
fn line_break(paragraph: &str) -> &str {
    if MARKER.is_match(paragraph) && usfm::is_paragraph(paragraph) {
        paragraph
    } else {
        "b"
    }
}

/// A verse's or subtitle's pieces; poetry lines each start a \q paragraph.
fn inline(
    w: &mut String,
    content: &Value,
    notes: &HashMap<i64, &Footnote>,
    red_runs_on: bool,
) -> Result<(), String> {
    let mut items = inline_items(content)?;
    if red_runs_on {
        items = finish_red(items);
    }
    let mut in_poem = false;
    for it in items {
        if let Some(id) = it.note_id {
            let Some(n) = notes.get(&id) else { continue };
            let caller = match n.caller.as_deref() {
                None => "-",
                Some(c) if !c.is_empty() && !c.contains([' ', '\\', '\n']) => c,
                _ => "+",
            };
            let note = text(&LINK.replace_all(&n.text, ""));
            let _ = write!(w, "\\f {caller} \\ft {note}\\f*");
        } else if let Some(heading) = &it.heading {
            let _ = write!(w, "\n\\s1 {}\n\\p\n", text(heading));
            in_poem = false;
        } else if it.line_break {
            let _ = write!(w, "\n\\{}\n", line_break(&it.paragraph));
            in_poem = false;
        } else {
            let t = text(&it.text);
            if t.is_empty() {
                continue;
            }
            if it.poem > 0 {
                let _ = write!(w, "\n\\q{}\n", it.poem.min(4));
                in_poem = true;
            } else if in_poem {
                w.push_str("\n\\m\n");
                in_poem = false;
            }
            if it.words_of_jesus {
                let _ = write!(w, "\\wj {t}\\wj*");
            } else {
                w.push_str(&t);
            }
            w.push(' ');
        }
    }
    Ok(())
}

fn chapter(w: &mut String, c: &Chapter, red_runs_on: bool) -> Result<(), String> {
    let notes: HashMap<i64, &Footnote> = c.footnotes.iter().map(|n| (n.note_id, n)).collect();
    let _ = writeln!(w, "\\c {}", c.number);
    for item in &c.content {
        match item.kind.as_str() {
            "heading" => {
                let parts = Vec::<String>::deserialize(&item.content).map_err(|e| e.to_string())?;
                let t = text(&parts.join(" "));
                if !t.is_empty() {
                    let _ = writeln!(w, "\\s1 {t}");
                }
            }
            "line_break" => {
                let _ = writeln!(w, "\\{}", line_break(&item.paragraph));
            }
            "hebrew_subtitle" => {
                w.push_str("\\d ");
                inline(w, &item.content, &notes, red_runs_on)?;
                w.push('\n');
            }
            "verse" => {
                let _ = write!(w, "\\v {} ", item.number);
                inline(w, &item.content, &notes, red_runs_on)?;
                w.push('\n');
            }
            _ => {}
        }
    }
    Ok(())
}

#[derive(Serialize)]
pub struct File {
    name: String,
    text: String,
}

#[derive(Serialize)]
pub struct Converted {
    files: Vec<File>,
    warnings: Vec<String>,
}

/// One USFM file for each book of complete.json. Footnotes become \f notes, headings \s1 and \d,
/// poetry \q, line breaks and paragraphs their markers, and the words of Jesus \wj. Books OpenGlossa
/// has no place for are left out with a warning.
pub fn convert(data: &[u8]) -> Result<Converted, String> {
    // Anything after the JSON value is left unread.
    let complete = Complete::deserialize(&mut serde_json::Deserializer::from_slice(data))
        .map_err(|e| format!("the download is not a translation: {e}"))?;
    let red_runs_on = complete.translation.id.eq_ignore_ascii_case("BSB");
    let mut out = Converted {
        files: Vec::new(),
        warnings: Vec::new(),
    };
    for (i, book) in complete.books.iter().enumerate() {
        let code = book.id.to_uppercase();
        let plain = book.id.len() == 3 && book.id.bytes().all(|b| b.is_ascii_alphanumeric());
        if !plain || usfm::book_code(&code) == 0 {
            out.warnings.push(format!(
                "book {:?} is not one OpenGlossa can place; skipped",
                book.id
            ));
            continue;
        }
        let mut w = format!("\\id {code}\n");
        for c in &book.chapters {
            chapter(&mut w, &c.chapter, red_runs_on)
                .map_err(|e| format!("{} {}: {e}", book.id, c.chapter.number))?;
        }
        out.files.push(File {
            name: format!("{:03}-{code}.usfm", i + 1),
            text: w,
        });
    }
    if out.files.is_empty() {
        return Err("the download holds no books".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_of_jesus_run_to_the_closing_quote() {
        let red = |text: &str| Inline {
            text: text.into(),
            words_of_jesus: true,
            ..Default::default()
        };
        let plain = |text: &str| Inline {
            text: text.into(),
            ..Default::default()
        };
        let line_break = Inline {
            line_break: true,
            ..Default::default()
        };
        for (input, want) in [
            (
                vec![red("“You give them"), plain(" food.” They asked")],
                "[“You give them][ food.”] They asked",
            ),
            (
                vec![
                    red("“Go"),
                    line_break,
                    plain(" and see,"),
                    plain(" now.” He said"),
                ],
                "[“Go][ and see,][ now.”] He said",
            ),
            (
                vec![red("“Peace.”"), plain(" “Who?” they said.")],
                "[“Peace.”] “Who?” they said.",
            ),
            (
                vec![red("For God"), plain(" did not send him.")],
                "[For God][ did not send him.]",
            ),
        ] {
            let got: String = finish_red(input)
                .iter()
                .map(|it| {
                    if it.words_of_jesus {
                        format!("[{}]", it.text)
                    } else {
                        it.text.clone()
                    }
                })
                .collect();
            assert_eq!(got, want);
        }
    }
}
