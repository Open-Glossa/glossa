# Android trial

The first Android version of OpenGlossa (ADR 0008): the Go core built with gomobile, the desktop's interface in a web
view, and a thin Kotlin shell in `android/`. It is for trying out, not for release.

## Build

`scripts/build-android.sh` writes `build/bin/Glossa-android-trial.apk` (arm64, Android 8 or later). It needs the
Android SDK and an NDK. CI builds the same APK on every change (the `android` job's artifact) and starts an emulator
build to check that the page reaches the core, then uses it as a new student would with the real catalogues
(`frontend/e2e/android-journey.mjs`): download, read, add a book, restart. Screens are in the run's
`android-journey-screens` artifact. That emulator build is x86_64 and runs with Android's system call
filter off (`scripts/check-android.sh` says why), so only a real phone tries the arm64 APK as it is.

## Install on a phone

Open the APK on the phone and allow your browser or file app to install apps when asked.

CI signs with OpenGlossa's own key, so its builds install over each other and keep the notes and Bibles in the app. The key
is the repository secret `GLOSSA_ANDROID_KEY`: the keystore's password, a colon, and the PKCS#12 keystore in base64
(alias `glossa`). `android/signing-cert.sha256` is its certificate's fingerprint, and the build stops if the APK has
another. GitHub never shows a secret again, so keep a copy elsewhere: without the key, no update installs over the app.

A build without the secret (a fork, or your own computer) is signed with the builder's debug key. To change between the
two, uninstall first. **Uninstalling deletes the notes and Bibles kept in the app.**

## What works and what does not yet

The interface and every command are the desktop's. Missing from the trial:

- Choosing a folder. Files work: adding books, importing and exporting.
- Backups to a folder you choose, and printing.

Sync works through Google Drive sync, not through a folder (`docs/sync.md`). The sign-in page opens in the phone's browser and
Google's answer comes back to OpenGlossa at `127.0.0.1`; switch back to OpenGlossa when the page says you are done.
- Updates: install a newer APK by hand.
- Listening with the phone's voice, Android Auto and voice assistants (`docs/tasks/T35-android-app.md`).

## Working with other apps

- **Into OpenGlossa:** another app's Share button sends text or a link (saved as a note), or a book (EPUB, PDF, Word, HTML,
  Markdown or text, added to the library). "Open with" works for EPUB and PDF.
- **Out of OpenGlossa:** "Share" on selected Bible or book text hands it to another app, with the same licence limits and
  credit line as Copy. "Share…" on a note sends it as Markdown.
- **Online services:** keys and sign-ins are encrypted with the Android keystore and stay on the phone.

## Where things are

- `mobile/`: what the shell calls (`Start`, `Commands`, `Run`, `Close`).
- `frontend/src/mobile.ts`: gives the page the same bindings as on the desktop.
- `frontend/src/share.ts` and `android/.../Inbox.kt`: sharing to and from other apps.
- `frontend/src/phone.css` and `frontend/src/shell/phonebar.ts`: the phone's layout and its bar.
- `android/`: the shell.
