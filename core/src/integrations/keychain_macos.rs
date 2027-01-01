//! The macOS Keychain, through /usr/bin/security as go-keyring used it. It must stay that tool:
//! the Keychain lets the program that saved an entry read it, and asks the person about any other.

use base64::{Engine, engine::general_purpose::STANDARD};
use std::io::Write;
use std::process::{Command, Stdio};

const SECURITY: &str = "/usr/bin/security";
const HEX: &str = "go-keyring-encoded:";
const BASE64: &str = "go-keyring-base64:";

fn run(args: &[&str]) -> Result<Option<String>, String> {
    let out = Command::new(SECURITY)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(Some(String::from_utf8_lossy(&out.stdout).into_owned()));
    }
    if String::from_utf8_lossy(&out.stderr).contains("could not be found") {
        return Ok(None);
    }
    Err(format!("security: {}", out.status))
}

fn decode(stored: &str) -> Result<String, String> {
    let s = stored.trim();
    let bytes = if let Some(hex) = s.strip_prefix(HEX) {
        (0..hex.len())
            .step_by(2)
            .map(|i| {
                hex.get(i..i + 2)
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
            })
            .collect::<Option<Vec<u8>>>()
            .ok_or("the saved secret is damaged")?
    } else if let Some(b) = s.strip_prefix(BASE64) {
        STANDARD.decode(b).map_err(|e| e.to_string())?
    } else {
        return Ok(s.to_string());
    };
    String::from_utf8(bytes).map_err(|_| "the saved secret is not text".into())
}

pub fn get(service: &str, name: &str) -> Result<Option<String>, String> {
    run(&["find-generic-password", "-s", service, "-wa", name])?
        .map(|s| decode(&s))
        .transpose()
}

/// A word for `security -i`'s command line.
fn quote(s: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c);
    if !s.is_empty() && s.chars().all(plain) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\"'\"'"))
    }
}

pub fn set(service: &str, name: &str, value: &str) -> Result<(), String> {
    // Encoded, because the tool gives back anything but plain ASCII in another form.
    let value = format!("{BASE64}{}", STANDARD.encode(value));
    let line = format!(
        "add-generic-password -U -s {} -a {} -w {}\n",
        quote(service),
        quote(name),
        quote(&value)
    );
    if line.len() > 4096 {
        return Err("data passed to Set was too big".into());
    }
    // On standard input, so the secret is not in the list of running programs.
    let mut child = Command::new(SECURITY)
        .arg("-i")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut input) = child.stdin.take() {
        input
            .write_all(line.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("security: {status}"));
    }
    Ok(())
}

pub fn delete(service: &str, name: &str) -> Result<(), String> {
    run(&["delete-generic-password", "-s", service, "-a", name])?;
    Ok(())
}
