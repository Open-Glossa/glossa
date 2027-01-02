//! The work of commands the Go app still registers and describes (internal/command): it opens the
//! transaction and calls them by name through gc_command (core/src/command), which hands on here
//! any it does not list itself.

mod backup;
mod bin;
mod cite;
mod cloudfolder;
mod connect;
mod datadir;
pub(crate) mod documents;
mod exchange;
mod folder;
mod highlights;
mod library;
mod lists;
pub(crate) mod logos;
mod notes;
mod picture;
mod plan;
mod plugins;
mod reading;
pub(crate) mod reference;
mod sync;
mod syncbooks;
mod tx;

use crate::store::sql::Conn;
pub(crate) use cite::style_task;
use rusqlite::ffi::sqlite3;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value as Json;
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
    if name == "note.turn_into" {
        return documents::run(tx, name, p);
    }
    match name.split_once('.').map_or(name, |(area, _)| area) {
        "cite" => cite::run(tx, name, p),
        "sync" => sync::run(tx, name, p),
        "syncbooks" => syncbooks::run(tx, name, p),
        "connect" => connect::run(tx, name, p),
        "plan" => plan::run(tx, name, p),
        "plugin" => plugins::run(tx, name, p),
        "reading" => reading::run(tx, name, p),
        "list" => lists::run(tx, name, p),
        "logos" => logos::run(tx, name, p),
        "document" => documents::run(tx, name, p),
        "note" => notes::run(tx, name, p),
        "highlight" | "ink" => highlights::run(tx, name, p),
        "exchange" => exchange::run(tx, name, p),
        "library" | "collection" | "facet" => library::run(tx, name, p),
        "reader" => crate::reader::run(name, p),
        "licence" => crate::licence::run(name, p),
        "meta" => crate::bookmeta::run(name, p),
        "disk" => crate::disk::run(name, p),
        #[cfg(not(target_os = "wasi"))]
        "oauth1" => crate::oauth1::run(name, p),
        "cloud" => cloudfolder::run(name, p),
        "backup" => backup::run(tx, name, p),
        _ if matches!(name, "export.data" | "import.data") => backup::run(tx, name, p),
        "folder" => folder::run(tx, name, p),
        "bin" => bin::run(tx, name, p),
        "picture" => picture::run(tx, name, p),
        "datadir" => datadir::run(name, p),
        _ => Err(format!("core: no command {name}").into()),
    }
}

/// Runs one command on db. Nothing here begins or commits. Also returns the last clock value the
/// command used.
pub fn run(db: *mut sqlite3, context: Context, name: &str, params: Json) -> (Res, Option<String>) {
    let mut tx = Tx::new(Conn(db), context);
    let out = dispatch(&mut tx, name, params);
    (out, tx.last_stamp())
}
