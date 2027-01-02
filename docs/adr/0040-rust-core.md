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
- Also moved: reading OSIS, USFM and USX Bibles and SWORD module files
  (`core/src/bible`), then the conversion of verse and dictionary markup and of data tables (STEPBible,
  MACULA, BSB, cross-references), then opening, reading and searching installed Bible modules, grammar search, word study and dictionary lookup, and reading the Hebrew and STEPBible lexicons.
- Bible and dictionary downloads: turning a Free Use Bible API download into USFM has moved, and so has
  reading the catalogues (CrossWire's repository list, SWORD `mods.d.tar.gz`, eBible.org and the Free Use Bible
  API), the licence each states, and finding the same Bible in two of them. Language names come from a table made
  from `golang.org/x/text` (`internal/bible/languagesgen`). An unknown language is no longer counted as English
  when looking for duplicates. Still in Go, and still to move: fetching the files (`internal/bible/repos`). The web
  version downloads Bibles too, so this is to be written as a task (`core/src/task`, below).
- Then writing module files, SWORD settings files, the Church Fathers excerpt headings, and turning `.leaf`
  notes into modules (read by the format's own Rust reader, `interleaf-core`). Also who speaks where, and
  the Gospel parallels, with their data.
- Also still in Go for Bibles, and still to move: the licence an imported Bible's own files state; writing to the library of installed modules and most `bible.*`
  commands (listing and reading them, `bible.modules`, `bible.read`, `bible.parallel` and `bible.search`, are in
  `core/src/bible/library.rs`, and `reference.for_passage`, `lexicon.lookup` and `word.study` in
  `core/src/bible/reference.rs`), which go through the command registry the whole app shares. Cancelling a request no longer stops a Bible search that is already running; those searches
  take milliseconds.
- Two SQLite libraries in one process lose each other's file locks, so one library opens every database: the
  Rust core's. The Go code keeps using `database/sql`, through a driver that calls it (`internal/sqldriver`).
  Saving, history and sync can then move to Rust a part at a time.
- The web version runs the same Rust library, compiled to WebAssembly beside the Go program, which calls it
  through JavaScript. No part is written twice. The Go indexer and the other SQLite drivers are gone.

- The system keychain, API.Bible and the Digital Bible Library are in Rust (`core/src/integrations`). Their
  commands stay registered in Go (`internal/integrations`), which hands the core the saved key. Keychain entries are
  read and written as go-keyring did, so saved keys and sign-ins stay. Android's key store is still reached through Go,
  and the web version has none of these.

- Citing is in Rust (`core/src/csl/cite`): the citation syntax in Markdown, SBL passages, the CSL-JSON of library books
  and typed entries, and the rendering of a document's citations. `internal/cite` still registers the commands.
- The bundled styles, finding a style by its id and choosing one for a document are in Rust (`core/src/csl/library.rs`,
  `core/src/commands/cite`).
- Finding sources, reading and checking a plugin's answers, and the downloaded styles are in Rust
  (`core/src/commands/cite`): the search, what a key names, typed entries, the kept copies, the chosen style, and what is
  done with the styles repository's answers. Searching and downloading styles are tasks (`core/src/task`). Go still
  hands in the installed Bibles and what the plugins answer, until the Bible library and the plugin host move.

- Sync's work in the synced copy is in Rust (`core/src/sync`). For large files (books, modules, pictures): cutting
  them into sealed pieces, putting them together again and checking them. For the change files: which to read and
  in what order, opening and checking them, the joining marker, snapshots, forgetting a device and the space used.
  The synced copy may be a folder or a sync plugin, which Go still reaches, so the work is a task that stops at
  each file it needs and `internal/sync/task.go` fetches it. That works the same on the web. Applying the changes
  to the library, and picking this device's changes to send, are in `core/src/commands/sync.rs`, in the transaction
  Go opens. The sync commands and the bookkeeping for books and pictures are still in Go.
- Downloads that the web version needs too are written as tasks (`core/src/task`): async Rust that says
  `host.fetch(url, headers).await`. On the web, which cannot make the core wait for a request, the task stops and
  Go's `internal/coretask` makes the request; elsewhere the core makes it itself (`core/src/net.rs`) and can be
  cancelled. Downloads so far in Rust and left out of the web (book sources, connections) are unchanged.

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
  store's entries; which addresses a plugin or the store may reach; what to make of each step of a sign-in, its addresses and forms, and the tokens to keep.
- Go still does the work around them: files, connections, the sign-in's listener and random numbers, and the password
  store. It sends each question to the core as JSON. Addresses are parsed by Go, which connects to them, and the
  core is given the parts, so what is checked is what is connected to.
- What a plugin sees and changes of notes, sermons, highlights and reading is in the core too. The core runs no
  command itself: it says which one it needs next, Go runs it, having checked it is on the plugin's list, and asks
  again with what came back. The web version then needs no call back into itself.
- So is what a plugin may add to the library, read of Bibles and books, and open. Go still copies the file, runs each
  command and passes the text through the licence gate before the core sees it.

- Citation formatting (`internal/csl`) is in `core/src/csl`, for the apps and the web version alike. It sorts
  with ICU4X.
- Putting a plugin's files in place is the core's: copying a folder or unzipping it, installing and removing, a
  plugin's saved state, and the switch that turns all of them off. The web version's core works on the same files
  as the Go program.
- So is what the code checker says about a plugin's handlers and its calls to glossa.

## Consequences

- Building needs Rust and a C compiler as well as Go.
- The web version downloads one more file, and building it needs clang and the WASI C library.
- The free book sources (Project Gutenberg, CCEL) are in Rust too, with their web requests (`core/src/net.rs`).
  The web version leaves them out, because a web page may not read those sites: `core/` is built for it without
  them, and the Go commands answer that they are off.
