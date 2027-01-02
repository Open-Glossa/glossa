//! OAuth 1.0a request signing with HMAC-SHA1 (RFC 5849), for services that have nothing newer: Zotero. Go makes the
//! random numbers and sends the requests (internal/plugin/zoterosignin.go); this writes the Authorization header.

use crate::commands::{Res, bad_params, params};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use ring::hmac;
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;

/// Everything but the characters RFC 3986 leaves unreserved is percent-encoded (RFC 5849 §3.6).
const ENCODE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

#[derive(Deserialize)]
struct Sign {
    method: String,
    /// The address without a query: query values go in oauth.
    url: String,
    /// The oauth_* parameters (and any query or form values), without oauth_signature.
    oauth: BTreeMap<String, String>,
    consumer_secret: String,
    #[serde(default)]
    token_secret: String,
}

fn encode(s: &str) -> String {
    utf8_percent_encode(s, ENCODE).to_string()
}

fn signature(p: &Sign) -> String {
    let mut pairs: Vec<(String, String)> = p
        .oauth
        .iter()
        .map(|(k, v)| (encode(k), encode(v)))
        .collect();
    pairs.sort();
    let joined = pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let base = format!(
        "{}&{}&{}",
        encode(&p.method.to_uppercase()),
        encode(&p.url),
        encode(&joined)
    );
    let key = format!("{}&{}", encode(&p.consumer_secret), encode(&p.token_secret));
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key.as_bytes());
    STANDARD.encode(hmac::sign(&key, base.as_bytes()))
}

fn header(p: &Sign) -> String {
    let signature = signature(p);
    let parts: Vec<String> = p
        .oauth
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .filter(|(k, _)| k.starts_with("oauth_"))
        .chain([("oauth_signature", signature.as_str())])
        .map(|(k, v)| format!("{}=\"{}\"", encode(k), encode(v)))
        .collect();
    format!("OAuth {}", parts.join(", "))
}

pub(crate) fn run(name: &str, p: Json) -> Res {
    if name != "oauth1.sign" {
        return Err(bad_params(format!("core: no command {name}")));
    }
    let p: Sign = params(p)?;
    Ok(json!({ "authorization": header(&p) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The worked example of OAuth Core 1.0, appendix A.5.
    #[test]
    fn signs_the_published_example() {
        let oauth = [
            ("file", "vacation.jpg"),
            ("size", "original"),
            ("oauth_consumer_key", "dpf43f3p2l4k3l03"),
            ("oauth_token", "nnch734d00sl2jdk"),
            ("oauth_signature_method", "HMAC-SHA1"),
            ("oauth_timestamp", "1191242096"),
            ("oauth_nonce", "kllo9940pd9333jh"),
            ("oauth_version", "1.0"),
        ];
        let p = Sign {
            method: "GET".into(),
            url: "http://photos.example.net/photos".into(),
            oauth: oauth.map(|(k, v)| (k.into(), v.into())).into(),
            consumer_secret: "kd94hf93k423kf44".into(),
            token_secret: "pfkkdhi9sl3r4s00".into(),
        };
        assert_eq!(signature(&p), "tR3+Ty81lMeYAr/Fid0kMTYa/WM=");
        let h = header(&p);
        assert!(h.contains(r#"oauth_signature="tR3%2BTy81lMeYAr%2FFid0kMTYa%2FWM%3D""#));
        assert!(!h.contains("vacation"));
    }
}
