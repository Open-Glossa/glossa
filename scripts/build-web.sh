#!/usr/bin/env bash
# Builds the web version of Glossa into build/web: static files that any web server can serve.
set -euo pipefail
cd "$(dirname "$0")/.."

out="$PWD/build/web"
rm -rf "$out"
npm --prefix frontend run build:web
# sqlite3_dotlk: a browser has no file locks or shared memory (internal/sqldriver).
GOOS=js GOARCH=wasm go build -tags sqlite3_dotlk -trimpath -ldflags "-s -w" -o "$out/glossa.wasm" ./cmd/glossa-web
cp "$(go env GOROOT)/lib/wasm/wasm_exec.js" "$out/"
cp LICENSE LICENSE-EXCEPTION.md NOTICE THIRD-PARTY-NOTICES.md "$out/"
