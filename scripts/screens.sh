#!/usr/bin/env bash
# Temporary: see .github/workflows/screens.yml. The root and SELinux steps are check-android.sh's.
set -euo pipefail
for try in 1 2 3 4 5; do adb wait-for-device; adb root && break; sleep 3; done
adb wait-for-device
adb shell 'setenforce 0; stop; setprop sys.boot_completed 0; start'
timeout 300 bash -c 'until [ "$(adb shell getprop sys.boot_completed | tr -d "\r")" = 1 ]; do sleep 2; done'
sleep 20
adb install -r "$1"
node frontend/e2e/android-screens.mjs
