//! The plugin engine's C interface (js.rs). internal/plugin/engine_rust.go is the caller.
use crate::js::{Call, Fault, HostFn, Js, Outcome, Ran};
use std::ffi::{CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;

fn text<'a>(p: *const c_char, len: usize) -> &'a str {
    if p.is_null() {
        return "";
    }
    // SAFETY: Go passes buffers of the length it says, which outlive the call.
    let bytes = unsafe { std::slice::from_raw_parts(p.cast::<u8>(), len) };
    std::str::from_utf8(bytes).unwrap_or("")
}

fn give(s: String) -> *mut c_char {
    // Everything given back is JSON, which escapes NUL.
    CString::new(s).unwrap_or_default().into_raw()
}

fn ran(f: impl FnOnce() -> Ran) -> *mut c_char {
    let r = catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Ran {
        fault: Some(Fault {
            msg: "the plugin engine stopped unexpectedly".into(),
            ..Fault::default()
        }),
        ..Ran::default()
    });
    give(serde_json::to_string(&r).unwrap_or_default())
}

/// Makes a runtime, or returns null. spec is JSON: {"consts": {...}, "funcs": [...]}.
///
/// # Safety
/// host must stay callable, and spec must be len bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_js_new(
    host: HostFn,
    data: usize,
    spec: *const c_char,
    len: usize,
) -> *mut Js {
    match catch_unwind(AssertUnwindSafe(|| Js::new(host, data, text(spec, len)))) {
        Ok(Ok(js)) => Box::into_raw(Box::new(js)),
        _ => std::ptr::null_mut(),
    }
}

// The web version's host function: an import, answered by the Go program through the page's worker
// (frontend/src/web/core.ts), which cannot hand over a function pointer. The call is only ever a
// pointer to it, so its layout does not matter.
#[cfg(target_os = "wasi")]
#[link(wasm_import_module = "glossa")]
#[allow(improper_ctypes)]
unsafe extern "C" {
    fn js_host(data: usize, function: i32, call: *mut Call);
}

/// gc_js_new for the web version.
///
/// # Safety
/// spec must be len bytes.
#[cfg(target_os = "wasi")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_js_new_web(data: usize, spec: *const c_char, len: usize) -> *mut Js {
    unsafe { gc_js_new(js_host, data, spec, len) }
}

/// # Safety
/// js is from gc_js_new, not yet freed, and not running.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_js_free(js: *mut Js) {
    if !js.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(js) })));
    }
}

/// Stops (or, with 0, lets go on) what the runtime is running. Safe from any thread.
///
/// # Safety
/// js is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_js_interrupt(js: *const Js, on: i32) {
    unsafe { &*js }
        .stop_flag()
        .store(on != 0, Ordering::Relaxed);
}

/// Loads code. The reply (free it with gc_free) is a `Ran`.
///
/// # Safety
/// js is live; the strings have the lengths given.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_js_load(
    js: *const Js,
    name: *const c_char,
    name_len: usize,
    code: *const c_char,
    code_len: usize,
) -> *mut c_char {
    ran(|| unsafe { &*js }.load(text(name, name_len), text(code, code_len)))
}

/// # Safety
/// As gc_js_load.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_js_invoke(
    js: *const Js,
    name: *const c_char,
    name_len: usize,
    args: *const c_char,
    args_len: usize,
    number: u32,
) -> *mut c_char {
    ran(|| unsafe { &*js }.call(text(name, name_len), text(args, args_len), number))
}

/// # Safety
/// As gc_js_load.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_js_settle(
    js: *const Js,
    id: u32,
    ok: i32,
    payload: *const c_char,
    len: usize,
) -> *mut c_char {
    ran(|| unsafe { &*js }.settle(id, ok != 0, text(payload, len)))
}

/// # Safety
/// As gc_js_load.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_js_global(
    js: *const Js,
    name: *const c_char,
    len: usize,
    index: i32,
) -> *mut c_char {
    ran(|| unsafe { &*js }.global(text(name, len), index))
}

/// Checks a theme's stylesheet (theme.rs). The request and the reply, which gc_free frees, are JSON.
///
/// # Safety
/// request is len bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_theme_filter(request: *const c_char, len: usize) -> *mut c_char {
    let checked = catch_unwind(|| {
        serde_json::from_str(text(request, len))
            .ok()
            .map(|r| serde_json::to_string(&crate::theme::filter(&r)).unwrap_or_default())
    });
    give(checked.ok().flatten().unwrap_or_default())
}

/// Checks what a plugin declares or asks to show (plugin_check.rs). The request and the reply, which gc_free frees,
/// are JSON.
///
/// # Safety
/// request is len bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_plugin_check(request: *const c_char, len: usize) -> *mut c_char {
    let checked = catch_unwind(|| {
        serde_json::from_str(text(request, len))
            .ok()
            .map(|r| serde_json::to_string(&crate::plugin_check::check(&r)).unwrap_or_default())
    });
    give(checked.ok().flatten().unwrap_or_default())
}

/// Unpacks a plugin's zip (unzip.rs). The reply is *n bytes, which gc_sealed_free frees; null if it could not.
///
/// # Safety
/// zip is len bytes and n points to a writable size.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_plugin_unzip(zip: *const u8, len: usize, n: *mut usize) -> *mut u8 {
    let zip = if len == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(zip, len) }
    };
    match catch_unwind(|| crate::unzip::unpack(zip)) {
        Ok(reply) => {
            let reply = reply.into_boxed_slice();
            unsafe { *n = reply.len() };
            Box::into_raw(reply).cast()
        }
        Err(_) => std::ptr::null_mut(),
    }
}

// The functions below are for the host function, with the call it was given.

/// # Safety
/// call is the one the host function was given, while it runs. So for all below.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_js_argc(call: *const Call) -> usize {
    unsafe { &*call }.argc()
}

/// # Safety
/// See gc_js_argc.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_js_arg_type(call: *const Call, i: usize) -> i32 {
    unsafe { &*call }.arg_type(i)
}

/// # Safety
/// See gc_js_argc.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_js_arg_truthy(call: *const Call, i: usize) -> i32 {
    unsafe { &*call }.arg_truthy(i).into()
}

/// The argument as JSON (free it with gc_free), or null when the plugin's code threw.
///
/// # Safety
/// See gc_js_argc.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_js_arg(call: *mut Call, i: usize, as_string: i32) -> *mut c_char {
    let call = unsafe { &mut *call };
    match catch_unwind(AssertUnwindSafe(|| call.arg_json(i, as_string != 0))) {
        Ok(Some(s)) => give(s),
        _ => std::ptr::null_mut(),
    }
}

/// Sets what the call gives back: 0 undefined, 1 the value in payload, 2 a promise numbered id,
/// 3 a rejected promise, 4 a thrown Error, 5 a thrown TypeError (3 to 5 take a Fault in payload),
/// 6 what reading an argument threw.
///
/// # Safety
/// See gc_js_argc.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_js_result(
    call: *mut Call,
    kind: i32,
    id: u32,
    payload: *const c_char,
    len: usize,
) {
    let payload = text(payload, len);
    let fault = || serde_json::from_str::<Fault>(payload).unwrap_or_default();
    unsafe { &mut *call }.outcome = match kind {
        1 => Outcome::Value(serde_json::from_str(payload).unwrap_or_default()),
        2 => Outcome::Promise(id),
        3 => Outcome::Rejected(fault()),
        4 => Outcome::Throw(fault()),
        5 => Outcome::TypeError(fault()),
        6 => Outcome::Rethrow,
        _ => Outcome::Undefined,
    };
}
