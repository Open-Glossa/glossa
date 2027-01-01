# Contributing to OpenGlossa

OpenGlossa is a free Bible study app, and help is welcome. You don't have to write code.

## Report a bug or suggest something

[Open an issue](https://github.com/Perlsowisdom/glossa/issues). For a bug, say what you did, what you expected and what happened, along with your OpenGlossa version and operating system. Leave out private notes, keys and library files.

## Write a plugin or theme

This needs no change to OpenGlossa itself. Start with the [plugin tutorial](docs/plugin-tutorial.md) or the [theme guide](docs/themes.md).

## Change the code

### Set up

You need Git, [Go](https://go.dev/dl/) (the version in `go.mod`) and Node.js 22. On Linux, also install `libgtk-3-dev` and `libwebkit2gtk-4.1-dev`.

Fork the repository on GitHub, clone your fork, then run these from its top folder:

```sh
npm ci --prefix plugins
npm ci --prefix frontend
npm run build --prefix frontend
bash scripts/build-core.sh
go test ./...
```

Build the interface and the Rust core before the Go commands, because the app embeds one and links the other. [building.md](docs/building.md) lists the tools they need. To build the app itself, see [building.md](docs/building.md).

### Make your change

Work on a new branch. A few things to know:

- Every feature is a command in `internal/command`. The app, the command line and AI agents all use the same commands, so nothing should work only through the interface.
- Add a test for what you changed. Don't test the wording of labels or messages.
- Write interface text in plain words, without command names or jargon.
- If you change what OpenGlossa sends over the internet, update [privacy.md](docs/privacy.md). Network features stay off until the user turns them on (the update check in the direct download is the one exception), and OpenGlossa collects no telemetry.

[AGENTS.md](AGENTS.md) has the full working rules, for people and AI agents.

### Check it

```sh
gofmt -l .                     # should print nothing
go vet ./...
go test ./...
npm test --prefix frontend
```

### Open a pull request

Say what you changed and why. If you added a feature, say where the idea came from.

The first time, a check will ask you to sign the [contributor agreement](CLA.md) by posting this comment on your pull request:

> I have read the CLA Document and I hereby sign the CLA

You keep your copyright. The agreement lets the project owner license your work, including under other terms later. You only sign once.

## Rules we can't bend

### No copying from commercial Bible software

OpenGlossa is built only from public sources and open data, to keep it free of legal claims ([ADR 0007](docs/adr/0007-clean-room.md)).

- Don't use, run, study, screenshot or copy Logos or any other commercial Bible software to work on OpenGlossa. That covers its files, file formats, databases, network traffic, content and interface. Don't decompile it.
- You can learn from published specifications, open data and open-source projects such as AndBible, BibleTime, Xiphos, Ezra Bible App, STEPBible, the SWORD Project, Calibre and KOReader. Take ideas from them, never code. Rewriting GPL code in Go is still copying it.
- Describe features in your own, general words. Don't reuse another product's screen names, layouts or text.

The one exception in the code is the importer for a user's own Logos notes and records. [AGENTS.md](AGENTS.md#clean-room-rules) sets its limits. If you're unsure whether something is allowed, ask in an issue first.

### Licences

- Dependencies must be permissive (MIT, Apache-2.0, BSD, ISC, zlib or similar). No GPL, LGPL, AGPL, SSPL or "source available" code, even as a linked library. List new ones in `THIRD-PARTY-NOTICES.md`.
- Bibles and datasets shipped with OpenGlossa must be public domain or openly licensed, with the licence recorded.
- OpenGlossa is [AGPL-3.0-only](LICENSE), with an [exception for plugins](LICENSE-EXCEPTION.md). A few parts for plugin authors are Apache-2.0, and [NOTICE](NOTICE) lists them. Your contribution takes the licence of the part you change.

### Secrets

Never commit API keys, private keys or anyone's library.
