# ADR 0040: Move the core to Rust in stages

Status: accepted (2027-01-01)

## Context

OpenGlossa is young and will run on phones. A trial ported indexing and search to Rust and ran both on 10,000
books: building the index took 243 s against 861 s in Go, search was usually faster, and the Windows program
was smaller. Both gave the same results. Rewriting everything at once would stall other work.

## Decision

- The core moves to Rust one part at a time. The Go app calls the Rust library in `core/` through cgo, and
  the interface keeps calling the same commands.
- First to move: reading EPUB, Word, HTML, Markdown and text files, the search index, and book search. PDF text
  is still read in Go, so that its paragraphs do not change.
- Two SQLite libraries in one process lose each other's file locks, so one library opens every database: the
  Rust core's. The Go code keeps using `database/sql`, through a driver that calls it (`internal/sqldriver`).
  Saving, history and sync can then move to Rust a part at a time.
- The web version runs the same Rust library, compiled to WebAssembly beside the Go program, which calls it
  through JavaScript. The indexer and databases are not written twice: the Go indexer and the other SQLite drivers
  are gone. Plugins are the exception (below).

- Citing is in Rust (`core/src/csl/cite`): the citation syntax in Markdown, SBL passages, the CSL-JSON of library books
  and typed entries, and the rendering of a document's citations. `internal/cite` still registers the commands and finds
  the sources, which are in the library, the Bibles and the plugins, and downloads styles.

## Plugin engine (second stage)

- Plugins run in QuickJS (MIT), through the `rquickjs` crate, in place of goja. Everything the `glossa` object does,
  and every permission check, stays in Go: the Rust engine calls back for it, because the library and its commands are still in Go.
- QuickJS, not a JavaScript engine written in Rust, because it supports more of the language and is faster than
  they are. Plugins now also have limits on stack (512 KB) and memory (512 MB).
- The web version keeps goja, behind the same interface (`internal/plugin/engine.go`).

- Citation formatting (`internal/csl`) is in `core/src/csl`, for the apps and the web version alike. It sorts
  with ICU4X.

## Consequences

- Building needs Rust and a C compiler as well as Go.
- The web version downloads one more file, and building it needs clang and the WASI C library.
- A change to how the plugin engine behaves is made twice until the web version moves.
- The free book sources (Project Gutenberg, CCEL) are in Rust too, with their web requests (`core/src/net.rs`).
  The web version leaves them out, because a web page may not read those sites: `core/` is built for it without
  them, and the Go commands answer that they are off.
