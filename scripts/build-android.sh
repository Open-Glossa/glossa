#!/usr/bin/env bash
# Builds the Android trial app: the interface, the Go core (gomobile) and a debug APK in build/bin.
# Needs Go, Rust (rustup), Node, JDK 17 or later, Gradle 8.13 or later, and the Android SDK with an NDK (ANDROID_HOME).
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
: "${ANDROID_HOME:?set ANDROID_HOME to the Android SDK}"

npm ci --prefix frontend
npm run build --prefix frontend
rm -rf android/app/src/main/assets
mkdir -p android/app/src/main/assets android/app/libs build/bin
cp -R frontend/dist/. android/app/src/main/assets/

# gomobile and gobind at the version go.mod names.
tools="$(mktemp -d)"
trap 'rm -rf "$tools"' EXIT
version="$(go list -m -f '{{.Version}}' golang.org/x/mobile)"
GOBIN="$tools" go install "golang.org/x/mobile/cmd/gomobile@$version"
GOBIN="$tools" go install "golang.org/x/mobile/cmd/gobind@$version"
# Phones are arm64. An amd64 build is only for the CI emulator check.
# The store tag leaves out the desktop's updater.
# OpenGlossa's Google sign-in client, when the build has it (docs/google-signin.md).
ld="-s -w"
if [ -n "${GLOSSA_GOOGLE_CLIENT_ID:-}" ]; then
  ld="$ld -X github.com/Perlsowisdom/glossa/internal/plugin.GoogleClientID=$GLOSSA_GOOGLE_CLIENT_ID -X github.com/Perlsowisdom/glossa/internal/plugin.GoogleClientSecret=$GLOSSA_GOOGLE_CLIENT_SECRET"
fi
# The Rust core for each target, which gomobile's build links in.
targets="${ANDROID_TARGETS:-android/arm64}"
for t in ${targets//,/ }; do bash ./scripts/build-core.sh "android_${t#android/}"; done
PATH="$tools:$PATH" gomobile bind -target="$targets" -androidapi 26 -tags store -trimpath -ldflags="$ld" \
  -javapkg io.github.perlsowisdom.glossa.core -o android/app/libs/glossa.aar ./mobile

# GLOSSA_ANDROID_KEY is "password:keystore in base64" (docs/android.md). Without it the builder's debug key signs.
if [ -n "${GLOSSA_ANDROID_KEY:-}" ]; then
  export GLOSSA_ANDROID_KEYSTORE="$tools/signing.p12"
  export GLOSSA_ANDROID_KEYSTORE_PASSWORD="$(printf '%s' "${GLOSSA_ANDROID_KEY%%:*}" | tr -d '[:space:]')"
  (umask 077; printf '%s' "${GLOSSA_ANDROID_KEY#*:}" | tr -d '[:space:]' | base64 -d > "$GLOSSA_ANDROID_KEYSTORE") ||
    { echo "GLOSSA_ANDROID_KEY is not whole: copy the key again." >&2; exit 1; }
fi
gradle -p android --no-daemon assembleDebug
cp android/app/build/outputs/apk/debug/app-debug.apk build/bin/Glossa-android-trial.apk
if [ -n "${GLOSSA_ANDROID_KEY:-}" ]; then
  # Another key would make an app that phones refuse to install over the one they have.
  apksigner="$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -n 1)/apksigner"
  "$apksigner" verify --print-certs build/bin/Glossa-android-trial.apk | grep -q "SHA-256 digest: $(cat android/signing-cert.sha256)" ||
    { echo "The APK is not signed with OpenGlossa's key (android/signing-cert.sha256)." >&2; exit 1; }
  echo "Signed with OpenGlossa's key."
  "$apksigner" verify --print-certs build/bin/Glossa-android-trial.apk | grep "SHA-1 digest" # Google asks for it when registering an Android client
fi
ls -lh build/bin/Glossa-android-trial.apk
