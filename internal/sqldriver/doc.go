// Package sqldriver registers the SQLite driver Glossa uses as "sqlite". Desktop and phone builds use
// the Rust core's SQLite (rust.go), so that one library opens every database. The web build (js) uses
// ncruces/go-sqlite3 (js.go), and the goindex build modernc.org/sqlite (native.go).
package sqldriver
