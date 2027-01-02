//! The C interface to the connections. As in crate::ffi, requests and replies are JSON; a reply is
//! {"ok": ...} or {"err": "...", "code": "..."}, freed with gc_free.
use super::{Error, apibible, dbl, keychain};
use crate::net::Cancel;
use serde::Deserialize;
use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// What lasts between calls: the API.Bible cache of one registry of commands.
#[derive(Default)]
pub struct Connections {
    apibible: apibible::Cache,
}

#[derive(Deserialize)]
#[serde(tag = "service", rename_all = "snake_case")]
enum Request {
    Apibible {
        client: apibible::Client,
        request: apibible::Request,
    },
    /// The number of cached API.Bible replies, after emptying the cache if asked.
    ApibibleCache {
        #[serde(default)]
        clear: bool,
    },
    Dbl {
        client: dbl::Client,
        request: dbl::Request,
    },
    /// get, set or delete a secret. legacy, if set, is also read and deleted from.
    Keychain {
        op: String,
        keychain: String,
        #[serde(default)]
        legacy: String,
        name: String,
        #[serde(default)]
        value: String,
    },
}

fn run(state: &Connections, request: &str, cancel: &Cancel) -> Result<Value, Error> {
    let request: Request = serde_json::from_str(request).map_err(|e| e.to_string())?;
    match request {
        Request::Apibible { client, request } => {
            apibible::run(&client, &state.apibible, cancel, request)
        }
        Request::ApibibleCache { clear } => {
            if clear {
                state.apibible.clear();
            }
            Ok(json!(state.apibible.len()))
        }
        Request::Dbl { client, request } => dbl::run(&client, cancel, request),
        Request::Keychain {
            op,
            keychain: service,
            legacy,
            name,
            value,
        } => match op.as_str() {
            // null: nothing is stored under the name.
            "get" => Ok(json!(keychain::get_migrating(&service, &legacy, &name)?)),
            "set" => Ok(json!(keychain::set(&service, &name, &value)?)),
            "delete" => Ok(json!(keychain::delete_migrating(&service, &legacy, &name)?)),
            op => Err(format!("unknown operation {op:?}").into()),
        },
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gc_connections_new() -> *mut Connections {
    Box::into_raw(Box::default())
}

/// # Safety
/// p is from gc_connections_new and not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_connections_free(p: *mut Connections) {
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) })
    }
}

/// Runs one request. Safe to call from several threads at once.
///
/// # Safety
/// state is from gc_connections_new; request is a C string; cancel points to an int32 that lives
/// until the call returns and is only written atomically.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_connections_call(
    state: *const Connections,
    request: *const c_char,
    cancel: *const Cancel,
) -> *mut c_char {
    let done = catch_unwind(AssertUnwindSafe(|| {
        let state = unsafe { state.as_ref() }.ok_or("no connections".to_string())?;
        let cancel = unsafe { cancel.as_ref() }.ok_or("no cancel flag".to_string())?;
        if request.is_null() {
            return Err("no request".to_string().into());
        }
        // SAFETY: Go passes a NUL-terminated string that outlives the call.
        let request = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|e| e.to_string())?;
        run(state, request, cancel)
    }));
    let reply = match done {
        Ok(Ok(v)) => json!({"ok": v}),
        Ok(Err(e)) => json!({"err": e.message, "code": e.code}),
        Err(_) => json!({"err": "the connection stopped unexpectedly"}),
    };
    // JSON escapes NUL, so this cannot fail.
    CString::new(reply.to_string())
        .unwrap_or_default()
        .into_raw()
}
