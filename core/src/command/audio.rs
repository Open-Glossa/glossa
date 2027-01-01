//! core.audio.step, for internal/audio: which chapter is so many on from another.

use super::{Call, Failure, Spec, hidden, params};
use crate::books::BOOKS;
use serde::Deserialize;
use serde_json::{Value as Json, json};

pub const COMMANDS: &[Spec] = &[hidden("core.audio.step", step)];

#[derive(Deserialize)]
struct Params {
    book: i64,
    chapter: i64,
    step: i64,
}

/// A book's chapter count in English numbering (Book.chapters is the most in any numbering).
fn chapters(book: i64) -> i64 {
    let b = &BOOKS[book as usize - 1];
    match b.osis {
        "Ps" => 150,
        "Esth" => 10,
        "Dan" => 12,
        "Joel" => 3,
        "Mal" => 4,
        _ => b.chapters,
    }
}

/// Steps through the 66 books in order; the ends stay where they are.
fn step(_: &Call, p: Json) -> Result<Json, Failure> {
    let Params {
        mut book,
        mut chapter,
        step,
    } = params(p)?;
    if !(1..=66).contains(&book) {
        return Err(Failure::new("not_found", "there is no such recording"));
    }
    for _ in 0..step.max(0) {
        if chapter < chapters(book) {
            chapter += 1;
        } else if book < 66 {
            (book, chapter) = (book + 1, 1);
        } else {
            break;
        }
    }
    for _ in step.min(0)..0 {
        if chapter > 1 {
            chapter -= 1;
        } else if book > 1 {
            book -= 1;
            chapter = chapters(book);
        } else {
            break;
        }
    }
    if chapter > chapters(book) {
        let name = BOOKS[book as usize - 1].name;
        return Err(Failure::new(
            "not_found",
            format!("there is no recording of {name} {chapter}"),
        ));
    }
    Ok(json!({"book": book, "chapter": chapter}))
}
