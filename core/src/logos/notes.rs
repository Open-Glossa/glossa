//! Notebooks, notes and highlights (notestool.db).

use super::richtext::{plain_text, to_markdown};
use super::{
    Catalog, FROM_LOGOS_TAG, Found, Highlight, Item, Note, Res, add_tag, first_words, int, millis,
    refs, resource_link, rows, text,
};
use crate::verse::Range;
use rusqlite::Connection;
use serde_json::Value as Json;
use std::collections::HashMap;

struct Entry {
    id: i64,
    external: String,
    kind: i64,
    created: String,
    modified: String,
    content: String,
    anchors: String,
    tags: String,
    notebook: String,
    style: String,
    colour: String,
    role: i64,
    deleted: bool,
    trashed: bool,
}

impl Entry {
    fn changed(&self) -> &str {
        if self.modified.is_empty() {
            &self.created
        } else {
            &self.modified
        }
    }
}

struct Notebook {
    key: String,
    name: String,
    role: i64,
    gone: bool,
}

/// The references Logos worked out for a note's anchors, by anchor.
type Facets = HashMap<i64, Vec<String>>;

pub(super) fn read(c: &Connection, found: &mut Found, catalog: &mut Catalog) -> Res<()> {
    let notebooks: HashMap<String, Notebook> = rows(
        c,
        "SELECT ExternalId, COALESCE(Title, ''), Role, IsDeleted, IsTrashed FROM Notebooks ORDER BY NotebookId",
        |r| {
            let id = text(r, 0)?;
            let mut name = text(r, 1)?.split_whitespace().collect::<Vec<_>>().join(" ");
            if name.is_empty() {
                name = "Untitled notebook".into();
            }
            let notebook = Notebook {
                key: format!("notebook:{id}"),
                name,
                role: int(r, 2)?,
                gone: int(r, 3)? != 0 || int(r, 4)? != 0,
            };
            Ok((id, notebook))
        },
    )?
    .into_iter()
    .collect();
    let mut facets: HashMap<i64, Facets> = HashMap::new();
    for (note, anchor, reference) in rows(
        c,
        "SELECT NoteId, AnchorIndex, Reference FROM NoteAnchorFacetReferences
		ORDER BY NoteId, AnchorIndex, NoteAnchorFacetReferenceId",
        |r| Ok((int(r, 0)?, int(r, 1)?, text(r, 2)?)),
    )? {
        facets
            .entry(note)
            .or_default()
            .entry(anchor)
            .or_default()
            .push(reference);
    }
    let entries = rows(
        c,
        "SELECT n.NoteId, n.ExternalId, n.Kind, n.CreatedDate, COALESCE(n.ModifiedDate, ''),
			COALESCE(n.ContentRichText, ''), COALESCE(n.AnchorsJson, ''), COALESCE(n.TagsJson, ''),
			n.NotebookExternalId, COALESCE(st.Name, ''), COALESCE(co.Name, ''), n.Role, n.IsDeleted, n.IsTrashed
		FROM Notes n
		LEFT JOIN NoteStyles st ON st.NoteStyleId = n.NoteStyleId
		LEFT JOIN NoteColors co ON co.NoteColorId = n.NoteColorId
		ORDER BY n.NoteId",
        |r| {
            Ok(Entry {
                id: int(r, 0)?,
                external: text(r, 1)?,
                kind: int(r, 2)?,
                created: text(r, 3)?,
                modified: text(r, 4)?,
                content: text(r, 5)?,
                anchors: text(r, 6)?,
                tags: text(r, 7)?,
                notebook: text(r, 8)?,
                style: text(r, 9)?,
                colour: text(r, 10)?,
                role: int(r, 11)?,
                deleted: int(r, 12)? != 0,
                trashed: int(r, 13)? != 0,
            })
        },
    )?;
    let none = Facets::new();
    for n in &entries {
        let facets = facets.get(&n.id).unwrap_or(&none);
        map(found, catalog, &notebooks, n, facets);
    }
    Ok(())
}

/// Where one of a note's anchors points.
enum Place {
    /// A Bible place; partial when the anchor covered part of a verse.
    Verses(Range, bool),
    Book(String),
    /// Why a Bible place could not be read.
    Problem(String),
}

fn places(n: &Entry, facets: &Facets, catalog: &mut Catalog) -> Vec<Place> {
    let anchors: Vec<Json> = serde_json::from_str(&n.anchors).unwrap_or_default();
    let mut out = Vec::new();
    for (i, a) in (0..).zip(&anchors) {
        let reference = a["reference"]["raw"].as_str().unwrap_or("");
        if a["reference"].is_object() && refs::is_bible(reference) {
            out.push(match refs::parse(reference) {
                Ok(r) => Place::Verses(r, false),
                Err(e) => Place::Problem(e),
            });
            continue;
        }
        if !a["textRange"].is_object() {
            continue;
        }
        let resource = a["textRange"]["resourceId"].as_str().unwrap_or("");
        let info = catalog.lookup(resource);
        if info.found && !info.is_bible() {
            out.push(Place::Book(resource.into()));
            continue;
        }
        // A Bible, or a resource the catalogue does not know: Logos worked out the verses.
        let span = facets
            .get(&i)
            .into_iter()
            .flatten()
            .filter(|r| refs::is_bible(r))
            .filter_map(|r| refs::parse(r).ok())
            .reduce(refs::union);
        out.push(match span {
            Some(r) => Place::Verses(r, true),
            None if info.found => {
                Place::Problem("the verses it is on could not be worked out".into())
            }
            None => Place::Book(resource.into()),
        });
    }
    out
}

fn map(
    found: &mut Found,
    catalog: &mut Catalog,
    notebooks: &HashMap<String, Notebook>,
    n: &Entry,
    facets: &Facets,
) {
    let kind = if n.kind == 1 { "highlight" } else { "note" };
    let key = format!("{kind}:{}", n.external);
    let notebook = notebooks.get(&n.notebook);
    let body = to_markdown(&n.content);
    let label = first_words(&plain_text(&n.content), 60);
    if n.kind != 0 && n.kind != 1 {
        let reason = "A kind of Logos entry OpenGlossa has no place for";
        return found.skip("note", &key, &label, reason);
    }
    if n.deleted {
        return; // deleted in Logos: nothing to say
    }
    if n.trashed || notebook.is_some_and(|b| b.gone) {
        return found.skip(kind, &key, &label, "In the Logos trash");
    }
    if n.role != 1 || notebook.is_some_and(|b| b.role != 1) {
        let reason = "Shared with you by someone else, not your own";
        return found.skip(kind, &key, &label, reason);
    }
    if n.kind == 1 {
        return highlight(found, catalog, n, facets, key);
    }
    if body.trim().is_empty() {
        return found.skip(kind, &key, "", "An empty note");
    }
    let mut bibles = Vec::new();
    let mut book = String::new();
    for p in places(n, facets, catalog) {
        match p {
            Place::Verses(r, _) => bibles.push(r),
            Place::Book(id) if book.is_empty() => book = id,
            _ => {}
        }
    }
    let mut data = Note {
        body,
        tags: tags(&n.tags),
        created: millis(&n.created),
        updated: millis(n.changed()),
        ..Default::default()
    };
    if let Some(first) = bibles.first() {
        data.verses = Some((*first).into());
        if bibles.len() > 1 {
            let also: Vec<String> = bibles[1..].iter().map(|r| refs::display(*r)).collect();
            data.body.push_str("\n\nAlso on: ");
            data.body.push_str(&also.join("; "));
        }
    } else if !book.is_empty() {
        data.body = format!(
            "**Logos:** *{}* — [Open in Logos]({})\n\n{}",
            catalog.title(&book),
            resource_link(&book),
            data.body
        );
        add_tag(&mut data.tags, FROM_LOGOS_TAG);
    }
    let mut item = Item {
        kind: "note".into(),
        key,
        changed: n.changed().into(),
        title: label,
        sample: first_words(&plain_text(&n.content), 120),
        note: Some(data),
        ..Default::default()
    };
    if let Some(b) = notebook {
        item.folder = b.key.clone();
        found.add_folder(&b.key, &b.name);
    }
    found.items.push(item);
}

fn highlight(found: &mut Found, catalog: &mut Catalog, n: &Entry, facets: &Facets, key: String) {
    let places = places(n, facets, catalog);
    let mut span: Option<Range> = None;
    let mut partial = false;
    let mut book = String::new();
    for p in &places {
        match p {
            Place::Verses(r, part) => {
                span = Some(span.map_or(*r, |s| refs::union(s, *r)));
                partial |= part;
            }
            Place::Book(id) if book.is_empty() => book = catalog.title(id),
            _ => {}
        }
    }
    let Some(span) = span else {
        if !book.is_empty() {
            let reason = "A highlight in a book, not in a Bible";
            return found.skip("highlight", &key, &book, reason);
        }
        if let Some(Place::Problem(problem)) = places.first() {
            let reason = format!("A highlight whose place could not be read: {problem}");
            return found.skip("highlight", &key, "", reason);
        }
        return found.skip("highlight", &key, "", "A highlight with no place to put it");
    };
    if partial {
        found.note("highlights that covered part of a verse now cover the whole verse");
    }
    let (style, exact) = map_style(&n.style, &n.colour);
    if !exact {
        found.note("highlights in a style OpenGlossa has no match for use the nearest colour");
    }
    let original = n.style.strip_prefix("custom:").unwrap_or(&n.style);
    found.items.push(Item {
        kind: "highlight".into(),
        key,
        changed: n.changed().into(),
        title: refs::display(span),
        sample: format!("{style}, from {original}"),
        highlight: Some(Highlight {
            range: span.into(),
            style: style.into(),
            original_style: original.into(),
            created: millis(&n.created),
        }),
        ..Default::default()
    });
}

/// OpenGlossa's nearest highlight style for a Logos style name (or its colour). False when the
/// nearest is a guess.
pub fn map_style(style: &str, colour: &str) -> (&'static str, bool) {
    let mut name = style
        .strip_prefix("custom:")
        .unwrap_or(style)
        .to_lowercase();
    if name.is_empty() || name == "none" {
        name = colour.to_lowercase();
    }
    let underline = name.contains("underline");
    for (word, plain, lined) in [
        ("yellow", "yellow", "yellow-underline"),
        ("green", "green", "green-underline"),
        ("blue", "blue", "blue-underline"),
        ("pink", "pink", "pink-underline"),
        ("red", "pink", "pink-underline"),
        ("purple", "purple", "purple-underline"),
        ("violet", "purple", "purple-underline"),
        ("magenta", "purple", "purple-underline"),
        ("orange", "yellow", "yellow-underline"),
    ] {
        if name.contains(word) {
            return (if underline { lined } else { plain }, word == plain);
        }
    }
    if underline {
        ("underline", true)
    } else {
        ("yellow", false)
    }
}

fn tags(raw: &str) -> Vec<String> {
    let all: Vec<Json> = serde_json::from_str(raw).unwrap_or_default();
    let mut out = Vec::new();
    for t in &all {
        let tag = match t["plain"]["text"].as_str() {
            Some(s) if !s.is_empty() => s,
            _ => t["text"].as_str().unwrap_or(""),
        };
        add_tag(&mut out, tag);
    }
    out
}
