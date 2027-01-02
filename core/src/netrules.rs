//! Where a plugin, and the plugin store, may connect. Go makes the connections; these are the rules it asks about,
//! with the address as Go itself parsed it, so what is checked is what is connected to.

use std::collections::BTreeMap;
use std::net::IpAddr;

use crate::manifest::quote;

/// HTTPS goes only to the exact hosts the plugin declared. Plain HTTP goes only to this computer, on a declared port.
pub fn fetch(
    scheme: &str,
    host: &str,
    port: &str,
    user: bool,
    hosts: &[String],
    ports: &[u16],
) -> Result<(), String> {
    let host = host.to_lowercase();
    if user {
        return Err("an address with a name and password in it is not allowed".into());
    }
    match scheme {
        "https" if !matches!(port, "" | "443") => Err(format!(
            "this plugin didn't ask to talk to {host} on port {port}"
        )),
        "https" if !hosts.contains(&host) => {
            Err(format!("this plugin didn't ask to talk to {host}"))
        }
        "https" => Ok(()),
        "http" if host != "127.0.0.1" && host != "localhost" => Err(format!(
            "this plugin may only use plain http to a program on this computer, not {host}"
        )),
        "http" => {
            let port: i64 = match port {
                "" => 80,
                p => p.parse().map_err(|_| "that port is not a number")?,
            };
            if u16::try_from(port).is_ok_and(|p| ports.contains(&p)) {
                Ok(())
            } else {
                Err(format!(
                    "this plugin didn't ask to talk to a program on port {port}"
                ))
            }
        }
        _ => Err(format!(
            "this plugin can only use https (or http to this computer), not {}",
            quote(scheme)
        )),
    }
}

/// An IPv4 address written as IPv6 counts as the IPv4 one.
fn address(ip: &str) -> Option<IpAddr> {
    // A zone ("%eth0") says which network card, not which address.
    let ip = ip.split_once('%').map_or(ip, |(ip, _)| ip);
    ip.parse::<IpAddr>().ok().map(|ip| ip.to_canonical())
}

/// A host name may not lead to an address on this computer or a private network, unless the plugin declared that port
/// on this computer. ports holds the declared ones.
pub fn dial(ip: &str, port: u16, ports: &[u16]) -> Result<(), String> {
    let Some(ip) = address(ip) else { return Ok(()) };
    if ip.is_loopback() {
        return if ports.contains(&port) {
            Ok(())
        } else {
            Err("that address is on this computer, and the plugin didn't ask for it".into())
        };
    }
    let private = match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local(),
    };
    if private || ip.is_unspecified() || ip.is_multicast() {
        return Err("that address is on a private network, and plugins may not use those".into());
    }
    Ok(())
}

fn is_loopback_host(host: &str) -> bool {
    host == "localhost" || !host.contains('%') && address(host).is_some_and(|ip| ip.is_loopback())
}

/// The store reads over https (http only on this computer in a test) from the hosts it names.
pub fn store_address(
    scheme: &str,
    host: &str,
    name: &str,
    user: bool,
    allow_http: bool,
    hosts: &[String],
) -> Result<(), String> {
    if !(scheme == "https" || scheme == "http" && allow_http && is_loopback_host(name)) {
        return Err("the store only uses secure (https) addresses".into());
    }
    let host = host.to_lowercase();
    if user || !hosts.iter().any(|h| h.to_lowercase() == host) {
        return Err(format!(
            "the store does not use {name}, so OpenGlossa did not go there"
        ));
    }
    Ok(())
}

/// A typed address of a program on this computer, as plugins use it. The error is "address" when it is not an address
/// with a port, and "local" when it is somewhere else.
pub fn loopback(host: &str, port: &str) -> Result<(String, Option<u16>), &'static str> {
    let host = host.to_lowercase();
    let digits = port.strip_prefix('+').unwrap_or(port);
    let port = digits
        .parse::<u16>()
        .ok()
        .filter(|p| *p > 0)
        .ok_or("address")?;
    if host.is_empty() {
        return Err("address");
    }
    if !is_loopback_host(&host) {
        return Err("local");
    }
    // Every loopback address is this computer; plugins use plain 127.0.0.1.
    let host = if host == "localhost" {
        host
    } else {
        "127.0.0.1".into()
    };
    Ok((format!("{host}:{port}"), Some(port)))
}

const METHODS: &[&str] = &["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"];

/// The method as it is sent, and the names of the plugin's headers that are sent with it. OpenGlossa sets the others.
pub fn request_head(
    method: &str,
    headers: &BTreeMap<String, String>,
) -> Result<(String, Vec<String>), String> {
    let sent = if method.is_empty() {
        "GET".to_string()
    } else {
        method.to_uppercase()
    };
    if !METHODS.contains(&sent.as_str()) {
        return Err(format!(
            "{} is not a request method OpenGlossa allows",
            quote(method)
        ));
    }
    let mut keep = Vec::new();
    for (name, value) in headers {
        let lower = name.to_lowercase();
        if matches!(
            lower.as_str(),
            "host" | "user-agent" | "content-length" | "connection" | "transfer-encoding"
        ) {
            continue;
        }
        if name.contains(['\r', '\n']) || value.contains(['\r', '\n']) {
            return Err("a header has a line break in it".into());
        }
        keep.push(name.clone());
    }
    Ok((sent, keep))
}

/// When a 429 names no time: the limit is usually per minute.
const DEFAULT_WAIT: u64 = 60;
/// How much of a 403 reply is read to see whether it is a rate limit. A bigger one is something else.
const MAX_LIMIT_BODY: usize = 64 << 10;

/// The seconds a reply asks the caller to wait: a 429, a 503 with a Retry-After, or a 403 whose JSON says the rate
/// limit was reached (Google Drive answers that way). Any other 403 (no permission, a full Drive) is not a request to
/// wait.
pub fn limit_reply(status: i64, retry_after: Option<&str>, body: &str) -> Option<u64> {
    let slow = match status {
        429 => true,
        503 => retry_after.is_some(),
        403 => rate_limit(body),
        _ => false,
    };
    slow.then(|| {
        retry_after
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(DEFAULT_WAIT)
    })
}

fn rate_limit(body: &str) -> bool {
    if body.len() > MAX_LIMIT_BODY {
        return false;
    }
    let Ok(reply) = serde_json::from_str::<serde_json::Value>(body) else {
        return false;
    };
    let error = &reply["error"];
    error["status"] == "RESOURCE_EXHAUSTED"
        || error["errors"].as_array().is_some_and(|list| {
            list.iter().any(|x| {
                x["reason"] == "rateLimitExceeded" || x["reason"] == "userRateLimitExceeded"
            })
        })
}
