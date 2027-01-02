//! JSON written as Go's encoding/json wrote it, so that an export reads the same whichever program
//! made it: object keys of a map in order, <, > and & escaped, numbers and indentation as Go's.

use crate::store::{Val, base64};
use std::collections::BTreeMap;

/// A quoted string.
pub fn string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// A number as Go writes a float64: plain between 1e-6 and 1e21, otherwise with an exponent.
fn float(f: f64) -> String {
    if f != 0.0 && (f.abs() < 1e-6 || f.abs() >= 1e21) {
        exponent(f)
    } else {
        format!("{f}")
    }
}

/// 1e+21 and 1e-7.
fn exponent(f: f64) -> String {
    let s = format!("{f:e}");
    match s.split_once('e') {
        Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
        _ => s,
    }
}

/// A database value as JSON; text that holds bytes is text.
pub fn value(v: &Val) -> String {
    match v {
        Val::Null => "null".into(),
        Val::Int(i) => i.to_string(),
        Val::Real(f) => float(*f),
        Val::Text(s) => string(s),
        Val::Blob(b) => string(&String::from_utf8_lossy(b)),
    }
}

/// A database value as text (Go's fmt.Sprint).
pub fn sprint(v: &Val) -> String {
    match v {
        Val::Null => "<nil>".into(),
        Val::Int(i) => i.to_string(),
        Val::Real(f) if *f != 0.0 && (f.abs() < 1e-4 || f.abs() >= 1e21) => exponent(*f),
        Val::Real(f) => format!("{f}"),
        Val::Text(s) => s.clone(),
        Val::Blob(b) if b.is_empty() => String::new(),
        Val::Blob(b) => base64(b),
    }
}

/// An object of already written values, as a Go map: keys in order.
pub fn map(entries: &BTreeMap<String, String>) -> String {
    object(entries.iter().map(|(k, v)| (k.as_str(), v.as_str())))
}

/// An object of already written values, in the order given, as a Go struct.
pub fn object<'a>(fields: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let all: Vec<String> = fields
        .into_iter()
        .map(|(k, v)| format!("{}:{v}", string(k)))
        .collect();
    format!("{{{}}}", all.join(","))
}

pub fn array(items: &[String]) -> String {
    format!("[{}]", items.join(","))
}

/// Takes the space between tokens out of valid JSON, and nothing else.
pub fn compact(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let (mut inside, mut escaped) = (false, false);
    for c in s.chars() {
        if inside {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                inside = false;
            }
        } else if !matches!(c, ' ' | '\t' | '\n' | '\r') {
            inside = c == '"';
            out.push(c);
        }
    }
    out
}

/// The characters Go escapes that only ever stand inside strings.
pub fn escape(s: &str) -> String {
    s.replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// Compact JSON laid out with two spaces, as json.MarshalIndent does.
pub fn indent(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    let (mut inside, mut escaped, mut depth) = (false, false, 0usize);
    let line = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n("  ", depth));
    };
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if inside {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                inside = false;
            }
            continue;
        }
        match c {
            '"' => {
                inside = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                let close = if c == '{' { '}' } else { ']' };
                if chars.peek() == Some(&close) {
                    out.extend(chars.next());
                } else {
                    depth += 1;
                    line(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                line(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                line(&mut out, depth);
            }
            ':' => out.push_str(": "),
            _ => out.push(c),
        }
    }
    out
}

/// A whole file of JSON: indented, with a newline at the end.
pub fn file(compacted: &str) -> Vec<u8> {
    let mut out = indent(&escape(compacted));
    out.push('\n');
    out.into_bytes()
}
