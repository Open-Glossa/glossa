//! The C interface to the book sources. As in crate::ffi, requests and replies are JSON; a reply is
//! {"ok": ...} or {"err": "...", "code": "..."}, freed with gc_free.
use super::{Call, Error, Kind, Source};
use crate::net::Cancel;
use serde::Serialize;
use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

fn text<'a>(p: *const c_char) -> &'a str {
    if p.is_null() {
        return "";
    }
    // SAFETY: Go passes NUL-terminated strings that outlive the call.
    unsafe { CStr::from_ptr(p) }.to_str().unwrap_or("")
}

fn value<T: Serialize>(v: T) -> Result<Value, Error> {
    serde_json::to_value(v).map_err(|e| e.to_string().into())
}

fn run(source: &Source, request: &str, cancel: &Cancel) -> Result<Value, Error> {
    let req: Value = serde_json::from_str(request).map_err(|e| e.to_string())?;
    let str_of = |key: &str| req[key].as_str().unwrap_or("");
    let call = || -> Result<Call, Error> {
        let mut call: Call = serde_json::from_str(request).map_err(|e| e.to_string())?;
        call.cancel = cancel;
        Ok(call)
    };
    match str_of("op") {
        "settings" => value(source.settings(req["enable"].as_bool())?),
        "items" => value(source.items(str_of("text"), req["limit"].as_i64().unwrap_or(0))?),
        "installed" => value(source.installed(str_of("id"))?),
        "refresh" => value(source.refresh(&call()?)?),
        "get" => value(source.get(
            &call()?,
            str_of("id"),
            req["preview"].as_bool().unwrap_or(false),
            Path::new(str_of("dir")),
        )?),
        op => Err(format!("unknown operation {op:?}").into()),
    }
}

/// Makes the source named "gutenberg" or "ccel", caching in dir. Null for another name.
///
/// # Safety
/// Arguments are C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_source_new(name: *const c_char, dir: *const c_char) -> *mut Source {
    match Kind::named(text(name)) {
        Some(kind) => Box::into_raw(Box::new(Source::new(kind, Path::new(text(dir))))),
        None => std::ptr::null_mut(),
    }
}

/// # Safety
/// source is from gc_source_new and not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_source_free(source: *mut Source) {
    if !source.is_null() {
        drop(unsafe { Box::from_raw(source) })
    }
}

/// Runs one operation on a source. Safe to call from several threads at once.
///
/// # Safety
/// source is from gc_source_new; request is a C string; cancel points to an int32 that lives until
/// the call returns and is only written atomically.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_source_call(
    source: *const Source,
    request: *const c_char,
    cancel: *const Cancel,
) -> *mut c_char {
    let done = catch_unwind(AssertUnwindSafe(|| {
        let source = unsafe { source.as_ref() }.ok_or("no book source".to_string())?;
        let cancel = unsafe { cancel.as_ref() }.ok_or("no cancel flag".to_string())?;
        run(source, text(request), cancel)
    }));
    let reply = match done {
        Ok(Ok(v)) => json!({"ok": v}),
        Ok(Err(e)) => json!({"err": e.message, "code": e.code}),
        Err(_) => json!({"err": "the book source stopped unexpectedly"}),
    };
    // JSON escapes NUL, so this cannot fail.
    CString::new(reply.to_string())
        .unwrap_or_default()
        .into_raw()
}
