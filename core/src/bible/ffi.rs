//! The C interface for Bibles (internal/bible/core_cgo.go and core_js.go). Replies are JSON,
//! {"ok": ...} or {"err": "..."}, freed with gc_free.
use super::import;
use serde::{Deserialize, Serialize};
use serde_json::json;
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

#[derive(Deserialize)]
struct Request {
    files: Vec<String>,
    /// osis, usfm or usx; empty to detect from each file.
    format: String,
}

/// Reads source files into one set of verses.
///
/// # Safety
/// request is a C string that outlives the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_bible_import(request: *const c_char) -> *mut c_char {
    reply(|| {
        // SAFETY: the caller's promise above.
        let request = unsafe { CStr::from_ptr(request) }.to_bytes();
        let r: Request = serde_json::from_slice(request).map_err(|e| e.to_string())?;
        import::files(&r.files, &r.format)
    })
}
