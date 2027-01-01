//! Verse IDs as text, as internal/verse (the parts crate::verse does not have).
use crate::books::{BOOKS, Book};

pub fn book(number: i64) -> Option<&'static Book> {
    BOOKS.iter().find(|b| b.number == number)
}

/// Verse 0 is allowed, for a chapter heading or superscription.
pub fn make(book_number: i64, chapter: i64, verse: i64) -> Result<i64, String> {
    let b = book(book_number).ok_or_else(|| format!("verse: no book {book_number}"))?;
    if chapter < 1 || chapter > b.chapters {
        return Err(format!("verse: {} has no chapter {chapter}", b.name));
    }
    if !(0..=crate::verse::END_OF_CHAPTER).contains(&verse) {
        return Err(format!("verse: verse {verse} out of range"));
    }
    Ok(book_number * 1_000_000 + chapter * 1000 + verse)
}

/// "Romans 8:28"
pub fn format(id: i64) -> String {
    match book(id / 1_000_000) {
        Some(b) => format!("{} {}:{}", b.name, id / 1000 % 1000, id % 1000),
        None => id.to_string(),
    }
}
