# Trial: today's interface in a Rust (Tauri) window

Not part of the app, and not to be merged. It answers what would go wrong when the app window moves from Wails to
Rust. The window is Tauri 2. Commands still written in Go are answered by `cmd/glossa-bridge`, a helper that the
real port would not have.

- `src/main.rs`: serves `frontend/dist` under Wails' own name (`wails`), so the page keeps its origin, and points the
  web view at the folder today's app uses, so saved interface settings are found.
- `src/dock.rs`, `src/shot.rs`: Dock to side and the window picture, ported from `app/`.
- `src/bin/keyread.rs`: reads a key saved the way the Go app saves it.
- `tours/`: scripts that walk the real screens (`GLOSSA_TRIAL_TOUR`, `GLOSSA_TRIAL_OUT`).
- `ci/`: what `.github/workflows/trial-rust-window.yml` runs on Windows and macOS.

Linux by hand: build `frontend`, `cargo build --release` here, build `cmd/glossa-bridge` into `target/release`.
