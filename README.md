<div align="center">

<h1>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/store/logo-name-dark.svg">
  <img src="docs/store/logo-name-light.svg" alt="OpenGlossa" width="380">
</picture>
</h1>

**Read the Bible, write your sermons and keep your work.**

Bible study that isn't locked into one ecosystem. Free, open source, and your notes and library go wherever you go. No account needed.
OpenGlossa runs on Windows, Mac and Linux, works without the internet and is [built to be open](#built-to-be-open).

[![Latest release](https://img.shields.io/github/v/release/Perlsowisdom/glossa?include_prereleases&label=release)](https://github.com/Perlsowisdom/glossa/releases)
[![CI](https://github.com/Perlsowisdom/glossa/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Perlsowisdom/glossa/actions/workflows/ci.yml)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey.svg)](#how-to-start)
[![Licence: AGPL v3](https://img.shields.io/badge/licence-AGPLv3-blue.svg)](LICENSE)
[![Status: early version](https://img.shields.io/badge/status-early%20version-orange.svg)](#how-to-start)
[![Part of the Free Use Ecosystem](https://bible.helloao.org/docs/badges/free-use-ecosystem-readme-black.svg)](https://bible.helloao.org)

[**Download OpenGlossa**](https://github.com/Perlsowisdom/glossa/releases) · [Screenshots](#screenshots) · [Get started](#how-to-start) · [Privacy](docs/privacy.md) · [Write a plugin](docs/plugin-tutorial.md)

<img src="docs/images/read.png" alt="Romans 8 in two translations side by side, with your notes on the chapter beside it" width="900">

</div>

## Why use OpenGlossa

- **You keep your work.** Your notes and sermons are saved on your own computer. You can save copies in common file types at any time.
- **You can write as you study.** Your notes and sermons sit next to the Bible text.
- **It is free.** The code is open, so anyone can see how it works or help improve it.
- **It is private.** OpenGlossa does not track you or show ads. [This page lists everything it sends over the internet](docs/privacy.md). The AI helper is optional, and it is off until you set it up.

## Built to be open

Your Bible study shouldn't be locked into one ecosystem. OpenGlossa is built to be open, not only free. You can export your notes and sermons in open formats at any time. Other apps can connect to it, and anyone can build a plugin to add what's missing.

- **Export** as Word, PDF, HTML or Markdown.
- **Connect** other apps with plugins. On your computer, programs can also use the [local API](docs/local-api.md), and AI apps can use [MCP](docs/mcp.md). You choose what to connect.
- **Build** what's missing with the [plugin tutorial](docs/plugin-tutorial.md).

<details>
<summary>Examples of what it connects with</summary>

| What moves | With |
| --- | --- |
| Notes and sermons, both ways | Obsidian, Any |
| Sources you cite | Zotero |
| Books | Calibre |
| Highlights, brought in | Readwise |
| Your library, between computers | A folder shared by OneDrive, Dropbox, iCloud, Google Drive or Syncthing |

Turn each one on in Settings, under Plugins. The Obsidian, Any, Zotero and Calibre connections work with those apps on the same computer.

</details>

## What you can do

| Study | Write | Read |
| --- | --- | --- |
| Search your Bibles, books and notes at once | Plan sermons and link each point to its passage | Show two or more translations side by side |
| See the Greek and Hebrew words behind the English | Print, or save as a Word or PDF file | Listen to a passage read aloud |
| Look up words and highlight text | Sort notes with folders, tags and lists | Follow narrated e-books, highlighted as they play |
| Add your own books and PDFs | Write by hand with a pen | Follow a reading plan |
| | | Download free Bibles, dictionaries and commentaries |

You can also keep two computers in step using a shared folder, add features with plugins and change the look with themes.

## Screenshots

<table>
<tr>
<td align="center" width="50%"><img src="docs/images/sermon.png" alt="A sermon on Romans 8 with headings, a quoted verse and a list"><br><sub>Write a sermon with its passages</sub></td>
<td align="center" width="50%"><img src="docs/images/search.png" alt="Searching for 'no condemnation' finds two translations and a note"><br><sub>Search everything at once</sub></td>
</tr>
</table>

## How to start

1. **Download OpenGlossa** from the [download page](https://github.com/Perlsowisdom/glossa/releases) and install it.

   | Your computer | File to download |
   | --- | --- |
   | Windows | the file ending in `windows-x64-setup.exe` |
   | Mac (macOS 11 or newer) | the file ending in `macos-universal.dmg` |
   | Ubuntu, Debian or Mint | the file ending in `linux-amd64.deb` |
   | Other Linux | the file ending in `linux-amd64.tar.gz` |

   Your computer may warn you the first time, because OpenGlossa is not yet signed by a company Windows or Apple knows. The [install guide](docs/installing.md) shows what to click.

2. **Choose a Bible.** OpenGlossa asks you the first time you open it. Tick one or more, then press **Download**.

3. **Write your first note** on any passage.

<div align="center">
<img src="docs/images/first.png" alt="The first screen, where you choose a Bible and press Download" width="600">
</div>

**Moving from Logos?** OpenGlossa can copy over your own notes, highlights, sermons, lists and reading plans. It does not change anything in Logos, and it cannot copy the books you bought there.

OpenGlossa is still an early version, so keep a backup of anything important. If something goes wrong or you have an idea, [tell us](https://github.com/Perlsowisdom/glossa/issues).

## Help build OpenGlossa

See [how to contribute](CONTRIBUTING.md). Developers can also read about [building OpenGlossa and using it from the command line](docs/building.md).

## Licence

OpenGlossa is free software under the [GNU Affero General Public License, version 3](LICENSE). In short, you may use, change and share it, and if you share a changed version you must share its code too.

Plugins may use any licence if they only use the [plugin interface](LICENSE-EXCEPTION.md). Some files for plugin writers use the Apache 2.0 licence. [NOTICE](NOTICE) lists them, and [this page](THIRD-PARTY-NOTICES.md) lists the other software inside OpenGlossa.
