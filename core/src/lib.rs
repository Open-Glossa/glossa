//! OpenGlossa's core, Rust part: book text extraction and the per-folder search indexes. The Go app
//! links it as a static library (internal/search/index_rust.go) and calls it through ffi.rs.
//!
//! Only this library opens index files. Two SQLite libraries in one process must not open the same
//! file: on Unix, one closing a descriptor drops the other's locks (sqlite.org/howtocorrupt.html).
mod annotations;
mod bookmeta;
mod books;
mod command;
mod commands;
mod db;
mod disk;
mod extract;
mod ffi;
mod fuzzy;
mod index;
mod licence;
mod reader;
mod refs;
mod sealed;
mod store;
mod verse;
#[cfg(target_os = "wasi")]
mod web;
#[cfg(target_os = "wasi")]
mod webvfs;
mod xmltree;
