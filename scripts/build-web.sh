#!/usr/bin/env bash
# Builds the web version of Glossa into build/web: static files that any web server can serve.
set -euo pipefail
cd "$(dirname "$0")/.."

out="$PWD/build/web"
rm -rf "$out"
npm --prefix frontend run build:web
bash ./scripts/build-core-web.sh
cp core/lib/web/glossacore.wasm "$out/"
# The Go program calls the Rust core, the other .wasm, for its databases and search.
GOOS=js GOARCH=wasm go build -trimpath -ldflags "-s -w" -o "$out/glossa.wasm" ./cmd/glossa-web
cp "$(go env GOROOT)/lib/wasm/wasm_exec.js" "$out/"
cp LICENSE LICENSE-EXCEPTION.md NOTICE THIRD-PARTY-NOTICES.md "$out/"
