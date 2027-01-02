//! Sermon Builder documents (Sermon.db).

use super::richtext::{plain_text, to_markdown};
use super::{Found, Item, Res, int, millis, refs, rows, text};
use regex::Regex;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value as Json;
use std::collections::HashMap;
use std::sync::LazyLock;

const FOLDER: &str = "Sermons from Logos";
/// What a sermon in OpenGlossa can hold.
const MAX_PASSAGES: usize = 20;
const MAX_HEADING: usize = 300;
const MAX_THEME: usize = 200;

static TAG_SHORT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^bible\+([0-9A-Za-z_-]+)\.").expect("pattern"));
static DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}").expect("pattern"));

/// What a Sermon Builder document becomes (logosimport.SermonData).
#[derive(Serialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct Sermon {
    title: String,
    /// Each as OpenGlossa writes a reference.
    passages: Vec<String>,
    preached_on: String,
    theme: String,
    points: Vec<Point>,
    blocks: Vec<Block>,
    updated: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Point {
    heading: String,
    #[serde(rename = "Ref")]
    reference: String,
    level: u8,
}

/// A piece of the sermon's text: Markdown, or a Bible quotation whose text Go takes from an
/// installed Bible when the sermon is made.
#[derive(Serialize, Default)]
#[serde(rename_all = "PascalCase")]
struct Block {
    text: String,
    /// Joins the block before it with a line break, not a blank line (list items).
    tight: bool,
    quote: Option<Quote>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "PascalCase")]
struct Quote {
    display: String,
    #[serde(rename = "OSIS")]
    osis: String,
    abbr: String,
    title: String,
    #[serde(rename = "ResourceID")]
    resource_id: String,
    /// The short name in the reference, such as "esv".
    tag: String,
}

struct Document {
    id: i64,
    external: String,
    modified: String,
    title: String,
    author: String,
    church: String,
    series: String,
    date: String,
    tags: String,
    notes: String,
    description: String,
    slides: String,
    template: bool,
}

struct Row {
    kind: String,
    indent: usize,
    content: String,
    passage: String,
    clipping: String,
}

pub(super) fn read(c: &Connection, found: &mut Found) -> Res<()> {
    let documents = rows(
        c,
        "SELECT Id, COALESCE(ExternalId, ''), COALESCE(ModifiedDate, ''), COALESCE(Title, ''), COALESCE(AuthorName, ''),
			COALESCE(ChurchTitle, ''), COALESCE(Series, ''), COALESCE(Date, ''), COALESCE(TagsJson, ''), COALESCE(Notes, ''),
			COALESCE(Description, ''), COALESCE(SlideGroupJson, ''), IsTemplate
		FROM Documents WHERE IsDeleted = 0 ORDER BY Id",
        |r| {
            Ok(Document {
                id: int(r, 0)?,
                external: text(r, 1)?,
                modified: text(r, 2)?,
                title: text(r, 3)?,
                author: text(r, 4)?,
                church: text(r, 5)?,
                series: text(r, 6)?,
                date: text(r, 7)?,
                tags: text(r, 8)?,
                notes: text(r, 9)?,
                description: text(r, 10)?,
                slides: text(r, 11)?,
                template: int(r, 12)? != 0,
            })
        },
    )?;
    for d in documents {
        let blocks = rows(
            c,
            &format!(
                "SELECT Kind, COALESCE(Indent, 0), COALESCE(Content, ''), COALESCE(PassageJson, ''), COALESCE(ClippingJson, '')
		FROM Blocks WHERE DocumentId = {} AND IsDeleted = 0 ORDER BY Rank, Id",
                d.id
            ),
            |r| {
                Ok(Row {
                    kind: text(r, 0)?,
                    indent: usize::try_from(int(r, 1)?).unwrap_or(0).min(20),
                    content: text(r, 2)?,
                    passage: text(r, 3)?,
                    clipping: text(r, 4)?,
                })
            },
        )?;
        map(found, d, &blocks);
    }
    Ok(())
}

fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn single_spaced(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The blocks of a sermon's text as they are collected.
#[derive(Default)]
struct Text {
    blocks: Vec<Block>,
    list: &'static str,
}

impl Text {
    fn add(&mut self, text: String, list: &'static str) {
        if text.trim().is_empty() {
            self.list = "";
            return;
        }
        self.blocks.push(Block {
            text,
            tight: !list.is_empty() && list == self.list,
            quote: None,
        });
        self.list = list;
    }
}

fn map(found: &mut Found, d: Document, blocks: &[Row]) {
    let key = if d.external.is_empty() {
        format!("sermon:id{}", d.id)
    } else {
        format!("sermon:{}", d.external)
    };
    let title = single_spaced(&plain_text(&d.title));
    if d.template {
        let reason = "A Logos sermon template, not a sermon";
        return found.skip("sermon", &key, &title, reason);
    }
    let mut data = Sermon {
        title: cut(&title, 300),
        updated: millis(&d.modified),
        ..Default::default()
    };

    let mut text = Text::default();
    let mut block_refs = Vec::new();
    // The count of numbered lines at each indent.
    let mut numbers: HashMap<usize, usize> = HashMap::new();
    let mut unknown = false;
    for b in blocks {
        let kind = b.kind.as_str();
        if kind != "number" {
            numbers.clear();
        }
        if let Some(level) = kind.strip_prefix("heading") {
            let level: i64 = level.parse().unwrap_or(0);
            let heading = plain_text(&b.content);
            if heading.is_empty() {
                continue;
            }
            // OpenGlossa has three sizes.
            let mark = "#".repeat(level.clamp(1, 3) as usize);
            text.add(format!("{mark} {heading}"), "");
            data.points.push(Point {
                heading: cut(&heading, MAX_HEADING),
                reference: String::new(),
                level: if level > 1 { 2 } else { 1 },
            });
            continue;
        }
        match kind {
            "bullet" => {
                let marker = format!("{}- ", "  ".repeat(b.indent));
                text.add(list_line(&marker, &to_markdown(&b.content)), "bullet");
            }
            "number" => {
                numbers.retain(|indent, _| *indent <= b.indent);
                let n = numbers.entry(b.indent).or_default();
                *n += 1;
                let marker = format!("{}{n}. ", "   ".repeat(b.indent));
                text.add(list_line(&marker, &to_markdown(&b.content)), "number");
            }
            "blockquote" => text.add(quote_lines(&to_markdown(&b.content)), ""),
            "illustration" => text.add(labelled("Illustration", &to_markdown(&b.content)), ""),
            "prompt" => text.add(labelled("Question", &to_markdown(&b.content)), ""),
            "passage" => match passage(&b.passage, found) {
                Ok(q) => {
                    block_refs.push(q.display.clone());
                    if let Some(p) = data.points.last_mut()
                        && p.reference.is_empty()
                    {
                        p.reference = q.display.clone();
                    }
                    text.blocks.push(Block {
                        quote: Some(q),
                        ..Default::default()
                    });
                    text.list = "";
                }
                Err(fallback) => text.add(fallback, ""),
            },
            "clipping" => text.add(clipping(&b.clipping, to_markdown(&b.content)), ""),
            "normal" | "" => text.add(to_markdown(&b.content), ""),
            _ => {
                unknown = true;
                text.add(to_markdown(&b.content), "");
            }
        }
    }
    if unknown {
        found.note("sermons with blocks of a kind OpenGlossa does not know, kept as plain text");
    }

    // The description comes first, then the text, then the notes the user wrote in the sermon.
    let plain = |text: String| Block {
        text,
        ..Default::default()
    };
    let mut all = text.blocks;
    let description = to_markdown(&d.description);
    if !description.is_empty() {
        all.insert(0, plain(quote_lines(&description)));
    }
    let notes = to_markdown(&d.notes);
    if !notes.is_empty() {
        all.extend([plain("## Notes".into()), plain(notes)]);
    }
    data.blocks = all;

    // Passages: the sermon's own reference tags, or else the verses it quotes.
    let tags: Json = serde_json::from_str(&d.tags).unwrap_or_default();
    let listed = |name: &str| tags[name].as_array().cloned().unwrap_or_default();
    let mut passages: Vec<String> = Vec::new();
    let add_passage = |passages: &mut Vec<String>, p: String| {
        if !p.is_empty() && !passages.contains(&p) {
            passages.push(p);
        }
    };
    let mut lost = false;
    for t in listed("referenceTags") {
        match refs::parse(t["raw"].as_str().unwrap_or("")) {
            Ok(r) => add_passage(&mut passages, refs::display(r)),
            Err(_) => lost = true,
        }
    }
    if passages.is_empty() {
        for r in block_refs {
            add_passage(&mut passages, r);
        }
    }
    if lost {
        found
            .note("sermons with passage tags that are not Bible passages OpenGlossa has, left out");
    }
    if passages.len() > MAX_PASSAGES {
        found.note(format!("sermons with more than {MAX_PASSAGES} passages, which is all a sermon in OpenGlossa can hold; the rest are left out"));
        passages.truncate(MAX_PASSAGES);
    }
    data.passages = passages;

    // The date preached, and the theme: the series, or else the topic tags.
    if let Some(m) = DATE.find(d.date.trim()) {
        data.preached_on = m.as_str().into();
    } else if !d.date.trim().is_empty() {
        found.note("sermons whose date OpenGlossa could not read, left out");
    }
    let series = single_spaced(&d.series);
    let topics: Vec<String> = listed("topicTags")
        .iter()
        .map(|t| match t["text"].as_str() {
            Some(s) if !s.is_empty() => single_spaced(s),
            _ => single_spaced(t["raw"].as_str().unwrap_or("")),
        })
        .filter(|name| !name.is_empty())
        .collect();
    let theme = if series.is_empty() {
        topics.join(", ")
    } else {
        series.clone()
    };
    data.theme = cut(&theme, MAX_THEME);
    if (!series.is_empty() && !topics.is_empty()) || !listed("miscellaneousTags").is_empty() {
        found.note("sermons with topic or other tags that are not the theme, which are not kept");
    }
    if !d.author.is_empty() || !d.church.is_empty() {
        found.note("sermons with an author or church name, which OpenGlossa sermons do not keep");
    }
    if !matches!(d.slides.as_str(), "" | "[]" | "{}") {
        found.note("sermons with slide settings, which OpenGlossa sermons do not keep");
    }

    if data.blocks.is_empty() && data.title.is_empty() {
        return found.skip("sermon", &key, "", "An empty sermon with no title or text");
    }
    let folder = if series.is_empty() {
        found.add_folder("sermons", FOLDER);
        "sermons".to_string()
    } else {
        let folder = format!("sermon-series:{series}");
        found.add_folder(&folder, &series);
        folder
    };
    found.items.push(Item {
        kind: "sermon".into(),
        key,
        changed: d.modified,
        title: if data.title.is_empty() {
            "Untitled sermon".into()
        } else {
            data.title.clone()
        },
        sample: data.passages.join("; "),
        folder,
        sermon: Some(data),
        ..Default::default()
    });
}

/// A verse quotation block. With a reference OpenGlossa has, a quotation to fill in later;
/// otherwise the text to keep in its place.
fn passage(raw: &str, found: &mut Found) -> Result<Quote, String> {
    let p: Json = serde_json::from_str(raw).unwrap_or_default();
    if !p["reference"].is_object() {
        return Err(String::new());
    }
    let reference = p["reference"]["raw"].as_str().unwrap_or("");
    let Ok(r) = refs::parse(reference) else {
        found.note(
            "verse quotes whose passage OpenGlossa could not read, kept as their reference text",
        );
        return Err(quote_lines(p["reference"]["text"].as_str().unwrap_or("")));
    };
    let field = |name: &str| p["resource"][name].as_str().unwrap_or("").to_string();
    Ok(Quote {
        display: refs::display(r),
        osis: refs::osis(r),
        abbr: field("abbreviatedTitle"),
        title: field("title"),
        resource_id: field("id"),
        tag: TAG_SHORT
            .captures(reference)
            .map(|m| m[1].to_string())
            .unwrap_or_default(),
    })
}

fn clipping(raw: &str, mut text: String) -> String {
    let c: Json = serde_json::from_str(raw).unwrap_or_default();
    if text.is_empty() {
        text = c["slideText"].as_str().unwrap_or("").trim().into();
    }
    if text.is_empty() {
        return text;
    }
    let mut out = quote_lines(&text);
    let parts: Vec<String> = [
        single_spaced(c["title"].as_str().unwrap_or("")),
        c["resource"]["title"].as_str().unwrap_or("").into(),
    ]
    .into_iter()
    .filter(|p| !p.is_empty())
    .collect();
    if !parts.is_empty() {
        out.push_str("\n> — ");
        out.push_str(&parts.join(", "));
    }
    out
}

fn quote_lines(markdown: &str) -> String {
    if markdown.trim().is_empty() {
        return String::new();
    }
    markdown
        .replace("\r\n", "\n")
        .split('\n')
        .map(|l| {
            if l.trim().is_empty() {
                ">".to_string()
            } else {
                format!("> {l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn labelled(label: &str, markdown: &str) -> String {
    if markdown.is_empty() {
        String::new()
    } else {
        format!("**{label}:** {markdown}")
    }
}

/// A list marker before text; later lines of the same item are indented under it.
fn list_line(marker: &str, markdown: &str) -> String {
    let markdown = markdown.trim().replace("\n\n", "\n");
    let pad = " ".repeat(marker.len());
    markdown
        .split('\n')
        .enumerate()
        .map(|(i, line)| format!("{}{line}", if i == 0 { marker } else { &pad }))
        .collect::<Vec<_>>()
        .join("\n")
}
