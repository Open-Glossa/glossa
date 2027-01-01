//! Free public-domain books: Project Gutenberg and CCEL (ADR 0009: off until turned on, and only the
//! requests docs/privacy.md lists). This half keeps each source's cache, makes its requests and
//! leaves a downloaded book in a folder; the Go command (internal/booksource) adds it to the library.
mod ccel;
mod ffi;
mod gutenberg;

use crate::net::{self, Cancel};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const USER_AGENT: &str = "Glossa";
const REFRESH_EVERY_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const MAX_BOOK: u64 = 512 << 20;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Gutenberg,
    Ccel,
}

impl Kind {
    pub fn named(name: &str) -> Option<Kind> {
        match name {
            "gutenberg" => Some(Kind::Gutenberg),
            "ccel" => Some(Kind::Ccel),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Gutenberg => "gutenberg",
            Kind::Ccel => "ccel",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::Gutenberg => "Project Gutenberg",
            Kind::Ccel => "CCEL",
        }
    }

    fn default_base(self) -> &'static str {
        match self {
            Kind::Gutenberg => gutenberg::BASE,
            Kind::Ccel => ccel::BASE,
        }
    }
}

/// Why an operation failed. code is the command error's, or empty for an ordinary failure.
#[derive(Debug)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

impl Error {
    fn coded(code: &'static str, message: String) -> Error {
        Error { code, message }
    }
}

impl From<String> for Error {
    fn from(message: String) -> Error {
        Error { code: "", message }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        e.to_string().into()
    }
}

/// One book in a source's catalogue.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Work {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub classic: bool,
}

/// The source's file in the data folder. base, into and gap_ms are for tests and for people who run
/// a mirror, not interface settings.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    enabled: bool,
    #[serde(skip_serializing_if = "is_zero")]
    refreshed_at: i64,
    #[serde(deserialize_with = "or_empty", skip_serializing_if = "Vec::is_empty")]
    works: Vec<Work>,
    #[serde(deserialize_with = "or_empty", skip_serializing_if = "Vec::is_empty")]
    installed: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    base: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    into: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    gap_ms: Option<u64>,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

fn or_empty<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

/// What the caller decides for each call: where the source is, the pause between requests, and the
/// time, which tests move.
#[derive(Deserialize)]
pub struct Call<'a> {
    base: String,
    gap_ms: u64,
    now_ms: i64,
    #[serde(skip, default = "never")]
    pub cancel: &'a Cancel,
}

fn never() -> &'static Cancel {
    static NEVER: Cancel = Cancel::new(0);
    &NEVER
}

#[derive(Default)]
struct Inner {
    state: Option<State>,
    /// When the next request may be made.
    next: Option<Instant>,
}

pub struct Source {
    kind: Kind,
    dir: PathBuf,
    inner: Mutex<Inner>,
}

#[derive(Serialize)]
pub struct Settings {
    enabled: bool,
    works: usize,
    refreshed_at: i64,
}

#[derive(Serialize)]
pub struct Refreshed {
    works: usize,
    refreshed_at: i64,
    fetched: bool,
}

#[derive(Serialize)]
pub struct Item {
    #[serde(flatten)]
    work: Work,
    installed: bool,
    #[serde(skip_serializing_if = "str::is_empty")]
    kind: &'static str,
}

#[derive(Serialize)]
pub struct Items {
    items: Vec<Item>,
    total: usize,
    enabled: bool,
}

/// A book asked for: what it is, its size, and where it was left unless only previewed.
#[derive(Default, Serialize)]
pub struct Got {
    work: Work,
    rights: String,
    size: u64,
    /// The address of the book's page, for its licence record.
    page: String,
    /// The folder the source's file asks for books to go in.
    into: String,
    path: String,
}

impl Source {
    pub fn new(kind: Kind, dir: &Path) -> Source {
        Source {
            kind,
            dir: dir.to_path_buf(),
            inner: Mutex::default(),
        }
    }

    fn path(&self) -> PathBuf {
        self.dir.join(format!("{}.json", self.kind.name()))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn load<'a>(&self, inner: &'a mut Inner) -> Result<&'a mut State, Error> {
        if inner.state.is_none() {
            let path = self.path();
            let state = match fs::read(&path) {
                Ok(data) => serde_json::from_slice(&data)
                    .map_err(|e| format!("{}: {}: {e}", self.kind.name(), path.display()))?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => State::default(),
                Err(e) => return Err(e.into()),
            };
            inner.state = Some(state);
        }
        Ok(inner.state.get_or_insert_default())
    }

    /// Changes the state and writes it; the old one stays if it cannot be written.
    fn update(&self, change: impl FnOnce(&mut State)) -> Result<(), Error> {
        let mut inner = self.lock();
        let mut next = self.load(&mut inner)?.clone();
        change(&mut next);
        fs::create_dir_all(&self.dir)?;
        let path = self.path();
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec(&next).map_err(|e| e.to_string())?)?;
        fs::rename(&tmp, &path)?;
        inner.state = Some(next);
        Ok(())
    }

    fn read<T>(&self, f: impl FnOnce(&State) -> T) -> Result<T, Error> {
        let mut inner = self.lock();
        Ok(f(self.load(&mut inner)?))
    }

    fn check_on(&self) -> Result<(), Error> {
        if self.read(|s| s.enabled)? {
            return Ok(());
        }
        Err(Error::coded(
            "off",
            format!(
                "{} is turned off. Turn it on in Settings → Books and Bibles first.",
                self.kind.label()
            ),
        ))
    }

    /// The source's address and pause, as the caller and then the source's file give them.
    fn reach(&self, call: &Call) -> Result<(String, Duration), Error> {
        let (base, gap_ms) = self.read(|s| (s.base.clone(), s.gap_ms))?;
        let default = self.kind.default_base();
        let mut to = call.base.trim_end_matches('/').to_string();
        if !base.is_empty() && to == default {
            to = base.trim_end_matches('/').to_string();
        }
        // The pause can be shortened only for a mirror of one's own.
        let gap = match gap_ms {
            Some(ms) if to != default => ms,
            _ => call.gap_ms,
        };
        Ok((to, Duration::from_millis(gap)))
    }

    /// Makes one request, after checking the switch and waiting out the pause.
    fn fetch<'a>(
        &self,
        call: &Call<'a>,
        method: &str,
        url: &str,
        range: &str,
    ) -> Result<net::Response<'a>, Error> {
        self.check_on()?;
        let (_, gap) = self.reach(call)?;
        let wait_until = {
            let mut inner = self.lock();
            let now = Instant::now();
            let at = inner.next.map_or(now, |n| n.max(now));
            inner.next = Some(at + gap);
            at
        };
        while let Some(left) = wait_until.checked_duration_since(Instant::now()) {
            if net::cancelled(call.cancel) {
                return Err(net::CANCELLED.to_string().into());
            }
            std::thread::sleep(left.min(Duration::from_millis(100)));
        }
        let mut headers = vec![("User-Agent", USER_AGENT)];
        if !range.is_empty() {
            headers.push(("Range", range));
        }
        Ok(net::send(method, url, &headers, call.cancel)?)
    }

    /// Turns the source on or off, or with None only looks.
    pub fn settings(&self, enable: Option<bool>) -> Result<Settings, Error> {
        if let Some(on) = enable
            && self.read(|s| s.enabled)? != on
        {
            self.update(|s| s.enabled = on)?;
        }
        self.read(|s| Settings {
            enabled: s.enabled,
            works: s.works.len(),
            refreshed_at: s.refreshed_at,
        })
    }

    /// Fetches the catalogue, unless the cached one is less than a week old.
    pub fn refresh(&self, call: &Call) -> Result<Refreshed, Error> {
        self.check_on()?;
        let (count, at) = self.read(|s| (s.works.len(), s.refreshed_at))?;
        if count > 0 && call.now_ms.saturating_sub(at) < REFRESH_EVERY_MS {
            return Ok(Refreshed {
                works: count,
                refreshed_at: at,
                fetched: false,
            });
        }
        let (base, _) = self.reach(call)?;
        let works = match self.kind {
            Kind::Gutenberg => {
                let url = format!("{base}{}", gutenberg::CATALOGUE);
                let resp = self.fetch(call, "GET", &url, "")?;
                gutenberg::parse_catalogue(resp.body.take(gutenberg::MAX_CATALOGUE))?
            }
            Kind::Ccel => {
                let url = format!("{base}{}", ccel::INDEX);
                let resp = self.fetch(call, "GET", &url, "")?;
                let mut page = Vec::new();
                resp.body.take(ccel::MAX_INDEX).read_to_end(&mut page)?;
                ccel::parse_index(&String::from_utf8_lossy(&page))
            }
        };
        if works.is_empty() {
            return Err(match self.kind {
                Kind::Gutenberg => {
                    "gutenberg: the catalogue had no texts in it; the file may have changed"
                }
                Kind::Ccel => {
                    "ccel: the list of books had no books in it; the page may have changed"
                }
            }
            .to_string()
            .into());
        }
        let count = works.len();
        self.update(|s| {
            s.works = works;
            s.refreshed_at = call.now_ms;
        })?;
        Ok(Refreshed {
            works: count,
            refreshed_at: call.now_ms,
            fetched: true,
        })
    }

    /// Lists the cached catalogue; never uses the network.
    pub fn items(&self, text: &str, limit: i64) -> Result<Items, Error> {
        let limit = usize::try_from(limit)
            .ok()
            .filter(|n| *n > 0)
            .unwrap_or(100);
        let words: Vec<String> = text
            .to_lowercase()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        self.read(|s| {
            let mut out = Items {
                items: Vec::new(),
                total: 0,
                enabled: s.enabled,
            };
            if !s.enabled {
                return out;
            }
            let have: HashSet<&str> = s.installed.iter().map(String::as_str).collect();
            for w in &s.works {
                if !words.is_empty() {
                    let hay = format!("{} {}", w.title, w.author).to_lowercase();
                    if !words.iter().all(|x| hay.contains(x)) {
                        continue;
                    }
                }
                out.total += 1;
                if out.items.len() < limit {
                    out.items.push(Item {
                        installed: have.contains(w.id.as_str()),
                        kind: match self.kind {
                            Kind::Ccel => ccel::kind_of(&w.title),
                            Kind::Gutenberg => "",
                        },
                        work: w.clone(),
                    });
                }
            }
            out
        })
    }

    fn find(&self, id: &str) -> Result<Work, Error> {
        self.read(|s| s.works.iter().find(|w| w.id == id).cloned())?
            .ok_or_else(|| {
                Error::coded(
                    "not_found",
                    format!(
                        "{} has no book {id:?} in the cached list",
                        self.kind.label()
                    ),
                )
            })
    }

    /// Checks a book and, unless preview, downloads it into dir.
    pub fn get(&self, call: &Call, id: &str, preview: bool, dir: &Path) -> Result<Got, Error> {
        let valid = match self.kind {
            Kind::Gutenberg => gutenberg::valid_id(id),
            Kind::Ccel => ccel::split_id(id).is_some(),
        };
        if !valid {
            let what = match self.kind {
                Kind::Gutenberg => "a Project Gutenberg book number",
                Kind::Ccel => "a CCEL book id",
            };
            return Err(Error::coded(
                "bad_params",
                format!("{}.get: {id:?} is not {what}", self.kind.name()),
            ));
        }
        self.check_on()?;
        let work = self.find(id)?;
        let into = self.read(|s| s.into.clone())?;
        let (base, _) = self.reach(call)?;
        let mut got = Got {
            work,
            into,
            ..Got::default()
        };
        let url = match ccel::split_id(id) {
            Some((author, book)) if self.kind == Kind::Ccel => {
                got.page = format!("{base}/ccel/{id}");
                got.rights = self.rights(call, &base, author, book)?;
                ccel::require_public_domain(&got.rights)?;
                ccel::epub_url(&base, author, book)
            }
            _ => {
                got.page = format!("{base}/ebooks/{id}");
                gutenberg::epub_url(&base, id)
            }
        };
        // CCEL's size is asked before downloading too; a download goes ahead without it.
        if preview || self.kind == Kind::Ccel {
            match self.fetch(call, "HEAD", &url, "") {
                Ok(head) => got.size = head.content_length.unwrap_or(0),
                Err(e) if preview => return Err(e),
                Err(_) => {}
            }
        }
        if !preview {
            let resp = self.fetch(call, "GET", &url, "")?;
            if self.kind == Kind::Gutenberg {
                got.size = resp.content_length.unwrap_or(0);
            }
            let dest = dir.join(file_name(&got.work));
            self.keep(resp.body, &dest)?;
            got.path = dest.to_string_lossy().into_owned();
        }
        Ok(got)
    }

    /// Reads the start of the book's ThML file for CCEL's rights statement.
    fn rights(&self, call: &Call, base: &str, author: &str, book: &str) -> Result<String, Error> {
        let url = ccel::thml_url(base, author, book);
        let resp = self.fetch(call, "GET", &url, "bytes=0-32767")?;
        let mut data = Vec::new();
        // A cut-off reply may still hold the statement.
        let _ = resp.body.take(64 << 10).read_to_end(&mut data);
        Ok(ccel::rights_in(&String::from_utf8_lossy(&data)))
    }

    fn keep(&self, body: impl Read, dest: &Path) -> Result<(), Error> {
        let mut file = fs::File::create(dest)?;
        let n = io::copy(&mut body.take(MAX_BOOK + 1), &mut file)?;
        drop(file);
        if n > MAX_BOOK {
            return Err(format!(
                "{}: the book is larger than OpenGlossa accepts",
                self.kind.name()
            )
            .into());
        }
        let mut start = [0; 2];
        if fs::File::open(dest)?.read_exact(&mut start).is_err() || &start != b"PK" {
            let site = match self.kind {
                Kind::Gutenberg => "gutenberg.org",
                Kind::Ccel => "ccel.org",
            };
            return Err(
                format!("{}: what {site} sent is not an EPUB file", self.kind.name()).into(),
            );
        }
        Ok(())
    }

    /// Remembers that a book is in the library.
    pub fn installed(&self, id: &str) -> Result<(), Error> {
        self.update(|s| s.installed.push(id.to_string()))
    }
}

/// "Author - Title.epub", without characters a file name cannot hold.
fn file_name(w: &Work) -> String {
    let full = if w.author.is_empty() {
        w.title.clone()
    } else {
        format!("{} - {}", w.author, w.title)
    };
    let safe = full.replace(|c: char| c < ' ' || r#"<>:"/\|?*"#.contains(c), " ");
    let mut name = safe.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.len() > 120 {
        let mut end = 120;
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        name.truncate(end);
        name.truncate(name.trim_end().len());
    }
    name + ".epub"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_is_cut_between_characters() {
        let w = Work {
            author: "A/B".into(),
            title: "é".repeat(100),
            ..Work::default()
        };
        let name = file_name(&w);
        assert!(name.starts_with("A B - é"));
        assert!(name.ends_with("é.epub"));
        assert!(name.len() <= 125);
    }
}
