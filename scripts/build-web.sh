#!/usr/bin/env bash
# Builds the website into build/web: static files that any web server can serve. The homepage (site/) is at the
# top and the web version of Glossa is in app/.
set -euo pipefail
cd "$(dirname "$0")/.."

site="$PWD/build/web"
out="$site/app"
rm -rf "$site"
npm --prefix frontend run build:web
# sqlite3_dotlk: a browser has no file locks or shared memory (internal/sqldriver).
GOOS=js GOARCH=wasm go build -tags sqlite3_dotlk -trimpath -ldflags "-s -w" -o "$out/glossa.wasm" ./cmd/glossa-web
cp "$(go env GOROOT)/lib/wasm/wasm_exec.js" "$out/"
cp LICENSE LICENSE-EXCEPTION.md NOTICE THIRD-PARTY-NOTICES.md "$out/"
cp site/index.html docs/store/logo-name-light.svg docs/store/logo-name-dark.svg docs/images/read.png "$site/"
