# 0034: Plugins add recordings to the Bible audio player

Status: Accepted 28 December 2026. The user: "It might make more sense to build it as a plugin though so others can build on the audio player part of it." and "I asked you to build an audio player plugin that has bible brain as one source, but the possibility of adding more in the future."

## Decision

A plugin with one or more `audio:<host>` permissions answers an `audio` handler: what recordings it has, and the
address of one chapter. Glossa's player streams it. Glossa accepts only an https address on a host named in those
permissions (`*.example.com` covers names under one host), and works out chapter order itself.

## Reasons

- Audio catalogues differ in terms and keys, so each belongs in a plugin the person turns on, with their own key.
- The player, chapter stepping and the credit line are shared, so a new catalogue needs only the two questions.
- The host list is part of the permissions, so the install screen shows it and an update that adds a host asks again.

## Consequences

- Glossa has no recordings of its own: the Audio Bibles plugin that ships with it holds the sources, and with no
  audio plugin on, the reader offers no listening.
- A plugin cannot download or play anything itself; offline copies are not part of this interface.
- The host of a recording sees the person's internet address and the chapter, like any stream.
