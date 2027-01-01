#!/usr/bin/env bash
# Builds the Rust core (core/) for the web version: core/lib/web/glossacore.wasm. Needs Rust, clang and
# the WASI C library (Ubuntu: sudo apt install clang llvm wasi-libc libclang-rt-dev-wasm32).
set -euo pipefail
cd "$(dirname "$0")/../core"
rustup target add wasm32-wasip1 >/dev/null
export CC_wasm32_wasip1="${CC_wasm32_wasip1:-clang}" AR_wasm32_wasip1="${AR_wasm32_wasip1:-llvm-ar}"
export CFLAGS_wasm32_wasip1="${CFLAGS_wasm32_wasip1:---sysroot=/usr -isystem /usr/include/wasm32-wasi} -DSQLITE_THREADSAFE=0"
# The plugin engine's C code builds with the same clang, not a WASI SDK of its own.
export RQUICKJS_SYS_NO_WASI_SDK=1
cargo rustc --release --locked --lib --crate-type cdylib --target wasm32-wasip1
mkdir -p lib/web
cp target/wasm32-wasip1/release/glossacore.wasm lib/web/
