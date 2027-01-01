//! A column's value, and its three forms: in SQLite, in the history and on the wire from Go.

use serde_json::{Map, Number, Value as Json, json};

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &x)| n | (x as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= c.len() {
                out.push(BASE64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub(crate) fn unbase64(s: &str) -> Vec<u8> {
    let (mut n, mut bits, mut out) = (0u32, 0, Vec::new());
    for c in s.bytes() {
        let Some(v) = BASE64.iter().position(|&b| b == c) else {
            continue;
        };
        n = n << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
        }
    }
    out
}

impl Val {
    /// The form written to the history.
    pub fn json(&self) -> Json {
        match self {
            Val::Null => Json::Null,
            Val::Int(i) => Json::from(*i),
            // A whole number has no decimal point, as Go writes it.
            Val::Real(f) if f.fract() == 0.0 && f.abs() < 1e21 && f.abs() <= i64::MAX as f64 => {
                Json::from(*f as i64)
            }
            Val::Real(f) => Number::from_f64(*f).map_or(Json::Null, Json::Number),
            Val::Text(s) => Json::String(s.clone()),
            Val::Blob(b) => Json::String(base64(b)),
        }
    }

    /// Reads a value from the history.
    pub fn from_json(v: &Json) -> Val {
        match v {
            Json::Null => Val::Null,
            Json::Bool(b) => Val::Int(*b as i64),
            Json::Number(n) => match n.as_i64() {
                Some(i) => Val::Int(i),
                None => Val::Real(n.as_f64().unwrap_or(0.0)),
            },
            Json::String(s) => Val::Text(s.clone()),
            other => Val::Text(other.to_string()),
        }
    }

    /// On the wire a real is {"f": n} and a blob {"b": base64}, so that both arrive as they are.
    pub fn from_wire(v: &Json) -> Val {
        if let Some(f) = v.get("f") {
            return Val::Real(f.as_f64().unwrap_or(0.0));
        }
        if let Some(Json::String(b)) = v.get("b") {
            return Val::Blob(unbase64(b));
        }
        Val::from_json(v)
    }

    pub fn wire(&self) -> Json {
        match self {
            Val::Real(f) => json!({"f": f}),
            Val::Blob(b) => json!({"b": base64(b)}),
            v => v.json(),
        }
    }

    /// Whether the history would write both the same way.
    pub fn same(&self, other: &Val) -> bool {
        self.json() == other.json()
    }
}

/// JSON text as the history has it. Go wrote these characters as escapes, and a history that two
/// versions write should not differ in how it spells the same text.
pub fn text(v: &Json) -> String {
    // They only ever appear inside strings, where the escape means the same.
    v.to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// Columns and their values, in column name order.
#[derive(Clone, Default, Debug)]
pub struct Row(pub Vec<(String, Val)>);

impl Row {
    pub fn get(&self, column: &str) -> Option<&Val> {
        self.0.iter().find(|(c, _)| c == column).map(|(_, v)| v)
    }

    pub fn value(&self, column: &str) -> Val {
        self.get(column).cloned().unwrap_or(Val::Null)
    }

    pub fn set(&mut self, column: &str, v: Val) {
        match self.0.binary_search_by(|(c, _)| c.as_str().cmp(column)) {
            Ok(i) => self.0[i].1 = v,
            Err(i) => self.0.insert(i, (column.to_string(), v)),
        }
    }

    pub fn from_wire(v: &Json) -> Result<Row, String> {
        let m = v.as_object().ok_or("store: a row must be an object")?;
        let mut row = Row::default();
        for (c, v) in m {
            row.set(c, Val::from_wire(v));
        }
        Ok(row)
    }

    pub fn from_history(m: &Map<String, Json>) -> Row {
        let mut row = Row::default();
        for (c, v) in m {
            row.set(c, Val::from_json(v));
        }
        row
    }

    pub fn json(&self) -> Json {
        Json::Object(self.0.iter().map(|(c, v)| (c.clone(), v.json())).collect())
    }

    pub fn wire(&self) -> Json {
        Json::Object(self.0.iter().map(|(c, v)| (c.clone(), v.wire())).collect())
    }
}
