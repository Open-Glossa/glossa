//! A SWORD module's .conf file, from CrossWire's published reference.
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize, Default)]
pub struct Conf {
    name: String,
    /// Every key with its values in file order.
    fields: BTreeMap<String, Vec<String>>,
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
