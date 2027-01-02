//! The catalogues Bibles and reference works are found in: CrossWire's list of SWORD
//! repositories, a repository's mods.d.tar.gz, eBible.org's translations.csv and the Free Use
//! Bible API's available_translations.json. The Go side downloads them (internal/bible/repos).
use super::{language, sword};
use crate::licence::{self, Licence};
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::LazyLock;

/// The catalogue being read.
#[derive(Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub url: String,
    /// sword, ebible or helloao.
    pub kind: String,
}

#[derive(Serialize)]
pub struct Repository {
    id: String,
    name: String,
    kind: &'static str,
    url: String,
}

/// One text a catalogue offers, as repos.Item.
#[derive(Serialize, Default)]
pub struct Item {
    source: String,
    source_name: String,
    id: String,
    name: String,
    abbreviation: String,
    language: String,
    language_name: String,
    kind: &'static str,
    version: String,
    size: i64,
    licence: Licence,
    licence_clear: bool,
    rights: String,
    about: String,
    locked: bool,
    supported: bool,
    reason: String,
    origin: String,
    /// Where its files are.
    base: String,
    /// The source's kind, where the item is installed in its own way.
    source_kind: &'static str,
    conf: Option<sword::Conf>,
}

/// A licence read from a catalogue or a module's own .conf. clear is false when the words do not
/// say plainly what is allowed.
#[derive(Serialize)]
pub struct Mapped {
    pub licence: Licence,
    pub clear: bool,
    pub rights: String,
}

/// The first value that is not blank, trimmed.
fn first<'a>(values: &[&'a str]) -> &'a str {
    values
        .iter()
        .map(|v| v.trim())
        .find(|v| !v.is_empty())
        .unwrap_or_default()
}

fn must(kind_of: &str, spdx: &str) -> Licence {
    licence::defaults(kind_of, spdx)
        .or_else(|_| licence::defaults("unknown", ""))
        .expect("a known type")
}

/// A copyrighted text the user may read and quote within the usual limits.
fn restricted() -> Licence {
    let mut l = must("open_other", "");
    l.share_allowed = false;
    let limit = licence::personal_limit();
    (l.print_limit, l.export_limit) = (Some(limit.clone()), Some(limit));
    l
}

static CC_CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:cc[- ])?(by(?:-nc)?(?:-sa|-nd)?)[\t\n\x0c\r ]*([0-9]\.[0-9])$")
        .expect("pattern")
});

/// "BY-SA 4.0" or "CC0" as an SPDX ID, or "" when no version is given.
fn cc_spdx(s: &str) -> String {
    if s.eq_ignore_ascii_case("cc0") || s.eq_ignore_ascii_case("cc0 1.0") {
        return "CC0-1.0".into();
    }
    match CC_CODE.captures(s.trim()) {
        Some(m) => format!("CC-{}-{}", m[1].to_uppercase(), &m[2]),
        None => String::new(),
    }
}

/// A module's DistributionLicense, using the values the CrossWire .conf documentation lists.
pub fn sword_licence(c: &sword::Conf) -> Mapped {
    let dl = c.get("DistributionLicense").trim();
    let copyright = sword::plain_rtf(first(&[c.get("Copyright"), c.get("ShortCopyright")]));
    let notes = sword::plain_rtf(c.get("DistributionNotes"));
    let rights = [
        ("DistributionLicense", dl),
        ("Copyright", &copyright),
        ("CopyrightHolder", c.get("CopyrightHolder")),
        ("DistributionNotes", &notes),
    ]
    .iter()
    .filter(|(_, v)| !v.is_empty())
    .map(|(k, v)| format!("{k}: {v}"))
    .collect::<Vec<_>>()
    .join("\n");
    let lower = dl.to_lowercase();
    let mut clear = true;
    let mut l = match lower.as_str() {
        "public domain" => must("public_domain", ""),
        _ if lower.starts_with("creative commons:") => {
            let spdx = cc_spdx(
                dl.get("creative commons:".len()..)
                    .unwrap_or_default()
                    .trim(),
            );
            clear = !spdx.is_empty();
            must("creative_commons", &spdx)
        }
        // Free licences for the module as a whole; the version is not stated.
        "gpl" | "gfdl" => {
            let mut l = must("open_other", "");
            l.commercial_allowed = true;
            l
        }
        "copyrighted; freely distributable" | "copyrighted; free non-commercial distribution" => {
            must("open_other", "")
        }
        // The repository may distribute it; the user may read it but not pass it on.
        "copyrighted; permission granted to distribute non-commercially in sword format" => {
            restricted()
        }
        _ if lower.starts_with("copyrighted; permission to distribute granted to") => restricted(),
        _ => {
            clear = false;
            restricted()
        }
    };
    if l.kind_of != "public_domain" {
        l.rights_holder = c.get("CopyrightHolder").trim().into();
        l.attribution = copyright.clone();
    }
    let l = l.with_ai_words(&format!("{rights}\n{}", sword::plain_rtf(c.get("About"))));
    Mapped {
        licence: l,
        clear,
        rights,
    }
}

/// eBible.org's catalogue fields. Only "public domain" is clear from the catalogue alone; other
/// licences are read from the translation's copyright page.
fn ebible_licence(copyright: &str, redistributable: bool) -> Mapped {
    let mut rights = format!("Copyright: {copyright}");
    if !redistributable {
        rights.push_str("\nRedistributable: False");
    }
    let clear = copyright.to_lowercase().contains("public domain");
    let l = if clear {
        must("public_domain", "")
    } else {
        let mut l = restricted();
        l.attribution = copyright.into();
        l
    };
    Mapped {
        licence: l.with_ai_words(&rights),
        clear,
        rights,
    }
}

static CC_LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"creativecommons\.org/(licenses/([a-z-]+)/([0-9.]+)|publicdomain/(zero)/1\.0|publicdomain/(mark))")
        .expect("pattern")
});

#[derive(Serialize)]
pub struct Linked {
    licence: Licence,
    link: String,
}

/// The Creative Commons licence a copyright page links to, and the link.
pub fn cc_from_page(page: &str) -> Option<Linked> {
    let m = CC_LINK.captures(page)?;
    let link = format!("https://{}", &m[0]);
    let l = if m.get(5).is_some() {
        must("public_domain", "")
    } else if m.get(4).is_some() {
        must("creative_commons", "CC0-1.0")
    } else {
        let spdx = format!("CC-{}-{}", m[2].to_uppercase(), &m[3]);
        let mut l = licence::defaults("creative_commons", &spdx).ok()?;
        l.url = link.clone();
        l
    };
    Some(Linked {
        licence: l.with_ai_words(page),
        link,
    })
}

/// CrossWire's masterRepoList.conf: lines "id=Type=Name|host|path" in a [Repos] section. Only
/// HTTPS repositories are used.
pub fn master_list(data: &str) -> Vec<Repository> {
    let mut out = vec![];
    let mut seen = HashSet::new();
    for line in data.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', '[']) {
            continue;
        }
        let parts: Vec<&str> = line.splitn(3, '=').collect();
        let [_, "HTTPSPackagePreference", entry] = parts[..] else {
            continue;
        };
        let f: Vec<&str> = entry.split('|').collect();
        if f.len() < 3 || f[0].is_empty() || f[1].is_empty() || f[1].contains(['/', ' ']) {
            continue;
        }
        let id = slug(f[0]);
        if id.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        out.push(Repository {
            id,
            name: f[0].into(),
            kind: "sword",
            url: format!("https://{}/{}", f[1], f[2].trim_matches('/')),
        });
    }
    out
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').into()
}

/// Reads a source's catalogue, its items in ID order.
pub fn parse(src: &Source, data: &[u8]) -> Result<Vec<Item>, String> {
    let mut items = match src.kind.as_str() {
        "ebible" => ebible(src, data)?,
        "helloao" => helloao(src, data)?,
        _ => sword_repository(src, data)?,
    };
    items.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(items)
}

/// Caps one .conf file in a catalogue archive.
const MAX_CONF: u64 = 1 << 20;

fn sword_repository(src: &Source, data: &[u8]) -> Result<Vec<Item>, String> {
    let fail = |e: std::io::Error| e.to_string();
    let mut archive = tar::Archive::new(flate2::read::MultiGzDecoder::new(data));
    let mut out = vec![];
    for entry in archive.entries().map_err(fail)? {
        let entry = entry.map_err(fail)?;
        let conf = entry.path_bytes().to_ascii_lowercase().ends_with(b".conf");
        if !entry.header().entry_type().is_file() || !conf {
            continue;
        }
        let mut body = vec![];
        entry.take(MAX_CONF).read_to_end(&mut body).map_err(fail)?;
        // One bad file does not spoil the catalogue.
        if let Ok(c) = sword::parse_conf(&String::from_utf8_lossy(&body)) {
            out.push(sword_item(src, c));
        }
    }
    Ok(out)
}

fn sword_item(src: &Source, c: sword::Conf) -> Item {
    let mapped = sword_licence(&c);
    let name = c.name();
    let (language, language_name) = language::describe(c.get("Lang"), "");
    let reason = match sword::supported(&c) {
        Err(e) => e.strip_prefix("sword: ").unwrap_or(&e).to_string(),
        Ok(()) if c.get("DataPath").contains("..") => "its data path leaves the repository".into(),
        Ok(()) => String::new(),
    };
    Item {
        source: src.id.clone(),
        source_name: src.name.clone(),
        id: name.into(),
        name: first(&[c.get("Description"), name]).into(),
        abbreviation: first(&[c.get("Abbreviation"), name]).into(),
        language,
        language_name,
        kind: c.kind(),
        version: c.get("Version").into(),
        size: c.get("InstallSize").trim().parse().unwrap_or(0),
        licence: mapped.licence,
        licence_clear: mapped.clear,
        rights: mapped.rights,
        about: sword::plain_rtf(c.get("About")),
        locked: c.has("CipherKey"),
        supported: reason.is_empty(),
        reason,
        origin: format!("{}#{name}", src.url),
        base: src.url.clone(),
        source_kind: "",
        conf: Some(c),
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn abbreviation(short: &str, id: &str) -> String {
    if !short.is_empty() && short.len() <= 12 && !short.contains(' ') {
        short.into()
    } else {
        id.to_uppercase()
    }
}

/// The eBible.org translation whose USFM carries Strong's numbers, installed at first start.
const TAGGED_KJV: &str = "eng-kjv2006";

/// The translations.csv columns used here.
const COLUMNS: [&str; 12] = [
    "languageCode",
    "translationId",
    "languageNameInEnglish",
    "title",
    "Redistributable",
    "Copyright",
    "UpdateDate",
    "OTverses",
    "NTverses",
    "downloadable",
    "shortTitle",
    "description",
];

fn ebible(src: &Source, data: &[u8]) -> Result<Vec<Item>, String> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let mut r = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(data);
    let mut records = r.byte_records();
    let fail = |e: csv::Error| e.to_string();
    let head = records.next().ok_or("EOF")?.map_err(fail)?;
    let columns: HashMap<String, usize> = head
        .iter()
        .enumerate()
        .map(|(i, h)| (String::from_utf8_lossy(h).trim().to_string(), i))
        .collect();
    for c in COLUMNS {
        if !columns.contains_key(c) {
            return Err(format!("translations.csv has no {c:?} column"));
        }
    }
    let mut out = vec![];
    for record in records {
        let record = record.map_err(fail)?;
        let get = |name: &str| {
            let v = columns.get(name).and_then(|&i| record.get(i));
            String::from_utf8_lossy(v.unwrap_or_default())
                .trim()
                .to_string()
        };
        let id = get("translationId");
        if !valid_id(&id) {
            continue;
        }
        let verses = get("OTverses").parse::<i64>().unwrap_or(0)
            + get("NTverses").parse::<i64>().unwrap_or(0);
        let mapped = ebible_licence(
            &get("Copyright"),
            get("Redistributable").eq_ignore_ascii_case("true"),
        );
        let (language, language_name) =
            language::describe(&get("languageCode"), &get("languageNameInEnglish"));
        let reason = if !get("downloadable").eq_ignore_ascii_case("true") {
            "eBible.org does not offer it for download"
        } else if verses == 0 {
            "eBible.org lists no verses for it"
        } else {
            ""
        };
        out.push(Item {
            source: src.id.clone(),
            source_name: src.name.clone(),
            name: first(&[&get("title"), &id]).into(),
            // Offered at first start, so its short title would be the first a person reads.
            abbreviation: if id == TAGGED_KJV {
                "KJV".into()
            } else {
                abbreviation(&get("shortTitle"), &id)
            },
            language,
            language_name,
            kind: "bible",
            version: get("UpdateDate"),
            licence: mapped.licence,
            licence_clear: mapped.clear,
            rights: mapped.rights,
            about: get("description"),
            supported: reason.is_empty(),
            reason: reason.into(),
            origin: format!("{}/{id}/", src.url),
            base: src.url.clone(),
            id,
            ..Item::default()
        });
    }
    Ok(out)
}

/// A null is the same as a missing value.
fn nullable<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Option::<T>::deserialize(d).map(Option::unwrap_or_default)
}

/// One entry of available_translations.json.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Translation {
    #[serde(deserialize_with = "nullable")]
    id: String,
    #[serde(deserialize_with = "nullable")]
    name: String,
    #[serde(deserialize_with = "nullable")]
    english_name: String,
    #[serde(deserialize_with = "nullable")]
    website: String,
    #[serde(deserialize_with = "nullable")]
    license_url: String,
    #[serde(deserialize_with = "nullable")]
    license_notice: String,
    #[serde(deserialize_with = "nullable")]
    license_notes: String,
    #[serde(deserialize_with = "nullable")]
    short_name: String,
    #[serde(deserialize_with = "nullable")]
    language: String,
    #[serde(deserialize_with = "nullable")]
    language_english_name: String,
    #[serde(deserialize_with = "nullable")]
    available_formats: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    complete_translation_api_link: String,
    #[serde(deserialize_with = "nullable")]
    number_of_books: i64,
    #[serde(deserialize_with = "nullable")]
    total_number_of_chapters: i64,
    #[serde(deserialize_with = "nullable")]
    total_number_of_verses: i64,
    license: Option<Terms>,
}

/// The API's structured summary of a licence, set when it could be detected.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Terms {
    #[serde(deserialize_with = "nullable")]
    attribution: String,
    #[serde(deserialize_with = "nullable")]
    commercial_use: String,
    #[serde(deserialize_with = "nullable")]
    derivatives: String,
    #[serde(deserialize_with = "nullable")]
    copyleft: bool,
    #[serde(deserialize_with = "nullable")]
    public_domain: bool,
}

const HELLOAO: &str = "Free Use Bible API";

/// A translation whose licence cannot be matched to Public Domain or a Creative Commons licence
/// is left out of the list.
fn helloao(src: &Source, data: &[u8]) -> Result<Vec<Item>, String> {
    #[derive(Deserialize)]
    struct List {
        translations: Option<Vec<Translation>>,
    }
    let list: List = serde_json::from_slice(data).map_err(|e| e.to_string())?;
    let translations = list
        .translations
        .ok_or("available_translations.json has no translations")?;
    Ok(translations
        .iter()
        .filter_map(|t| helloao_item(src, t))
        .collect())
}

fn helloao_item(src: &Source, t: &Translation) -> Option<Item> {
    if !valid_id(&t.id) {
        return None;
    }
    let mapped = helloao_licence(t)?;
    let (language, language_name) = language::describe(&t.language, &t.language_english_name);
    let reason = if t.number_of_books == 0 || t.total_number_of_verses == 0 {
        format!("{HELLOAO} lists no text for it")
    } else if !t.available_formats.is_empty() && !t.available_formats.iter().any(|f| f == "json") {
        format!("{HELLOAO} does not offer it as JSON")
    } else if t.complete_translation_api_link.is_empty() {
        format!("{HELLOAO} offers no complete download of it")
    } else {
        String::new()
    };
    Some(Item {
        source: src.id.clone(),
        source_name: src.name.clone(),
        id: t.id.clone(),
        name: first(&[&t.english_name, &t.name, &t.id]).into(),
        abbreviation: abbreviation(&t.short_name, &t.id),
        language,
        language_name,
        kind: "bible",
        licence: mapped.licence,
        licence_clear: mapped.clear,
        rights: mapped.rights,
        about: format!(
            "{} books, {} chapters, {} verses. Source: {}, https://bible.helloao.org/",
            t.number_of_books, t.total_number_of_chapters, t.total_number_of_verses, src.name
        ),
        supported: reason.is_empty(),
        reason,
        origin: format!("{}/{}/", src.url.trim_end_matches('/'), t.id),
        base: src.url.clone(),
        source_kind: "helloao",
        ..Item::default()
    })
}

/// Public Domain comes from the API's own publicDomain flag; a Creative Commons licence from a
/// creativecommons.org link or a plain "CC BY-SA 4.0" in the licence URL or notice, so NC and ND
/// terms are recorded in the licence's SPDX identifier and limits. The API's structured summary
/// must not contradict the licence found. Anything else cannot be mapped and is not offered.
fn helloao_licence(t: &Translation) -> Option<Mapped> {
    let rights = helloao_rights(t);
    let mut l = if t.license.as_ref().is_some_and(|x| x.public_domain) {
        must("public_domain", "")
    } else {
        let text = format!("{} {}", t.license_url, t.license_notice);
        let l = match cc_from_page(&text) {
            Some(found) => found.licence,
            None => {
                let mut l = licence::from_rights(&t.license_notice)
                    .filter(|l| l.kind_of == "creative_commons")?;
                l.url = t.license_url.trim().into();
                l
            }
        };
        if let Some(terms) = &t.license {
            // The link says public domain and the summary does not.
            if l.kind_of == "public_domain" {
                return None;
            }
            let id = l.spdx.to_uppercase();
            if terms.commercial_use == "not-allowed" && !id.contains("-NC")
                || terms.derivatives == "not-allowed" && !id.contains("-ND")
            {
                return None;
            }
        }
        l
    };
    if l.kind_of != "public_domain" {
        let notice = first(&[&t.license_notice, &t.english_name, &t.name, &t.id]);
        let from = format!("from the {HELLOAO}, bible.helloao.org");
        l.attribution = [notice, &l.spdx, &l.url, &from]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
    }
    Some(Mapped {
        licence: l.with_ai_words(&rights),
        clear: true,
        rights,
    })
}

/// What the source says, with the API's own words.
fn helloao_rights(t: &Translation) -> String {
    let mut out: Vec<String> = [
        ("Licence URL", &t.license_url),
        ("Licence notice", &t.license_notice),
        ("Licence notes", &t.license_notes),
        ("Website", &t.website),
    ]
    .iter()
    .filter(|(_, v)| !v.trim().is_empty())
    .map(|(k, v)| format!("{k}: {}", v.trim()))
    .collect();
    if let Some(x) = &t.license {
        out.push(format!(
            "Terms detected by the API: attribution {}; commercial use {}; derivatives {}; share-alike {}; public domain {}",
            x.attribution, x.commercial_use, x.derivatives, x.copyleft, x.public_domain
        ));
    }
    out.push(format!(
        "Source: {HELLOAO} (AO Lab), https://bible.helloao.org/"
    ));
    out.join("\n")
}

/// What the duplicate check reads of an item.
#[derive(Deserialize)]
pub struct Listed {
    source: String,
    #[serde(default)]
    source_name: String,
    id: String,
    kind: String,
    language: String,
    #[serde(default)]
    abbreviation: String,
    name: String,
    #[serde(default)]
    installed: bool,
}

#[derive(Serialize)]
pub struct Duplicate {
    index: usize,
    source: String,
    source_name: String,
    id: String,
}

/// Lower case letters and digits, without a leading ISO 639-3 code of the item's language
/// ("engKJV" and "eng-kjv" become "kjv") when more than one letter is left.
fn norm(s: &str, iso3: &str) -> String {
    let out: String = s
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    match out.strip_prefix(iso3) {
        Some(rest) if !iso3.is_empty() && out.len() >= iso3.len() + 2 => rest.into(),
        _ => out,
    }
}

/// What two items must share to count as the same translation: the kind, the base language and
/// the abbreviation (the name when there is none). None when an item has neither.
fn key(it: &Listed) -> Option<String> {
    let (lang, iso3) = match language::base(&it.language) {
        Some((base, iso3)) => (base.to_string(), iso3),
        None => (
            it.language
                .split('-')
                .next()
                .unwrap_or_default()
                .to_lowercase(),
            "",
        ),
    };
    let mut abbr = norm(&it.abbreviation, iso3);
    if abbr.is_empty() {
        let name = norm(&it.name, "");
        if name.is_empty() {
            return None;
        }
        abbr = format!("name:{name}");
    }
    Some(format!("{}|{lang}|{abbr}", it.kind))
}

/// The items a more preferred source also offers, each with the item that replaces it. order lists
/// the source IDs, most preferred first. Items of one source are never duplicates of each other,
/// and an installed item is never hidden.
pub fn duplicates(items: &[Listed], order: &[String]) -> Vec<Duplicate> {
    let rank = |id: &str| order.iter().position(|s| s == id).unwrap_or(order.len());
    let keys: Vec<Option<String>> = items.iter().map(key).collect();
    // For each key, the item from the most preferred source.
    let mut best: HashMap<&str, usize> = HashMap::new();
    for (i, k) in keys.iter().enumerate() {
        if let Some(k) = k {
            let j = best.entry(k).or_insert(i);
            if rank(&items[i].source) < rank(&items[*j].source) {
                *j = i;
            }
        }
    }
    keys.iter()
        .enumerate()
        .filter_map(|(index, k)| {
            let with = &items[*best.get(k.as_deref()?)?];
            (!items[index].installed && with.source != items[index].source).then(|| Duplicate {
                index,
                source: with.source.clone(),
                source_name: with.source_name.clone(),
                id: with.id.clone(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abbreviations_lose_only_their_language_code() {
        for (abbr, lang, want) in [
            ("engKJV", "en", "kjv"),
            ("ENG-KJV", "en", "kjv"),
            ("eng_kjv", "en", "kjv"),
            ("KJV", "en", "kjv"),
            ("kjv", "en-US", "kjv"),
            ("ESV", "es", "esv"),
            ("ENG", "en", "eng"),
            ("engwebp", "en", "webp"),
            ("spaRV1909", "es", "rv1909"),
            ("grcSBLGNT", "grc", "sblgnt"),
            ("N.T. Wright", "en", "ntwright"),
        ] {
            let iso3 = language::base(lang)
                .map(|(_, iso3)| iso3)
                .unwrap_or_default();
            assert_eq!(norm(abbr, iso3), want, "{abbr} {lang}");
        }
    }

    #[test]
    fn language_tags() {
        for (code, tag, name) in [
            ("eng", "en", "English"),
            ("ENG-us", "en-US", "English"),
            ("zzzz", "und", "Unknown language"),
            ("", "und", "Unknown language"),
        ] {
            assert_eq!(language::describe(code, ""), (tag.into(), name.into()));
        }
        assert_eq!(language::base("und"), None);
        assert_eq!(language::base("grc"), Some(("grc", "grc")));
    }
}
