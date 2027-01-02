//! Each library item's licence, and what printing, exporting, sharing and sending to an AI model it
//! allows. Limits come from the licence the user confirmed at import, not from a single rule for
//! every book. The Go package internal/licence has the types and asks here for every decision.

mod ai;
mod rights;
pub use rights::from_rights;

pub use rights::{default, detect};

use crate::commands::{Res, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

const PUBLIC_DOMAIN: &str = "public_domain";
const CREATIVE_COMMONS: &str = "creative_commons";
const OPEN_OTHER: &str = "open_other";
const PERSONAL_PURCHASE: &str = "personal_purchase";
const OWN_WORK: &str = "own_work";
const UNKNOWN: &str = "unknown";

const FROM_FILE: &str = "file";
const BY_DEFAULT: &str = "default";
pub(crate) const BY_USER: &str = "user";

fn no(v: &f64) -> bool {
    *v == 0.0
}

fn none(v: &i64) -> bool {
    *v == 0
}

/// How much of an item one print or export may include. A zero field is not a limit.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Limit {
    #[serde(skip_serializing_if = "none")]
    pub pages: i64,
    #[serde(skip_serializing_if = "no")]
    pub percent: f64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Licence {
    #[serde(rename = "type")]
    pub kind_of: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub spdx: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rights_holder: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub attribution: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub print_limit: Option<Limit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export_limit: Option<Limit>,
    pub commercial_allowed: bool,
    pub share_allowed: bool,
    pub store_allowed: bool,
    pub confirmed_by_user: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ai_use: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ai_words: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ai_confirmed: String,
    #[serde(skip_serializing_if = "no")]
    pub ai_cap_percent: f64,
    #[serde(skip_serializing_if = "none")]
    pub ai_cap_days: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ai_cap_confirmed: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub origin: String,
}

/// The limit on purchased and unknown items until the user sets their own.
pub fn personal_limit() -> Limit {
    Limit {
        pages: 0,
        percent: 10.0,
    }
}

/// The starting licence the import prompt shows for a type. The user confirms or changes it before
/// it is saved.
pub fn defaults(kind_of: &str, spdx: &str) -> Result<Licence, String> {
    let mut l = Licence {
        kind_of: kind_of.into(),
        spdx: spdx.into(),
        store_allowed: true,
        ..Licence::default()
    };
    match kind_of {
        PUBLIC_DOMAIN | OWN_WORK => (l.commercial_allowed, l.share_allowed) = (true, true),
        CREATIVE_COMMONS => {
            let id = spdx.to_uppercase();
            if !id.is_empty() && !id.starts_with("CC") {
                return Err(format!(
                    "licence: {spdx:?} is not a Creative Commons licence"
                ));
            }
            l.share_allowed = true;
            l.commercial_allowed = !id.contains("-NC");
        }
        OPEN_OTHER => l.share_allowed = true,
        PERSONAL_PURCHASE | UNKNOWN => {
            let limit = personal_limit();
            (l.print_limit, l.export_limit) = (Some(limit.clone()), Some(limit));
        }
        _ => return Err(format!("licence: unknown type {kind_of:?}")),
    }
    Ok(l)
}

/// The starting licence for choosing a kind: the defaults of the matching type, so choosing a kind
/// never gives more than choosing that type does. An spdx that does not fit the kind is ignored.
fn from_kind(kind: &str, spdx: &str) -> Result<Licence, String> {
    let id = spdx.trim().to_uppercase();
    let open_cc = id.starts_with("CC-BY") && !id.contains("-NC") && !id.contains("-ND");
    let read_cc = id.starts_with("CC-BY") && !open_cc;
    match kind {
        "free" if id.starts_with("CC0") => defaults(CREATIVE_COMMONS, spdx),
        "free" => defaults(PUBLIC_DOMAIN, ""),
        "open" if open_cc => defaults(CREATIVE_COMMONS, spdx),
        "open" if !id.is_empty() && !id.starts_with("CC") => defaults(OPEN_OTHER, spdx),
        "open" => defaults(CREATIVE_COMMONS, "CC-BY-4.0"),
        "read" if read_cc => defaults(CREATIVE_COMMONS, spdx),
        "read" => defaults(CREATIVE_COMMONS, "CC-BY-NC-ND-4.0"),
        "personal" => defaults(PERSONAL_PURCHASE, ""),
        _ => Err(format!("licence: unknown kind {kind:?}")),
    }
}

/// A kind's name, its sentence and the conditions every licence of it has.
fn words(kind: &str) -> (&'static str, &'static str, &'static [&'static str]) {
    match kind {
        "free" => ("Free to use", "Use it any way you like.", &[]),
        "open" => (
            "Open, with credit",
            "Share and change it; credit the source (and keep the same licence, if it says so).",
            &["credit"],
        ),
        "read" => (
            "Free to read",
            "Read, quote and share it as it is; don't sell it or change it.",
            &["credit", "no changes", "not for sale"],
        ),
        _ => ("Personal copy", "For you only; quotes are limited.", &[]),
    }
}

impl Licence {
    /// Nothing beyond a personal copy: a purchase, a licence that states nothing, an unrecognised
    /// type, and another open licence that does not allow sharing.
    fn personal(&self) -> bool {
        match self.kind_of.as_str() {
            PUBLIC_DOMAIN | CREATIVE_COMMONS | OWN_WORK => false,
            OPEN_OTHER => !self.share_allowed,
            _ => true,
        }
    }

    /// Which of the four kinds the licence is shown as. When it does not say enough, the narrower
    /// kind is chosen: a licence is never shown as giving more than it does.
    pub fn kind(&self) -> &'static str {
        if self.personal() {
            return "personal";
        }
        let id = self.spdx.to_uppercase();
        match self.kind_of.as_str() {
            PUBLIC_DOMAIN | OWN_WORK => "free",
            CREATIVE_COMMONS if id.starts_with("CC0") => "free",
            CREATIVE_COMMONS
                if id.starts_with("CC-BY") && !id.contains("-NC") && !id.contains("-ND") =>
            {
                "open"
            }
            CREATIVE_COMMONS => "read", // BY-NC, BY-ND, or no version named
            _ => "open",                // another open licence that may be shared
        }
    }

    /// The conditions of this licence, only those that apply.
    fn tags(&self) -> Vec<String> {
        let kind = self.kind();
        let credit = kind == "open" || kind == "read";
        let mut tags = Vec::new();
        let mut add = |t: &str| tags.push(t.to_string());
        if credit {
            add("credit");
        }
        if kind == "open" && self.spdx.to_uppercase().contains("-SA") {
            add("same licence");
        }
        if kind == "read" {
            add("no changes");
        }
        if credit && !self.commercial_allowed {
            add("not for sale");
        }
        match self.ai() {
            "none" => add("AI never sent"),
            // A personal copy is local by its kind.
            "local" if kind != "personal" => add("AI on this computer only"),
            _ => {}
        }
        match &self.export_limit {
            Some(l) if l.pages > 0 => add(&format!("quote limit {} pages", l.pages)),
            Some(l) if l.percent > 0.0 => add(&format!("quote limit {}%", l.percent)),
            _ => {}
        }
        tags
    }

    fn needs_attribution(&self) -> bool {
        match self.kind_of.as_str() {
            PUBLIC_DOMAIN | OWN_WORK => false,
            CREATIVE_COMMONS => !self.spdx.to_uppercase().starts_with("CC0"),
            _ => !self.attribution.is_empty() || !self.rights_holder.is_empty(),
        }
    }

    /// The credit printed with any copy, or nothing when none is needed.
    pub fn attribution_line(&self) -> String {
        if !self.needs_attribution() {
            return String::new();
        }
        if !self.attribution.is_empty() {
            return self.attribution.clone();
        }
        let mut parts = Vec::new();
        if !self.rights_holder.is_empty() {
            parts.push(format!("© {}", self.rights_holder));
        }
        if !self.spdx.is_empty() {
            parts.push(format!("licensed under {}", self.spdx));
        }
        if !self.url.is_empty() {
            parts.push(self.url.clone());
        }
        parts.join(", ")
    }

    /// Whether this many pages may be taken out of a work of `total` pages.
    pub(crate) fn may_export(&self, pages: i64, total: i64) -> Decision {
        self.check(&Request {
            action: "export".into(),
            pages,
            total_pages: total,
            commercial: false,
        })
    }

    /// Whether the licence allows a request.
    fn check(&self, r: &Request) -> Decision {
        let mut d = Decision {
            attribution: self.attribution_line(),
            confirm: !self.confirmed_by_user,
            ..Decision::default()
        };
        let deny = |mut d: Decision, reason: String| {
            d.reason = reason;
            d
        };
        if r.commercial && !self.commercial_allowed {
            return deny(d, "the licence does not allow commercial use".into());
        }
        let limit = match r.action.as_str() {
            "share" if self.share_allowed => None,
            "share" => {
                return deny(
                    d,
                    "the licence does not allow giving copies to others".into(),
                );
            }
            "print" => self.print_limit.as_ref(),
            "export" => self.export_limit.as_ref(),
            other => return deny(d, format!("unknown action {other:?}")),
        };
        let Some(limit) = limit else {
            d.allowed = true;
            return d;
        };
        let Some(max) = limit.max_pages(r.total_pages) else {
            let reason = "the limit is a percentage and the item's length is unknown";
            return deny(d, reason.into());
        };
        d.max_pages = max;
        if r.pages > max {
            let reason = format!(
                "the licence allows {} of at most {max} pages at a time",
                r.action
            );
            return deny(d, reason);
        }
        d.allowed = true;
        d
    }

    /// The kind with its words, tags and AI rule, as the API gives it; the rule is the one given.
    fn info(&self, ai: &str) -> Json {
        let kind = self.kind();
        let (name, sentence, _) = words(kind);
        let mut out = json!({"kind": kind, "name": name, "sentence": sentence, "tags": self.tags(),
            "ai": ai, "ai_line": ai::line(ai)});
        if !self.ai_words.is_empty() {
            out["ai_words"] = json!(self.ai_words);
        }
        if !self.ai_confirmed.is_empty() {
            out["ai_confirmed"] = json!(self.ai_confirmed);
        }
        if self.ai_capped() {
            let (percent, days) = self.ai_cap();
            out["ai_cap_percent"] = json!(percent);
            out["ai_cap_days"] = json!(days);
        }
        out
    }

    /// The licence as one of the four kinds, as the catalogue shows it.
    pub(crate) fn shown(&self) -> Json {
        self.info(self.ai())
    }

    /// The kind as the text of a Bible or reference work shows it. The gate has never held such
    /// text back as a personal copy, so its line says the stated rule.
    pub(crate) fn work_info(&self) -> Json {
        self.info(self.ai_stated())
    }

    /// Everything worked out from a licence.
    fn describe(&self) -> Json {
        let (percent, days) = self.ai_cap();
        let work = self.work_info();
        json!({"needs_attribution": self.needs_attribution(), "attribution": self.attribution_line(),
            "ai": self.ai(), "ai_stated": self.ai_stated(), "ai_capped": self.ai_capped(),
            "cap_percent": percent, "cap_days": days, "info": self.info(self.ai()), "work_info": work})
    }
}

impl Limit {
    fn max_pages(&self, total: i64) -> Option<i64> {
        let mut max = i64::MAX;
        if self.pages > 0 {
            max = self.pages;
        }
        if self.percent > 0.0 {
            if total <= 0 {
                return None;
            }
            max = max.min((total as f64 * self.percent / 100.0).floor() as i64);
        }
        if max < 1 && (self.pages > 0 || self.percent > 0.0) {
            max = 1;
        }
        Some(max)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Request {
    action: String,
    pages: i64,
    total_pages: i64,
    commercial: bool,
}

#[derive(Default, Serialize)]
pub(crate) struct Decision {
    pub(crate) allowed: bool,
    #[serde(skip_serializing_if = "none")]
    pub(crate) max_pages: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    attribution: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) reason: String,
    confirm: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Params {
    licence: Licence,
    request: Request,
    #[serde(rename = "type")]
    kind_of: String,
    spdx: String,
    kind: String,
    text: String,
    /// The rule asked for, whether the person has the rights holder's permission, and the date.
    ai_use: String,
    permission: bool,
    today: String,
    percent: f64,
    days: i64,
    /// For a Bible or reference work, whose rule in force is the stated one.
    work: bool,
}

pub fn run(name: &str, p: Json) -> Res {
    // A question with nothing to say, such as the default licence, sends no params.
    let p: Params = if p.is_null() {
        Params::default()
    } else {
        params(p)?
    };
    let l = p.licence;
    Ok(match name {
        "licence.describe" => l.describe(),
        "licence.check" => json!(l.check(&p.request)),
        "licence.defaults" => json!(defaults(&p.kind_of, &p.spdx)?),
        "licence.from_kind" => json!(from_kind(&p.kind, &p.spdx)?),
        "licence.kind_words" => {
            let (name, sentence, tags) = words(&p.kind);
            json!({"name": name, "sentence": sentence, "tags": tags})
        }
        "licence.from_rights" => json!(rights::from_rights(&p.text)),
        "licence.detect" => json!(rights::detect(&p.text)),
        "licence.default" => json!(rights::default()),
        "licence.read_ai" => {
            let (ai_use, words) = ai::read(&p.text);
            json!({"use": ai_use, "words": words})
        }
        "licence.with_ai_words" => json!(l.with_ai_words(&p.text)),
        "licence.with_ai" => json!(l.with_ai(&p.ai_use, p.permission, &p.today, p.work)?),
        "licence.with_ai_cap" => {
            json!(l.with_ai_cap(p.percent, p.days, p.permission, &p.today)?)
        }
        _ => return Err(format!("core: no command {name}").into()),
    })
}
