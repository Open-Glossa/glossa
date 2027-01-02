#!/usr/bin/env bash
# Builds the Rust core (core/) into core/lib/<goos>_<goarch>, where the Go build links it from.
# Usage: scripts/build-core.sh [goos_goarch ...]   (default: this machine). Needs Rust (rustup) and a C compiler.
# Android targets also need ANDROID_HOME or ANDROID_NDK_HOME.
set -euo pipefail
cd "$(dirname "$0")/../core"
[ $# -gt 0 ] || set -- "$(go env GOOS)_$(go env GOARCH)"
for target in "$@"; do
  case "$target" in
    linux_amd64) triple=x86_64-unknown-linux-gnu ;;
    linux_arm64) triple=aarch64-unknown-linux-gnu ;;
    darwin_amd64) triple=x86_64-apple-darwin ;;
    darwin_arm64) triple=aarch64-apple-darwin ;;
    windows_amd64) triple=x86_64-pc-windows-gnu ;;
    android_arm64) triple=aarch64-linux-android ;;
    android_amd64) triple=x86_64-linux-android ;;
    *) echo "build-core: unknown target $target" >&2; exit 1 ;;
  esac
  rustup target add "$triple" >/dev/null
  case "$target" in
    darwin_*) export MACOSX_DEPLOYMENT_TARGET=11.0 ;;
    android_*)
      ndk="${ANDROID_NDK_HOME:-}"
      [ -n "$ndk" ] || ndk="$(ls -d "${ANDROID_HOME:?set ANDROID_HOME or ANDROID_NDK_HOME}"/ndk/* | sort -V | tail -n 1)"
      bin="$(ls -d "$ndk"/toolchains/llvm/prebuilt/*/bin | head -n 1)"
      var="$(echo "$triple" | tr 'a-z-' 'A-Z_')"
      export "CARGO_TARGET_${var}_LINKER=$bin/${triple}26-clang"
      export "CC_${triple//-/_}=$bin/${triple}26-clang" "AR_${triple//-/_}=$bin/llvm-ar"
      # The plugin engine's bindings are generated from the NDK's headers (core/Cargo.toml). This needs libclang.
      export "BINDGEN_EXTRA_CLANG_ARGS_${triple//-/_}=--sysroot=$bin/../sysroot"
      ;;
  esac
  cargo build --release --locked --target "$triple"
  mkdir -p "lib/$target"
  cp "target/$triple/release/libglossacore.a" "lib/$target/"
done

# Go's build cache does not see a changed library, only changed sources: this header, made from the
# libraries, is one of them, so that go build and go test link the new library.
printf '#define GC_STAMP "%s"\n' "$(cat lib/*/libglossacore.a | git hash-object --stdin)" > ../internal/search/glossacore_stamp.h
for d in sqldriver sync coretask bible/biblecore; do cp ../internal/search/glossacore_stamp.h "../internal/$d/"; done
