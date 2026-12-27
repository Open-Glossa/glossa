<div align="center">

<img src="docs/store/logo-300.png" alt="Glossa logo: a pen nib with a cross" width="96" height="96">

# Glossa

**Study the Bible, write the sermon, keep your work.**

A free, open-source Bible study app for Windows, macOS and Linux.
It works offline, needs no account and has no subscription.

[**Download Glossa**](https://github.com/Perlsowisdom/glossa/releases) · [Get started](#get-started) · [Privacy](docs/privacy.md) · [Write a plugin](docs/plugin-tutorial.md)

<img src="docs/images/read.png" alt="Romans 8 in two translations side by side, with your notes on the chapter beside it" width="900">

</div>

## Why Glossa

- **Your work is yours.** Notes, sermons and highlights stay on your computer, and you can export them in open formats whenever you like.
- **Writing comes first.** Notes and sermons sit beside the text you are studying, not in another program.
- **Free for good.** Glossa is licensed under the AGPL, so anyone can use it, study it and improve it.
- **Quiet by default.** No tracking and no ads. [Every use of the internet is listed](docs/privacy.md). The AI assistant is optional and stays off until you choose a provider.

## Write sermons and notes

Outline a sermon, quote the passage and link your points to their verses. Then print it, or save it as Word, PDF, Markdown or a web page.

<img src="docs/images/sermon.png" alt="A sermon on Romans 8 with headings, a quoted verse and a list" width="900">

## Find it again

One search covers your Bibles, books and notes.

<img src="docs/images/search.png" alt="Searching for 'no condemnation' finds two translations and a note" width="900">

## Everything else on your desk

- Read translations side by side, with an interlinear view for the Greek and Hebrew
- Look up words, highlight, and have a passage read aloud
- Add your own EPUBs and PDFs, or download free Bibles, dictionaries and commentaries
- Keep order with folders, tags and lists, and follow a reading plan
- Write by hand with a pen
- Sync between your computers through a folder you choose
- Extend it with plugins and themes

## Get started

1. **Install** Glossa for your system from the [Releases page](https://github.com/Perlsowisdom/glossa/releases).

   | System | File to download |
   | --- | --- |
   | Windows | `Glossa-<version>-windows-x64-setup.exe` |
   | macOS 11 or later | `Glossa-<version>-macos-universal.dmg` |
   | Debian, Ubuntu, Mint | `Glossa-<version>-linux-amd64.deb` |
   | Other Linux (x86-64) | `Glossa-<version>-linux-amd64.tar.gz` |

   Glossa is not code-signed yet, so Windows and macOS warn you the first time. The [installing guide](docs/installing.md) shows what to click.

2. **Pick a Bible.** Glossa offers one on first start. Press **Download** and you are reading.

3. **Make your first note** on any passage.

<div align="center">
<img src="docs/images/first.png" alt="The first screen: pick a Bible and press Download" width="600">
</div>

**Coming from Logos?** Glossa can import your own notes, highlights, sermons, lists and reading plans. It reads a copy, changes nothing in Logos, and does not bring over the books you bought there.

Glossa is in alpha and changing quickly, so keep a backup of work you care about. The screenshots show the development version, which may be ahead of the latest download. Found a problem or want something? [Open an issue](https://github.com/Perlsowisdom/glossa/issues).

## For developers

Everything Glossa does is a command, so the app, the command line and AI agents (over MCP) can all drive it. See [building and the command line](docs/building.md).

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md) first. Glossa is designed clean-room from public sources: contributions must not use or copy any commercial Bible software.

## Licence

Glossa is licensed under the GNU Affero General Public License, version 3 only (AGPL-3.0-only): see [LICENSE](LICENSE). Plugins that talk to Glossa only through the documented plugin interface are not covered by the AGPL and may use any licence: see [LICENSE-EXCEPTION.md](LICENSE-EXCEPTION.md).

Writing a plugin? Start with [the tutorial](docs/plugin-tutorial.md).

These parts are licensed under Apache-2.0, so plugin authors can copy them freely: the built-in plugins in `plugins/` ([plugins/LICENSE](plugins/LICENSE)), `docs/glossa.d.ts`, and the example plugins. [NOTICE](NOTICE) lists them, and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) lists the software built into Glossa and its licences.

Versions 0.4.0-alpha to 0.12.0-alpha were released under MIT OR Apache-2.0 and stay available under those terms. The new licence applies from the next release.

Contributions need a signed contributor agreement: see [CLA.md](CLA.md) and [CONTRIBUTING.md](CONTRIBUTING.md).
