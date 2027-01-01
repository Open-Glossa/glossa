//! Verse numberings. A SWORD verse index is positional: entry 0 is the module introduction, entry 1
//! the testament introduction, and then each book has an introduction entry followed, for each
//! chapter, by a chapter introduction and one entry per verse. The counts are the files Go embeds
//! too (internal/bible/sword).
use crate::bible::numbering;

/// One book of a numbering with the verse count of each chapter.
pub struct Book {
    /// The book number of crate::books; 0 for a book OpenGlossa does not know, which is skipped.
    pub number: i64,
    pub verses: Vec<i64>,
}

pub struct Versification {
    pub name: &'static str,
    /// The numbering OpenGlossa records for modules in it.
    pub system: &'static str,
    pub ot: Vec<Book>,
    pub nt: Vec<Book>,
}

macro_rules! counts {
    ($file:literal) => {
        include_str!(concat!("../../../../internal/bible/sword/", $file))
    };
}

const NUMBERINGS: [(&str, &str, &str); 12] = [
    ("KJV", "english", counts!("kjv.txt")),
    ("KJVA", "english", counts!("v11n/kjva.txt")),
    ("NRSV", "nrsv", counts!("v11n/nrsv.txt")),
    ("MT", "hebrew", counts!("v11n/mt.txt")),
    ("Leningrad", "hebrew", counts!("v11n/leningrad.txt")),
    ("Synodal", "synodal", counts!("v11n/synodal.txt")),
    ("Vulg", "vulg", counts!("v11n/vulg.txt")),
    ("Catholic", "catholic", counts!("v11n/catholic.txt")),
    ("Catholic2", "catholic2", counts!("v11n/catholic2.txt")),
    ("German", "german", counts!("v11n/german.txt")),
    ("Luther", "luther", counts!("v11n/luther.txt")),
    ("Calvin", "calvin", counts!("v11n/calvin.txt")),
];

/// A numbering by its .conf name; "" is KJV, the documented default.
pub fn lookup(name: &str) -> Result<Versification, String> {
    let name = match name {
        "" => "KJV",
        n => n.trim(),
    };
    let (name, system, data) = NUMBERINGS
        .iter()
        .find(|(n, _, _)| n.eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("sword: the {name} verse numbering is not supported yet"))?;
    parse(name, system, data)
}

/// Lines after "[ot]" or "[nt]" belong to that testament; a file without sections (kjv.txt) is
/// split by book number.
fn parse(name: &'static str, system: &'static str, data: &str) -> Result<Versification, String> {
    let mut v = Versification {
        name,
        system,
        ot: vec![],
        nt: vec![],
    };
    let mut section = "";
    for line in data.lines() {
        let mut f = line.split_whitespace();
        let Some(osis) = f.next().filter(|w| !w.starts_with('#')) else {
            continue;
        };
        if osis == "[ot]" || osis == "[nt]" {
            section = osis;
            continue;
        }
        let number = crate::verse::lookup(osis).map_or(0, |b| b.number);
        let verses = f
            .map(|s| {
                s.parse::<i64>()
                    .ok()
                    .filter(|n| (1..=998).contains(n))
                    .ok_or_else(|| format!("sword: {name} numbering: bad count {s:?} in {osis}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if numbering::book(number).is_some_and(|b| verses.len() as i64 > b.chapters) {
            return Err(format!(
                "sword: {name} numbering: {osis} has too many chapters"
            ));
        }
        let book = Book { number, verses };
        if section == "[nt]" || (section.is_empty() && number >= 40) {
            v.nt.push(book);
        } else if section == "[ot]" || (section.is_empty() && number != 0) {
            v.ot.push(book);
        } else {
            return Err(format!("sword: {name} numbering: unknown book {osis:?}"));
        }
    }
    Ok(v)
}

/// What one index entry holds. id is 0 for entries of books OpenGlossa does not know.
pub struct Slot {
    /// The verse, or for an introduction the first verse after it.
    pub id: i64,
    pub intro: bool,
}

pub fn id(book: i64, chapter: i64, verse: i64) -> i64 {
    book * 1_000_000 + chapter * 1000 + verse
}

impl Versification {
    pub fn testament(&self, i: usize) -> &[Book] {
        if i == 0 { &self.ot } else { &self.nt }
    }

    pub fn book(&self, number: i64) -> Option<&Book> {
        self.ot
            .iter()
            .chain(&self.nt)
            .find(|b| b.number == number && number != 0)
    }

    /// The number of index entries a testament (0 Old, 1 New) has in this numbering.
    pub fn entries(&self, testament: usize) -> usize {
        2 + self
            .testament(testament)
            .iter()
            .map(|b| 1 + b.verses.iter().map(|&c| 1 + c as usize).sum::<usize>())
            .sum::<usize>()
    }

    /// A testament's index entries in order.
    pub fn slots(&self, testament: usize) -> Vec<Slot> {
        let books = self.testament(testament);
        let first = books
            .iter()
            .find(|b| b.number != 0)
            .map_or(0, |b| id(b.number, 1, 1));
        let intro = |id| Slot { id, intro: true };
        let mut out = vec![intro(first), intro(first)];
        for b in books {
            let at = |c, v| if b.number == 0 { 0 } else { id(b.number, c, v) };
            out.push(intro(at(1, 1)));
            for (c, &n) in (1..).zip(&b.verses) {
                out.push(intro(at(c, 1)));
                out.extend((1..=n).map(|v| Slot {
                    id: at(c, v),
                    intro: false,
                }));
            }
        }
        out
    }
}
