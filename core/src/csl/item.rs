//! One source as the engine reads it, from CSL-JSON: text and number variables, names and dates by
//! their CSL variable names.
use super::chars::{fields, is_lower, is_upper};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// One person or organisation.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Name {
    pub family: String,
    pub given: String,
    pub suffix: String,
    pub dropping_particle: String,
    pub non_dropping: String,
    pub comma_suffix: bool,
    pub static_ordering: bool,
    pub literal: String,
}

/// Parts, an optional end of a range, a season, "circa", or free text.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Date {
    pub y: i64,
    pub m: i64,
    pub d: i64,
    pub end_y: i64,
    pub end_m: i64,
    pub end_d: i64,
    /// A range; with end_y == 0 it is open-ended.
    pub has_end: bool,
    /// 1..4
    pub season: i64,
    pub end_season: i64,
    pub circa: bool,
    pub literal: String,
}

impl Date {
    /// True when the date says nothing.
    pub fn is_empty(&self) -> bool {
        self.y == 0
            && self.m == 0
            && self.d == 0
            && self.season == 0
            && self.literal.is_empty()
            && !self.has_end
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Item {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "Type")]
    pub kind: String,
    #[serde(deserialize_with = "nullable")]
    pub vars: BTreeMap<String, String>,
    #[serde(deserialize_with = "nullable")]
    pub names: BTreeMap<String, Vec<Name>>,
    #[serde(deserialize_with = "nullable")]
    pub dates: BTreeMap<String, Date>,
}

/// Go writes an empty slice or map it never filled as null.
fn nullable<'de, D, K, V>(d: D) -> Result<BTreeMap<K, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    K: Deserialize<'de> + Ord,
    V: Deserialize<'de> + Default,
{
    let m: Option<BTreeMap<K, Option<V>>> = Option::deserialize(d)?;
    Ok(m.unwrap_or_default()
        .into_iter()
        .map(|(k, v)| (k, v.unwrap_or_default()))
        .collect())
}

impl Item {
    pub fn var(&self, v: &str) -> &str {
        self.vars.get(v).map_or("", String::as_str)
    }

    pub fn names(&self, v: &str) -> &[Name] {
        self.names.get(v).map_or(&[], Vec::as_slice)
    }
}

const KNOWN_DATES: [&str; 7] = [
    "issued",
    "accessed",
    "event-date",
    "original-date",
    "submitted",
    "available-date",
    "container",
];

/// A string's text, or any other value as written.
fn scalar(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string().trim_matches('"').to_string(),
    }
}

/// Reads one CSL-JSON item.
pub fn parse_item(v: &Value) -> Result<Item, String> {
    let m = match v {
        Value::Object(m) => m,
        Value::Null => return Ok(Item::default()),
        _ => return Err("csl: item: not a JSON object".into()),
    };
    let mut it = Item::default();
    for (k, v) in m {
        match v {
            Value::Null => {}
            _ if k == "id" => it.id = scalar(v),
            _ if k == "type" => it.kind = scalar(v),
            Value::Array(a) => {
                it.names.insert(k.clone(), parse_names(a));
            }
            Value::Object(_) => {
                if let Some(d) = parse_date(v) {
                    it.dates.insert(k.clone(), d);
                }
            }
            Value::String(_) | Value::Number(_) => {
                if KNOWN_DATES.contains(&k.as_str()) {
                    if let Some(d) = parse_date(v) {
                        it.dates.insert(k.clone(), d);
                    }
                    continue;
                }
                let s = scalar(v);
                if !s.is_empty() || v.is_string() {
                    it.vars.insert(k.clone(), s);
                }
            }
            Value::Bool(_) => {}
        }
    }
    Ok(it)
}

fn parse_names(a: &[Value]) -> Vec<Name> {
    if a.iter().any(|o| !o.is_object() && !o.is_null()) {
        return Vec::new();
    }
    let empty = Map::new();
    a.iter()
        .map(|o| {
            let o = o.as_object().unwrap_or(&empty);
            let text = |k: &str| o.get(k).map(scalar).unwrap_or_default();
            let flag = |k: &str| matches!(text(k).to_lowercase().as_str(), "true" | "1");
            let mut n = Name {
                family: text("family"),
                given: text("given"),
                suffix: text("suffix"),
                dropping_particle: text("dropping-particle"),
                non_dropping: text("non-dropping-particle"),
                comma_suffix: flag("comma-suffix"),
                static_ordering: flag("static-ordering"),
                literal: text("literal"),
            };
            n.normalise();
            if n.literal.is_empty() && n.family.is_empty() && n.given.is_empty() {
                n.literal = text("name");
            }
            n
        })
        .collect()
}

/// A date part as a number or a numeric string; anything else is 0.
fn flex_num(v: &Value) -> i64 {
    scalar(v).trim().parse().unwrap_or(0)
}

pub fn parse_date(v: &Value) -> Option<Date> {
    let m = match v {
        Value::String(_) | Value::Number(_) => return parse_raw_date(&scalar(v)),
        Value::Object(m) => m,
        _ => return None,
    };
    let text = |k: &str| match m.get(k) {
        None | Some(Value::Null) => Some(String::new()),
        Some(Value::String(s)) => Some(s.clone()),
        _ => None,
    };
    let (literal, raw) = (text("literal")?, text("raw")?);
    let parts: Vec<Vec<i64>> = match m.get("date-parts") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|p| match p {
                Value::Array(p) => Some(p.iter().map(flex_num).collect()),
                Value::Null => Some(Vec::new()),
                _ => None,
            })
            .collect::<Option<_>>()?,
        _ => return None,
    };
    let mut d = Date {
        literal: literal.clone(),
        ..Date::default()
    };
    if literal.is_empty() && !raw.is_empty() && parts.is_empty() {
        if let Some(rd) = parse_raw_date(&raw) {
            return Some(rd);
        }
        d.literal = raw;
    }
    let circa = m.get("circa").map(scalar).unwrap_or_default();
    d.circa = matches!(circa.to_lowercase().as_str(), "true" | "1");
    if let Some(s) = m.get("season") {
        d.season = season_number(&scalar(s));
    }
    if let Some(p) = parts.first() {
        let part = |p: &[i64], i: usize| p.get(i).copied().unwrap_or(0);
        (d.y, d.m, d.d) = (part(p, 0), part(p, 1), part(p, 2));
        if let Some(q) = parts.get(1) {
            d.has_end = true;
            (d.end_y, d.end_m, d.end_d) = (part(q, 0), part(q, 1), part(q, 2));
            if (13..=16).contains(&d.end_m) {
                (d.end_season, d.end_m) = (d.end_m - 12, 0);
            } else if (21..=24).contains(&d.end_m) {
                (d.end_season, d.end_m) = (d.end_m - 20, 0);
            }
        }
    }
    if (13..=16).contains(&d.m) {
        (d.season, d.m) = (d.m - 12, 0);
    } else if (21..=24).contains(&d.m) {
        (d.season, d.m) = (d.m - 20, 0);
    }
    if d.y != 0 || d.m != 0 || d.d != 0 || d.season != 0 {
        d.literal = String::new();
    }
    Some(d)
}

fn season_number(s: &str) -> i64 {
    match s.trim().to_lowercase().as_str() {
        "1" | "spring" => 1,
        "2" | "summer" => 2,
        "3" | "autumn" | "fall" => 3,
        "4" | "winter" => 4,
        _ => 0,
    }
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// The simple textual forms people write: 2000, 2000-05, 2000-5-3, 2000/5/3, "May 3, 2000" and
/// "3 May 2000".
fn parse_raw_date(s: &str) -> Option<Date> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(d) = parse_numeric_date(s) {
        return Some(d);
    }
    let lower = s.to_lowercase();
    let mut d = Date::default();
    for t in lower.split([' ', ',', '.']).filter(|t| !t.is_empty()) {
        match t.parse::<i64>() {
            Ok(n) if t.len() == 4 => d.y = n,
            Ok(n) if (1..=31).contains(&n) => d.d = n,
            Err(_) if t.len() >= 3 => {
                for (i, m) in MONTHS.iter().enumerate() {
                    if t.starts_with(m) {
                        d.m = i as i64 + 1;
                    }
                }
                if d.m == 0 {
                    let season = season_number(t);
                    if season > 0 {
                        d.season = season;
                    }
                }
            }
            _ => {}
        }
    }
    if d.y == 0 {
        return Some(Date {
            literal: s.into(),
            ..Date::default()
        });
    }
    Some(d)
}

fn parse_numeric_date(s: &str) -> Option<Date> {
    for sep in ['-', '/'] {
        let parts: Vec<&str> = s.split(sep).collect();
        if parts.len() > 3 {
            continue;
        }
        let Ok(nums) = parts
            .iter()
            .map(|p| p.trim().parse::<i64>())
            .collect::<Result<Vec<_>, _>>()
        else {
            continue;
        };
        let d = Date {
            y: nums[0],
            m: nums.get(1).copied().unwrap_or(0),
            d: nums.get(2).copied().unwrap_or(0),
            ..Date::default()
        };
        if d.y > 31 || parts.len() == 1 {
            return Some(d);
        }
    }
    None
}

fn is_lower_word(w: &str) -> bool {
    w.chars().next().is_some_and(is_lower)
}

impl Name {
    /// Splits particles and suffixes out of family and given names the way people write them,
    /// when the data does not already do so: "van Gogh", "al-One", "Ludwig van", "John, Jr.".
    fn normalise(&mut self) {
        if !self.literal.is_empty() || self.static_ordering {
            return;
        }
        if self.non_dropping.is_empty() && self.dropping_particle.is_empty() {
            let family = self.family.clone();
            let words = fields(&family);
            let mut k = 0;
            while k + 1 < words.len() && is_lower_word(words[k]) {
                k += 1;
            }
            if k > 0 {
                self.non_dropping = words[..k].join(" ");
                self.family = words[k..].join(" ");
            } else if let Some(i) = family.find('-')
                && i > 0
                && i + 1 < family.len()
                && is_lower_word(&family[..i])
                && family[i + 1..].chars().next().is_some_and(is_upper)
            {
                self.non_dropping = family[..=i].into();
                self.family = family[i + 1..].into();
            }
            let given = self.given.clone();
            let gw = fields(&given);
            let mut j = gw.len();
            while j > 1 && is_lower_word(gw[j - 1]) {
                j -= 1;
            }
            if j < gw.len() {
                self.dropping_particle = gw[j..].join(" ");
                self.given = gw[..j].join(" ");
            }
        }
        if self.suffix.is_empty()
            && let Some(i) = self.given.rfind(',')
            && i > 0
        {
            let rest = self.given[i + 1..].trim().to_string();
            let head = self.given[..i].trim().to_string();
            match rest.strip_suffix('.').unwrap_or(&rest) {
                "Jr" | "Sr" => {
                    (self.suffix, self.given, self.comma_suffix) = (rest.clone(), head, true)
                }
                "II" | "III" | "IV" | "V" | "VI" => {
                    (self.suffix, self.given) = (rest.clone(), head)
                }
                _ => {}
            }
        }
    }
}
