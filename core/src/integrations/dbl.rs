//! A client for the Digital Bible Library API 4.0, written from its public reference
//! (https://app.thedigitalbiblelibrary.org/static/docs/). Listing public and open-access entries
//! needs no account; everything else needs an organisation's API token and secret.
//!
//! The older email-and-key login is deprecated and is not supported: its key is equivalent to the
//! account password. See docs/integrations.md.

use super::{Error, get, segment};
use crate::net::{self, Cancel};
use ring::hmac;
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{self, Read};
use std::time::{Duration, SystemTime};

const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_BODY: u64 = 32 << 20;

#[derive(Deserialize)]
pub struct Client {
    base: String,
    #[serde(default)]
    token: String,
    #[serde(default)]
    secret: String,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    Entries {
        kind: String,
        #[serde(default, rename = "type")]
        entry_type: String,
        #[serde(default)]
        latest: bool,
    },
    Entry {
        id: String,
    },
    /// Writes a revision's zip bundle to dest, which must not exist. At most max bytes.
    Download {
        entry: String,
        licence: String,
        dest: String,
        max: u64,
    },
}

fn no_credentials() -> Error {
    let message = "this needs a DBL organisation API token and secret: add them with the dbl.set_credentials command";
    Error::new("unavailable", message)
}

fn status_error(status: u16) -> Error {
    match status {
        401 | 403 => Error::new(
            "unavailable",
            "the Digital Bible Library refused the request: check the token, secret and licence",
        ),
        404 => Error::new("not_found", "not found in the Digital Bible Library"),
        429 => Error::new("unavailable", "Digital Bible Library rate limit reached"),
        _ => Error::new("", format!("dbl: HTTP {status}")),
    }
}

/// The request signature, as the reference describes token and secret signing: the signing string
/// is "METHOD path", then one line for each of content-type, date and x-dbl-* headers in name
/// order (x-dbl-* as name:value, others as the value alone). HMAC-SHA1 is keyed with the
/// lowercased token and fed the string and then the lowercased secret. It has been checked only
/// against that description, not against a live organisation account.
fn signature(
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    token: &str,
    secret: &str,
) -> String {
    let mut lines = std::collections::BTreeMap::from([
        ("content-type".to_string(), ""),
        ("date".to_string(), ""),
    ]);
    for (name, value) in headers {
        let name = name.to_ascii_lowercase();
        let signed = name == "content-type"
            || name == "date"
            || name.starts_with("x-dbl-") && name != "x-dbl-authorization";
        if signed {
            lines.insert(name, value.trim());
        }
    }
    let mut text = format!("{method} {path}\n");
    for (name, value) in &lines {
        if name.starts_with("x-dbl-") {
            text.push_str(name);
            text.push(':');
        }
        text.push_str(value);
        text.push('\n');
    }
    let key = hmac::Key::new(
        hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
        token.to_lowercase().as_bytes(),
    );
    text.push_str(&secret.to_lowercase());
    hmac::sign(&key, text.as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Client {
    fn signed_in(&self) -> bool {
        !self.token.is_empty() || !self.secret.is_empty()
    }

    /// The headers for a request whose path, before escaping, is `path` below the base.
    fn headers(&self, path: &str, signed: bool) -> Result<Vec<(&'static str, String)>, Error> {
        let mut headers = vec![("Accept", "application/json".to_string())];
        if !signed {
            return Ok(headers);
        }
        if !self.signed_in() {
            return Err(no_credentials());
        }
        let date = httpdate::fmt_http_date(SystemTime::now());
        // The signature covers the whole path of the address, so the base's too.
        let after_scheme = self.base.split_once("://").map_or("", |(_, rest)| rest);
        let base_path = after_scheme.find('/').map_or("", |i| &after_scheme[i..]);
        let sig = signature(
            "GET",
            &format!("{base_path}{path}"),
            &[("Date", &date)],
            &self.token,
            &self.secret,
        );
        headers.push(("Date", date));
        headers.push((
            "X-DBL-Authorization",
            format!("version=v1,token={},signature={sig}", self.token),
        ));
        Ok(headers)
    }

    /// The body of a 200 reply to `url`, whose unescaped path below the base is `path`.
    fn read(&self, url: &str, path: &str, signed: bool, cancel: &Cancel) -> Result<Vec<u8>, Error> {
        let headers = self.headers(path, signed)?;
        let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let (status, body) = get(url, &headers, TIMEOUT, MAX_BODY, cancel)?;
        if status != 200 {
            return Err(status_error(status));
        }
        Ok(body)
    }

    fn download(
        &self,
        entry: &str,
        licence: &str,
        dest: &str,
        max: u64,
        cancel: &Cancel,
    ) -> Result<u64, Error> {
        if !self.signed_in() {
            return Err(no_credentials());
        }
        let mut open = fs::OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        let mut file = open
            .open(dest)
            .map_err(|e| Error::new("bad_params", format!("cannot create {dest}: {e}")))?;
        let done = self.stream(entry, licence, &mut file, max, cancel);
        drop(file);
        if done.is_err() {
            let _ = fs::remove_file(dest);
        }
        done
    }

    fn stream(
        &self,
        entry: &str,
        licence: &str,
        file: &mut File,
        max: u64,
        cancel: &Cancel,
    ) -> Result<u64, Error> {
        let path = format!("/entries/{entry}/revision/latest/license/{licence}.zip");
        let url = format!(
            "{}/entries/{}/revision/latest/license/{}.zip",
            self.base,
            segment(entry),
            segment(licence)
        );
        let headers = self.headers(&path, true)?;
        let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let reply = net::fetch(&url, &headers, TIMEOUT, cancel)?;
        if reply.status != 200 {
            return Err(status_error(reply.status));
        }
        let n =
            io::copy(&mut reply.body.take(max + 1), file).map_err(|e| format!("GET {url}: {e}"))?;
        if n > max {
            let message = "download is larger than the allowed size";
            return Err(Error::new("", message));
        }
        Ok(n)
    }
}

/// An entry list is a bare array or an object holding one, because the reference does not show
/// the list's envelope.
fn entries(body: &[u8]) -> Result<Vec<Value>, Error> {
    let got: Value = serde_json::from_slice(body)
        .map_err(|e| Error::new("", format!("dbl: unreadable entry list: {e}")))?;
    let list = |v: Value| match v {
        Value::Array(items) if items.iter().all(Value::is_object) => Some(items),
        Value::Null => Some(Vec::new()),
        _ => None,
    };
    match got {
        // serde_json keeps an object's names in order.
        Value::Object(fields) => fields.into_iter().find_map(|(_, v)| list(v)),
        other => list(other),
    }
    .ok_or_else(|| Error::new("", "dbl: no entry list in response"))
}

pub fn run(client: &Client, cancel: &Cancel, request: Request) -> Result<Value, Error> {
    match request {
        Request::Entries {
            kind,
            entry_type,
            latest,
        } => {
            let mut path = format!("/{kind}");
            let mut url = format!("{}{path}", client.base);
            if latest {
                path.push_str("/latest");
                url.push_str("/latest");
            }
            if !entry_type.is_empty() {
                path = format!("{path}/type/{entry_type}");
                url = format!("{url}/type/{}", segment(&entry_type));
            }
            let anonymous = kind == "public_entries_list" || kind == "open_access_entries_list";
            let body = client.read(&url, &path, !anonymous, cancel)?;
            Ok(Value::Array(entries(&body)?))
        }
        Request::Entry { id } => {
            if !client.signed_in() {
                return Err(no_credentials());
            }
            let url = format!("{}/entries/{}", client.base, segment(&id));
            let body = client.read(&url, &format!("/entries/{id}"), true, cancel)?;
            // The record goes on as it came.
            Ok(json!(String::from_utf8_lossy(&body)))
        }
        Request::Download {
            entry,
            licence,
            dest,
            max,
        } => Ok(json!(
            client.download(&entry, &licence, &dest, max, cancel)?
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Both signatures are what the Go implementation this replaced computed.
    #[test]
    fn signatures_match_the_go_implementation() {
        let date = "Fri, 02 Jan 2026 03:04:05 GMT";
        let headers = [
            ("Date", date),
            ("Accept", "x"),
            ("X-DBL-Authorization", "y"),
        ];
        assert_eq!(
            signature(
                "GET",
                "/api/owned_entries_list",
                &headers,
                "TokenABC",
                "SecretXYZ"
            ),
            "888af5cb72895bfe7258c6991d8cf2b9e8bf4073"
        );
        let extra = [("Date", "d"), ("X-Dbl-Extra", "1")];
        assert_eq!(
            signature("GET", "/api/x", &extra, "tok", "sec"),
            "e3b18cf8be9ebf032b973d9addcb4c6519deb95d"
        );
        assert_eq!(
            signature("GET", "/api/x", &extra, "TOK", "SEC"),
            signature("GET", "/api/x", &extra, "tok", "sec")
        );
    }

    #[test]
    fn entry_lists_are_read_bare_or_wrapped() {
        assert_eq!(entries(br#"[{"id":"a"}]"#).unwrap().len(), 1);
        assert_eq!(entries(br#"{"n":2,"entries":[{},{}]}"#).unwrap().len(), 2);
        assert!(entries(br#"{"n":2}"#).is_err());
        assert!(entries(b"nonsense").is_err());
    }
}
