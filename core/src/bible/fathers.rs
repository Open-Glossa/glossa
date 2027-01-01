//! The Church Fathers commentary (github.com/narski00/bible-commentaries, from the Historical
//! Christian Faith database) is a SWORD commentary whose entries hold several excerpts, each a
//! record separator, a JSON header and the excerpt. The header is turned into a readable line, so
//! each excerpt says who wrote it and where. Machine translations are left out, because a reader
//! cannot cite them.
use serde::{Deserialize, Deserializer};
use serde_json::Value;

const MARK: char = '\u{1e}';
/// The newest translation kept: later ones may still be in copyright, whatever the package says.
const LATEST_FREE_YEAR: i64 = 1930;

fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Head {
    a: Option<String>,
    ax: Option<String>,
    y: Option<i64>,
    src: Option<String>,
    mt: Option<bool>,
    /// A row of the package's table of translators.
    q: Option<i64>,
    /// Where the passage commented on ends, when after this verse.
    v2: Option<i64>,
    c2: Option<i64>,
    /// A note filed under an earlier chapter.
    #[serde(deserialize_with = "present")]
    p: Option<Value>,
}

#[derive(Deserialize)]
struct Works {
    tr: Option<Vec<Option<Vec<String>>>>,
}

/// Which rows of the package's table of [translator, year, edition] to keep: those dated to
/// LATEST_FREE_YEAR or before, and undated volumes of a printed series (the Ante-Nicene and Nicene
/// Fathers).
pub fn translators(works: &[u8]) -> Result<Vec<bool>, String> {
    let works: Works = serde_json::from_slice(works)
        .map_err(|e| format!("bible: the commentary's list of translators: {e}"))?;
    Ok(works
        .tr
        .unwrap_or_default()
        .into_iter()
        .map(|row| match row.as_deref() {
            Some([_, year, edition, ..]) => match year.get(..4) {
                Some(y) => y.parse::<i64>().is_ok_and(|y| y <= LATEST_FREE_YEAR),
                None => year.is_empty() && edition.contains("Nicene"),
            },
            _ => false,
        })
        .collect())
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&#34;")
        .replace('\'', "&#39;")
}

/// Rewrites an entry's excerpt records as ThML, leaving out machine translations and those that
/// keep does not allow. An entry without records is returned as it is, and one with nothing left is
/// empty. Without keep every translation by a person is allowed.
pub fn label(entry: &str, keep: Option<&[bool]>) -> String {
    let mut parts = entry.split(MARK);
    let mut out = parts.next().unwrap_or("").to_string();
    for p in parts {
        let mut values = serde_json::Deserializer::from_str(p).into_iter::<Option<Head>>();
        let Some(Ok(head)) = values.next() else {
            continue;
        };
        let head = head.unwrap_or_default();
        if head.p.is_some() || head.mt == Some(true) {
            continue;
        }
        if let (Some(keep), Some(q)) = (keep, head.q) {
            if !usize::try_from(q).is_ok_and(|q| keep.get(q) == Some(&true)) {
                continue;
            }
        }
        let mut said = head.a.unwrap_or_default();
        if let Some(about) = head.ax.filter(|s| !s.is_empty()) {
            said = format!("{said} {about}");
        }
        if let Some(year) = head.y.filter(|&y| y > 0 && y < 9999) {
            said = format!("{said}, AD {year}");
        }
        if let Some(source) = head.src.filter(|s| !s.is_empty()) {
            said = format!("{said}, {source}");
        }
        let (chapter, v) = (head.c2.unwrap_or(0), head.v2.unwrap_or(0));
        if chapter > 0 {
            said = format!("{said} (to {chapter}:{v})");
        } else if v > 0 {
            said = format!("{said} (to verse {v})");
        }
        let text = &p[values.byte_offset()..];
        out.push_str(&format!("<p><b>{}</b></p><p>{text}</p>", escape(&said)));
    }
    out
}
