//! Whole commands that run in the core. The Go app (internal/corecmd) still registers them, describes
//! their parameters and opens the transaction; what they do is here. A request is
//! {"name": ..., "params": ..., "context": ...}; the reply is {"ok": ..., "hlc": ...} or
//! {"err": ..., "code": ...}.

mod highlights;
mod library;
mod lists;
mod plan;
pub(crate) mod reference;
mod tx;

use crate::store::sql::Conn;
use rusqlite::ffi::sqlite3;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::ffi::{CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
pub use tx::Tx;

/// A failure a command reports. An empty code is a fault rather than an answer to the caller.
#[derive(Debug)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Error { code: "", message }
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::from(e.to_string())
    }
}

pub fn bad_params(message: impl Into<String>) -> Error {
    Error {
        code: "bad_params",
        message: message.into(),
    }
}

pub fn not_found(message: impl Into<String>) -> Error {
    Error {
        code: "not_found",
        message: message.into(),
    }
}

pub type Res<T = Json> = Result<T, Error>;

/// What the app knows and the core does not.
#[derive(Deserialize)]
pub struct Context {
    pub device: String,
    /// The command ID as the history records it.
    pub command: String,
    pub now: i64,
    /// A clock value later than any used before; history entries continue from it.
    pub hlc: String,
    /// When the next soft delete happens.
    pub deleted: i64,
}

#[derive(Deserialize)]
struct Request {
    name: String,
    #[serde(default)]
    params: Json,
    context: Context,
}

/// Writes whole numbers as Go does, 1 and not 1.0.
struct AsGo;

impl serde_json::ser::Formatter for AsGo {
    fn write_f64<W: ?Sized + std::io::Write>(&mut self, w: &mut W, v: f64) -> std::io::Result<()> {
        if v.fract() == 0.0 && v.abs() < 1e18 {
            write!(w, "{v:.0}")
        } else {
            write!(w, "{v}")
        }
    }
}

/// JSON as it is stored, spelled as the Go app spelled it, so rewriting a value that has not
/// changed does not make a history entry.
pub fn stored<T: Serialize>(v: &T) -> Res<String> {
    let mut out = Vec::new();
    v.serialize(&mut serde_json::Serializer::with_formatter(&mut out, AsGo))?;
    Ok(String::from_utf8_lossy(&out)
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029"))
}

pub fn params<T: DeserializeOwned>(p: Json) -> Res<T> {
    serde_json::from_value(p).map_err(|e| bad_params(e.to_string()))
}

fn dispatch(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name.split_once('.').map_or(name, |(area, _)| area) {
        "plan" => plan::run(tx, name, p),
        "list" => lists::run(tx, name, p),
        "highlight" | "ink" => highlights::run(tx, name, p),
        "library" | "collection" | "facet" => library::run(tx, name, p),
        "reader" => crate::reader::run(name, p),
        "licence" => crate::licence::run(name, p),
        "meta" => crate::bookmeta::run(name, p),
        _ => Err(format!("core: no command {name}").into()),
    }
}

/// Runs one command on db. Nothing here begins or commits.
pub fn call(db: *mut sqlite3, request: &[u8]) -> String {
    let run = || -> (Res, Option<String>) {
        let request: Request = match serde_json::from_slice(request) {
            Ok(r) => r,
            Err(e) => return (Err(e.into()), None),
        };
        let mut tx = Tx::new(Conn(db), request.context);
        let out = dispatch(&mut tx, &request.name, request.params);
        (out, tx.last_stamp())
    };
    let reply = match catch_unwind(AssertUnwindSafe(run)) {
        Ok((Ok(v), hlc)) => json!({"ok": v, "hlc": hlc}),
        Ok((Err(e), _)) => json!({"err": e.message, "code": e.code}),
        Err(_) => json!({"err": "the command stopped unexpectedly", "code": ""}),
    };
    reply.to_string()
}

/// # Safety
/// db is from gc_db_open, or null; request points to len bytes. The reply is freed with gc_free.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_command(
    db: *mut crate::db::Db,
    request: *const u8,
    len: usize,
) -> *mut c_char {
    let request = unsafe { std::slice::from_raw_parts(request, len) };
    // A command that reads nothing is given no database.
    let handle = unsafe { db.as_ref() }.map_or(std::ptr::null_mut(), |db| db.handle());
    let reply = call(handle, request);
    CString::new(reply).unwrap_or_default().into_raw()
}
