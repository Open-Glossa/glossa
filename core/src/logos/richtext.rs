//! Logos keeps the text of notes and clippings as XAML-like rich text:
//!
//!   <Paragraph><Run FontBold="True" Text="Hello"/><UriLink Uri="https://..."><Run Text="link"/></UriLink></Paragraph>
//!
//! to_markdown turns it into OpenGlossa's Markdown (docs/editor-behaviour.md): paragraphs
//! separated by a blank line, "- " and "1. " list lines, **bold**, *italic*, <u>underline</u>,
//! [text](url) for web links and pipe tables. Colours, fonts and sizes are dropped. Text is written
//! as it is, without escaping, because OpenGlossa reads only the forms it writes.

use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use regex::{Captures, Regex};
use std::sync::LazyLock;

static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").expect("pattern"));
static LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([^\]]*)\]\([^)]*\)").expect("pattern"));
static ENTITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"&(#x[0-9A-Fa-f]+|#[0-9]+|[A-Za-z]+);").expect("pattern"));

#[derive(Default, Clone, PartialEq)]
struct Marks {
    bold: bool,
    italic: bool,
    underline: bool,
    link: String,
}

struct Segment {
    text: String,
    marks: Marks,
    br: bool,
}

struct ListState {
    ordered: bool,
    n: usize,
}

#[derive(Default)]
struct Writer {
    blocks: Vec<String>,
    current: Vec<Segment>,
    lists: Vec<ListState>,
    /// The next paragraph in a list item starts it.
    item_new: bool,
    link: String,
    table: Vec<Vec<String>>,
    row: Vec<String>,
    cell: Vec<String>,
    in_cell: bool,
}

/// An attribute's value with its entities read; one that is not known stays as written.
fn unescape(s: &str) -> String {
    let s = s.replace("\r\n", "\n");
    ENTITY
        .replace_all(&s, |m: &Captures| {
            let name = &m[1];
            let c = if let Some(hex) = name.strip_prefix("#x") {
                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
            } else if let Some(decimal) = name.strip_prefix('#') {
                decimal.parse().ok().and_then(char::from_u32)
            } else {
                match name {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some('\u{a0}'),
                    "ndash" => Some('–'),
                    "mdash" => Some('—'),
                    "lsquo" => Some('‘'),
                    "rsquo" => Some('’'),
                    "ldquo" => Some('“'),
                    "rdquo" => Some('”'),
                    "hellip" => Some('…'),
                    "copy" => Some('©'),
                    _ => None,
                }
            };
            c.map_or_else(|| m[0].to_string(), String::from)
        })
        .into_owned()
}

fn attr(t: &BytesStart, name: &str) -> String {
    t.html_attributes()
        .with_checks(false)
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name.as_bytes())
        .map(|a| unescape(&String::from_utf8_lossy(&a.value)))
        .unwrap_or_default()
}

impl Writer {
    fn start(&mut self, t: &BytesStart) {
        match t.local_name().as_ref() {
            b"Run" => {
                let text = attr(t, "Text").replace('\u{feff}', "");
                if text.is_empty() {
                    return;
                }
                self.current.push(Segment {
                    text,
                    marks: Marks {
                        bold: attr(t, "FontBold") == "True",
                        italic: attr(t, "FontItalic") == "True",
                        underline: attr(t, "HasUnderline") == "True",
                        link: self.link.clone(),
                    },
                    br: false,
                });
            }
            b"UriLink" => {
                let u = attr(t, "Uri");
                if u.starts_with("http://") || u.starts_with("https://") {
                    self.link = u;
                }
            }
            b"LineBreak" => self.current.push(Segment {
                text: String::new(),
                marks: Marks::default(),
                br: true,
            }),
            b"List" => {
                self.flush_paragraph();
                self.lists.push(ListState {
                    ordered: attr(t, "Kind") == "Decimal",
                    n: 0,
                });
            }
            b"ListItem" => {
                self.flush_paragraph();
                if let Some(list) = self.lists.last_mut() {
                    list.n += 1;
                }
                self.item_new = true;
            }
            b"Table" => {
                self.flush_paragraph();
                self.table.clear();
            }
            b"TableRow" => self.row.clear(),
            b"TableCell" => {
                self.flush_paragraph();
                self.in_cell = true;
                self.cell.clear();
            }
            _ => {}
        }
    }

    fn end(&mut self, name: &[u8]) {
        match name {
            b"Paragraph" => self.flush_paragraph(),
            b"UriLink" => self.link.clear(),
            b"List" => {
                self.flush_paragraph();
                self.lists.pop();
            }
            b"TableCell" => {
                self.flush_paragraph();
                self.row.push(self.cell.join("<br>"));
                self.in_cell = false;
            }
            b"TableRow" => {
                if !self.row.is_empty() {
                    self.table.push(self.row.clone());
                }
            }
            b"Table" => self.flush_table(),
            _ => {}
        }
    }

    fn flush_paragraph(&mut self) {
        let text = render(&std::mem::take(&mut self.current));
        if text.is_empty() {
            return;
        }
        if self.in_cell {
            self.cell
                .push(text.replace('|', r"\|").replace('\n', "<br>"));
            return;
        }
        let Some(list) = self.lists.last() else {
            self.blocks.push(text);
            return;
        };
        let mut marker = if list.ordered {
            format!("{}. ", list.n)
        } else {
            "- ".to_string()
        };
        if !self.item_new {
            marker = " ".repeat(marker.len());
        }
        self.item_new = false;
        let pad = " ".repeat(marker.len());
        let lines: Vec<String> = text
            .split('\n')
            .enumerate()
            .map(|(i, line)| format!("{}{line}", if i == 0 { &marker } else { &pad }))
            .collect();
        let item = lines.join("\n");
        // Items of one list stay on consecutive lines.
        match self.blocks.last_mut() {
            Some(last) if is_list(last) => {
                last.push('\n');
                last.push_str(&item);
            }
            _ => self.blocks.push(item),
        }
    }

    fn flush_table(&mut self) {
        if self.table.is_empty() {
            return;
        }
        let columns = self.table.iter().map(Vec::len).max().unwrap_or(0);
        let row = |r: &[String]| {
            let mut cells = r.to_vec();
            cells.resize(columns, String::new());
            format!("| {} |", cells.join(" | "))
        };
        let mut lines = vec![
            "<!-- table header=no -->".to_string(),
            row(&self.table[0]),
            format!("| {} |", vec!["---"; columns].join(" | ")),
        ];
        lines.extend(self.table[1..].iter().map(|r| row(r)));
        self.blocks.push(lines.join("\n"));
        self.table.clear();
    }
}

fn is_list(block: &str) -> bool {
    let b = block.as_bytes();
    block.starts_with("- ")
        || (b.len() > 2
            && b[0].is_ascii_digit()
            && b[..b.len().min(5)].windows(2).any(|w| w == b". "))
}

/// Joins runs of the same formatting and writes the marks around each, keeping the spaces outside
/// them so the Markdown stays valid.
fn render(segments: &[Segment]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < segments.len() {
        if segments[i].br {
            out.push('\n');
            i += 1;
            continue;
        }
        let marks = &segments[i].marks;
        let mut text = String::new();
        while i < segments.len() && !segments[i].br && segments[i].marks == *marks {
            text.push_str(&segments[i].text);
            i += 1;
        }
        out.push_str(&wrap(&text, marks));
    }
    out.trim().to_string()
}

fn wrap(text: &str, m: &Marks) -> String {
    let mut body = text.trim().to_string();
    if body.is_empty() {
        return text.to_string();
    }
    let space = [' ', '\t', '\r', '\n'];
    let lead = &text[..text.len() - text.trim_start_matches(space).len()];
    let trail = &text[text.trim_end_matches(space).len()..];
    if m.underline {
        body = format!("<u>{body}</u>");
    }
    if m.italic {
        body = format!("*{body}*");
    }
    if m.bold {
        body = format!("**{body}**");
    }
    if !m.link.is_empty() {
        body = format!("[{body}]({})", m.link);
    }
    format!("{lead}{body}{trail}")
}

/// Logos rich text as Markdown. Plain text comes back as it is.
pub fn to_markdown(source: &str) -> String {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    if source.trim().is_empty() {
        return String::new();
    }
    if !source.trim().starts_with('<') {
        return source.trim().to_string();
    }
    let mut reader = Reader::from_str(source);
    let config = reader.config_mut();
    config.check_end_names = false;
    config.allow_unmatched_ends = true;
    config.expand_empty_elements = true;
    let mut w = Writer::default();
    loop {
        match reader.read_event() {
            Ok(Event::Start(t)) => w.start(&t),
            Ok(Event::End(t)) => w.end(t.local_name().as_ref()),
            Ok(Event::Eof) => break,
            Ok(_) => {}
            // Broken markup: keep what was read so far.
            Err(_) => break,
        }
    }
    w.flush_paragraph();
    let text = w.blocks.join("\n\n").trim().to_string();
    // Nothing could be read from broken markup: fall back to the text alone.
    if text.is_empty() && roxmltree::Document::parse(&format!("<Root>{source}</Root>")).is_err() {
        return TAG.replace_all(source, "").trim().to_string();
    }
    text
}

/// The text of rich text with no marks, as a title or a sample.
pub fn plain_text(source: &str) -> String {
    let mut text = LINK.replace_all(&to_markdown(source), "${1}").into_owned();
    for (from, to) in [
        ("**", ""),
        ("*", ""),
        ("<u>", ""),
        ("</u>", ""),
        ("<br>", " "),
        ("\n", " "),
    ] {
        text = text.replace(from, to);
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
