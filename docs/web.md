# The web version

OpenGlossa can be opened in a web browser, with nothing to install and no account. It is a set of static files: the core
compiled to WebAssembly (a Go program and the Rust library it calls), and the desktop's interface. There is no OpenGlossa server. Notes, highlights, Bibles and
books are kept in the browser of the device they were made on, and nowhere else.

## Build and try

    sudo apt install clang llvm wasi-libc libclang-rt-dev-wasm32   # once, for the Rust core (Ubuntu); also Go and Rust
    npm ci --prefix frontend
    bash ./scripts/build-web.sh
    node frontend/e2e/web.mjs        # checks it in Chrome

The site is `build/web`. Serve it over HTTPS (or `localhost`) with any web server. Every address in it is relative,
so it can live in a folder. About 16 MB is downloaded on a first visit when the server compresses `.wasm` files.

## Publish

Run the "Publish web version" workflow (`.github/workflows/web.yml`). GitHub Pages has to be turned on once, under
the repository's Settings, Pages, with "GitHub Actions" as the source.

## How it works

- `cmd/glossa-web` starts the same core the phone app uses (`mobile`) inside a web worker.
- `frontend/src/web/memfs.ts` is the core's file system. It holds the files in memory and saves what changed to
  IndexedDB in one transaction after each command, and every second while other work goes on.
- The Rust core (`core/`) is a second module, `glossacore.wasm`, which the Go program calls for its databases and
  search (`internal/webcore`). `frontend/src/web/wasi.ts` gives it the same files.
- `frontend/src/web.ts` gives the page the bindings the desktop app has.

Only one tab can have OpenGlossa open, because two would save over each other.

## What the web version leaves out

| Left out | Why |
| --- | --- |
| Bibles and data from CrossWire, eBible.org, bereanbible.com and the Church Fathers commentary | A web page may only read from a server that allows other sites to. These did not, or could not be checked. A file downloaded by hand can still be added with Get Bibles, From a file. |
| Greek and Hebrew in the King James | The copy with Strong's numbers is eBible.org's. The Berean Standard Bible has them on the web too. |
| Free books from CCEL and Project Gutenberg | The same reason. |
| Sync, the assistant, API.Bible, other apps (local API), updates | Each needs a folder, a program or a server a web page does not have, or has not been made to work in one. |
| Saving as PDF, printing | The PDF writer needs the computer's fonts. Word, HTML and Markdown work. |
| Search by meaning (the downloaded models) | The models are release files, which a web page may not read. |
| Greek and Hebrew added to a downloaded Bible | Adding the word data takes many minutes in a browser, and nothing can be read meanwhile. |
| Keys for online services | There is no keychain, so a key is forgotten when the page closes. |

Plugins that only work with the network may fail, and have not been tried.

## Keeping what you made

The browser owns the storage. Clearing its site data deletes the library, and Safari deletes the data of a site not
visited for seven days of use unless the site has been added to the home screen. OpenGlossa asks the browser to keep the
data (`navigator.storage.persist`), which a browser may refuse. Settings, Your library, saves copies in open formats.
