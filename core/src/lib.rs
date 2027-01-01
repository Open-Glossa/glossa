//! OpenGlossa's core, Rust part: book text extraction and the per-folder search indexes. The Go app
//! links it as a static library (internal/search/index_rust.go) and calls it through ffi.rs.
//!
//! Only this library opens index files. Two SQLite libraries in one process must not open the same
//! file: on Unix, one closing a descriptor drops the other's locks (sqlite.org/howtocorrupt.html).
mod bible;
mod atlas;
mod bookmatch;
mod books;
mod command;
mod csl;
mod annotations;
mod bookmeta;
mod commands;
mod db;
mod disk;
mod extract;
mod ffi;
mod fuzzy;
mod index;
#[cfg(not(target_os = "wasi"))]
mod integrations;
// The web version runs plugins in Go (internal/plugin/engine_goja.go), so it has no engine here.
#[cfg(not(target_os = "wasi"))]
mod js;
mod js_ffi;
mod licence;
mod lectionary;
mod logos;
#[cfg(not(target_os = "wasi"))]
mod net;
mod reader;
mod refs;
mod sealed;
#[cfg(not(target_os = "wasi"))]
mod sources;
mod manifest;
mod netrules;
mod plugin_check;
mod signin;
mod store;
mod theme;
mod unzip;
mod verse;
#[cfg(target_os = "wasi")]
mod web;
#[cfg(target_os = "wasi")]
mod webvfs;
mod xmltree;
