//! The list of books in the user's Logos library, from the catalogue's metadata only: title,
//! author, type, resource ID and the rights fields.

use super::{Res, rows, text};
use regex::Regex;
use rusqlite::Connection;
use serde::Serialize;
use std::collections::HashSet;
use std::sync::LazyLock;

static YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?-u:\b)(1[0-9]{3}|20[0-9]{2})(?-u:\b)").expect("pattern"));

/// One book as the catalogue describes it (logosimport.LibraryBook).
#[derive(Serialize)]
pub struct Book {
    pub resource_id: String,
    pub title: String,
    pub abbreviation: String,
    pub authors: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub published: String,
    pub edition: String,
    pub languages: String,
    pub rights: String,
    pub public_domain: bool,
    pub pd_basis: &'static str,
}

/// Whether the catalogue clearly marks a book public domain, and on what: "rights" or "date".
/// "Public Domain" alone is; a note that also claims a copyright (a modern edition, a translation,
/// a morphology layer) is not. With no rights claim at all, a publication date before 1900 counts
/// too, marked as only the date.
pub fn classify_rights(rights: &str, published: &str) -> (bool, &'static str) {
    let r = rights.trim().to_lowercase();
    let r = r.trim_matches([' ', '.', ';', ',']);
    let claims = ["copyright", "©", "(c)", "all rights", "licen", "permission"]
        .iter()
        .any(|word| r.contains(word));
    if ["public domain", "public-domain", "in the public domain"].contains(&r) && !claims {
        return (true, "rights");
    }
    if r.is_empty() {
        let year = YEAR
            .find_iter(published)
            .filter_map(|m| m.as_str().parse::<u32>().ok())
            .max();
        if year.is_some_and(|y| y < 1900) {
            return (true, "date");
        }
    }
    (false, "")
}

/// Every book's metadata from the copied catalogue. It copes with one that lacks some columns.
pub fn read(c: &Connection) -> Res<Vec<Book>> {
    let have: HashSet<String> = rows(c, "SELECT name FROM pragma_table_info('Records')", |r| {
        text(r, 0)
    })?
    .into_iter()
    .collect();
    if !have.contains("ResourceId") || !have.contains("Title") {
        return Err("the Logos library catalogue has no book list".into());
    }
    let column = |names: &[&str]| {
        let parts: Vec<String> = names
            .iter()
            .filter(|n| have.contains(**n))
            .map(|n| format!("NULLIF({n}, '')"))
            .collect();
        if parts.is_empty() {
            "''".to_string()
        } else {
            format!("COALESCE({}, '')", parts.join(", "))
        }
    };
    let columns = [
        column(&["UserTitle", "Title"]),
        column(&["UserAbbreviatedTitle", "AbbreviatedTitle"]),
        column(&["Authors"]),
        column(&["Type"]),
        column(&["PublicationDate"]),
        column(&["Edition"]),
        column(&["Languages"]),
        column(&["Copyright"]),
    ];
    let sql = format!(
        "SELECT ResourceId, {} FROM Records ORDER BY ResourceId",
        columns.join(", ")
    );
    let parts = |s: String, joined: &str| {
        s.split('\t')
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join(joined)
    };
    let all = rows(c, &sql, |r| {
        let (rights, published) = (text(r, 8)?, text(r, 5)?);
        let (public_domain, pd_basis) = classify_rights(&rights, &published);
        Ok(Book {
            resource_id: text(r, 0)?,
            title: text(r, 1)?,
            abbreviation: text(r, 2)?,
            authors: parts(text(r, 3)?, "; "),
            kind: text(r, 4)?,
            published,
            edition: text(r, 6)?,
            languages: parts(text(r, 7)?, ","),
            rights,
            public_domain,
            pd_basis,
        })
    })?;
    let mut seen = HashSet::new();
    Ok(all
        .into_iter()
        .filter(|b| !b.resource_id.is_empty() && seen.insert(b.resource_id.clone()))
        .collect())
}
