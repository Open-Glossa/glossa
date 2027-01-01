//! The verses of a numbering whose english number differs from the one OpenGlossa would guess
//! without a table (the same number, or for the hebrew numbering a conversion). Installed modules
//! store it in their versification_map table.
//!
//! The table is worked out from the verse counts alone, using differences between numbering
//! traditions that are facts of the texts:
//!   - Psalms numbered as in the Greek and Latin Bibles (Psalm 9 holding English Psalms 9 and 10,
//!     and so on), recognised by a Psalm 9 of more than 30 verses; Psalm 151 is the Psalm 151 book.
//!   - Psalm titles counted as verses: a psalm with one or two verses more than the English one
//!     has its first verses as the title (english verse 0) and the rest shifted down.
//!   - Books whose chapters follow the Hebrew text are converted with it.
//!   - Daniel with the Greek additions inside chapter 3 (verses 24-90 are the Prayer of Azariah)
//!     and as chapters 13 and 14 (Susanna, and Bel and the Dragon), and Esther with the Greek
//!     additions as chapters 10:4 to 16.
//!
//! Chapters that differ from the English ones in any other way keep their numbers; they are
//! listed as approximate.
use super::v11n::{self, Book, Versification, id};
use crate::bible::numbering::{HEBREW, convert};
use serde::Serialize;

#[derive(Serialize)]
pub struct Pair {
    pub module: i64,
    pub english: i64,
}

#[derive(Serialize)]
pub struct Map {
    pub pairs: Vec<Pair>,
    /// The first verse of each chapter the table could not line up.
    pub approximate: Vec<i64>,
}

pub fn english_map(name: &str) -> Result<Map, String> {
    let v = v11n::lookup(name)?;
    let mut map = Map {
        pairs: vec![],
        approximate: vec![],
    };
    if v.system == "english" {
        return Ok(map);
    }
    let kjv = v11n::lookup("KJV")?;
    let greek = v
        .book(19)
        .is_some_and(|ps| ps.verses.len() >= 9 && ps.verses[8] > 30);
    for b in v.ot.iter().chain(&v.nt).filter(|b| b.number != 0) {
        let plan = plan_book(b, &kjv, greek, &mut map.approximate);
        for (c, &n) in (1..).zip(&b.verses) {
            for vs in 1..=n {
                let module = id(b.number, c, vs);
                let english = plan.english(c, vs);
                if english != fallback(&v, module) {
                    map.pairs.push(Pair { module, english });
                }
            }
        }
    }
    Ok(map)
}

/// What OpenGlossa assumes without a table.
fn fallback(v: &Versification, module: i64) -> i64 {
    if v.system == HEBREW {
        convert(module, HEBREW, "english").unwrap_or(module)
    } else {
        module
    }
}

/// How the verses after the Greek additions are placed.
enum Rest {
    Same,
    Hebrew,
}

enum Greek {
    None,
    Daniel,
    Esther,
}

enum Plan {
    Book {
        number: i64,
        greek: Greek,
        rest: Rest,
    },
    Psalms {
        greek: bool,
        counts: Vec<i64>,
        english: Vec<i64>,
    },
}

/// The KJV verses of a book laid out in the Hebrew chapters.
fn hebrew_layout(b: &Book) -> Vec<i64> {
    let mut counts: Vec<i64> = vec![];
    for (c, &n) in (1..).zip(&b.verses) {
        for vs in 1..=n {
            let h = id(b.number, c, vs);
            let h = convert(h, "english", HEBREW).unwrap_or(h);
            let chapter = (h / 1000 % 1000) as usize;
            if counts.len() < chapter {
                counts.resize(chapter, 0);
            }
            counts[chapter - 1] = counts[chapter - 1].max(h % 1000);
        }
    }
    counts
}

fn plan_book(b: &Book, kjv: &Versification, greek: bool, approx: &mut Vec<i64>) -> Plan {
    let number = b.number;
    let same = Plan::Book {
        number,
        greek: Greek::None,
        rest: Rest::Same,
    };
    // Books outside the KJV keep their numbers.
    let Some(k) = kjv.book(number) else {
        return same;
    };
    if number == 19 {
        return plan_psalms(b, k, greek, approx);
    }
    let mut counts = b.verses.clone();
    let mut additions = Greek::None;
    if number == 27 && b.verses.len() >= 3 && b.verses[2] >= 90 {
        counts[2] -= 67;
        counts.truncate(12);
        additions = Greek::Daniel;
    } else if number == 17 && b.verses.len() == 16 {
        counts.truncate(10);
        counts[9] = counts[9].min(3);
        additions = Greek::Esther;
    }
    let mut rest = Rest::Same;
    // The layout is of Old Testament books only.
    let hebrew = if number < 40 {
        hebrew_layout(k)
    } else {
        vec![]
    };
    if counts != k.verses {
        if counts == hebrew {
            rest = Rest::Hebrew;
        } else {
            for (c, &n) in (1..).zip(&counts) {
                if k.verses.get(c as usize - 1) != Some(&n) {
                    approx.push(id(number, c, 1));
                }
            }
        }
    }
    Plan::Book {
        number,
        greek: additions,
        rest,
    }
}

/// Psalms, in the Greek or Hebrew chapter numbering, with titles counted as verses.
fn plan_psalms(b: &Book, k: &Book, greek: bool, approx: &mut Vec<i64>) -> Plan {
    let plan = Plan::Psalms {
        greek,
        counts: b.verses.clone(),
        english: k.verses.clone(),
    };
    for c in 1..=(b.verses.len() as i64).min(150) {
        let e = if greek { single(c) } else { c };
        if e != 0 {
            let n = at(&b.verses, c);
            if n != at(&k.verses, e) && title(n, at(&k.verses, e)) == 0 {
                approx.push(id(19, c, 1));
            }
        }
    }
    plan
}

fn at(counts: &[i64], chapter: i64) -> i64 {
    usize::try_from(chapter - 1)
        .ok()
        .and_then(|i| counts.get(i))
        .copied()
        .unwrap_or(0)
}

/// The number of title verses: the extra verses beyond the English count.
fn title(count: i64, english: i64) -> i64 {
    match count - english {
        d @ (1 | 2) => d,
        _ => 0,
    }
}

/// The English chapter of a one-to-one Greek chapter, or 0.
fn single(c: i64) -> i64 {
    match c {
        ..=8 | 148.. => c,
        10..=112 | 116..=145 => c + 1,
        _ => 0,
    }
}

fn psalm(c: i64, vs: i64) -> i64 {
    id(19, c, vs.max(0))
}

impl Plan {
    fn english(&self, c: i64, vs: i64) -> i64 {
        match self {
            Plan::Book {
                number,
                greek,
                rest,
            } => {
                let mut vs = vs;
                match greek {
                    Greek::Daniel => match (c, vs) {
                        (3, 24..=90) => return id(74, 1, vs - 23),
                        (3, 91..) => vs -= 67,
                        (13, _) => return id(75, 1, vs),
                        (14, _) => return id(76, 1, vs),
                        _ => {}
                    },
                    Greek::Esther => {
                        if c > 10 || (c == 10 && vs > 3) {
                            return id(69, c, vs);
                        }
                    }
                    Greek::None => {}
                }
                let same = id(*number, c, vs);
                match rest {
                    Rest::Same => same,
                    Rest::Hebrew => convert(same, HEBREW, "english").unwrap_or(same),
                }
            }
            Plan::Psalms {
                greek,
                counts,
                english,
            } => {
                let (count, eng) = (|c| at(counts, c), |c| at(english, c));
                if c > 150 {
                    return id(84, 1, vs);
                }
                if !greek {
                    return psalm(c, vs - title(count(c), eng(c)));
                }
                // Greek 9 = English 9 + 10, and Greek 113 = English 114 + 115.
                let merged = |first: i64| {
                    let vs = vs - title(count(c), eng(first) + eng(first + 1));
                    if vs <= eng(first) {
                        psalm(first, vs)
                    } else {
                        psalm(first + 1, vs - eng(first))
                    }
                };
                // Greek 114 + 115 = English 116 (split after verse 9), and Greek 146 + 147 =
                // English 147 (split after verse 11).
                let split = |into: i64, before: i64, second: bool| {
                    let n = if second { eng(into) - before } else { before };
                    let mut vs = vs - title(count(c), n);
                    if second {
                        vs += before;
                    }
                    psalm(into, vs)
                };
                match c {
                    9 => merged(9),
                    113 => merged(114),
                    114 | 115 => split(116, 9, c == 115),
                    146 | 147 => split(147, 11, c == 147),
                    _ => psalm(single(c), vs - title(count(c), eng(single(c)))),
                }
            }
        }
    }
}
