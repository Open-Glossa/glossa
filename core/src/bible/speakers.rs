//! Who speaks in each verse, from Glyssen's CharacterVerse.txt (speakers.tsv, made by
//! internal/bible/speakersgen).
use serde::Serialize;
use std::sync::LazyLock;

#[derive(Clone, Copy)]
struct Spoken {
    first: i64,
    last: i64,
    certain: bool,
}

struct Speaker {
    name: &'static str,
    /// In verse order.
    runs: Vec<Spoken>,
    /// The letters written in this person's name.
    books: &'static [i64],
}

/// The books whose own text names who is writing, so their words are that person's wherever no one
/// else is speaking.
fn letters(name: &str) -> &'static [i64] {
    match name {
        "Paul" => &[45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57],
        "James" => &[59],
        "Peter (Simon)" => &[60, 61],
        "Jude" => &[65],
        "John" => &[66],
        _ => &[],
    }
}

struct Data {
    all: Vec<Speaker>,
    /// Every certain run, merged: where someone is speaking.
    others: Vec<Spoken>,
}

static DATA: LazyLock<Data> = LazyLock::new(|| {
    let mut all = Vec::new();
    let mut certain = Vec::new();
    for line in include_str!("speakers.tsv").lines() {
        let Some((name, list)) = line.split_once('\t').filter(|_| !line.starts_with('#')) else {
            continue;
        };
        let runs: Vec<Spoken> = list
            .split_whitespace()
            .filter_map(|f| {
                let (f, sure) = match f.strip_suffix('?') {
                    Some(f) => (f, false),
                    None => (f, true),
                };
                let (a, b) = f.split_once('-').unwrap_or((f, f));
                Some(Spoken {
                    first: a.parse().ok()?,
                    last: b.parse().ok()?,
                    certain: sure,
                })
            })
            .collect();
        certain.extend(runs.iter().copied().filter(|r| r.certain));
        all.push(Speaker {
            name,
            runs,
            books: letters(name),
        });
    }
    certain.sort_by_key(|r| r.first);
    let mut others: Vec<Spoken> = Vec::new();
    for r in certain {
        match others.last_mut() {
            Some(last) if r.first <= last.last + 1 => last.last = last.last.max(r.last),
            _ => others.push(r),
        }
    }
    Data { all, others }
});

/// The runs that touch the verses id to end.
fn touching(runs: &[Spoken], id: i64, end: i64) -> impl Iterator<Item = &Spoken> {
    let i = runs.partition_point(|r| r.last < id);
    runs[i..].iter().take_while(move |r| r.first <= end)
}

impl Speaker {
    /// Whether the person speaks anywhere in the verses id to end (English numbering), and whether
    /// that is certain.
    fn says(&self, id: i64, end: i64) -> (bool, bool) {
        let mut ok = false;
        for run in touching(&self.runs, id, end) {
            ok = true;
            if run.certain {
                return (true, true);
            }
        }
        let own_letter = self.books.contains(&(id / 1_000_000));
        if own_letter && touching(&DATA.others, id, end).next().is_none() {
            return (true, true);
        }
        (ok, false)
    }
}

/// For each [first, last] span, whether the person speaks there and whether that is certain.
pub fn says(name: &str, spans: &[(i64, i64)]) -> Vec<(bool, bool)> {
    let who = DATA.all.iter().find(|s| s.name == name);
    spans
        .iter()
        .map(|&(id, end)| who.map_or((false, false), |s| s.says(id, end)))
        .collect()
}

/// A name without what tells it apart: "Peter (Simon)" is "peter", "Solomon, king" is "solomon".
fn short(name: &str) -> String {
    let name = name.split(" (").next().unwrap_or(name);
    name.split(", ").next().unwrap_or(name).to_lowercase()
}

/// Finds one person by the name as listed, or by its first part when only one fits.
pub fn lookup(name: &str) -> Result<&'static str, String> {
    let name = name.trim();
    let want = name.to_lowercase();
    let (mut near, mut partial) = (Vec::new(), Vec::new());
    for s in &DATA.all {
        let full = s.name.to_lowercase();
        if full == want {
            return Ok(s.name);
        } else if short(s.name) == want {
            near.push(s.name);
        } else if full.contains(&want) {
            partial.push(s.name);
        }
    }
    if near.is_empty() {
        near = partial;
    }
    match near[..] {
        [one] => Ok(one),
        [] => Err(format!(
            "no one called {name:?} speaks in the Bible; bible.speakers lists the names"
        )),
        _ => Err(format!(
            "which {name:?}: {}?",
            near[..near.len().min(8)].join("; ")
        )),
    }
}

#[derive(Serialize)]
pub struct Listed {
    name: &'static str,
    verses: i64,
    letters: bool,
}

/// Those who speak in the verses start to end and whose name holds q, most verses first.
pub fn list(q: &str, start: i64, end: i64) -> Vec<Listed> {
    let q = q.trim().to_lowercase();
    let mut out: Vec<Listed> = DATA
        .all
        .iter()
        .filter(|s| s.name.to_lowercase().contains(&q))
        .filter_map(|s| {
            let verses = s
                .runs
                .iter()
                .map(|r| (r.last.min(end) - r.first.max(start) + 1).max(0))
                .sum();
            let in_letters = s.books.iter().any(|b| {
                let first = b * 1_000_000;
                start <= first + 999_999 && end >= first
            });
            (verses > 0 || in_letters).then_some(Listed {
                name: s.name,
                verses,
                letters: !s.books.is_empty(),
            })
        })
        .collect();
    out.sort_by(|a, b| b.verses.cmp(&a.verses));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_name_finds_the_one_person() {
        for (name, want) in [
            ("peter", "Peter (Simon)"),
            ("Solomon", "Solomon, king"),
            ("John", "John"),
        ] {
            assert_eq!(lookup(name), Ok(want), "{name}");
        }
    }

    #[test]
    fn letters_are_their_writers() {
        assert!(says("Paul", &[(45_008_028, 45_008_028)])[0].0);
        assert!(!says("Paul", &[(58_011_001, 58_011_001)])[0].0);
    }
}
