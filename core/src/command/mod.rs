//! Commands written in Rust (internal/command is the registry every command is used through). The
//! Go app lists them with gc_commands, registers each one beside its own, so that the app, the CLI,
//! MCP and plugins see no difference, and runs one with gc_command (internal/corecmd).
//!
//! To add commands: a module with a `pub const COMMANDS: &[Spec]`, named in AREAS.

mod atlas;
mod audio;
mod bookmatch;
mod lectionary;
mod logos;
mod password;

use rusqlite::ffi::sqlite3;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value as Json, json};
use std::cell::RefCell;
use std::ffi::{CString, c_char};

const AREAS: &[&[Spec]] = &[
    atlas::COMMANDS,
    audio::COMMANDS,
    bookmatch::COMMANDS,
    lectionary::COMMANDS,
    logos::COMMANDS,
    password::COMMANDS,
];

/// One command, as internal/command describes one.
pub struct Spec {
    /// Dotted lowercase, such as "note.create".
    pub id: &'static str,
    pub summary: &'static str,
    /// Changes anything. It then runs in a write transaction and may log changes.
    pub writes: bool,
    /// Takes a key, token or password: never offered over MCP.
    pub secret: bool,
    /// Only the interface or OpenGlossa itself uses it.
    pub internal: bool,
    /// Returns text from a book or a Bible, which MCP passes through the licence gate.
    pub text: bool,
    /// Returns text that cannot be gated: MCP refuses it.
    pub text_refused: bool,
    /// Left out of gc_commands: Go registers the command itself, with its own types and marks, and
    /// calls this one (corecmd.Call). params and result are then not read.
    pub hidden: bool,
    /// The parameters' schema (command.Schema). Go refuses unknown, missing and out-of-enum
    /// parameters by it before the command runs.
    pub params: fn() -> Json,
    /// The result's schema.
    pub result: fn() -> Json,
    pub run: fn(&Call, Json) -> Result<Json, Failure>,
}

impl Spec {
    /// A command with no mark set; set the others with `..Spec::new(..)`.
    pub const fn new(
        id: &'static str,
        summary: &'static str,
        params: fn() -> Json,
        result: fn() -> Json,
        run: fn(&Call, Json) -> Result<Json, Failure>,
    ) -> Spec {
        Spec {
            id,
            summary,
            writes: false,
            secret: false,
            internal: false,
            text: false,
            text_refused: false,
            hidden: false,
            params,
            result,
            run,
        }
    }
}

/// A command Go registers or calls itself (see Spec::hidden).
pub const fn hidden(id: &'static str, run: fn(&Call, Json) -> Result<Json, Failure>) -> Spec {
    let mut spec = Spec::new(id, "", schema, schema, run);
    spec.hidden = true;
    spec
}

fn schema() -> Json {
    Json::Null
}

/// Why a command failed: a code callers act on (command.Error) and a message for the person.
pub struct Failure {
    pub code: &'static str,
    pub message: String,
}

impl Failure {
    pub fn new(code: &'static str, message: impl Into<String>) -> Failure {
        Failure {
            code,
            message: message.into(),
        }
    }
}

/// What a command works with.
#[derive(Deserialize)]
#[allow(dead_code)] // for the Bible and library commands, which are still to come
pub struct Call {
    /// The folder holding library.db; Bible modules are in its "modules".
    #[serde(default)]
    pub data_dir: String,
    /// The connection to library.db, if a library is open. For a command that writes, Go has
    /// begun a transaction on it and commits it only if the command succeeds.
    #[serde(skip)]
    pub db: Option<*mut sqlite3>,
    /// For a command that writes: this device, the command ID to log under, and the latest value
    /// of the library's hybrid clock, which the command's changes must come after.
    #[serde(default)]
    pub device: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub clock: String,
    /// For a command that writes: the time in UTC milliseconds, and the deleted_at to give what it
    /// deletes, which no earlier deletion on this device has.
    #[serde(default)]
    pub now: i64,
    #[serde(default)]
    pub deleted: i64,
    /// The last clock value the command used, for Go's clock to move past.
    #[serde(skip)]
    pub stamped: RefCell<Option<String>>,
}

/// Reads a command's parameters; P should deny unknown fields.
pub fn params<P: DeserializeOwned>(p: Json) -> Result<P, Failure> {
    let p = if p.is_null() { json!({}) } else { p };
    serde_json::from_value(p).map_err(|e| Failure::new("bad_params", e.to_string()))
}

fn list() -> Json {
    AREAS
        .iter()
        .flat_map(|area| area.iter())
        .filter(|c| !c.hidden)
        .map(|c| {
            json!({"id": c.id, "summary": c.summary, "writes": c.writes, "secret": c.secret,
                "internal": c.internal, "text": c.text, "text_refused": c.text_refused,
                "params": (c.params)(), "result": (c.result)()})
        })
        .collect()
}

#[derive(Deserialize)]
struct Request {
    id: String,
    #[serde(default)]
    params: Json,
    #[serde(flatten)]
    call: Call,
}

fn run(db: Option<*mut sqlite3>, request: &[u8]) -> Json {
    let failed = |f: Failure| json!({"error": {"code": f.code, "message": f.message}});
    let mut r: Request = match serde_json::from_slice(request) {
        Ok(r) => r,
        Err(e) => return failed(Failure::new("failed", e.to_string())),
    };
    r.call.db = db;
    let out = match AREAS.iter().flat_map(|a| a.iter()).find(|c| c.id == r.id) {
        Some(spec) => (spec.run)(&r.call, r.params),
        None => registered_in_go(&r.call, &r.id, r.params),
    };
    match out {
        Ok(result) => json!({"ok": result, "clock": r.call.stamped.take()}),
        Err(f) => failed(f),
    }
}

/// A command the Go app registers, whose work is in core/src/commands.
fn registered_in_go(call: &Call, id: &str, params: Json) -> Result<Json, Failure> {
    let context = crate::commands::Context {
        device: call.device.clone(),
        command: call.command.clone(),
        now: call.now,
        hlc: call.clock.clone(),
        deleted: call.deleted,
    };
    let db = call.db.unwrap_or(std::ptr::null_mut());
    let (out, stamped) = crate::commands::run(db, context, id, params);
    *call.stamped.borrow_mut() = stamped;
    out.map_err(|e| Failure::new(if e.code.is_empty() { "failed" } else { e.code }, e.message))
}

fn hand_over(v: &Json) -> *mut c_char {
    // JSON text has no NUL byte: it is written as an escape.
    CString::new(v.to_string()).unwrap_or_default().into_raw()
}

/// The commands, as a JSON array. Free with gc_free.
#[unsafe(no_mangle)]
pub extern "C" fn gc_commands() -> *mut c_char {
    hand_over(&list())
}

/// Runs a command on a database connection's handle, or none. Free the reply with gc_free.
///
/// # Safety
/// db is null or from gc_db_open and not in use elsewhere; request is len bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_command(
    db: *const crate::db::Db,
    request: *const u8,
    len: usize,
) -> *mut c_char {
    let db = unsafe { db.as_ref() }.map(crate::db::Db::raw);
    let request = unsafe { std::slice::from_raw_parts(request, len) };
    let run = std::panic::AssertUnwindSafe(|| run(db, request));
    // A panic must not cross into Go, which could only crash.
    let reply = std::panic::catch_unwind(run).unwrap_or_else(
        |_| json!({"error": {"code": "failed", "message": "the command stopped unexpectedly"}}),
    );
    hand_over(&reply)
}
