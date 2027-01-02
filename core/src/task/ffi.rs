//! The C interface of tasks. internal/coretask is the caller, on the desktop through cgo and on the
//! web through the core's WebAssembly module.

use super::{Ask, Cancel, Fault, Reply, Step, Task};
use crate::sync::blob::{self, Key, Source};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct Spec {
    work: String,
    #[serde(default)]
    sha: String,
    /// The file to upload; without it the bytes are passed beside the spec.
    #[serde(default)]
    path: String,
    /// Where a download is put.
    #[serde(default)]
    dir: String,
    #[serde(default)]
    chunk: usize,
    #[serde(default)]
    limit: i64,
    #[serde(default)]
    url: String,
    /// What a command's own work is given (core/src/commands).
    #[serde(default)]
    params: serde_json::Value,
}

fn start(spec: Spec, key: Option<Key>, data: Vec<u8>) -> Option<Task> {
    if spec.work == "fetch" {
        return Some(Task::new(async move |h| {
            let f = h.fetch(spec.url, Vec::new()).await?;
            if !(200..300).contains(&f.status) {
                return Err(Fault::new(
                    "net",
                    format!("the server answered {}", f.status),
                ));
            }
            Ok(f.body)
        }));
    }
    // A file kept only when its size and SHA-256 are the ones expected: sha, limit bytes, at dir.
    if spec.work == "download" {
        return Some(Task::new(async move |h| {
            let max = usize::try_from(spec.limit).unwrap_or(0);
            let f = h.fetch_at_most(spec.url, Vec::new(), max).await?;
            if !(200..300).contains(&f.status) {
                return Err(Fault::new(
                    "net",
                    format!("the server answered {}", f.status),
                ));
            }
            keep(&PathBuf::from(spec.dir), &f.body, &spec.sha, spec.limit)?;
            Ok(Vec::new())
        }));
    }
    if spec.work.starts_with("cite_") {
        return crate::commands::style_task(&spec.work, spec.params);
    }
    let key = key?;
    let sha = spec.sha;
    Some(match spec.work.as_str() {
        "put" if (1..=blob::MAX_CHUNK).contains(&spec.chunk) => {
            let source = if spec.path.is_empty() {
                Source::Data(data)
            } else {
                Source::File(PathBuf::from(spec.path))
            };
            Task::new(async move |h| {
                let wrote = blob::put(h, key, sha, source, spec.chunk).await?;
                Ok(vec![u8::from(wrote)])
            })
        }
        "get" => {
            let dir = PathBuf::from(spec.dir);
            Task::new(async move |h| {
                let path = blob::get(h, key, sha, dir).await?;
                Ok(path.to_string_lossy().into_owned().into_bytes())
            })
        }
        "get_data" => Task::new(move |h| blob::get_data(h, key, sha, spec.limit)),
        "verify" => Task::new(async move |h| {
            blob::verify(h, key, sha).await?;
            Ok(Vec::new())
        }),
        "remove" => Task::new(async move |h| {
            blob::remove(h, sha).await?;
            Ok(Vec::new())
        }),
        "list" => Task::new(async move |h| {
            let all = blob::list(h).await?;
            serde_json::to_vec(&all).map_err(|e| Fault::new("io", e.to_string()))
        }),
        _ => return None,
    })
}

fn keep(path: &Path, data: &[u8], sha: &str, size: i64) -> Result<(), Fault> {
    let sum: String = Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if data.len() as i64 != size || sum != sha {
        return Err(Fault::new("mismatch", "the file is not the expected one"));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(Fault::io)?;
    }
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let written = std::fs::write(&part, data).and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written.map_err(Fault::io)
}

fn bytes<'a>(p: *const u8, len: usize) -> &'a [u8] {
    if p.is_null() || len == 0 {
        return &[];
    }
    // SAFETY: the caller passes buffers of the length it says, which outlive the call.
    unsafe { std::slice::from_raw_parts(p, len) }
}

/// One step as the caller reads it: a byte for what is asked (0: done, 255: stopped), the length of
/// the name in four bytes, little endian, the name, then the body.
fn frame(step: Step) -> Vec<u8> {
    let (op, name, body) = match step {
        Step::Ask(Ask::List(name)) => (1, name, Vec::new()),
        Step::Ask(Ask::Read(name)) => (2, name, Vec::new()),
        Step::Ask(Ask::Create(name, data)) => (3, name, data),
        Step::Ask(Ask::Remove(name)) => (4, name, Vec::new()),
        Step::Ask(Ask::Advance(n)) => (5, String::new(), n.to_le_bytes().to_vec()),
        Step::Ask(Ask::Fetch(url, headers, max)) => {
            let what = serde_json::json!({"headers": headers, "max": max});
            (6, url, what.to_string().into_bytes())
        }
        Step::Done(Ok(result)) => (0, String::new(), result),
        Step::Done(Err(f)) => (255, f.code.to_string(), f.detail.into_bytes()),
    };
    let mut out = Vec::with_capacity(5 + name.len() + body.len());
    out.push(op);
    out.extend_from_slice(&(name.len() as u32).to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(&body);
    out
}

/// Starts a piece of work, or returns null. spec is JSON; key is 32 bytes, or null for work that
/// needs none.
///
/// # Safety
/// spec and data must be as long as their lengths say, and key 32 bytes or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_task_new(
    spec: *const u8,
    spec_len: usize,
    key: *const u8,
    data: *const u8,
    data_len: usize,
) -> *mut Task {
    catch_unwind(AssertUnwindSafe(|| {
        let spec: Spec = serde_json::from_slice(bytes(spec, spec_len)).ok()?;
        let key: Option<Key> = bytes(key, 32).try_into().ok();
        start(spec, key, bytes(data, data_len).to_vec())
    }))
    .ok()
    .flatten()
    .map_or(std::ptr::null_mut(), |t| Box::into_raw(Box::new(t)))
}

/// What gc_task_cancel takes: it stops a request under way, from any thread.
///
/// # Safety
/// task is from gc_task_new and not yet freed, and not being stepped.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_task_canceller(task: *mut Task) -> *const Cancel {
    std::sync::Arc::into_raw(unsafe { &*task }.canceller())
}

/// # Safety
/// c is from gc_task_canceller and not yet dropped.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_task_cancel(c: *const Cancel) {
    if let Some(c) = unsafe { c.as_ref() } {
        c.store(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// # Safety
/// c is from gc_task_canceller and not dropped before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_task_canceller_free(c: *const Cancel) {
    if !c.is_null() {
        drop(unsafe { std::sync::Arc::from_raw(c) });
    }
}

/// Goes on until the work needs something or is done. status and body answer the last step. The
/// result is freed with gc_sealed_free.
///
/// # Safety
/// task is from gc_task_new, not yet done or freed; body is body_len bytes; out_len is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_task_step(
    task: *mut Task,
    status: u8,
    body: *const u8,
    body_len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    let out = catch_unwind(AssertUnwindSafe(|| {
        let reply = Reply {
            status,
            body: bytes(body, body_len).to_vec(),
        };
        frame(unsafe { &mut *task }.step(reply))
    }))
    .unwrap_or_else(|_| {
        frame(Step::Done(Err(Fault::new(
            "io",
            "the work stopped unexpectedly",
        ))))
    });
    let out = out.into_boxed_slice();
    unsafe { *out_len = out.len() };
    Box::into_raw(out).cast()
}

/// Ends a piece of work, done or not. A half-downloaded file goes with it.
///
/// # Safety
/// task is from gc_task_new and not freed before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_task_free(task: *mut Task) {
    if !task.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(task) })));
    }
}
