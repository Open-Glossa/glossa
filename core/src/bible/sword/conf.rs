//! A SWORD module's .conf file, from CrossWire's published reference.
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::LazyLock;

#[derive(Serialize, Deserialize, Default)]
pub struct Conf {
    name: String,
    /// Every key with its values in file order.
    fields: BTreeMap<String, Vec<String>>,
}

impl Conf {
    pub fn name(&self) -> &str {
        &self.name
    }

    /// A key's first value, or "".
    pub fn get(&self, key: &str) -> &str {
        self.fields
            .get(key)
            .and_then(|v| v.first())
            .map(String::as_str)
            .unwrap_or_default()
    }

    /// Whether the key is there, even with an empty value.
    pub fn has(&self, key: &str) -> bool {
        self.fields.contains_key(key)
    }

    /// bible, commentary, dictionary or book, by the driver.
    pub fn kind(&self) -> &'static str {
        match self.get("ModDrv").to_lowercase().as_str() {
            "rawtext" | "rawtext4" | "ztext" | "ztext4" => "bible",
            "rawcom" | "rawcom4" | "zcom" | "zcom4" | "hrefcom" | "rawfiles" => "commentary",
            "rawld" | "rawld4" | "zld" => "dictionary",
            _ => "book",
        }
    }
}

static RTF_UNICODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\u(-?[0-9]+)\??").expect("pattern"));

/// Text without the small RTF subset the .conf documentation allows.
pub fn plain_rtf(s: &str) -> String {
    let s = RTF_UNICODE.replace_all(s, |m: &Captures| match m[1].parse::<i64>() {
        Ok(n) => {
            let n = if n < 0 { n + 65536 } else { n };
            let c = u32::try_from(n).ok().and_then(char::from_u32);
            c.unwrap_or(char::REPLACEMENT_CHARACTER).to_string()
        }
        Err(_) => String::new(),
    });
    let s = s
        .replace("\\pard", "")
        .replace("\\par", "\n")
        .replace("\\qc", "");
    let lines: Vec<String> = s
        .split('\n')
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    lines.join("\n").trim().to_string()
}

/// Whether the module can be read, and why not.
pub fn supported(c: &Conf) -> Result<(), String> {
    if c.has("CipherKey") {
        return Err("sword: the module is locked; it needs the publisher's unlock key".into());
    }
    let driver = c.get("ModDrv").to_lowercase();
    let dict = matches!(driver.as_str(), "rawld" | "rawld4" | "zld");
    let verse_keyed = matches!(
        driver.as_str(),
        "rawtext" | "rawtext4" | "ztext" | "ztext4" | "rawcom" | "rawcom4" | "zcom" | "zcom4"
    );
    if !dict && !verse_keyed {
        return Err(format!(
            "sword: {} modules ({}) cannot be read yet",
            c.kind(),
            c.get("ModDrv")
        ));
    }
    let compression = c.get("CompressType");
    if driver.starts_with('z') {
        match compression.to_uppercase().as_str() {
            "ZIP" | "BZIP2" => {}
            "" => return Err("sword: LZSS compression cannot be read yet".into()),
            "LZSS" | "XZ" => {
                return Err(format!(
                    "sword: {compression} compression cannot be read yet"
                ));
            }
            _ => return Err(format!("sword: unknown compression {compression:?}")),
        }
    }
    let encoding = c.get("Encoding");
    if !matches!(encoding.to_uppercase().as_str(), "" | "UTF-8" | "LATIN-1") {
        return Err(format!("sword: {encoding} text encoding cannot be read"));
    }
    let markup = c.get("SourceType");
    match markup.to_lowercase().as_str() {
        "" | "plaintext" | "osis" | "thml" | "gbf" => {}
        "tei" if dict => {}
        "tei" => {
            return Err(format!(
                "sword: TEI markup cannot be read in {} modules",
                c.kind()
            ));
        }
        _ => return Err(format!("sword: {markup} markup cannot be read")),
    }
    let numbering = c.get("Versification");
    if verse_keyed && super::v11n::lookup(numbering).is_err() {
        return Err(format!(
            "sword: the {numbering} verse numbering is not supported yet"
        ));
    }
    Ok(())
}

/// Keys whose values may continue on the next line after a trailing backslash.
const CONTINUED: [&str; 9] = [
    "About",
    "Copyright",
    "CopyrightNotes",
    "CopyrightContactName",
    "CopyrightContactNotes",
    "CopyrightContactAddress",
    "DistributionNotes",
    "TextSource",
    "UnlockInfo",
];

fn continuation(s: &str) -> (&str, bool) {
    match s.strip_suffix('\\') {
        Some(rest) if !rest.ends_with('\\') => (rest, true),
        _ => (s, false),
    }
}

/// A key without a locale suffix such as "_fr".
fn base_key(k: &str) -> &str {
    match k.find('_') {
        Some(i) if i > 0 && !k.starts_with("History") => &k[..i],
        _ => k,
    }
}

/// The first line that is not blank or a comment must be the [ModName] section header. Repeated
/// keys keep every value.
pub fn parse(data: &str) -> Result<Conf, String> {
    let mut c = Conf::default();
    // The key whose value continues on the next line.
    let mut open: Option<String> = None;
    for line in data.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(values) = open.as_ref().and_then(|k| c.fields.get_mut(k)) {
            let (more, goes_on) = continuation(line);
            if let Some(last) = values.last_mut() {
                last.push('\n');
                last.push_str(more);
            }
            if !goes_on {
                open = None;
            }
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if c.name.is_empty() {
            let name = trimmed
                .strip_prefix('[')
                .and_then(|n| n.strip_suffix(']'))
                .filter(|n| {
                    !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                })
                .ok_or_else(|| {
                    format!("sword: conf must start with [ModName], found {trimmed:?}")
                })?;
            c.name = name.into();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let (v, goes_on) = continuation(v.trim());
        c.fields.entry(k.into()).or_default().push(v.into());
        if goes_on && CONTINUED.contains(&base_key(k)) {
            open = Some(k.into());
        }
    }
    if c.name.is_empty() {
        return Err("sword: empty conf file".into());
    }
    Ok(c)
}
