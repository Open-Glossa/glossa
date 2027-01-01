//! Project Gutenberg's catalogue file and addresses. Terms and formats are in
//! docs/sources/gutenberg.md.
use super::Work;
use csv::ByteRecord;
use flate2::read::MultiGzDecoder;
use regex::Regex;
use std::io::{BufRead, BufReader, Read};
use std::sync::LazyLock;

pub const BASE: &str = "https://www.gutenberg.org";
pub const CATALOGUE: &str = "/cache/epub/feeds/pg_catalog.csv.gz";
pub const MAX_CATALOGUE: u64 = 64 << 20;

static YEARS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?x-u:,?\s*\(?\s*(?:approximately\s+)?\d{0,4}\??\s*(?:BCE|BC|CE|AD)?\s*-\s*\d{0,4}\??\s*(?:BCE|BC|CE|AD)?\)?\s*$)",
    )
    .expect("a fixed pattern")
});
static BRACKET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?-u:\s)*\[[^\]]*\]").expect("a fixed pattern"));

/// Turns "Calvin, Jean, 1509-1564" into "Jean Calvin"; several authors are kept, separated by
/// semicolons.
fn clean_author(raw: &str) -> String {
    let mut out = Vec::new();
    for author in raw.split(';') {
        let a = BRACKET.replace_all(author.trim(), "");
        let a = YEARS.replace_all(&a, "");
        let a = a.trim();
        if a.is_empty() {
            continue;
        }
        out.push(match a.split_once(',') {
            Some((last, first)) => format!("{first} {last}").trim().to_string(),
            None => a.to_string(),
        });
    }
    out.join("; ")
}

/// Reads pg_catalog.csv.gz: one row per item with the columns Text#, Type, Issued, Title, Language,
/// Authors, Subjects, LoCC and Bookshelves. Only texts are kept (not audio, music, images or other
/// kinds); a text with no title is left out.
pub fn parse_catalogue(r: impl Read) -> Result<Vec<Work>, String> {
    let mut r = BufReader::new(r);
    let start = r
        .fill_buf()
        .map_err(|e| format!("gutenberg: read the catalogue: {e}"))?;
    if !start.starts_with(&[0x1f, 0x8b]) {
        return Err("gutenberg: the catalogue is not a gzip file".into());
    }
    let mut rows = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(MultiGzDecoder::new(r));
    let failed = |e: csv::Error| format!("gutenberg: read the catalogue: {e}");
    let mut row = ByteRecord::new();
    if !rows.read_byte_record(&mut row).map_err(failed)? {
        return Err("gutenberg: the catalogue is empty".into());
    }
    let head: Vec<String> = row
        .iter()
        .map(|h| {
            String::from_utf8_lossy(h)
                .trim_start_matches('\u{feff}')
                .trim()
                .to_lowercase()
        })
        .collect();
    let column = |name: &str| head.iter().position(|h| h == name);
    let (Some(id_at), Some(title_at)) = (column("text#"), column("title")) else {
        return Err(
            "gutenberg: the catalogue has no Text# and Title columns; the file may have changed"
                .into(),
        );
    };
    let (type_at, lang_at, author_at) = (column("type"), column("language"), column("authors"));
    let mut out = Vec::new();
    while rows.read_byte_record(&mut row).map_err(failed)? {
        let get = |i: Option<usize>| {
            let field = i.and_then(|i| row.get(i)).unwrap_or_default();
            String::from_utf8_lossy(field).trim().to_string()
        };
        if type_at.is_some() && !get(type_at).eq_ignore_ascii_case("Text") {
            continue;
        }
        let id = get(Some(id_at));
        if id.parse::<i64>().is_err() {
            continue;
        }
        let title = get(Some(title_at))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if title.is_empty() {
            continue;
        }
        let language = get(lang_at);
        out.push(Work {
            id,
            title,
            author: clean_author(&get(author_at)),
            language: language.split(';').next().unwrap_or("").trim().to_string(),
            classic: false,
        });
    }
    Ok(out)
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 9 && id.bytes().all(|b| b.is_ascii_digit())
}

/// Where Project Gutenberg keeps a book's EPUB 3 with images.
pub fn epub_url(base: &str, id: &str) -> String {
    format!("{base}/cache/epub/{id}/pg{id}-images-3.epub")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn gz(text: &str) -> Vec<u8> {
        let mut w = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        w.write_all(text.as_bytes()).unwrap();
        w.finish().unwrap()
    }

    #[test]
    fn catalogue_keeps_titled_texts() {
        let csv = "\u{feff}Text#,Type,Issued,Title,Language,Authors
45001,Text,2014-01-02,\"Institutes,\n Volume 1\",en,\"Calvin, Jean, 1509-1564\"
45003,Sound,2012-03-03,Morning and Evening (audio),en,\"Spurgeon, C. H. (Charles Haddon), 1834-1892\"
45004,Text,2001-01-01,Der Römerbrief,de; en,\"Barth, Karl, 1886-1968\"
45006,Text,2005-05-05,,en,\"Nobody, A.\"
abc,Text,2005-05-05,Not a number,en,
";
        let got = parse_catalogue(gz(csv).as_slice()).unwrap();
        let seen: Vec<_> = got
            .iter()
            .map(|w| {
                (
                    w.id.as_str(),
                    w.title.as_str(),
                    w.author.as_str(),
                    w.language.as_str(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("45001", "Institutes, Volume 1", "Jean Calvin", "en"),
                ("45004", "Der Römerbrief", "Karl Barth", "de"),
            ]
        );
        assert!(parse_catalogue(b"not gzip".as_slice()).is_err());
        assert!(parse_catalogue(gz("A,B\n1,2\n").as_slice()).is_err());
    }

    #[test]
    fn authors_are_first_then_last() {
        for (raw, want) in [
            ("Calvin, Jean, 1509-1564", "Jean Calvin"),
            ("Anonymous", "Anonymous"),
            ("Plato, 427? BCE-347? BCE", "Plato"),
            (
                "Henry, Matthew, 1662-1714; Scott, Thomas, 1747-1821 [Editor]",
                "Matthew Henry; Thomas Scott",
            ),
        ] {
            assert_eq!(clean_author(raw), want, "{raw}");
        }
    }
}
