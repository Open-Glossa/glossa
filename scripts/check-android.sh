#!/usr/bin/env bash
# Installs the APK on the running device or emulator, starts it, waits until the page has reached the Go core, and then
# uses the app as a new student would (frontend/e2e/android-journey.mjs; it needs Node and frontend/node_modules).
set -euo pipefail
apk="$1"
old="${2:-}" # an earlier version: given, updating from it is checked too
# On x86_64 the SQLite driver (modernc.org/libc) calls lstat and its like, which Android's system call filter
# forbids to apps. arm64, the phones' build, has no such calls. So on an x86_64 emulator the filter is turned off:
# Android leaves it off for apps started while SELinux is permissive. This check therefore does not try the
# filter itself; a real phone does.
if [ "$(adb shell getprop ro.product.cpu.abi | tr -d '\r')" = x86_64 ]; then
  # Just after start-up the emulator can drop this connection ("unable to connect for root: closed").
  for try in 1 2 3 4 5; do
    adb wait-for-device
    if adb root; then break; fi
    if [ "$try" = 5 ]; then echo "::error::the emulator did not give root access"; exit 1; fi
    sleep 3
  done
  adb wait-for-device
  adb shell 'setenforce 0; stop; setprop sys.boot_completed 0; start'
  timeout 300 bash -c 'until [ "$(adb shell getprop sys.boot_completed | tr -d "\r")" = 1 ]; do sleep 2; done'
  sleep 15
fi
# The emulator sometimes drops the connection, or is not yet serving, just after a start.
adb wait-for-device
timeout 120 bash -c 'until adb shell service check activity 2>/dev/null | grep -q ": found" && adb shell service check package | grep -q ": found"; do sleep 2; done'
adb install -r "$apk"
adb logcat -c
adb shell am start -W -n io.github.perlsowisdom.glossa/.MainActivity
for _ in $(seq 60); do
  log="$(adb logcat -d)"
  if grep -q "FATAL EXCEPTION\|Fatal signal" <<<"$log"; then break; fi
  if grep -q "Glossa *: core ready" <<<"$log"; then
    sleep 5 # the views' first calls
    log="$(adb logcat -d)"
    grep -q "FATAL EXCEPTION\|Fatal signal" <<<"$log" && break
    # Another app's Share button: the text must end up saved as a note.
    for _ in 1 2 3; do # an emulator still settling can lose the first one
      adb wait-for-device
      adb shell "am start -W -n io.github.perlsowisdom.glossa/.MainActivity -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT 'shared-from-another-app'" || true
      for _ in $(seq 20); do
        grep -q "Glossa *: shared saved 1" <<<"$(adb logcat -d)" && break 2
        sleep 2
      done
    done
    if ! grep -q "Glossa *: shared saved 1" <<<"$(adb logcat -d)"; then echo "::error::shared text was not saved"; exit 1; fi
    echo "::notice::Glossa started and reached its core. Failed commands: $(grep -o 'Glossa *: command [^ ]* failed' <<<"$log" | awk '{print $(NF-1)}' | sort -u | tr '\n' ' ')"
    node "$(dirname "$0")/../frontend/e2e/android-journey.mjs"
    if [ -n "$old" ]; then
      # Updating: the version a person already has, with something of theirs in it, then this one installed over it.
      adb uninstall io.github.perlsowisdom.glossa
      adb install "$old"
      adb logcat -c
      adb shell am start -W -n io.github.perlsowisdom.glossa/.MainActivity
      timeout 120 bash -c 'until adb logcat -d | grep -q "Glossa *: core ready"; do sleep 2; done'
      sleep 5
      adb shell "am start -W -n io.github.perlsowisdom.glossa/.MainActivity -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT 'kept-from-the-old-version'"
      timeout 60 bash -c 'until adb logcat -d | grep -q "Glossa *: shared saved 1"; do sleep 2; done'
      adb shell am force-stop io.github.perlsowisdom.glossa
      adb install -r "$apk"
      node "$(dirname "$0")/../frontend/e2e/android-journey.mjs" updated
    fi
    exit 0
  fi
  sleep 2
done
# Errors become annotations, so they can be read without downloading the log.
# The emulator's graphics messages share Go's tag, so they are left out.
adb logcat -d | grep -E "FATAL|Fatal signal|AndroidRuntime|OpenGlossa|GoLog|INFO:CONSOLE|Uncaught|ActivityManager.*perlsowisdom" | grep -v "s_gl\|elf_dynamic" | tail -40 |
  awk '{printf "%s%%0A", $0}' | sed 's/^/::error::OpenGlossa did not start:%0A/'
echo
exit 1
