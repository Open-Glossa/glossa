//! core.bookmatch, for internal/bookmatch.

use super::{Call, Failure, Spec, hidden, params};
use crate::bookmatch::{self, Book, FreeItem};
use serde::Deserialize;
use serde_json::{Value as Json, json};

pub const COMMANDS: &[Spec] = &[
    hidden("core.bookmatch", run),
    hidden("core.bookmatch.read", read),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    books: Vec<Book>,
    items: Vec<FreeItem>,
}

fn run(_: &Call, p: Json) -> Result<Json, Failure> {
    let Params { books, items } = params(p)?;
    Ok(bookmatch::match_all(&books, &items)
        .into_iter()
        .map(|(book, matches)| json!({"book": book, "matches": matches}))
        .collect())
}

/// How the matcher reads one book, for its tests (internal/bookmatch).
fn read(_: &Call, p: Json) -> Result<Json, Failure> {
    let book: Book = params(p)?;
    Ok(
        json!({"words": bookmatch::words(&book.title), "surnames": bookmatch::surnames(&book.authors),
        "year": bookmatch::book_year(&book)}),
    )
}
