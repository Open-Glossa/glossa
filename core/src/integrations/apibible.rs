//! A client for API.Bible (https://docs.api.bible), written from its public documentation. Each
//! person supplies their own API key; OpenGlossa ships none. No error holds the key.

use super::{Error, get, query, segment};
use crate::net::Cancel;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_BODY: u64 = 8 << 20;
/// API.Bible's terms want cached content refreshed at least every 30 days and recommend 14 or
/// less. The cache is in memory only, so nothing outlives the app.
const CACHE_AGE: Duration = Duration::from_secs(14 * 24 * 60 * 60);
/// The most whole chapters one request may fetch, to protect the monthly quota.
const MAX_CHAPTERS: i64 = 5;
const END_OF_CHAPTER: i64 = 999;

/// Raw responses by request URL. The key is never part of the URL or the reply.
#[derive(Default)]
pub struct Cache(Mutex<HashMap<String, (Instant, Vec<u8>)>>);

impl Cache {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, (Instant, Vec<u8>)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn get(&self, url: &str) -> Option<Vec<u8>> {
        let mut m = self.lock();
        if m.get(url)?.0.elapsed() >= CACHE_AGE {
            m.remove(url);
        }
        m.get(url).map(|(_, body)| body.clone())
    }

    fn put(&self, url: &str, body: &[u8]) {
        self.lock()
            .insert(url.to_string(), (Instant::now(), body.to_vec()));
    }

    pub fn clear(&self) {
        self.lock().clear();
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }
}

/// A null is an empty value, as Go reads one.
fn null<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

macro_rules! record {
    ($name:ident { $($(#[$m:meta])* $field:ident: $type:ty),* $(,)? }) => {
        #[derive(Default, Deserialize, Serialize)]
        #[serde(default, rename_all = "camelCase")]
        struct $name { $($(#[$m])* #[serde(deserialize_with = "null")] $field: $type,)* }
    };
}

record!(Language { id: String });
record!(Bible {
    id: String,
    abbreviation: String,
    name: String,
    description: String,
    language: Language,
    copyright: String,
});
record!(Book {
    id: String,
    abbreviation: String,
    name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    name_long: String,
});
record!(Passage {
    content: String,
    reference: String,
    verse_count: i64,
    copyright: String,
});
record!(Verse {
    id: String,
    book_id: String,
    chapter_id: String,
    text: String,
    reference: String,
});
record!(Found {
    total: i64,
    verse_count: i64,
    verses: Vec<Verse>,
    passages: Vec<Passage>,
});
record!(Meta {
    fums_token: String,
    fums_id: String,
    fums: String,
});

#[derive(Deserialize)]
struct Data<T> {
    #[serde(
        default,
        deserialize_with = "null",
        bound = "T: Deserialize<'de> + Default"
    )]
    data: T,
    #[serde(default, deserialize_with = "null")]
    meta: Meta,
}

/// A verse range as references are stored: BBCCCVVV.
#[derive(Deserialize)]
pub struct Range {
    start: i64,
    end: i64,
}

/// One request covering part of a range.
#[derive(Debug, PartialEq)]
struct Target {
    chapter: bool,
    id: String,
}

fn book_code(book: i64) -> Result<&'static str, Error> {
    const CODES: [&str; 84] = [
        "GEN", "EXO", "LEV", "NUM", "DEU", "JOS", "JDG", "RUT", "1SA", "2SA", "1KI", "2KI", "1CH",
        "2CH", "EZR", "NEH", "EST", "JOB", "PSA", "PRO", "ECC", "SNG", "ISA", "JER", "LAM", "EZK",
        "DAN", "HOS", "JOL", "AMO", "OBA", "JON", "MIC", "NAM", "HAB", "ZEP", "HAG", "ZEC", "MAL",
        "MAT", "MRK", "LUK", "JHN", "ACT", "ROM", "1CO", "2CO", "GAL", "EPH", "PHP", "COL", "1TH",
        "2TH", "1TI", "2TI", "TIT", "PHM", "HEB", "JAS", "1PE", "2PE", "1JN", "2JN", "3JN", "JUD",
        "REV", "TOB", "JDT", "ESG", "WIS", "SIR", "BAR", "LJE", "S3Y", "SUS", "BEL", "1MA", "2MA",
        "3MA", "4MA", "MAN", "1ES", "2ES", "PS2",
    ];
    usize::try_from(book - 1)
        .ok()
        .and_then(|i| CODES.get(i))
        .copied()
        .ok_or_else(|| Error::new("", format!("apibible: no book {book}")))
}

/// Whole chapters use chapter IDs, since passage IDs need a concrete last verse; everything else
/// becomes one passage ID.
fn targets(r: &Range) -> Result<Vec<Target>, Error> {
    let split = |id: i64| (id / 1_000_000, id / 1000 % 1000, id % 1000);
    let (sb, sc, sv) = split(r.start);
    let (eb, ec, ev) = split(r.end);
    let (start, end) = (book_code(sb)?, book_code(eb)?);
    if sv <= 1 && ev == END_OF_CHAPTER && sb == eb {
        if ec - sc + 1 > MAX_CHAPTERS {
            let message = format!("apibible: at most {MAX_CHAPTERS} whole chapters per request");
            return Err(Error::new("", message));
        }
        return Ok((sc..=ec)
            .map(|c| Target {
                chapter: true,
                id: format!("{start}.{c}"),
            })
            .collect());
    }
    if ev == END_OF_CHAPTER {
        let message = "apibible: give an explicit last verse (for example Rom 8:28-39)";
        return Err(Error::new("bad_params", message));
    }
    Ok(vec![Target {
        chapter: false,
        id: format!("{start}.{sc}.{}-{end}.{ec}.{ev}", sv.max(1)),
    }])
}

/// One person's key, and where to use it.
#[derive(Deserialize)]
pub struct Client {
    key: String,
    base: String,
    #[serde(default)]
    fums: String,
}

fn failed(status: u16, body: &[u8]) -> Error {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    let said = body["message"].as_str().or(body["error"].as_str());
    let (code, kind) = match status {
        401 => ("unavailable", "API.Bible rejected the API key"),
        403 => (
            "unavailable",
            "that Bible is not included in your API.Bible plan",
        ),
        404 => ("not_found", "not found on API.Bible"),
        429 => ("unavailable", "API.Bible rate limit reached"),
        400 => ("bad_params", "API.Bible rejected the request"),
        _ => ("unavailable", "API.Bible request failed"),
    };
    match said.filter(|s| !s.is_empty()) {
        Some(said) => Error::new(code, format!("{kind} (HTTP {status}: {said})")),
        None => Error::new(code, format!("{kind} (HTTP {status})")),
    }
}

struct Call<'a> {
    client: &'a Client,
    cache: &'a Cache,
    cancel: &'a Cancel,
}

impl Call<'_> {
    /// The reply to one request, and whether it came from the cache.
    fn read<T: for<'de> Deserialize<'de> + Default>(
        &self,
        path: &str,
        params: &[(&str, &str)],
        cache: bool,
    ) -> Result<(Data<T>, bool), Error> {
        let mut url = format!("{}{path}", self.client.base);
        if !params.is_empty() {
            url = format!("{url}?{}", query(params));
        }
        let read = |body: &[u8]| {
            serde_json::from_slice::<Data<T>>(body)
                .map_err(|e| Error::new("", format!("apibible: unreadable response: {e}")))
        };
        if cache && let Some(body) = self.cache.get(&url) {
            return Ok((read(&body)?, true));
        }
        let headers = [
            ("api-key", self.client.key.as_str()),
            ("Accept", "application/json"),
        ];
        let (status, body) = get(&url, &headers, TIMEOUT, MAX_BODY, self.cancel)?;
        if status != 200 {
            return Err(failed(status, &body));
        }
        let data = read(&body)?;
        if cache {
            self.cache.put(&url, &body);
        }
        Ok((data, false))
    }

    fn bible(&self, id: &str) -> Result<Bible, Error> {
        let path = format!("/bibles/{}", segment(id));
        Ok(self.read::<Bible>(&path, &[], true)?.0.data)
    }
}

/// A Bible as apibible.bibles lists it.
fn listed(b: Bible) -> Value {
    json!({"id": b.id, "abbreviation": b.abbreviation, "name": b.name, "language": b.language.id,
        "description": b.description, "copyright": b.copyright})
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// One cheap request, to check that the key works.
    Verify,
    Bibles {
        #[serde(default)]
        language: String,
        #[serde(default)]
        abbreviation: String,
        #[serde(default)]
        name: String,
    },
    Books {
        bible: String,
    },
    Passage {
        bible: String,
        range: Range,
        #[serde(default)]
        content_type: String,
        #[serde(default)]
        include_notes: bool,
    },
    Search {
        bible: String,
        query: String,
        #[serde(default)]
        limit: i64,
        #[serde(default)]
        offset: i64,
        #[serde(default)]
        sort: String,
    },
    /// Tells API.Bible's usage reporting that Scripture was shown, as the terms require. It sends
    /// the tokens with an anonymous device ID and session ID, and no user ID or key.
    Report {
        device: String,
        session: String,
        tokens: Vec<String>,
    },
}

pub fn run(
    client: &Client,
    cache: &Cache,
    cancel: &Cancel,
    request: Request,
) -> Result<Value, Error> {
    let call = Call {
        client,
        cache,
        cancel,
    };
    match request {
        Request::Verify => {
            let params = [("language", "eng"), ("abbreviation", "KJV")];
            call.read::<Value>("/bibles", &params, false)?;
            Ok(Value::Null)
        }
        Request::Bibles {
            language,
            abbreviation,
            name,
        } => {
            let mut params = vec![("include-full-details", "true")];
            for (k, v) in [
                ("language", &language),
                ("abbreviation", &abbreviation),
                ("name", &name),
            ] {
                if !v.is_empty() {
                    params.push((k, v));
                }
            }
            let (got, _) = call.read::<Vec<Bible>>("/bibles", &params, true)?;
            Ok(got.data.into_iter().map(listed).collect())
        }
        Request::Books { bible } => {
            let path = format!("/bibles/{}/books", segment(&bible));
            Ok(json!(call.read::<Vec<Book>>(&path, &[], true)?.0.data))
        }
        Request::Passage {
            bible,
            range,
            content_type,
            include_notes,
        } => {
            let targets = targets(&range)?;
            let notes = include_notes.to_string();
            let content_type = match content_type.as_str() {
                "" => "text",
                t => t,
            };
            let params = [
                ("content-type", content_type),
                ("include-notes", notes.as_str()),
                ("include-titles", "false"),
                ("include-verse-numbers", "true"),
            ];
            let (mut parts, mut tokens) = (Vec::new(), Vec::new());
            let (mut verses, mut copyright, mut cached) = (0, String::new(), true);
            for t in targets {
                let kind = if t.chapter { "chapters" } else { "passages" };
                let path = format!("/bibles/{}/{kind}/{}", segment(&bible), segment(&t.id));
                let (got, hit) = call.read::<Passage>(&path, &params, true)?;
                cached &= hit;
                parts.push(got.data.content.trim().to_string());
                verses += got.data.verse_count;
                if copyright.is_empty() {
                    copyright = got.data.copyright;
                }
                if !got.meta.fums_token.is_empty() {
                    tokens.push(got.meta.fums_token);
                }
            }
            // The copyright must be shown with the text. A failure here does not hold the text back.
            if copyright.is_empty() {
                copyright = call.bible(&bible).map(|b| b.copyright).unwrap_or_default();
            }
            Ok(json!({"content": parts.join("\n\n"), "verse_count": verses,
                "copyright": copyright, "tokens": tokens, "cached": cached}))
        }
        Request::Search {
            bible,
            query: words,
            limit,
            offset,
            sort,
        } => {
            let (limit_text, offset_text) = (limit.to_string(), offset.to_string());
            let mut params = vec![("query", words.as_str())];
            if limit > 0 {
                params.push(("limit", &limit_text));
            }
            if offset > 0 {
                params.push(("offset", &offset_text));
            }
            if !sort.is_empty() {
                params.push(("sort", &sort));
            }
            let path = format!("/bibles/{}/search", segment(&bible));
            // Searches are never cached.
            let (got, _) = call.read::<Found>(&path, &params, false)?;
            let found = got.data;
            let copyright = call.bible(&bible).map(|b| b.copyright).unwrap_or_default();
            let passages: Vec<Value> = found
                .passages
                .iter()
                .map(|p| json!({"reference": p.reference, "content": p.content}))
                .collect();
            let tokens: Vec<&str> = Some(got.meta.fums_token.as_str())
                .filter(|t| !t.is_empty())
                .into_iter()
                .collect();
            Ok(
                json!({"total": found.total, "verse_count": found.verse_count,
                "verses": found.verses, "passages": passages, "copyright": copyright,
                "tokens": tokens}),
            )
        }
        Request::Report {
            device,
            session,
            tokens,
        } => {
            let mut params: Vec<(&str, &str)> = tokens.iter().map(|t| ("t", t.as_str())).collect();
            params.push(("dId", &device));
            params.push(("sId", &session));
            let url = format!("{}?{}", client.fums, query(&params));
            let (status, _) = get(&url, &[], TIMEOUT, 1 << 16, cancel)?;
            if status >= 300 {
                let message = format!("apibible: usage reporting returned HTTP {status}");
                return Err(Error::new("", message));
            }
            Ok(Value::Null)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: i64, end: i64) -> Range {
        Range { start, end }
    }

    fn ids(start: i64, end: i64) -> Vec<String> {
        let got = targets(&range(start, end)).unwrap();
        got.into_iter().map(|t| t.id).collect()
    }

    #[test]
    fn ranges_become_passage_or_chapter_ids() {
        assert_eq!(ids(45_008_028, 45_008_030), ["ROM.8.28-ROM.8.30"]);
        assert_eq!(ids(43_003_016, 43_003_016), ["JHN.3.16-JHN.3.16"]);
        assert_eq!(ids(62_004_007, 62_004_008), ["1JN.4.7-1JN.4.8"]);
        assert_eq!(ids(40_005_003, 40_007_029), ["MAT.5.3-MAT.7.29"]);
        assert_eq!(ids(19_023_000, 19_024_999), ["PSA.23", "PSA.24"]);
        assert_eq!(ids(66_022_001, 66_022_999), ["REV.22"]);
        assert!(targets(&range(19_023_000, 19_023_999)).unwrap()[0].chapter);
    }

    #[test]
    fn open_and_oversized_ranges_are_refused() {
        let open = targets(&range(45_008_028, 45_008_999)).unwrap_err();
        assert_eq!(open.code, "bad_params");
        assert!(targets(&range(1_001_000, 1_009_999)).is_err());
        assert!(targets(&range(99_001_001, 99_001_001)).is_err());
    }

    #[test]
    fn every_book_has_its_own_code() {
        let mut seen = std::collections::HashSet::new();
        for book in 1..=84 {
            assert!(seen.insert(book_code(book).unwrap()));
        }
        assert!(book_code(0).is_err() && book_code(85).is_err());
    }

    #[test]
    fn the_cache_expires() {
        let cache = Cache::default();
        cache.put("u", b"body");
        assert_eq!(cache.get("u").unwrap(), b"body");
        if let Some(old) = Instant::now().checked_sub(CACHE_AGE) {
            cache.lock().get_mut("u").unwrap().0 = old;
            assert!(cache.get("u").is_none());
            assert_eq!(cache.len(), 0);
        }
    }
}
