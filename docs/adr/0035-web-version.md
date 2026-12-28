# 0035: A web version that keeps everything in the browser

## Decision

Glossa is also offered as a website, with no server of its own and no accounts. The Go core runs in the page as
WebAssembly and the library is kept in the browser's storage. Chosen by the owner on 28 December 2026 over serving a
person's own computer to their other devices, and over a hosted service with accounts.

## Reasons

- Every feature is already a command with JSON in and out (ADR 0008), so the page needs one bridge, as the phone did.
- Notes stay on the person's device, as ADR 0009 promises, and there is nothing to pay for or to secure on a server.

## Consequences

- A second SQLite, ncruces/go-sqlite3 (MIT), for the web build only, behind `internal/sqldriver`.
- Only sources that allow a web page to read them can be downloaded from (`internal/bible/repos/reach_js.go`).
- Browser storage can be cleared by the browser or the person, so copies matter more than on a computer.
- Publishing is a separate step, started by hand.
