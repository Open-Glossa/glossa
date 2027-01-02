//! What is wrong with a plugin's code that loading it does not show: handlers its manifest needs and its code does
//! not register, and calls to parts of glossa that do not exist. Go loads the code and says what it registered.

use regex::Regex;
use serde_json::{Value as Json, json};
use std::sync::LazyLock;

/// A handler the manifest needs, and why.
fn needed(manifest: &Json) -> Json {
    let list = |v: &Json| v.as_array().cloned().unwrap_or_default();
    let text = |v: &Json| v.as_str().unwrap_or_default().to_string();
    let permissions: Vec<String> = list(&manifest["permissions"]).iter().map(&text).collect();
    let mut out = vec![];
    let mut add = |name: &str, why: &str| out.push(json!({"name": name, "why": why}));
    if list(&manifest["menus"])
        .iter()
        .any(|m| text(&m["action"]).is_empty())
    {
        add("menu", "plugin.json declares menu entries");
    }
    if !list(&manifest["commands"]).is_empty() {
        add("command", "plugin.json declares commands");
    }
    if list(&manifest["settings"]["buttons"])
        .iter()
        .any(|b| text(&b["action"]).is_empty())
    {
        add("button", "plugin.json declares buttons");
    }
    if permissions.iter().any(|p| p.starts_with("audio:")) {
        add("audio", "plugin.json asks to add recordings");
    }
    if permissions.iter().any(|p| p == "lectionary") {
        add("lectionary", "plugin.json asks to show appointed readings");
    }
    if permissions.iter().any(|p| p == "sync") {
        add("sync", "it asks for the sync permission");
    }
    if manifest["kind"] == "sync" {
        for name in ["list", "read", "create", "replace", "remove", "removeAll"] {
            add(name, "a sync plugin keeps OpenGlossa's files through it");
        }
    }
    out.into()
}

/// Comments and the inside of quoted text become spaces; everything else is kept.
fn blank_text_and_comments(s: &str) -> String {
    let mut b = s.as_bytes().to_vec();
    let blank = |b: &mut [u8], from: usize, to: usize| {
        let to = to.min(b.len());
        for c in b.iter_mut().take(to).skip(from) {
            if *c != b'\n' {
                *c = b' ';
            }
        }
    };
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let next = b.get(i + 1).copied();
        if c == b'/' && next == Some(b'/') {
            let end = b[i..]
                .iter()
                .position(|c| *c == b'\n')
                .map_or(b.len(), |n| i + n);
            blank(&mut b, i, end);
            i = end;
        } else if c == b'/' && next == Some(b'*') {
            let end = b[i + 2..]
                .windows(2)
                .position(|w| w == b"*/")
                .map_or(b.len(), |n| i + 2 + n + 2);
            blank(&mut b, i, end);
            i = end;
        } else if matches!(c, b'"' | b'\'' | b'`') {
            let mut j = i + 1;
            while j < b.len() && b[j] != c {
                if b[j] == b'\\' {
                    j += 1;
                } else if c != b'`' && b[j] == b'\n' {
                    break;
                }
                j += 1;
            }
            blank(&mut b, i + 1, j);
            i = j + 1;
        } else {
            i += 1;
        }
    }
    String::from_utf8_lossy(&b).into_owned()
}

static CALL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?:^|[^A-Za-z0-9_$.])glossa\.([A-Za-z_$][A-Za-z0-9_$]*)(?:\.([A-Za-z_$][A-Za-z0-9_$]*))?",
    )
    .ok()
});

/// Uses of glossa.x and glossa.x.y that glossa does not have. shape is each part of glossa with the names inside it.
fn unknown_calls(code: &str, shape: &Json) -> Vec<String> {
    let (Some(shape), Some(call)) = (shape.as_object(), CALL.as_ref()) else {
        return vec![];
    };
    if shape.is_empty() {
        return vec![];
    }
    let code = blank_text_and_comments(code);
    let mut unknown = std::collections::BTreeSet::new();
    for m in call.captures_iter(&code) {
        let part = m.get(1).map_or("", |m| m.as_str());
        let name = m.get(2).map_or("", |m| m.as_str());
        let mut full = format!("glossa.{part}");
        if let Some(inner) = shape.get(part) {
            let inner = inner.as_array().map(Vec::as_slice).unwrap_or_default();
            if name.is_empty() || inner.is_empty() || inner.iter().any(|n| n == name) {
                continue;
            }
            full = format!("{full}.{name}");
        }
        unknown.insert(full);
    }
    let mut out: Vec<String> = unknown
        .into_iter()
        .map(|c| {
            format!(
                "The code calls {c}, which does not exist. See glossa.d.ts for what glossa has."
            )
        })
        .collect();
    out.sort();
    out
}

/// The calls about checking a plugin, by name.
pub fn run(name: &str, args: &[Json]) -> Option<Json> {
    let arg = |i: usize| args.get(i).unwrap_or(&Json::Null);
    match name {
        "lint.needed" => Some(needed(arg(0))),
        "lint.calls" => Some(unknown_calls(arg(0).as_str().unwrap_or_default(), arg(1)).into()),
        _ => None,
    }
}
