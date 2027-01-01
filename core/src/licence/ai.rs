//! A licence's rule for sending a work's text to an AI model, "allowed", "local" (only a model on
//! this computer) or "none", and the rolling cap on how much of a work may go to online ones.

use super::{BY_USER, Licence, OWN_WORK};
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

const CAP_PERCENT: f64 = 5.0; // of the work
const CAP_DAYS: i64 = 30; // in any stretch of this many days
const MAX_CAP_DAYS: i64 = 365;

/// The most of the quoted words kept in the record.
const MAX_WORDS: usize = 600;

/// A higher number sends less.
fn strictness(ai_use: &str) -> u8 {
    match ai_use {
        "none" => 2,
        "local" => 1,
        _ => 0,
    }
}

fn valid(ai_use: &str) -> bool {
    matches!(ai_use, "allowed" | "local" | "none")
}

/// The rule in one line for the licence details.
pub fn line(ai_use: &str) -> &'static str {
    match ai_use {
        "none" => "AI: never sent",
        "local" => "AI: only to a model on this computer",
        _ => "AI: may be sent",
    }
}

impl Licence {
    /// The rule that holds for the licence's book, as the gate applies it. A rule that sends more
    /// than the kind gives holds only when the person confirmed permission from the rights holder,
    /// or the work is their own; words read from a file never loosen.
    pub fn ai(&self) -> &str {
        // A personal copy may go only to a model on this computer.
        let default = match self.kind() {
            "personal" => "local",
            _ => "allowed",
        };
        let stated = self.ai_use.as_str();
        if !valid(stated) {
            return default;
        }
        if strictness(stated) >= strictness(default)
            || self.kind_of == OWN_WORK
            || !self.ai_confirmed.is_empty()
        {
            stated
        } else {
            default
        }
    }

    /// The rule the licence states itself, for text of Bibles and reference works: only a stated
    /// rule that sends less than "allowed" counts.
    pub fn ai_stated(&self) -> &str {
        match self.ai_use.as_str() {
            stricter @ ("none" | "local") => stricter,
            _ => "allowed",
        }
    }

    /// The licence with the person's rule. One that sends less than the one now holding can always
    /// be set. One that sends more is accepted for the person's own work, or when they confirm they
    /// have permission from the rights holder; that is recorded with its date.
    pub fn with_ai(
        mut self,
        ai_use: &str,
        permission: bool,
        today: &str,
        work: bool,
    ) -> Result<Licence, String> {
        if !valid(ai_use) {
            return Err(format!(
                "licence: ai_use must be allowed, local or none, not {ai_use:?}"
            ));
        }
        let current = if work { self.ai_stated() } else { self.ai() }.to_string();
        if strictness(ai_use) < strictness(&current) {
            if self.kind_of != OWN_WORK && !permission {
                let rule = line(&current).trim_start_matches("AI: ");
                return Err(format!(
                    "licence: the rule is {rule:?}; to send more than that, confirm you have permission from the rights holder"
                ));
            }
            self.ai_confirmed = today.into();
        }
        self.ai_use = ai_use.into();
        Ok(self)
    }

    /// Adds what the words of a rights statement say about AI. A licence the person set is not
    /// changed.
    pub fn with_ai_words(mut self, text: &str) -> Licence {
        if !self.ai_confirmed.is_empty() || self.origin == BY_USER {
            return self;
        }
        let (ai_use, words) = read(text);
        if !ai_use.is_empty() {
            (self.ai_use, self.ai_words) = (ai_use.into(), words);
        }
        self
    }

    /// Whether the work's text counts against the cap: a Free to read or Personal copy work, or any
    /// work whose licence limits printing or exporting.
    pub fn ai_capped(&self) -> bool {
        matches!(self.kind(), "read" | "personal")
            || self.print_limit.is_some()
            || self.export_limit.is_some()
    }

    /// The cap that holds: the percentage of the work, and the days it is counted over. The person
    /// may tighten it at any time; a looser one holds only for their own work or with the rights
    /// holder's permission. The percentage is never above the licence's own export percentage.
    pub fn ai_cap(&self) -> (f64, i64) {
        let (mut percent, mut days) = (CAP_PERCENT, CAP_DAYS);
        let loosen = self.kind_of == OWN_WORK || !self.ai_cap_confirmed.is_empty();
        let p = self.ai_cap_percent;
        if p > 0.0 && p <= 100.0 && (p < percent || loosen) {
            percent = p;
        }
        let d = self.ai_cap_days;
        if d > 0 && d <= MAX_CAP_DAYS && (d > days || loosen) {
            days = d;
        }
        if let Some(e) = &self.export_limit {
            if e.percent > 0.0 && e.percent < percent {
                percent = e.percent;
            }
        }
        (percent, days)
    }

    /// The licence with the person's cap; a zero leaves that part as it is.
    pub fn with_ai_cap(
        mut self,
        percent: f64,
        days: i64,
        permission: bool,
        today: &str,
    ) -> Result<Licence, String> {
        if !(0.0..=100.0).contains(&percent) || !(0..=MAX_CAP_DAYS).contains(&days) {
            return Err(format!(
                "licence: the cap is a percentage up to 100 over 1 to {MAX_CAP_DAYS} days"
            ));
        }
        let (held_percent, held_days) = self.ai_cap();
        let percent = if percent == 0.0 {
            held_percent
        } else {
            percent
        };
        let days = if days == 0 { held_days } else { days };
        if percent > held_percent || days < held_days {
            if self.kind_of != OWN_WORK && !permission {
                return Err(format!(
                    "licence: the cap is {held_percent}% in {held_days} days; to allow more than that, confirm you have permission from the rights holder"
                ));
            }
            self.ai_cap_confirmed = today.into();
        }
        (self.ai_cap_percent, self.ai_cap_days) = (percent, days);
        Ok(self)
    }
}

/// A pattern with ASCII word boundaries and white space.
fn re(pattern: &str) -> Regex {
    let pattern = pattern
        .replace(r"\b", r"(?-u:\b)")
        .replace(r"\s", r"[\t\n\x0c\r ]");
    Regex::new(&pattern).expect("a pattern of this file")
}

static HTML_TAG: LazyLock<Regex> = LazyLock::new(|| re(r"<[^>]*>"));
static SENTENCE: LazyLock<Regex> = LazyLock::new(|| re(r"[^.;!?\n]+(?:[.;!?]+|\n|$)"));

// The words that speak of AI. "AI", "TDM" and "LLM" count only in capitals.
static TERM: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i:\bartificial[- ]intelligence\b|\bmachine[- ]learning\b|\bgenerative\b|\blarge language models?\b|\bchat-?bots?\b|\bchatgpt\b|\btext[- ]and[- ]data[- ]mining\b|\bdata[- ]mining\b|\btext mining\b|\bneural networks?\b|\bmodel training\b)|\bA\.I\.|\bAIs?\b|\bTDM\b|\bLLMs?\b",
    )
});

// Words that plainly allow it.
static ALLOW: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:without\s+(?:requesting|asking(?:\s+for)?|needing|seeking|any|prior)\s+(?:any\s+)?(?:permission|consent|approval)|(?:may|can|are\s+free\s+to|are\s+welcome\s+to|are\s+allowed\s+to|are\s+permitted\s+to|feel\s+free\s+to)\s+(?:freely\s+)?(?:send|feed|use|upload|submit|share|pass|give)|permitted|(?:is|are)\s+(?:allowed|welcome)|welcome\s+to|no\s+(?:permission|restriction)s?\s+(?:is\s+|are\s+)?(?:needed|required))",
    )
});

// Words that forbid or reserve it.
static FORBID: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:no|not|never|without|prohibit(?:s|ed|ion)?|forbid(?:s|den)?|disallow(?:s|ed)?|ban(?:s|ned)?|may\s+not|must\s+not|shall\s+not|cannot|can't|don't|do\s+not|does\s+not|reserve[sd]?|opt[- ]?out|exclud(?:e|es|ed|ing)|restrict(?:s|ed|ion|ions)?|unauthori[sz]ed|only\s+with\s+(?:written\s+)?permission)\b",
    )
});

// "Without requesting permission" and the like, taken out before looking for a "no" or "without".
static PERMISSION: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\bwithout\s+(?:requesting|asking(?:\s+for)?|needing|seeking|any|prior)\s+(?:any\s+)?(?:permission|consent|approval)|\bno\s+(?:permission|restriction)s?\s+(?:is\s+|are\s+)?(?:needed|required)",
    )
});

/// What a rights statement or terms say about AI, machine learning, training, or text and data
/// mining, with the sentences read, word for word. Words forbidding or reserving it give "none";
/// words plainly allowing it "allowed"; any other mention "local". Empty when nothing is said.
pub fn read(text: &str) -> (&'static str, String) {
    let text = HTML_TAG.replace_all(text, " ").replace("&nbsp;", " ");
    let (mut forbid, mut allow, mut other) = (Vec::new(), Vec::new(), Vec::new());
    let mut seen = HashSet::new();
    for m in SENTENCE.find_iter(&text) {
        let s = m.as_str().split_whitespace().collect::<Vec<_>>().join(" ");
        if s.is_empty() || !TERM.is_match(&s) || !seen.insert(s.clone()) {
            continue;
        }
        if FORBID.is_match(&PERMISSION.replace_all(&s, " ")) {
            forbid.push(s);
        } else if ALLOW.is_match(&s) {
            allow.push(s);
        } else {
            other.push(s);
        }
    }
    let (ai_use, sentences) = if !forbid.is_empty() {
        ("none", forbid)
    } else if !allow.is_empty() && other.is_empty() {
        ("allowed", allow)
    } else if !allow.is_empty() || !other.is_empty() {
        allow.append(&mut other);
        ("local", allow)
    } else {
        return ("", String::new());
    };
    let mut words = sentences.join(" ");
    if words.len() > MAX_WORDS {
        let cut = (0..=MAX_WORDS)
            .rev()
            .find(|&i| words.is_char_boundary(i))
            .unwrap_or(0);
        words = format!("{} …", words[..cut].trim());
    }
    (ai_use, words)
}
