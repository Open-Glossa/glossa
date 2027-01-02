//! The rules of a plugin's sign-in (ADR 0024). Go runs the flow: it makes the random numbers, listens for the browser,
//! talks to the provider and keeps the tokens in the password store. What to make of each answer is decided here.

/// The scopes a sign-in asks for: the ones the plugin names now, or all it declared. None in the list is one that
/// was not text.
pub fn scopes(
    declared: &[String],
    asked: Option<&[Option<String>]>,
) -> Result<Vec<String>, String> {
    let Some(asked) = asked else {
        return Ok(declared.to_vec());
    };
    if asked.is_empty() {
        return Err("scopes is a list of the scopes to ask for".into());
    }
    let mut out: Vec<String> = Vec::new();
    for s in asked {
        let s = s.clone().unwrap_or_default();
        if !declared.contains(&s) {
            return Err(format!(
                "this plugin did not declare the scope {} in plugin.json",
                crate::manifest::quote(&s)
            ));
        }
        if !out.contains(&s) {
            out.push(s);
        }
    }
    Ok(out)
}

/// Signed-in requests go only over https, to the hosts the sign-in names.
pub fn signed_address(scheme: &str, host: &str, api_hosts: &[String]) -> Result<(), String> {
    if scheme == "https" && !host.is_empty() && api_hosts.contains(&host.to_lowercase()) {
        return Ok(());
    }
    Err(format!(
        "signed-in requests go only to https addresses at the hosts the sign-in names ({})",
        api_hosts.join(", ")
    ))
}

/// An error code from a provider, if it is safe to show.
fn error_code(code: &str) -> Option<&str> {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"_.-".contains(&b);
    (1..=40)
        .contains(&code.len())
        .then_some(code)
        .filter(|c| c.bytes().all(plain))
}

/// What the browser came back with: Ok when there is a code to trade, else the reason there is none.
pub fn callback(error: &str, code: &str) -> Result<(), String> {
    if !error.is_empty() {
        return Err(error_code(error).unwrap_or("error").into());
    }
    if code.is_empty() || code.len() > 4096 {
        return Err("no_code".into());
    }
    Ok(())
}

/// Why a token endpoint's answer cannot be used.
#[derive(Debug, PartialEq)]
pub enum Refused {
    /// The refresh token or code is no good any more.
    Spent,
    /// The provider said no, with this code.
    No(String),
    Unreadable,
}

pub fn token_reply(
    ok: bool,
    status: i64,
    error: &str,
    access: &str,
    kind: &str,
) -> Result<(), Refused> {
    if !ok || !error.is_empty() {
        return Err(match error_code(error) {
            Some("invalid_grant") => Refused::Spent,
            Some(code) => Refused::No(code.into()),
            None => Refused::No(format!("status {status}")),
        });
    }
    if access.is_empty() || !kind.is_empty() && !kind.eq_ignore_ascii_case("bearer") {
        return Err(Refused::Unreadable);
    }
    Ok(())
}

/// How long an access token lasts, in milliseconds. A provider that does not say: an hour, and a 401 refreshes
/// sooner.
pub fn lifetime_ms(expires_in: i64) -> i64 {
    if expires_in <= 0 {
        3600 * 1000
    } else {
        expires_in.saturating_mul(1000)
    }
}

/// What to do for a request that needs the access token. stale is set when a request has just failed with the one that
/// was sent, and same when that is still the one kept.
pub fn bearer(
    expires_at: i64,
    now: i64,
    stale: bool,
    same: bool,
    can_refresh: bool,
) -> &'static str {
    // A minute's margin, so it does not run out on the way.
    let good = if stale {
        !same
    } else {
        expires_at.saturating_sub(60_000) > now
    };
    match (good, can_refresh) {
        (true, _) => "use",
        (false, true) => "refresh",
        (false, false) => "expired",
    }
}

/// Text as it goes in a query or a form: a space is "+", and anything but letters, digits and -_.~ is escaped.
fn escape(s: &[u8], out: &mut String) {
    for &b in s {
        match b {
            b' ' => out.push('+'),
            b if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) => out.push(b.into()),
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
}

type Pairs = std::collections::BTreeMap<Vec<u8>, Vec<Vec<u8>>>;

fn set(pairs: &mut Pairs, key: &str, value: &str) {
    pairs.insert(key.into(), vec![value.into()]);
}

/// Names in order, each with its values.
fn encode(pairs: &Pairs) -> String {
    let mut out = String::new();
    for (key, values) in pairs {
        for value in values {
            if !out.is_empty() {
                out.push('&');
            }
            escape(key, &mut out);
            out.push('=');
            escape(value, &mut out);
        }
    }
    out
}

/// One name or value of a query as written, or None when its escapes are broken.
fn unescape(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len());
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'+' => b' ',
            b'%' => {
                let mut digit = || char::from(bytes.next()?).to_digit(16);
                let high = digit()?;
                (high * 16 + digit()?) as u8
            }
            b => b,
        });
    }
    Some(out)
}

/// The query of the page the browser is opened at: what the provider's address already asks, and the sign-in's.
pub fn authorize_query(
    existing: &str,
    client_id: &str,
    redirect: &str,
    state: &str,
    challenge: &str,
    scopes: &[String],
    offline: bool,
) -> String {
    let mut pairs = Pairs::new();
    // A part with a ";" or a broken escape is left out.
    for part in existing
        .split('&')
        .filter(|p| !p.is_empty() && !p.contains(';'))
    {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        if let (Some(key), Some(value)) = (unescape(key), unescape(value)) {
            pairs.entry(key).or_default().push(value);
        }
    }
    set(&mut pairs, "response_type", "code");
    set(&mut pairs, "client_id", client_id);
    set(&mut pairs, "redirect_uri", redirect);
    set(&mut pairs, "scope", &scopes.join(" "));
    set(&mut pairs, "state", state);
    set(&mut pairs, "code_challenge", challenge);
    set(&mut pairs, "code_challenge_method", "S256");
    if offline {
        set(&mut pairs, "access_type", "offline");
        set(&mut pairs, "prompt", "consent");
    }
    encode(&pairs)
}

/// A form for a token or revoke address. A client secret is sent only when there is one.
pub fn form(fields: &[(&str, &str)]) -> String {
    let mut pairs = Pairs::new();
    for (key, value) in fields {
        if !value.is_empty() || *key != "client_secret" {
            set(&mut pairs, key, value);
        }
    }
    encode(&pairs)
}

/// The sign-in to keep after a token address answered: what it said, over what was kept. asked is the scopes of a
/// new sign-in, which stand when the answer names none.
pub fn kept(
    old: &serde_json::Value,
    reply: &serde_json::Value,
    asked: &[String],
    expires_at: i64,
    client_id: &str,
) -> serde_json::Value {
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    let mut out = if old.is_object() {
        old.clone()
    } else {
        serde_json::json!({})
    };
    out["a"] = text(&reply["access_token"]).into();
    out["e"] = expires_at.into();
    if !text(&reply["refresh_token"]).is_empty() {
        out["r"] = reply["refresh_token"].clone();
    }
    let granted: Vec<String> = text(&reply["scope"])
        .split_whitespace()
        .map(String::from)
        .collect();
    if !granted.is_empty() {
        out["s"] = granted.into();
    } else if !old.is_object() {
        out["s"] = asked.into();
    }
    if !client_id.is_empty() {
        out["c"] = client_id.into();
    }
    out
}

/// What a plugin is told about a kept sign-in.
pub fn status(blob: &serde_json::Value, now: i64) -> serde_json::Value {
    let expires_at = blob["e"].as_i64().unwrap_or(0);
    let refresh = blob["r"].as_str().is_some_and(|r| !r.is_empty());
    let scopes = blob["s"].as_array().cloned().unwrap_or_default();
    serde_json::json!({"signedIn": refresh || expires_at > now, "scopes": scopes, "expiresAt": expires_at})
}

/// The calls about a sign-in's addresses and what is kept, by name.
pub fn run(name: &str, args: &[serde_json::Value]) -> Option<serde_json::Value> {
    let none = serde_json::Value::Null;
    let arg = |i: usize| args.get(i).unwrap_or(&none);
    let text = |i: usize| arg(i).as_str().unwrap_or_default();
    let list = |i: usize| -> Vec<String> {
        arg(i)
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(String::from))
            .collect()
    };
    Some(match name {
        "auth.authorizeQuery" => authorize_query(
            text(0),
            text(1),
            text(2),
            text(3),
            text(4),
            &list(5),
            arg(6) == true,
        )
        .into(),
        "auth.codeForm" => form(&[
            ("grant_type", "authorization_code"),
            ("code", text(0)),
            ("redirect_uri", text(1)),
            ("client_id", text(2)),
            ("code_verifier", text(3)),
            ("client_secret", text(4)),
        ])
        .into(),
        "auth.refreshForm" => form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", text(0)),
            ("client_id", text(1)),
            ("client_secret", text(2)),
        ])
        .into(),
        "auth.revokeForm" => form(&[("token", text(0))]).into(),
        "auth.kept" => kept(
            arg(0),
            arg(1),
            &list(2),
            arg(3).as_i64().unwrap_or(0),
            text(4),
        ),
        "auth.status" => status(arg(0), arg(1).as_i64().unwrap_or(0)),
        _ => return None,
    })
}
