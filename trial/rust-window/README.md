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

## What the trial found

Tested on GitHub's Windows and macOS runners (pictures and reports in `results/`) and on Ubuntu 24.04.

- **Saved interface settings** are read by the new window on all three, with no Go release first. Keep serving the
  page as `wails` and keep the web view's folder (`%APPDATA%\Glossa.exe`, `~/.local/share/glossa`), and on macOS the
  bundle id.
- **Saved keys** are read on all three (`src/bin/keyread.rs`). On macOS keep going through `/usr/bin/security`:
  asking the Keychain directly put up a password prompt.
- **Docking** works on all three. macOS needs a pause after unmaximising, or the new width is lost.
- **Window picture**: the Win32 code ports as it is.
- **Spelling** is underlined on Linux. It was not seen underlined on the Windows runner, and the macOS picture was
  covered by the Keychain prompt: check both by hand.
- **Updating**: on Windows, today's updater and installer replaced the Go app with the Rust window, which restarted
  with the old settings (test signing key). On Linux the `.deb` installed over the old one with the same
  dependencies. Not tried: the Store package, a `.dmg` drag, Android, and a Rust updater.
- **The real port must also** handle the program's `mcp-assistant`, `-library <path> mcp` and `--window library`
  arguments, which other apps and the app itself start it with.
