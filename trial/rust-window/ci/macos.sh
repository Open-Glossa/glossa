#!/usr/bin/env bash
# Trial only: today's app saves settings and a key, and the Rust window reads them. Run from the repository root.
set -euo pipefail
root="$PWD"; out="$root/trial-out"; mkdir -p "$out" build/bin
export MACOSX_DEPLOYMENT_TARGET=11.0

bundle() { # <folder> <program>
  app="$1/OpenGlossa.app"; mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  cp "$2" "$app/Contents/MacOS/OpenGlossa"
  sed "s/{{VERSION}}/0.0.1/g" build/darwin/Info.plist.template > "$app/Contents/Info.plist"
  cp build/darwin/icon.icns "$app/Contents/Resources/"
  codesign --force --deep --sign - "$app"
}

echo "== Today's app =="
bash scripts/build-core.sh
git apply --recount trial/rust-window/seed.patch
CGO_ENABLED=1 CGO_LDFLAGS="-framework UniformTypeIdentifiers" go build -tags desktop,production -o build/bin/wails ./app
bundle build/bin/old build/bin/wails

echo "== The Rust window =="
cargo build --release --manifest-path trial/rust-window/Cargo.toml
rel="$root/trial/rust-window/target/release"
bundle build/bin/new "$rel/Glossa"
go build -o build/bin/new/OpenGlossa.app/Contents/MacOS/glossa-bridge ./cmd/glossa-bridge

echo "== Saved keys =="
export GLOSSA_KEYRING_SERVICE=glossa-trial
go run ./cmd/glossa-keyseed
"$rel/keyread" | tee "$out/keys.txt"
# Asking the Keychain directly, not through /usr/bin/security: macOS may put up a prompt, so give it 30 seconds.
"$rel/keyread" --native > "$out/keys-native.txt" 2>&1 & pid=$!
for _ in $(seq 30); do kill -0 $pid 2>/dev/null || break; sleep 1; done
if kill -0 $pid 2>/dev/null; then kill $pid; echo "keys (native): no answer in 30 s, macOS was waiting for the person" > "$out/keys-native.txt"; screencapture -x "$out/keys-prompt.png" || true; fi
sed 's/^/native: /' "$out/keys-native.txt"
go run ./cmd/glossa-keyseed delete
unset GLOSSA_KEYRING_SERVICE

node frontend/e2e/seed.mjs "$RUNNER_TEMP/lib"
export GLOSSA_LIBRARY="$RUNNER_TEMP/lib/library.db"

echo "== Use today's app, then open the Rust window =="
GLOSSA_TRIAL_SEED='localStorage.setItem("glossa.theme", JSON.stringify("dark")); localStorage.setItem("glossa.ink.pen", JSON.stringify({colour:"#c0392b",width:3,tool:"pen"})); localStorage.setItem("glossa.trial.marker", "saved by the Wails app");' \
  build/bin/old/OpenGlossa.app/Contents/MacOS/OpenGlossa & pid=$!
for _ in $(seq 90); do kill -0 $pid 2>/dev/null || break; sleep 1; done
kill $pid 2>/dev/null && echo "today's app had to be stopped" || true
GLOSSA_TRIAL_OUT="$out" GLOSSA_TRIAL_TOUR="$root/trial/rust-window/tours/screens.js" \
  build/bin/new/OpenGlossa.app/Contents/MacOS/OpenGlossa & pid=$!
for _ in $(seq 150); do kill -0 $pid 2>/dev/null || break; sleep 1; done
kill $pid 2>/dev/null && echo "the tour had to be stopped" || true
cat "$out/report.txt"
