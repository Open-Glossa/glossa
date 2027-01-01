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
