//! Bible books are shortened as the SBL Handbook of Style (2nd ed., section 8.3.1) shortens them:
//! Gen, Exod, 1 Sam, Matt, Phlm ... The numbered books get a space after the number.
//!
//! The Handbook cites a Bible by book, chapter and verse ("Gen 1:1") and names the version once,
//! in parentheses, when it is first used or changes. It does not list a Bible version among the
//! works cited unless the version itself is discussed, so Bible cites get no bibliography entry.

use crate::books::{BOOKS, Book};
use crate::verse::{self, END_OF_CHAPTER, Range};

fn book(number: i64) -> Option<&'static Book> {
    BOOKS.iter().find(|b| b.number == number)
}

/// A reference in the OSIS form, "Rom.8.28" or "Rom.8.28-Rom.8.30".
fn osis(s: &str) -> Option<Range> {
    let one = |s: &str| -> Option<i64> {
        let mut p = s.split('.');
        let (name, c, v) = (p.next()?, p.next()?, p.next()?);
        if p.next().is_some() {
            return None;
        }
        let b = verse::lookup(name)?;
        let (c, v): (i64, i64) = (c.parse().ok()?, v.parse().ok()?);
        ((1..=b.chapters).contains(&c) && (0..=END_OF_CHAPTER).contains(&v))
            .then(|| b.number * 1_000_000 + c * 1000 + v)
    };
    let (start, end) = match s.split_once('-') {
        Some((a, z)) => (one(a)?, one(z)?),
        None => {
            let a = one(s)?;
            (a, a)
        }
    };
    (end >= start).then_some(Range { start, end })
}

/// Reads a typed reference (Rom 8:28-30, John 3) and writes it with the SBL book abbreviation.
pub fn passage(text: &str) -> Option<String> {
    let s = text.trim().replace('–', "-");
    let r = if s.matches('.').count() >= 2 && !s.contains([' ', ':']) {
        osis(&s)?
    } else {
        verse::parse(&s)?
    };
    let b = book(r.start / 1_000_000)?;
    if r.end / 1_000_000 != b.number {
        return None;
    }
    let mut name = b.osis.to_string();
    if name.starts_with(|c: char| ('1'..='9').contains(&c)) && name.len() > 1 {
        name.insert(1, ' ');
    }
    let (sc, sv) = (r.start / 1000 % 1000, r.start % 1000);
    let (ec, ev) = (r.end / 1000 % 1000, r.end % 1000);
    Some(if sv <= 1 && ev == END_OF_CHAPTER {
        if sc == ec {
            format!("{name} {sc}")
        } else {
            format!("{name} {sc}-{ec}")
        }
    } else if r.start == r.end {
        format!("{name} {sc}:{sv}")
    } else if sc == ec {
        format!("{name} {sc}:{sv}-{ev}")
    } else {
        format!("{name} {sc}:{sv}-{ec}:{ev}")
    })
}
