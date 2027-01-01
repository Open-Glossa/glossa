//! The grammar codes of tagged texts, read into named features so that bible.grammar can search
//! them: Robinson's Greek codes (STEPBible TAGNT, MACULA Greek and the KJV's "robinson:") and the
//! Open Scriptures Hebrew codes (STEPBible TAHOT, MACULA Hebrew and "oshm:"). The names are the
//! values bible.grammar takes. frontend/src/morphwords.ts says the same codes in words.
use regex::Regex;
use std::sync::LazyLock;

/// What one part of a word's code says; "" for a feature it does not have. A Hebrew word with
/// prefixes or suffixes has one for each part.
#[derive(Default, Clone, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Parsing {
    pub pos: String,
    pub stem: String,
    pub tense: String,
    pub voice: String,
    pub mood: String,
    pub form: String,
    pub person: String,
    pub gender: String,
    pub number: String,
    pub wcase: String,
    pub state: String,
}

impl Parsing {
    /// The parsing in words, in the order a grammar gives them.
    pub fn said(&self) -> String {
        let person = if self.person.is_empty() {
            String::new()
        } else {
            format!("{} person", self.person)
        };
        [
            &self.pos,
            &self.stem,
            &self.tense,
            &self.voice,
            &self.mood,
            &self.form,
            &person,
            &self.wcase,
            &self.gender,
            &self.number,
            &self.state,
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(" ")
    }

    /// Whether this part has every feature asked for.
    pub fn fits(&self, want: &Parsing) -> bool {
        // A suffix's person and number are not the word's own: they count only when suffixes are
        // asked for.
        if self.pos == "suffix" && want.pos != "suffix" {
            return false;
        }
        [
            (&want.pos, &self.pos),
            (&want.stem, &self.stem),
            (&want.tense, &self.tense),
            (&want.voice, &self.voice),
            (&want.mood, &self.mood),
            (&want.form, &self.form),
            (&want.person, &self.person),
            (&want.gender, &self.gender),
            (&want.number, &self.number),
            (&want.wcase, &self.wcase),
            (&want.state, &self.state),
        ]
        .iter()
        .all(|(w, p)| w.is_empty() || w == p)
    }
}

fn greek_pos(s: &str) -> &'static str {
    match s {
        "N" => "noun",
        "A" => "adjective",
        "T" => "article",
        "V" => "verb",
        "P" | "R" | "C" | "D" | "K" | "I" | "X" | "Q" | "F" | "S" => "pronoun",
        "ADV" => "adverb",
        "CONJ" | "COND" => "conjunction",
        "PRT" => "particle",
        "PREP" => "preposition",
        "INJ" => "interjection",
        _ => "",
    }
}

fn number(s: &str) -> &'static str {
    match s {
        "S" | "s" => "singular",
        "P" | "p" => "plural",
        "D" | "d" => "dual",
        _ => "",
    }
}

fn gender(s: &str) -> &'static str {
    match s {
        "M" | "m" => "masculine",
        "F" | "f" => "feminine",
        "N" => "neuter",
        "b" | "c" => "common",
        _ => "",
    }
}

fn person(s: &str) -> &'static str {
    match s {
        "1" => "first",
        "2" => "second",
        "3" => "third",
        _ => "",
    }
}

static NOMINAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([123])?([NGDAV])([SP])([MFN])?$").unwrap());
static VERB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^2?([PIFARL])([AMPEDONQ])([ISOMNP])$").unwrap());
static FINITE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([123])([SP])$").unwrap());
static JOINED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^G[0-9]+[A-Za-z]?=").unwrap());
static HEBREW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[HA][ACcDNPRSTV]").unwrap());

fn nominal(p: &mut Parsing, s: &str) {
    let Some(m) = NOMINAL.captures(s) else { return };
    let g = |i| m.get(i).map_or("", |x| x.as_str());
    p.person = person(g(1)).into();
    p.wcase = match g(2) {
        "N" => "nominative",
        "G" => "genitive",
        "D" => "dative",
        "A" => "accusative",
        "V" => "vocative",
        _ => "",
    }
    .into();
    p.number = number(g(3)).into();
    p.gender = gender(g(4)).into();
}

fn greek(code: &str) -> Option<Parsing> {
    let f: Vec<&str> = code.split('-').collect();
    let mut p = Parsing {
        pos: greek_pos(f[0]).into(),
        ..Default::default()
    };
    if p.pos.is_empty() {
        return None;
    }
    if p.pos != "verb" {
        if let Some(s) = f.get(1) {
            nominal(&mut p, s);
        }
        return Some(p);
    }
    let Some(m) = f.get(1).and_then(|s| VERB.captures(s)) else {
        return Some(p);
    };
    p.tense = match &m[1] {
        "P" => "present",
        "I" => "imperfect",
        "F" => "future",
        "A" => "aorist",
        "R" => "perfect",
        _ => "pluperfect",
    }
    .into();
    p.voice = match &m[2] {
        "A" | "Q" => "active",
        "M" | "D" => "middle",
        "P" | "O" => "passive",
        _ => "middle or passive",
    }
    .into();
    p.mood = match &m[3] {
        "I" => "indicative",
        "S" => "subjunctive",
        "O" => "optative",
        "M" => "imperative",
        "N" => "infinitive",
        _ => "participle",
    }
    .into();
    if let Some(s) = f.get(2) {
        if let Some(n) = FINITE.captures(s) {
            p.person = person(&n[1]).into();
            p.number = number(&n[2]).into();
        } else {
            nominal(&mut p, s);
        }
    }
    Some(p)
}

fn hebrew(s: &str, aramaic: bool) -> Option<Parsing> {
    let b = s.as_bytes();
    let first = *b.first()?;
    let mut p = Parsing {
        pos: match first {
            b'A' => "adjective",
            b'C' | b'c' => "conjunction",
            b'D' => "adverb",
            b'N' => "noun",
            b'P' => "pronoun",
            b'R' => "preposition",
            b'S' => "suffix",
            b'T' => "particle",
            _ => "",
        }
        .into(),
        ..Default::default()
    };
    let at = |i: usize| s.get(i..i + 1).unwrap_or("");
    let state = |s: &str| match s {
        "a" => "absolute",
        "c" => "construct",
        "d" => "determined",
        _ => "",
    };
    let agreement = |p: &mut Parsing, i: usize| {
        p.person = person(at(i)).into();
        p.gender = gender(at(i + 1)).into();
        p.number = number(at(i + 2)).into();
    };
    let inflection = |p: &mut Parsing, i: usize| {
        p.gender = gender(at(i)).into();
        p.number = number(at(i + 1)).into();
        p.state = state(at(i + 2)).into();
    };
    match first {
        b'N' | b'A' => inflection(&mut p, 2),
        b'P' | b'S' => agreement(&mut p, 2),
        b'T' if at(1) == "d" => p.pos = "article".into(),
        b'V' => {
            p.pos = "verb".into();
            if b.len() < 3 {
                return Some(p);
            }
            p.stem = match (aramaic, b[1]) {
                (true, b'q') => "peal",
                (true, b'Q') => "peil",
                (true, b'u') => "hithpeel",
                (true, b'i') => "ithpeel",
                (true, b'p') => "pael",
                (true, b'P') => "ithpaal",
                (true, b'M') => "hithpaal",
                (true, b'a') => "aphel",
                (true, b'h') => "haphel",
                (true, b'e') => "shaphel",
                (true, b'H') => "hophal",
                (false, b'q') => "qal",
                (false, b'N') => "niphal",
                (false, b'p') => "piel",
                (false, b'P') => "pual",
                (false, b'h') => "hiphil",
                (false, b'H') => "hophal",
                (false, b't') => "hithpael",
                (false, b'D') => "nithpael",
                (false, b'u') => "hothpaal",
                (false, b'o') => "polel",
                (false, b'O') => "polal",
                (false, b'r') => "hithpolel",
                (false, b'v') => "hishtaphel",
                (false, b'c') => "tiphil",
                _ => "",
            }
            .into();
            p.form = match b[2] {
                b'p' => "perfect",
                b'q' => "sequential perfect",
                b'i' => "imperfect",
                b'w' => "sequential imperfect",
                b'u' => "conjunctive imperfect",
                b'h' => "cohortative",
                b'j' => "jussive",
                b'v' => "imperative",
                b'r' => "participle",
                b's' => "passive participle",
                b'a' => "infinitive absolute",
                b'c' => "infinitive construct",
                _ => "",
            }
            .into();
            if !person(at(3)).is_empty() {
                agreement(&mut p, 3);
            } else if b.len() > 4 {
                // An infinitive has a state only, which its name already says.
                inflection(&mut p, 3);
            }
        }
        _ => {}
    }
    (!p.pos.is_empty()).then_some(p)
}

/// Reads a word's grammar code (the m attribute, which may hold several codes with their sources
/// named).
pub fn parse(morph: &str) -> Vec<Parsing> {
    let mut out = Vec::new();
    // A Greek word made of two ("CONJ + G1565=D-APM") joins its codes with " + ".
    for code in morph.split_whitespace() {
        let (source, rest) = code.split_once(':').unwrap_or(("", code));
        let source = source.to_lowercase();
        if !matches!(source.as_str(), "" | "robinson" | "oshm") {
            continue;
        }
        let rest = JOINED.replace_all(rest, "");
        match greek(&rest) {
            Some(p) if source != "oshm" => out.push(p),
            _ if source != "robinson" && HEBREW.is_match(&rest) => {
                let aramaic = rest.starts_with('A');
                out.extend(
                    rest[1..]
                        .split('/')
                        .filter_map(|part| hebrew(part, aramaic)),
                );
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn parse() {
        for (code, want) in [
            (
                "V-2AAP-NSM",
                "verb aorist active participle nominative masculine singular",
            ),
            (
                "V-AOI-3S-ATT",
                "verb aorist passive indicative third person singular",
            ),
            (
                "robinson:V-PAM-2P",
                "verb present active imperative second person plural",
            ),
            ("P-1GS", "pronoun first person genitive singular"),
            (
                "CONJ + G1565=D-APM",
                "conjunction + pronoun accusative masculine plural",
            ),
            ("HR/Ncfsa", "preposition + noun feminine singular absolute"),
            (
                "Hc/Vqw3ms",
                "conjunction + verb qal sequential imperfect third person masculine singular",
            ),
            (
                "HTd/Vhrmpa",
                "article + verb hiphil participle masculine plural absolute",
            ),
            ("HR/Vqcc", "preposition + verb qal infinitive construct"),
            ("AVqp3mp", "verb peal perfect third person masculine plural"),
            (
                "oshm:HNcmsc/Sp3ms",
                "noun masculine singular construct + suffix third person masculine singular",
            ),
            ("strongMorph:TH8804", ""),
            ("packard:V-AAI-3S", ""),
        ] {
            let got: Vec<String> = super::parse(code).iter().map(|p| p.said()).collect();
            assert_eq!(got.join(" + "), want, "{code}");
        }
    }
}
