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
  through JavaScript. No part is written twice. The Go indexer and the other SQLite drivers are gone.

## Plugin engine (second stage)

- Plugins run in QuickJS (MIT), through the `rquickjs` crate, in place of goja. Everything the `glossa` object does,
  stays in Go: the Rust engine calls back for it, because the library and its commands are still in Go.
- QuickJS, not a JavaScript engine written in Rust, because it supports more of the language and is faster than
  they are. Plugins now also have limits on stack (512 KB) and memory (512 MB).
- The web version runs the same engine. Each plugin gets a WebAssembly instance of the core of its own, because
  the browser's stack can run out before QuickJS's limit (128 KB there) notices, and an instance that fails so
  cannot be used again. Only that plugin stops; the databases are in another instance. goja is gone.

## Plugin rules

- The rules about plugins are in the Rust core: the checks of `plugin.json`, forms and wording; unpacking a zip; the
  store's entries; which addresses a plugin or the store may reach; and what to make of each step of a sign-in.
- Go still does the work around them: files, connections, the sign-in's listener and random numbers, and the password
  store. It sends each question to the core as JSON. Addresses are parsed by Go, which connects to them, and the
  core is given the parts, so what is checked is what is connected to.
- What a plugin can do with the library stays in Go until the library code is in Rust.

## Consequences

- Building needs Rust and a C compiler as well as Go.
- The web version downloads one more file, and building it needs clang and the WASI C library.
