# 0037: Moving the library

Status: Accepted (asked for by the user on 29 December 2026).

## Decision

- The data folder (library.db and what lives beside it) can be moved. `location.json` in the default folder says where it
  went. `GLOSSA_LIBRARY` and `-library` still win, and a library named that way cannot be moved from the app.
- **A move is asked for while the app runs and carried out at its next start**, before anything is open, so nothing can be
  written half way through. The database is copied with `VACUUM INTO` and checked; other files are copied and read back.
- **The old copy stays** until the person deletes it (`location.delete_old`), which removes only what was copied.
- **A missing folder stops the app** with a message. Falling back to the old place would split the person's notes.
- A folder that a sync service copies is refused unless the person insists: copying a database while it is written can
  damage it. Sync (ADR 0013) is the way to share a library between devices.
- `location.*` is for the interface and the command line only; AI apps are not offered it.

## Limits

A program that opened the library before the move and is still running (an AI app's `glossa mcp`) goes on writing to
the old copy until it is restarted. Phones keep their data where the system puts it.
