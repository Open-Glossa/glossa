//! The C interface of sync's tasks. internal/sync/task.go is the caller, on the desktop through cgo
//! and on the web through the core's WebAssembly module.

use super::blob::{self, Key, Source};
use super::task::{Ask, Fault, Reply, Step, Task};
use serde::Deserialize;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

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
}

fn start(spec: Spec, key: Key, data: Vec<u8>) -> Option<Task> {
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

/// Starts a piece of work, or returns null. spec is JSON; key is 32 bytes.
///
/// # Safety
/// spec and data must be as long as their lengths say, and key 32 bytes.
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
        let key: Key = bytes(key, 32).try_into().ok()?;
        start(spec, key, bytes(data, data_len).to_vec())
    }))
    .ok()
    .flatten()
    .map_or(std::ptr::null_mut(), |t| Box::into_raw(Box::new(t)))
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
            "sync stopped unexpectedly",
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
