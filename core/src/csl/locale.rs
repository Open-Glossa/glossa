use super::xml::{self, Node};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// One entry of a locale's terms.
#[derive(Clone)]
pub struct Term {
    pub form: String,
    pub gender: String,
    pub gender_form: String,
    pub matches: String,
    pub single: String,
    pub multiple: String,
}

/// Terms, date formats and style options for one language: a locale file, or the <locale>
/// element inside a style.
#[derive(Clone, Default)]
pub struct Locale {
    pub lang: String,
    pub terms: BTreeMap<String, Vec<Term>>,
    /// "text", "numeric"
    pub dates: HashMap<String, Node>,
    /// style-options attributes
    pub opts: HashMap<String, String>,
}

impl Locale {
    pub fn load(src: &str) -> Result<Locale, String> {
        Ok(Locale::from_node(&xml::parse(src)?))
    }

    pub fn from_node(n: &Node) -> Locale {
        let mut l = Locale {
            lang: n.a("xml:lang").into(),
            ..Locale::default()
        };
        if let Some(so) = n.child("style-options") {
            l.opts.extend(so.attr.clone());
        }
        for d in n.children("date") {
            l.dates.insert(d.a("form").into(), d.clone());
        }
        for ts in n.children("terms") {
            for t in ts.children("term") {
                l.add_term(t);
            }
        }
        l
    }

    fn add_term(&mut self, t: &Node) {
        let mut tm = Term {
            form: t.a("form").into(),
            gender: t.a("gender").into(),
            gender_form: t.a("gender-form").into(),
            matches: t.a("match").into(),
            single: String::new(),
            multiple: String::new(),
        };
        if tm.form.is_empty() {
            tm.form = "long".into();
        }
        let (single, multiple) = (t.child("single"), t.child("multiple"));
        if single.is_some() || multiple.is_some() {
            tm.single = single.map_or("", Node::trimmed).into();
            tm.multiple = multiple.map_or("", Node::trimmed).into();
        } else {
            tm.single = t.trimmed().into();
            tm.multiple = tm.single.clone();
        }
        self.put_term(t.a("name"), tm);
    }

    fn put_term(&mut self, name: &str, tm: Term) {
        let list = self.terms.entry(name.to_string()).or_default();
        let same = |o: &Term| {
            o.form == tm.form
                && o.gender_form == tm.gender_form
                && o.matches == tm.matches
                && o.gender == tm.gender
        };
        match list.iter().position(same) {
            Some(i) => list[i] = tm,
            None => list.push(tm),
        }
    }

    /// Copies what o defines onto self.
    fn overlay(&mut self, o: &Locale) {
        for (name, ts) in &o.terms {
            for t in ts {
                self.put_term(name, t.clone());
            }
        }
        self.dates.extend(o.dates.clone());
        self.opts.extend(o.opts.clone());
    }

    /// Finds a term in the requested form (falling back as the CSL specification says).
    pub fn lookup(&self, name: &str, form: &str, plural: bool) -> Option<&str> {
        let list = self.terms.get(name)?;
        let chain: &[&str] = match form {
            "verb-short" => &["verb-short", "verb", "long"],
            "symbol" => &["symbol", "short", "long"],
            "short" => &["short", "long"],
            "verb" => &["verb", "long"],
            "" | "long" => &["long"],
            _ => &[],
        };
        let other = [form, "long"];
        let chain: &[&str] = if chain.is_empty() { &other } else { chain };
        for f in chain {
            let mut fallback = None;
            let mut found = None;
            for t in list {
                if t.form != *f || !t.matches.is_empty() || !t.gender_form.is_empty() {
                    continue;
                }
                if t.gender.is_empty() {
                    found = Some(t);
                    break;
                }
                fallback = fallback.or(Some(t));
            }
            if let Some(t) = found.or(fallback) {
                return Some(if plural { &t.multiple } else { &t.single });
            }
        }
        None
    }

    /// A term's long form, empty when there is none.
    pub fn term(&self, name: &str) -> &str {
        self.lookup(name, "long", false).unwrap_or("")
    }

    /// The grammatical gender of a term (empty when neuter or unknown).
    pub fn gender_of(&self, name: &str) -> &str {
        self.terms
            .get(name)
            .and_then(|l| l.iter().find(|t| !t.gender.is_empty()))
            .map_or("", |t| &t.gender)
    }

    pub fn option(&self, name: &str) -> &str {
        self.opts.get(name).map_or("", String::as_str)
    }
}

/// A set of locale files by language tag.
#[derive(Default)]
pub struct Locales {
    by_lang: HashMap<String, Arc<Locale>>,
}

impl Locales {
    pub fn add(&mut self, l: Arc<Locale>) {
        self.by_lang.insert(l.lang.to_lowercase(), l);
    }

    fn get(&self, lang: &str) -> Option<&Locale> {
        self.by_lang.get(&lang.to_lowercase()).map(Arc::as_ref)
    }

    /// The locale to use for a language: en-US, then the language's locale file (primary
    /// dialect first), then the style's own <locale> overrides from general to specific.
    pub fn resolve(&self, lang: &str, inline: &[Locale]) -> Locale {
        let lang = if lang.is_empty() { "en-US" } else { lang };
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        let mut out = Locale {
            lang: lang.into(),
            ..Locale::default()
        };
        if let Some(b) = self.get("en-US") {
            out.overlay(b);
        }
        let short = match lang.find('-') {
            Some(i) if i > 0 => &lang[..i],
            _ => lang,
        };
        if let Some(d) = primary_dialect(short)
            && !same(d, lang)
            && !same(d, "en-US")
            && let Some(l) = self.get(d)
        {
            out.overlay(l);
        }
        if let Some(l) = self.get(lang) {
            out.overlay(l);
        }
        for l in inline {
            if !l.lang.is_empty() && same(&l.lang, short) && !same(&l.lang, lang) {
                out.overlay(l);
            }
        }
        for l in inline.iter().filter(|l| same(&l.lang, lang)) {
            out.overlay(l);
        }
        for l in inline.iter().filter(|l| l.lang.is_empty()) {
            out.overlay(l);
        }
        out
    }
}

/// The locale file used for a bare language (data from the CSL locales repository, locales.json).
fn primary_dialect(short: &str) -> Option<&'static str> {
    Some(match short {
        "af" => "af-ZA",
        "ar" => "ar",
        "bal" => "bal-PK",
        "bg" => "bg-BG",
        "brh" => "brh-PK",
        "ca" => "ca-AD",
        "cs" => "cs-CZ",
        "cy" => "cy-GB",
        "da" => "da-DK",
        "de" => "de-DE",
        "el" => "el-GR",
        "en" => "en-US",
        "es" => "es-ES",
        "et" => "et-EE",
        "eu" => "eu",
        "fa" => "fa-IR",
        "fi" => "fi-FI",
        "fr" => "fr-FR",
        "gl" => "gl-ES",
        "he" => "he-IL",
        "hi" => "hi-IN",
        "hr" => "hr-HR",
        "hu" => "hu-HU",
        "hy" => "hy-AM",
        "id" => "id-ID",
        "is" => "is-IS",
        "it" => "it-IT",
        "ja" => "ja-JP",
        "km" => "km-KH",
        "ko" => "ko-KR",
        "la" => "la",
        "lij" => "lij-IT",
        "lt" => "lt-LT",
        "lv" => "lv-LV",
        "mn" => "mn-MN",
        "ms" => "ms-MY",
        "nb" => "nb-NO",
        "nl" => "nl-NL",
        "nn" => "nn-NO",
        "pa" => "pa-PK",
        "pl" => "pl-PL",
        "pt" => "pt-PT",
        "ro" => "ro-RO",
        "ru" => "ru-RU",
        "sk" => "sk-SK",
        "sl" => "sl-SI",
        "sr" => "sr-Latn-RS",
        "sv" => "sv-SE",
        "th" => "th-TH",
        "tl" => "tl-PH",
        "tr" => "tr-TR",
        "uk" => "uk-UA",
        "vi" => "vi-VN",
        "zh" => "zh-CN",
        _ => return None,
    })
}
