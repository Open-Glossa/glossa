//! OpenGlossa's core, Rust part: book text extraction and the per-folder search indexes. The Go app
//! links it as a static library (internal/search/index_rust.go) and calls it through ffi.rs.
//!
//! Only this library opens index files. Two SQLite libraries in one process must not open the same
//! file: on Unix, one closing a descriptor drops the other's locks (sqlite.org/howtocorrupt.html).
mod annotations;
mod atlas;
mod bible;
mod bookmatch;
mod bookmeta;
mod books;
mod command;
mod commands;
mod csl;
mod db;
mod disk;
mod extract;
mod ffi;
mod fuzzy;
mod index;
#[cfg(not(target_os = "wasi"))]
mod integrations;
mod js;
mod js_ffi;
mod lectionary;
mod licence;
mod logos;
mod manifest;
mod meaning;
#[cfg(not(target_os = "wasi"))]
mod net;
mod netrules;
#[cfg(not(target_os = "wasi"))]
mod oauth1;
mod plugin_books;
mod plugin_check;
mod plugin_files;
mod plugin_items;
mod plugin_lint;
mod reader;
mod refs;
mod sealed;
mod signin;
#[cfg(not(target_os = "wasi"))]
mod sources;
mod store;
mod sync;
mod task;
mod theme;
mod unzip;
mod verse;
#[cfg(target_os = "wasi")]
mod web;
#[cfg(target_os = "wasi")]
mod webvfs;
mod xmltree;
