# Building and the command line

## Building

Needs Go (see `go.mod`), Rust ([rustup](https://rustup.rs)) and a C compiler (on Windows, MinGW-w64 gcc on the PATH; on macOS, the Xcode command line tools). On Linux, also `libgtk-3-dev` and `libwebkit2gtk-4.1-dev`; `scripts/package-linux.sh` builds the `.deb` and `.tar.gz`. On macOS, `scripts/package-macos.sh`
builds the universal app and disk image (to build just the binary, set
`CGO_LDFLAGS="-framework UniformTypeIdentifiers"`).

```sh
npm ci --prefix plugins                                     # the plugin tests need this
npm ci --prefix frontend && npm run build --prefix frontend # the interface, which the desktop app embeds
bash scripts/build-core.sh                                  # the Rust core; run again after changing core/
go test ./...
go build ./cmd/glossa                                       # CLI
go build -tags desktop,production -o glossa-desktop ./app   # desktop app (add ,webkit2_41 on Linux)
```

Release builds (setup, Store package, macOS disk image and Linux packages) are made by `scripts/package-nsis.ps1`, `scripts/package-msix.ps1`, `scripts/package-macos.sh` and `scripts/package-linux.sh`; [releasing.md](releasing.md) has the whole process. `go run ./cmd/glossa version` prints the version a build was stamped with.

`go build -tags goindex` uses the Go search index, `modernc.org/sqlite` and the goja plugin engine instead of the Rust core, and needs no Rust. The Android build also needs libclang, to generate the plugin engine's bindings from the NDK's headers.

## Using the CLI

Everything OpenGlossa does is a command. The CLI, the desktop app and the JSON channel all run the same ones.

```sh
glossa commands                                    # list commands with their parameters
glossa run verse.parse '{"ref":"Rom 8:28-30"}'
glossa run note.create '{"body":"All things work together","ref":"Rom 8:28"}'
glossa run history.list '{"object_type":"notes","object_id":"<id>"}'
glossa serve                                       # one JSON request per line on stdin
```

The library lives in your user config folder (`Glossa/library.db`); set `GLOSSA_LIBRARY` or `-library` to use another.
