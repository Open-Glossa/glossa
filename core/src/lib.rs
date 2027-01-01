//! OpenGlossa's core, Rust part: book text extraction and the per-folder search indexes. The Go app
//! links it as a static library (internal/search/index_rust.go) and calls it through ffi.rs.
//!
//! Only this library opens index files. Two SQLite libraries in one process must not open the same
//! file: on Unix, one closing a descriptor drops the other's locks (sqlite.org/howtocorrupt.html).
mod books;
mod db;
mod extract;
mod ffi;
mod fuzzy;
mod index;
mod js;
mod js_ffi;
mod manifest;
mod netrules;
mod plugin_check;
mod refs;
mod sealed;
mod signin;
mod store;
mod theme;
mod unzip;
mod verse;
#[cfg(target_os = "wasi")]
mod web;
#[cfg(target_os = "wasi")]
mod webvfs;
