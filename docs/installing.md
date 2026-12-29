# Installing OpenGlossa

## Installing (Windows)

- **Microsoft Store**: search for OpenGlossa once it is listed there. The Store installs updates.
- **Direct download**: take `OpenGlossa-<version>-windows-x64-setup.exe` from the [Releases page](https://github.com/Perlsowisdom/glossa/releases). It installs for your user only (no administrator prompt). The setup is not code-signed, so Windows SmartScreen may ask you to confirm: choose More info, then Run anyway. Compare the file with `SHA256SUMS` on the release page if you like. This build can check for updates once a day, but only if you turn that on; each update is verified with the project's own signature before it runs.

Uninstall it from Windows Settings, Apps. Your library (`%APPDATA%\Glossa`) is kept unless you tick "Also remove my library".

## Installing (macOS)

Take `OpenGlossa-<version>-macos-universal.dmg` from the [Releases page](https://github.com/Perlsowisdom/glossa/releases). It runs natively on Apple Silicon and Intel Macs with macOS 11 or later. Open the disk image and drag OpenGlossa onto Applications.

OpenGlossa is not signed by an Apple Developer account yet, so macOS asks before the first open. Do this once:

1. In Applications, right-click (or Control-click) OpenGlossa, choose **Open**, then **Open** again.
2. If there is no Open button, try to open OpenGlossa once, then go to **System Settings, Privacy & Security**, scroll down to "OpenGlossa was blocked" and choose **Open Anyway**.
3. As a last resort, in Terminal: `xattr -dr com.apple.quarantine /Applications/OpenGlossa.app`

You can compare the file with `SHA256SUMS` on the release page. Your library is in `~/Library/Application Support/Glossa`; Claude Code and Codex are found in the usual places (`~/.local/bin`, Homebrew, nvm). An unsigned app cannot replace itself, so updates on macOS are a download: if you turn on update checks, OpenGlossa tells you when a new version is out and opens its download page; drag the new OpenGlossa onto Applications again, and your library is kept. Uninstall by moving OpenGlossa to the Bin (and, if you want, deleting that folder).

## Installing (Linux)

OpenGlossa is built for 64-bit Intel/AMD (x86-64) Linux. Take one of these from the [Releases page](https://github.com/Perlsowisdom/glossa/releases):

- **Debian, Ubuntu and relatives** (Linux Mint, Pop!_OS and so on): `OpenGlossa-<version>-linux-amd64.deb`. Open a terminal where you saved it and run `sudo apt install ./OpenGlossa-<version>-linux-amd64.deb`. This also installs the libraries OpenGlossa needs (GTK 3 and WebKitGTK 4.1) and adds OpenGlossa to your application menu. It needs Ubuntu 22.04 or later, or Debian 12 or later.
- **Any other distribution**: `OpenGlossa-<version>-linux-amd64.tar.gz`. Unpack it (`tar xzf OpenGlossa-<version>-linux-amd64.tar.gz`) and run `./glossa` from the new folder. `README-linux.txt` inside says how to add it to your menu. You need GTK 3 and WebKitGTK 4.1 from your distribution (Fedora: `gtk3` and `webkit2gtk4.1`; Arch: `gtk3` and `webkit2gtk-4.1`; openSUSE: `libgtk-3-0` and `libwebkit2gtk-4_1-0`) and a glibc as new as Ubuntu 22.04's.

You can compare the file with `SHA256SUMS` on the release page. There is no AppImage or Flatpak yet. Your library is in `$XDG_CONFIG_HOME/Glossa`, which is `~/.config/Glossa` unless you have set that variable; Claude Code and Codex are found in the usual places (`~/.local/bin`, `/usr/local/bin`, npm's global folder, nvm). OpenGlossa cannot replace itself on Linux, so updates are a download: if you turn on update checks, OpenGlossa tells you when a new version is out and opens its download page; install the new `.deb` the same way (or unpack the new archive over the old program), and your library is kept. Uninstall with `sudo apt remove glossa` (or delete the unpacked folder); that keeps your library, and you can delete `~/.config/Glossa` as well if you want it gone.
