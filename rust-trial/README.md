# Rust trial: library and search

A trial, not a decision to switch. **Do not merge into main.**

Ports `library.add`, `library.folders`, `library.items` (text, kind, paging), `search.index`, `search.status`,
`search.query` and `search.refs` to Rust, using the Go app's migrations and index format, so either can read the
other's files. `glossa-rust serve` puts the current screens in front of it and hands every other command to the Go
core (`sidecar/`). Left out: changed, moved and removed files, loose files, covers, automatic book type, most list
filters, collection filter, OSIS references, Markdown markup.

## Run

    LIBSQLITE3_FLAGS="-DSQLITE_DEFAULT_MEMSTATUS=0" cargo build --release
    go build -o /tmp/bench/gobench ./gobench          # today's Go core
    cp target/release/glossa-rust /tmp/bench/rust; cp bench.sh report.py parity.py /tmp/bench/
    /tmp/bench/bench.sh 10000 && python3 -I /tmp/bench/report.py

`bench.sh` also expects two controls in /tmp/bench: `gotuned` (gobench built with `go-speedups.patch`) and `gocsq`
(gobench with SQLite replaced by mattn/go-sqlite3).

## Results

10,000 generated books (2.8 million passages), Linux, 4 cores, 16 GB. One run each.

| | Go today | Go + 2 fixes | Go + C SQLite | Rust |
| --- | --- | --- | --- | --- |
| Index build | 861 s | 602 s | 755 s | 243 s |
| Peak memory, indexing | 67 MB | 69 MB | 65 MB | 57 MB |
| Search "the" | 451 ms | as today | 251 ms | 303 ms |
| Search "grace" | 86 ms | as today | 33 ms | 63 ms |
| Misspelled word | 94 ms | as today | 45 ms | 72 ms |
| Books citing Rom 8:28 | 25 ms | as today | 16 ms | 12 ms |

Windows binary of just the ported part: Go 10.0 MB (4.3 MB compressed), Rust 6.1 MB (2.9 MB).
Not measured: running on Windows or a phone, Android and web builds, plugins.
