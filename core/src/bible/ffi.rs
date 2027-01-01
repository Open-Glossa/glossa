//! The C interface for Bibles (internal/bible/biblecore). Replies are JSON,
//! {"ok": ...} or {"err": "..."}, freed with gc_free.
use super::{import, sword};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json, to_value};
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn reply<T: Serialize>(f: impl FnOnce() -> Result<T, String>) -> *mut c_char {
    let v = match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => json!({"ok": v}),
        Ok(Err(e)) => json!({"err": e}),
        Err(_) => json!({"err": "reading the Bible stopped unexpectedly"}),
    };
    // JSON escapes NUL, so this cannot fail.
    CString::new(v.to_string()).unwrap_or_default().into_raw()
}

/// One request, named by its "op".
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    /// Reads source files into one set of verses.
    Import {
        files: Vec<String>,
        /// osis, usfm or usx; empty to detect from each file.
        format: String,
    },
    SwordCheck(sword::Module),
    SwordWalk(sword::Module),
    SwordDict(sword::DictModule),
    SwordEnglishMap { versification: String },
}

fn run(request: &[u8]) -> Result<Value, String> {
    let value = |r: Result<Value, serde_json::Error>| r.map_err(|e| e.to_string());
    match serde_json::from_slice(request).map_err(|e| e.to_string())? {
        Request::Import { files, format } => value(to_value(import::files(&files, &format)?)),
        Request::SwordCheck(m) => value(to_value(sword::check(&m)?)),
        Request::SwordWalk(m) => value(to_value(sword::walk(&m)?)),
        Request::SwordDict(m) => value(to_value(sword::walk_dict(&m)?)),
        Request::SwordEnglishMap { versification } => {
            value(to_value(sword::english_map(&versification)?))
        }
    }
}

/// Runs one Bible request.
///
/// # Safety
/// request is a C string that outlives the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_bible(request: *const c_char) -> *mut c_char {
    // SAFETY: the caller's promise above.
    reply(|| run(unsafe { CStr::from_ptr(request) }.to_bytes()))
}
