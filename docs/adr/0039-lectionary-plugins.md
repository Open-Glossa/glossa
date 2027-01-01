# ADR 0039: Plugins give the appointed readings; only free lists come with them

Status: accepted (2026-12-31)

## Context

People follow a lectionary to read through it (the Sunday readings or the daily office) and preachers write
sermons from it, usually weeks ahead. There are many lectionaries, and several belong to publishers who limit
reuse.

## Decision

- A plugin with the `lectionary` permission answers two questions: which lectionaries it has, and the readings
  between two dates. It works out its own church calendar. `lectionary.sources` and `lectionary.days` are the
  app's side, so other apps can ask too.
- The app shows the readings where reading already happens: a lectionary can be started as a reading plan
  whose days are fixed to their dates, its verses are tinted in the Bible, and the sermon writer can add a
  date's readings. The plugin's settings switch each of the three off.
- The built-in Lectionaries plugin reads JSON files from a folder the person picks. It also carries the lists that
  are free to share, so that it is useful as soon as it is turned on: the Sunday readings and the
  daily lessons of the 1928 and 1979 Books of Common Prayer, both of which are in the public domain (the 1979 daily
  office from an MIT-licensed transcription), the Sundays of the 1962 Roman Missal and the Orthodox daily readings
  (both from MIT-licensed projects); see THIRD-PARTY-NOTICES.md. The Catholic lectionary in
  use since 1970 is not shipped, as its publisher limits it. The 2019 book's Sunday table is shipped by the
  maintainer's decision; its publisher has not given permission.
- Dates are chosen with the app's own date box, which plugins also get from a form's `date` field.

## Consequences

A plan copies the readings when it is started, so changing a file does not change a plan already begun.
