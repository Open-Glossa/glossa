# Syncing through Google Drive, iCloud, OneDrive or Dropbox

OpenGlossa has no sync server and no account. It keeps its encrypted sync files in a folder, and your own cloud app copies that
folder between your devices. So any service that gives you a folder on your computer works, with no sign-in inside OpenGlossa.
The synced copy is not encrypted against whoever can open the folder or account it is kept in, unless you switch encryption
on (Options → Encrypt the synced copy). OpenGlossa then makes a key for you to save, and each other device asks for it (see
`docs/privacy.md`).

Choose the folder in Settings → Sync. OpenGlossa makes a `Glossa Sync` folder inside it. A library folder of books can live in
a cloud folder too (Library → Add books → Choose a folder).

## A phone, or no cloud app

A phone has no folder that a cloud app keeps in step, so it syncs through a sync plugin. Today that is Google Drive sync
(`plugins/googledrive/README.md`), which signs in to your own Drive. Your library stays on each device, and only the
encrypted synced copy goes to Drive.

To keep a computer and a phone in step, set both up the same way:

On each device, open Settings → Sync and press "Sign in with Google". That is all: sync starts, and a device that already
has notes of its own is backed up first. Whoever can open your Drive can read the synced copy. To prevent that, switch on
"Encrypt the synced copy" under Options on the first device, save the key it shows, and enter it on the others.

A build without OpenGlossa's own Google client (`docs/google-signin.md`) has no such button: turn on Google Drive sync in
Settings → Plugins, enter your own client ID and secret (its "Setup guide" shows how to make them), sign in, and use the same
client on every device.

A computer that already syncs through a folder moves over by turning sync off there and setting it up again with Google
Drive. Nothing on the computer is removed.

The phone syncs when you open OpenGlossa, every few minutes while it is on the screen, and when you leave it.

## The one thing to get right

Keep the folder **on this computer**, not only in the cloud. Cloud apps can leave a stand-in ("placeholder") for a file and
download it when something opens it. OpenGlossa will not trigger that download from a check; if it meets a file that is only in
the cloud it says: "This file is only in the cloud. Choose 'Always keep on this device' for the folder in your cloud app."

| Service | What to do |
| --- | --- |
| Google Drive | Install Google Drive for desktop and make a folder inside My Drive. Keep My Drive on this computer ("Mirror files" in Google's app) rather than streaming it. |
| iCloud Drive, Windows | Install iCloud for Windows, make a folder in iCloud Drive, right-click it and choose "Always keep on this device". |
| iCloud Drive, Mac | Make a folder in iCloud Drive. If a file shows a cloud icon, choose Download Now. |
| iCloud Drive, Linux | Apple has no iCloud app for Linux. |
| OneDrive | Make a folder in OneDrive, right-click it and choose "Always keep on this device". |
| Dropbox | Make a folder in Dropbox. With online-only files, right-click it and choose "Make available offline". |

These settings are in each service's own app and their wording can change; OpenGlossa never reads or changes them. Whether a
service's app keeps every file local depends on its own settings and plan; the research notes in
`docs/sources/online-book-hosting.md` mark what was confirmed and what was not.

## How OpenGlossa recognises a cloud folder

When you choose a folder for sync or books, OpenGlossa looks at where it is and, if it is inside a known cloud folder, shows that
service's one-line tip under it. It uses only well-known places (`cloud.check`, `internal/cloudfolder`):

| System | Where it looks |
| --- | --- |
| Windows | `%OneDrive%`, `%OneDriveConsumer%`, `%OneDriveCommercial%`; `OneDrive*`, `Dropbox*`, `Google Drive*`, `iCloudDrive` under your user folder; a `My Drive` or `Shared drives` folder (Google Drive for desktop's drive letter); the folders in Dropbox's `info.json` under `%APPDATA%\Dropbox` or `%LOCALAPPDATA%\Dropbox` |
| macOS | The same folders under your home folder; `~/Library/Mobile Documents` (iCloud Drive); `~/Library/CloudStorage/GoogleDrive-*`, `OneDrive-*`, `Dropbox*`; `My Drive`; `~/.dropbox/info.json` |
| Linux | `OneDrive*`, `Dropbox*` under your home folder; a `My Drive` folder; `~/.dropbox/info.json` |

It reads Dropbox's `info.json` and nothing else of any cloud app's, and changes nothing.

## Files only in the cloud

- **Windows:** a file the cloud app has not downloaded has the "recall on data access", "recall on open" or "offline"
  attribute. OpenGlossa reads the attribute only, never the file.
- **macOS:** iCloud leaves a `.name.icloud` stand-in in place of a file it has not downloaded.
- **Linux:** nothing is checked.

Sync stops on such a file with the message above, and a library scan lists it under "Why some files were not added" instead
of reading it or treating the book as deleted.
