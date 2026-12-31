use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub type Res<T> = Result<T, Error>;

/// A command failure, in the shape the screens already read.
#[derive(Debug)]
pub struct Error { pub code: &'static str, pub message: String }

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self { Error { code, message: message.into() } }
}
impl<E: std::error::Error> From<E> for Error {
    fn from(e: E) -> Self { Error::new("internal", e.to_string()) }
}

pub fn now() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64 }

/// A ULID, as internal/store makes them.
pub fn new_id() -> String {
    const A: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let n: u128 = ((now() as u128) << 80) | (rand::random::<u128>() >> 48);
    (0..26).map(|i| A[((n >> (125 - 5 * i)) & 31) as usize] as char).collect()
}

/// The hybrid logical clock that orders changes across devices.
pub struct Clock { pub device: String, last: Mutex<(i64, u32)> }

impl Clock {
    pub fn new(device: String) -> Self { Clock { device, last: Mutex::new((0, 0)) } }
    pub fn now(&self) -> String {
        let mut l = self.last.lock().unwrap();
        let t = now();
        if t > l.0 { *l = (t, 0) } else { l.1 += 1 }
        format!("{:013}.{:05}.{}", l.0, l.1, self.device)
    }
}

pub fn json_list(ids: &[String]) -> String { serde_json::to_string(ids).unwrap() }

/// Runs of white space become one space, ends trimmed.
pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for w in s.split_ascii_whitespace() {
        if !out.is_empty() { out.push(' ') }
        out.push_str(w);
    }
    out
}
