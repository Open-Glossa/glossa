// Package sqldriver registers the SQLite driver Glossa uses as "sqlite": the SQLite in the Rust core,
// so that one library opens every database. Desktop and phone builds link the core (core_cgo.go); the
// web build calls it as a second WebAssembly module (core_js.go).
package sqldriver
