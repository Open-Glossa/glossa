//! Guessing what type of book something is, from its title, series, subjects and folders, and saying
//! why. Nothing here reads the database.

use crate::books::Book;
use crate::verse;
use regex::Regex;
use std::sync::LazyLock;

pub const BIBLE: &str = "Bible";
pub const COMMENTARY_OT: &str = "Commentary (Old Testament)";
pub const COMMENTARY_NT: &str = "Commentary (New Testament)";
pub const COMMENTARY_WHOLE: &str = "Commentary (whole Bible)";
pub const DICTIONARY: &str = "Dictionary or encyclopedia";
pub const LEXICON: &str = "Lexicon or grammar";
pub const THEOLOGY: &str = "Theology";
pub const HISTORY: &str = "Church history";
pub const DEVOTIONAL: &str = "Devotional";
pub const SERMONS: &str = "Sermons";
pub const BIOGRAPHY: &str = "Biography";
pub const MONOGRAPH: &str = "Monograph (other)";
pub const FICTION: &str = "Fiction";
pub const OTHER: &str = "Other";

/// The types a book can have. Monograph and Other are never guessed; they are for the user to
/// choose.
pub const BOOK_TYPES: &[&str] = &[
    BIBLE,
    COMMENTARY_OT,
    COMMENTARY_NT,
    COMMENTARY_WHOLE,
    DICTIONARY,
    LEXICON,
    THEOLOGY,
    HISTORY,
    DEVOTIONAL,
    SERMONS,
    BIOGRAPHY,
    MONOGRAPH,
    FICTION,
    OTHER,
];

/// What the classifier knows about a book.
#[derive(Default)]
pub struct Details {
    pub kind: String,
    pub title: String,
    pub subtitle: String,
    pub series: String,
    pub subjects: Vec<String>,
    /// Names of the folders the book's file is in.
    pub folders: Vec<String>,
}

/// A guessed type, how sure the guess is and why, in plain words.
pub struct Suggestion {
    pub value: String,
    pub confidence: f64,
    pub reason: String,
    /// "metadata", or "bisac" when a subject code decided it.
    pub origin: &'static str,
}

fn suggestion(value: &str, confidence: f64, reason: String) -> Suggestion {
    Suggestion {
        value: value.into(),
        confidence,
        reason,
        origin: "metadata",
    }
}

/// Word boundaries are ASCII ones, as the app has always matched them.
fn re(pattern: &str) -> Regex {
    Regex::new(&pattern.replace(r"\b", r"(?-u:\b)")).expect("a pattern of this file")
}

struct Keyword {
    re: Regex,
    value: &'static str,
    confidence: f64,
    /// How the reason names what was found.
    say: &'static str,
}

static KEYWORDS: LazyLock<Vec<Keyword>> = LazyLock::new(|| {
    [
        (
            r"commentar(?:y|ies)\b",
            COMMENTARY_WHOLE,
            0.8,
            "a commentary",
        ),
        (
            r"exposition\b|expositor",
            COMMENTARY_WHOLE,
            0.55,
            "an exposition",
        ),
        (
            r"dictionar(?:y|ies)\b|encyclop(?:a)?edia",
            DICTIONARY,
            0.85,
            "a dictionary or encyclopedia",
        ),
        (r"concordance", DICTIONARY, 0.7, "a concordance"),
        (
            r"lexicon|grammar\b|syntax\b",
            LEXICON,
            0.85,
            "a lexicon or grammar",
        ),
        (r"sermons?\b", SERMONS, 0.75, "sermons"),
        (
            r"devotional|daily readings|meditations\b",
            DEVOTIONAL,
            0.7,
            "devotions",
        ),
        (
            r"church history|history of the church|history of christianity|ecclesiastical history",
            HISTORY,
            0.75,
            "church history",
        ),
        (r"biograph|memoirs?\b", BIOGRAPHY, 0.7, "a biography"),
        (r"novel\b|novels\b|fiction\b", FICTION, 0.75, "fiction"),
        (
            r"theolog|doctrine|dogmatics|systematic",
            THEOLOGY,
            0.65,
            "theology",
        ),
    ]
    .into_iter()
    .map(|(pattern, value, confidence, say)| Keyword {
        re: re(&format!(r"(?i)\b(?:{pattern})")),
        value,
        confidence,
        say,
    })
    .collect()
});

static OLD_TESTAMENT: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)\bold testament\b|\bbible\.?\s*o\.?t\b|\bhebrew bible\b"));
static NEW_TESTAMENT: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)\bnew testament\b|\bbible\.?\s*n\.?t\b"));
static LCSH_BIBLE: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^bible\b"));
static LCSH_TEXTS: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)^bible\.\s*(?:english|greek|hebrew|latin|german|spanish|french)\b|--\s*(?:versions?|translations?)\b",
    )
});
static JUST_BIBLE: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)^(?:the )?bible$|^(?:the )?(?:new|old) testament$"));
static NOT_BIBLE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:study|commentary|dictionary|handbook|introduction|story|stories|guide|concordance|history|companion|reading)\b",
    )
});
static VERSION: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:holy bible|english standard version|king james|new international version|new american standard|new revised standard|revised standard version|american standard version|new living translation|christian standard bible|world english bible|douay-rheims)\b",
    )
});
static BISAC: LazyLock<Regex> = LazyLock::new(|| re(r"\b([A-Z]{3})[0-9]{6}\b"));

const STOP_WORDS: &[&str] = &[
    "the", "a", "an", "is", "am", "on", "of", "to", "in", "and", "or", "for", "by", "as", "so",
];

/// Where a clue was found.
#[derive(Clone, Copy)]
enum Source {
    Subject,
    Series,
    Title,
    Subtitle,
    Folder,
}

impl Source {
    fn trust(self) -> f64 {
        match self {
            Source::Subject => 1.15,
            Source::Series | Source::Title => 1.0,
            Source::Subtitle => 0.9,
            Source::Folder => 0.7,
        }
    }

    fn reason(self, text: &str, say: &str) -> String {
        match self {
            Source::Subject => format!("the subject {text:?} points to {say}"),
            Source::Folder => format!("it is in a folder named {text:?}, which suggests {say}"),
            Source::Series => format!("series name mentions {say}"),
            Source::Subtitle => format!("subtitle mentions {say}"),
            Source::Title => format!("title mentions {say}"),
        }
    }
}

/// Suggests a type for a book, or nothing when none of its details points to one.
pub fn classify(d: &Details) -> Option<Suggestion> {
    let kind = match d.kind.as_str() {
        "bible" => Some(BIBLE),
        "commentary" => Some(COMMENTARY_WHOLE),
        "dictionary" => Some(DICTIONARY),
        "lexicon" => Some(LEXICON),
        _ => None,
    };
    if let Some(kind) = kind {
        return Some(suggestion(
            kind,
            1.0,
            format!("it was added as a {}", d.kind),
        ));
    }
    let mut clues = Vec::new();
    for s in &d.subjects {
        clues.push(bisac(s));
        clues.push(lcsh(s));
        clues.push(keyword(s, Source::Subject, d));
    }
    clues.push(bible_title(d));
    clues.push(keyword(&d.series, Source::Series, d));
    clues.push(keyword(&d.title, Source::Title, d));
    clues.push(keyword(&d.subtitle, Source::Subtitle, d));
    for f in &d.folders {
        clues.push(keyword(f, Source::Folder, d));
    }
    // The surest wins, and of equals the first.
    let mut best: Option<Suggestion> = None;
    for s in clues.into_iter().flatten() {
        if best.as_ref().is_none_or(|b| s.confidence > b.confidence) {
            best = Some(s);
        }
    }
    best
}

fn keyword(text: &str, source: Source, d: &Details) -> Option<Suggestion> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let k = KEYWORDS.iter().find(|k| k.re.is_match(text))?;
    let mut confidence = k.confidence * source.trust();
    let (mut value, mut say) = (k.value, k.say.to_string());
    if k.value == COMMENTARY_WHOLE {
        let (narrowed, words, found) = commentary_scope(text, d);
        (value, say) = (narrowed, words);
        if found {
            confidence += 0.1;
        }
    }
    let confidence = (confidence.min(0.95) * 100.0).round() / 100.0;
    Some(suggestion(value, confidence, source.reason(text, &say)))
}

/// Narrows "a commentary" to the Old or New Testament, or to one book, from the title, series,
/// subtitle and subjects: the type, the words for the reason and whether the scope was found.
fn commentary_scope(text: &str, d: &Details) -> (&'static str, String, bool) {
    for t in [&d.title, &d.subtitle, &d.series, text] {
        if let Some(b) = book_in(t) {
            return (testament(b), format!("a commentary on {}", b.name), true);
        }
    }
    let texts = [d.series.as_str(), &d.title, &d.subtitle, text];
    for t in texts
        .into_iter()
        .chain(d.subjects.iter().map(String::as_str))
    {
        if OLD_TESTAMENT.is_match(t) {
            return (
                COMMENTARY_OT,
                "a commentary on the Old Testament".into(),
                true,
            );
        }
        if NEW_TESTAMENT.is_match(t) {
            return (
                COMMENTARY_NT,
                "a commentary on the New Testament".into(),
                true,
            );
        }
    }
    (COMMENTARY_WHOLE, "a commentary".into(), false)
}

fn testament(b: &Book) -> &'static str {
    match b.number {
        ..=39 => COMMENTARY_OT,
        ..=66 => COMMENTARY_NT,
        _ => COMMENTARY_WHOLE, // the extra books between the Testaments
    }
}

/// The first Bible book named in text, looking after the word "commentary" first so that an
/// author's name ("John Calvin's Commentary on Romans") is not taken for a book.
fn book_in(text: &str) -> Option<&'static Book> {
    let parts = match text.to_ascii_lowercase().find("commentar") {
        Some(i) => [&text[i..], &text[..i]],
        None => [text, ""],
    };
    for part in parts {
        let words: Vec<&str> = part
            .split(|c: char| !(c.is_ascii_alphanumeric() || !c.is_ascii()))
            .filter(|w| !w.is_empty())
            .collect();
        for i in 0..words.len() {
            for n in (1..=3.min(words.len() - i)).rev() {
                let candidate = words[i..i + n].join(" ");
                let stop = n == 1 && STOP_WORDS.contains(&candidate.to_lowercase().as_str());
                if candidate.len() < 3 || stop {
                    continue;
                }
                if let Some(b) = verse::lookup(&candidate) {
                    return Some(b);
                }
            }
        }
    }
    None
}

/// Reads Library of Congress style subjects, such as "Bible. Romans -- Commentaries".
fn lcsh(subject: &str) -> Option<Suggestion> {
    if !LCSH_BIBLE.is_match(subject) {
        return None;
    }
    let why = |what: &str| format!("the subject {subject:?} says it is {what}");
    if subject.to_lowercase().contains("commentar") {
        let head = subject.split("--").next().unwrap_or_default();
        return Some(if let Some(b) = book_in(head) {
            suggestion(
                testament(b),
                0.92,
                why(&format!("a commentary on {}", b.name)),
            )
        } else if OLD_TESTAMENT.is_match(subject) {
            suggestion(COMMENTARY_OT, 0.9, why("a commentary on the Old Testament"))
        } else if NEW_TESTAMENT.is_match(subject) {
            suggestion(COMMENTARY_NT, 0.9, why("a commentary on the New Testament"))
        } else {
            suggestion(COMMENTARY_WHOLE, 0.8, why("a commentary on the Bible"))
        });
    }
    LCSH_TEXTS
        .is_match(subject)
        .then(|| suggestion(BIBLE, 0.8, why("a Bible text")))
}

fn bible_title(d: &Details) -> Option<Suggestion> {
    let title = d.title.trim();
    if NOT_BIBLE.is_match(title) || NOT_BIBLE.is_match(&d.subtitle) {
        return None;
    }
    if let Some(m) = VERSION.find(title) {
        let reason = format!("title names a Bible ({:?})", m.as_str());
        return Some(suggestion(BIBLE, 0.85, reason));
    }
    JUST_BIBLE
        .is_match(title)
        .then(|| suggestion(BIBLE, 0.8, "title is the Bible or a Testament".into()))
}

/// Reads subject codes. Only the major headings of the publishing trade's codes are mapped, and
/// only those whose meaning is certain; the full list needs a licence.
fn bisac(subject: &str) -> Option<Suggestion> {
    let m = BISAC.captures(subject)?;
    let value = match &m[1] {
        "FIC" => FICTION,
        "BIO" => BIOGRAPHY,
        "BIB" => BIBLE,
        _ => return None,
    };
    let reason = format!(
        "its subject code {} is in the {} section",
        &m[0],
        value.to_lowercase()
    );
    Some(Suggestion {
        origin: "bisac",
        ..suggestion(value, 0.9, reason)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(title: &str, subjects: &[&str], folders: &[&str], series: &str) -> Details {
        Details {
            title: title.into(),
            series: series.into(),
            subjects: subjects.iter().map(|s| s.to_string()).collect(),
            folders: folders.iter().map(|s| s.to_string()).collect(),
            ..Details::default()
        }
    }

    #[test]
    fn types() {
        let titled = |t| of(t, &[], &[], "");
        let cases = [
            (
                titled("Commentary on Romans"),
                COMMENTARY_NT,
                "commentary on Romans",
            ),
            (
                titled("John Calvin's Commentary on Genesis"),
                COMMENTARY_OT,
                "Genesis",
            ),
            (
                titled("Philippians: A Commentary"),
                COMMENTARY_NT,
                "Philippians",
            ),
            (
                of(
                    "The Gospel Accounts",
                    &[],
                    &[],
                    "Commentary on the New Testament",
                ),
                COMMENTARY_NT,
                "series",
            ),
            (
                titled("One Volume Bible Commentary"),
                COMMENTARY_WHOLE,
                "commentary",
            ),
            (
                of("Eglossa", &["Bible. Romans -- Commentaries"], &[], ""),
                COMMENTARY_NT,
                "Romans",
            ),
            (
                of("Notes", &["Bible. O.T. -- Commentaries"], &[], ""),
                COMMENTARY_OT,
                "Old Testament",
            ),
            (
                titled("The Holy Bible, English Standard Version"),
                BIBLE,
                "Bible",
            ),
            (titled("New Bible Dictionary"), DICTIONARY, "dictionary"),
            (titled("A Greek-English Lexicon"), LEXICON, "lexicon"),
            (
                of("Spurgeon on Faith", &["Sermons"], &[], ""),
                SERMONS,
                "Sermons",
            ),
            (
                of("Augustine", &["BIO018000"], &[], ""),
                BIOGRAPHY,
                "BIO018000",
            ),
            (
                of("Pilgrim", &["Christian fiction"], &[], ""),
                FICTION,
                "fiction",
            ),
            (of("Institutes", &[], &["Theology"], ""), THEOLOGY, "folder"),
            (
                of("Notes on Hebrews", &[], &["Commentaries"], ""),
                COMMENTARY_NT,
                "Hebrews",
            ),
            (
                of("A History of the Church", &["Church history"], &[], ""),
                HISTORY,
                "Church history",
            ),
        ];
        for (details, want, why) in cases {
            let got = classify(&details).unwrap_or_else(|| panic!("nothing for {}", details.title));
            assert_eq!(got.value, want, "{}", details.title);
            assert!(
                got.reason.contains(why),
                "{}: {}",
                details.title,
                got.reason
            );
            assert!(got.confidence > 0.0 && got.confidence <= 1.0);
        }
        for title in ["Bible Study Guide for Small Groups", "Hope in Hard Times"] {
            assert!(classify(&titled(title)).is_none(), "{title}");
        }
        assert_eq!(
            classify(&of("Notes", &["FIC027000"], &[], ""))
                .unwrap()
                .origin,
            "bisac"
        );
        let strong = Details {
            kind: "dictionary".into(),
            ..titled("Strong")
        };
        assert_eq!(classify(&strong).unwrap().value, DICTIONARY);
    }
}
