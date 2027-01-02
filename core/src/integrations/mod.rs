//! Connections to other services: the system keychain, API.Bible and the Digital Bible Library.
//! The commands are still registered in Go (internal/integrations), which calls these through
//! ffi.rs. The web version has none of them: it has no keychain, and API.Bible does not let a web
//! page read from it.
mod apibible;
mod dbl;
pub mod ffi;
pub mod keychain;

use crate::net::{self, Cancel};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use std::io::Read;
use std::time::Duration;

/// Why a call failed. An empty code is an unexpected failure; any other is a command's error code.
#[derive(Debug)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Error {
        Error {
            code,
            message: message.into(),
        }
    }
}

impl From<String> for Error {
    fn from(message: String) -> Error {
        Error::new("", message)
    }
}

/// One GET. The reply's status is the caller's to judge; max bytes of the body are read, and any
/// more are dropped.
fn get(
    url: &str,
    headers: &[(&str, &str)],
    timeout: Duration,
    max: u64,
    cancel: &Cancel,
) -> Result<(u16, Vec<u8>), Error> {
    let reply = net::fetch(url, headers, timeout, cancel)?;
    let mut body = Vec::new();
    reply
        .body
        .take(max)
        .read_to_end(&mut body)
        .map_err(|e| format!("GET {url}: {e}"))?;
    Ok((reply.status, body))
}

/// Everything but letters, digits and "-_.~".
const QUERY: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

/// What may stand unescaped in one segment of a path.
const SEGMENT: &AsciiSet = &QUERY
    .remove(b'$')
    .remove(b'&')
    .remove(b'+')
    .remove(b'=')
    .remove(b':')
    .remove(b'@');

fn segment(s: &str) -> String {
    utf8_percent_encode(s, SEGMENT).to_string()
}

/// A query string with its names in order, as the Go program wrote it: the cache is keyed by URL.
fn query(pairs: &[(&str, &str)]) -> String {
    let mut sorted = pairs.to_vec();
    sorted.sort_by_key(|(k, _)| *k); // stable: a repeated name keeps its values' order
    let part = |s: &str| {
        utf8_percent_encode(s, QUERY)
            .to_string()
            .replace("%20", "+")
    };
    sorted
        .iter()
        .map(|(k, v)| format!("{}={}", part(k), part(v)))
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_escaped_as_go_escapes_them() {
        assert_eq!(
            segment("a b/c?d#e%f&g=h:i@j$k+l,m;n!o'p(q)r*s"),
            "a%20b%2Fc%3Fd%23e%25f&g=h:i@j$k+l%2Cm%3Bn%21o%27p%28q%29r%2As"
        );
        assert_eq!(
            query(&[("t", "a b/c?d&=+~-_."), ("d", "2"), ("t", "z")]),
            "d=2&t=a+b%2Fc%3Fd%26%3D%2B~-_.&t=z"
        );
    }
}
