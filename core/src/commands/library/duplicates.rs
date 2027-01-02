//! Books that look like copies of each other (library.duplicates).

use super::{BATCH, authors_of, marks, strings};
use crate::commands::Res;
use crate::commands::tx::{Tx, int, string, text};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Params {
    folder_id: String,
    limit: i64,
    offset: i64,
}

/// One copy in a group, with what helps to choose which to keep.
#[derive(Serialize, Default, Clone)]
struct Book {
    id: String,
    title: String,
    authors: Vec<String>,
    year: i64,
    formats: Vec<String>,
    folders: Vec<String>,
    size_bytes: i64,
    added_at: i64,
    highlights: i64,
    notes: i64,
    sessions: i64,
    collections: i64,
}

impl Book {
    fn used(&self) -> i64 {
        self.highlights + self.notes + self.sessions + self.collections
    }
}

/// Lower case letters and digits; apostrophes go and everything else is a space.
fn flatten(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\'' | '’' => {}
            c if c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => out.push(' '),
        }
    }
    out
}

fn words(s: &str) -> Vec<String> {
    flatten(s).split_whitespace().map(String::from).collect()
}

fn trim_bracket_tail(s: &str) -> &str {
    let mut s = s.trim();
    for (open, close) in [('(', ')'), ('[', ']')] {
        if s.ends_with(close)
            && let Some(i) = s.rfind(open).filter(|&i| i > 0)
        {
            s = s[..i].trim();
        }
    }
    s
}

/// What decides whether two titles are the same book's: lower case, no punctuation, no leading
/// The/A/An, and no trailing note in brackets such as "(2nd ed.)" or "[EPUB]".
fn normalise_title(s: &str) -> String {
    let mut t = s.trim();
    loop {
        let shorter = trim_bracket_tail(t);
        if shorter == t {
            break;
        }
        t = shorter;
    }
    if words(t).is_empty() {
        t = s;
    }
    let mut w = words(t);
    if w.len() > 1 && matches!(w[0].as_str(), "the" | "a" | "an") {
        w.remove(0);
    }
    w.join(" ")
}

/// Live books that have a file with the same SHA-256 as a file of another live book. A book is in
/// the first group it is met in.
fn same_file(tx: &Tx, used: &mut HashSet<String>) -> Res<Vec<Vec<String>>> {
    let rows = tx.query(
        "SELECT f.sha256, f.item_id FROM files f JOIN items i ON i.id = f.item_id
		WHERE f.deleted_at IS NULL AND i.deleted_at IS NULL AND f.sha256 IN (
			SELECT f2.sha256 FROM files f2 JOIN items i2 ON i2.id = f2.item_id
			WHERE f2.deleted_at IS NULL AND i2.deleted_at IS NULL AND f2.sha256 <> ''
			GROUP BY f2.sha256 HAVING COUNT(DISTINCT f2.item_id) > 1)
		ORDER BY f.sha256, i.created_at, f.item_id",
        &[],
    )?;
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for r in rows {
        let (sha, id) = (string(&r, "sha256"), string(&r, "item_id"));
        match groups.last_mut() {
            Some((last, ids)) if *last == sha => {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            _ => groups.push((sha, vec![id])),
        }
    }
    let mut out = Vec::new();
    for (_, mut ids) in groups {
        ids.retain(|id| !used.contains(id));
        if ids.len() > 1 {
            used.extend(ids.iter().cloned());
            out.push(ids);
        }
    }
    Ok(out)
}

/// Live books not already in an exact-copy group, grouped by normalised title and first author, the
/// groups sorted by title.
fn same_book(tx: &Tx, used: &HashSet<String>) -> Res<Vec<Vec<String>>> {
    let rows = tx.query(
        "SELECT i.id, i.title, COALESCE((SELECT pe.name FROM item_people ip JOIN people pe ON pe.id = ip.person_id
			WHERE ip.item_id = i.id AND ip.role = 'author' ORDER BY ip.position, pe.name LIMIT 1), '') AS author
		FROM items i WHERE i.deleted_at IS NULL AND EXISTS (SELECT 1 FROM files f WHERE f.item_id = i.id AND f.deleted_at IS NULL)
		ORDER BY i.created_at, i.id",
        &[],
    )?;
    let mut by: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for r in rows {
        let id = string(&r, "id");
        let title = normalise_title(&string(&r, "title"));
        if used.contains(&id) || title.is_empty() {
            continue;
        }
        let author = words(&string(&r, "author")).join(" ");
        by.entry((title, author)).or_default().push(id);
    }
    Ok(by.into_values().filter(|ids| ids.len() > 1).collect())
}

fn details(tx: &Tx, ids: &[String]) -> Res<HashMap<String, Book>> {
    let mut out: HashMap<String, Book> = HashMap::new();
    for batch in ids.chunks(BATCH) {
        let (marks, args) = marks(batch);
        let sql = format!("SELECT id, title, year, created_at FROM items WHERE id IN ({marks})");
        for r in tx.query(&sql, &args)? {
            let book = Book {
                id: string(&r, "id"),
                title: string(&r, "title"),
                year: int(&r, "year"),
                added_at: int(&r, "created_at"),
                ..Book::default()
            };
            out.insert(book.id.clone(), book);
        }
        for (id, authors) in authors_of(tx, batch)? {
            out.entry(id).or_default().authors = authors;
        }
        let sql = format!(
            "SELECT f.item_id, f.format, f.size_bytes, COALESCE(lf.label, '') AS folder
			FROM files f LEFT JOIN library_folders lf ON lf.id = f.folder_id
			WHERE f.deleted_at IS NULL AND f.item_id IN ({marks}) ORDER BY f.rel_path"
        );
        for r in tx.query(&sql, &args)? {
            let book = out.entry(string(&r, "item_id")).or_default();
            book.size_bytes += int(&r, "size_bytes");
            for (value, list) in [
                (string(&r, "format"), &mut book.formats),
                (string(&r, "folder"), &mut book.folders),
            ] {
                if !value.is_empty() && !list.contains(&value) {
                    list.push(value);
                }
            }
        }
        type Set = fn(&mut Book, i64);
        let counts: [(String, Set); 4] = [
            (
                format!(
                    "SELECT a.item_id, COUNT(*) AS n FROM highlights h JOIN anchors a ON a.id = h.anchor_id
				WHERE h.deleted_at IS NULL AND a.item_id IN ({marks}) GROUP BY a.item_id"
                ),
                |b, n| b.highlights = n,
            ),
            (
                format!(
                    "SELECT a.item_id, COUNT(*) AS n FROM notes n JOIN anchors a ON a.id = n.anchor_id
				WHERE n.deleted_at IS NULL AND a.item_id IN ({marks}) GROUP BY a.item_id"
                ),
                |b, n| b.notes = n,
            ),
            (
                format!(
                    "SELECT item_id, COUNT(*) AS n FROM reading_sessions WHERE item_id IN ({marks}) GROUP BY item_id"
                ),
                |b, n| b.sessions = n,
            ),
            (
                format!(
                    "SELECT ci.item_id, COUNT(*) AS n FROM collection_items ci JOIN collections c ON c.id = ci.collection_id
				WHERE c.deleted_at IS NULL AND ci.item_id IN ({marks}) GROUP BY ci.item_id"
                ),
                |b, n| b.collections = n,
            ),
        ];
        for (sql, set) in counts {
            for r in tx.query(&sql, &args)? {
                set(out.entry(string(&r, "item_id")).or_default(), int(&r, "n"));
            }
        }
    }
    Ok(out)
}

pub fn duplicates(tx: &mut Tx, p: Params) -> Res {
    let limit = if p.limit <= 0 { 50 } else { p.limit.min(200) } as usize;
    let mut used = HashSet::new();
    let mut all: Vec<(&str, Vec<String>)> = same_file(tx, &mut used)?
        .into_iter()
        .map(|ids| ("same_file", ids))
        .collect();
    all.extend(
        same_book(tx, &used)?
            .into_iter()
            .map(|ids| ("same_book", ids)),
    );
    if !p.folder_id.is_empty() {
        let sql = "SELECT DISTINCT item_id FROM files WHERE folder_id = ? AND deleted_at IS NULL";
        let there: HashSet<String> = strings(tx, sql, "item_id", &[text(&p.folder_id)])?
            .into_iter()
            .collect();
        all.retain(|(_, ids)| ids.iter().any(|id| there.contains(id)));
    }
    let total = all.len();
    let page: Vec<_> = all
        .into_iter()
        .skip(p.offset.max(0) as usize)
        .take(limit)
        .collect();
    let ids: Vec<String> = page.iter().flat_map(|(_, ids)| ids.clone()).collect();
    let details = details(tx, &ids)?;
    let groups: Vec<Json> = page
        .into_iter()
        .map(|(reason, ids)| {
            let mut books: Vec<Book> = ids
                .iter()
                .map(|id| details.get(id).cloned().unwrap_or_default())
                .collect();
            books.sort_by(|a, b| (b.used(), a.added_at, &a.id).cmp(&(a.used(), b.added_at, &b.id)));
            json!({"reason": reason, "books": books})
        })
        .collect();
    Ok(json!({"groups": groups, "total": total}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles() {
        for (a, b) in [
            ("The Pilgrim's Progress", "pilgrims progress"),
            ("Institutes: Vol. 1 (2nd ed.)", "INSTITUTES VOL 1 [EPUB]"),
            ("An Introduction to Romans", "Introduction to Romans!"),
        ] {
            assert_eq!(normalise_title(a), normalise_title(b));
            assert!(!normalise_title(a).is_empty());
        }
        for (a, b) in [
            ("Romans", "Romans 2"),
            ("The", "A"),
            ("Commentary on Romans", "Commentary on Galatians"),
        ] {
            assert_ne!(normalise_title(a), normalise_title(b));
        }
        assert!(!normalise_title("(Untitled)").is_empty());
    }
}
