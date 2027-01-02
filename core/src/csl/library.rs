//! The styles there are to cite with: those that ship with OpenGlossa (styles/, CC BY-SA 3.0, see
//! styles/README.md) and those in the folder of added or downloaded ones.

use super::style::Style;
use serde_json::{Value, json};
use std::path::Path;

macro_rules! bundled {
    ($($name:literal),*) => {
        [$(($name, include_str!(concat!("styles/", $name)))),*]
    };
}

const BUNDLED: [(&str, &str); 5] = bundled!(
    "apa.csl",
    "chicago-notes-bibliography.csl",
    "society-of-biblical-literature-fullnote-bibliography.csl",
    "locales-en-GB.xml",
    "locales-en-US.xml"
);

/// A bundled style or locale file by its name.
pub fn bundled_file(name: &str) -> Option<&'static str> {
    BUNDLED.iter().find(|(n, _)| *n == name).map(|(_, x)| *x)
}

pub fn is_bundled(id: &str) -> bool {
    bundled_file(&format!("{id}.csl")).is_some()
}

/// A style ready to render with.
pub struct Found {
    pub title: String,
    /// "in-text" or "note"
    pub class: String,
    pub version: String,
    pub default_locale: String,
    pub has_bibliography: bool,
    pub xml: String,
    /// The independent style a dependent one follows.
    pub parent: Option<String>,
}

fn alone(xml: String) -> Result<(Style, Found), String> {
    let s = Style::load(&xml)?;
    let found = Found {
        title: s.title.clone(),
        class: s.class.clone(),
        version: s.version.clone(),
        default_locale: s.opt("default-locale").to_string(),
        has_bibliography: s.has_bibliography(),
        xml,
        parent: None,
    };
    Ok((s, found))
}

/// A dependent style keeps its own title and default locale and takes the rest from the style
/// it follows. follows bounds a chain of them, which could go round.
fn load(dir: &str, xml: String, follows: u8) -> Result<Found, String> {
    let (style, mut found) = alone(xml)?;
    if !style.dependent {
        return Ok(found);
    }
    let id = style.parent_link.rsplit('/').next().unwrap_or_default();
    let parent = match bundled_file(&format!("{id}.csl")) {
        Some(xml) => alone(xml.to_string())?.1,
        None if follows > 0 => from_dir(dir, id, follows - 1)?,
        None => return Err(format!("the parent style {id:?} is not available")),
    };
    found.class = parent.class;
    found.version = parent.version;
    found.has_bibliography = parent.has_bibliography;
    if found.default_locale.is_empty() {
        found.default_locale = parent.default_locale;
    }
    found.parent = Some(parent.parent.unwrap_or(parent.xml));
    Ok(found)
}

fn from_dir(dir: &str, id: &str, follows: u8) -> Result<Found, String> {
    if id.is_empty() || id.contains(['/', '\\']) || id.contains("..") {
        return Err(format!("bad style id {id:?}"));
    }
    let path = Path::new(dir).join(format!("{id}.csl"));
    let xml = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    load(dir, xml, follows)
}

/// The style of that id: a bundled one, or a file in dir.
pub fn find(dir: &str, id: &str) -> Option<Found> {
    match bundled_file(&format!("{id}.csl")) {
        Some(xml) => load(dir, xml.to_string(), 2).ok(),
        None => from_dir(dir, id, 2).ok(),
    }
}

/// Every style that can be used, by title.
pub fn list(dir: &str) -> Value {
    let entry = |id: &str, s: Found, source: &str| {
        (
            s.title.clone(),
            json!({"id": id, "title": s.title, "class": s.class, "source": source}),
        )
    };
    let mut out: Vec<(String, Value)> = BUNDLED
        .iter()
        .filter_map(|(name, xml)| {
            let id = name.strip_suffix(".csl")?;
            Some(entry(id, load(dir, xml.to_string(), 2).ok()?, "bundled"))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    let mut added: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.path().is_dir())
        .filter_map(|e| {
            e.file_name()
                .to_str()?
                .strip_suffix(".csl")
                .map(str::to_string)
        })
        .collect();
    added.sort();
    out.extend(
        added
            .iter()
            .filter_map(|id| Some(entry(id, from_dir(dir, id, 2).ok()?, "added"))),
    );
    // A stable sort, so a bundled style stays ahead of an added one of the same title.
    out.sort_by(|a, b| a.0.cmp(&b.0));
    json!(out.into_iter().map(|(_, v)| v).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_styles_load() {
        let all = list("no such folder");
        assert_eq!(all.as_array().map(Vec::len), Some(3));
        assert!(find("", "apa").is_some() && find("", "../apa").is_none());
        assert!(is_bundled("apa") && !is_bundled("locales-en-US"));
    }
}
