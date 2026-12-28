# Downloads

All versions are on the [releases page](https://github.com/pascalgroner/txtkit-rs/releases); each release (`v0.9.<build>`) holds one
archive per platform and a `SHA256SUMS` file. The newest one is at
[releases/latest](https://github.com/pascalgroner/txtkit-rs/releases/latest).

New releases currently hold the **Windows x64** and **macOS** files only; the other files below are in older releases.

| System | Archive | Notes |
| --- | --- | --- |
| Windows 10/11, 64-bit Intel/AMD | `txtkit-<version>-windows-x64-setup.exe` or `...-windows-x64.zip` | installer or portable; the right choice for most PCs |
| Windows, all installers | `txtkit-<version>-windows-setups.zip` | the x64, x86 and ARM64 installers in one zip, for networks that block `.exe` downloads; unzip, then run the one for your PC |
| Windows 32-bit | `...-windows-x86-setup.exe` or `...-windows-x86.zip` | not tested by the maintainer |
| Windows on ARM | `...-windows-arm64-setup.exe` or `...-windows-arm64.zip` | not tested by the maintainer |
| macOS (Intel and Apple silicon) | `...-macos-universal.dmg` or `...-macos-universal.zip` | contains `txtkit.app`; built by CI, little tested |
| Linux 64-bit Intel/AMD | `...-linux-x64.tar.gz` | built by CI, little tested |
| Linux 32-bit | `...-linux-x86.tar.gz` | not tested by the maintainer |
| Linux ARM64 | `...-linux-arm64.tar.gz` | not tested by the maintainer |

## Install

**Windows installer** (`...-setup.exe`): for all users or only you, choose the folder, optionally add to PATH and pick the file
types it opens (`.md`, `.log`, `.txt` are ticked). When it starts it looks for a newer version (4 seconds at most).

**macOS disk image** (`...-macos-universal.dmg`): open it and drag txtkit onto Applications. Built by `python3 tools/make_dmg.py <app zip> <outdir>` on a Mac
([RELEASING.md](RELEASING.md#macos-signing-and-notarising)).

**Portable** (all systems): unpack the archive anywhere and run the program; keep the folder writable to use portable mode
(settings, log and backups next to the program), or put it below `Program Files`/`/usr/local/bin` and the settings go to your user data folder.

- **Windows:** Windows SmartScreen may warn about an unsigned program: "More info", "Run anyway". Optional: `txtkit.exe --register-file-types` adds "Open with" entries and "Open with txtkit" to the right-click menu (Windows 11: under "Show more options").
- **macOS:** the app is signed and notarised. Move it to Applications if you like. Version 0.9.148 and older are not
  notarised: at the first start right-click `txtkit.app`, "Open", confirm.
- **Linux** (glibc 2.35 or newer, for example Ubuntu 22.04 or Debian 12): `tar xzf txtkit-<version>-linux-x64.tar.gz`, run `./txtkit`. For a menu entry copy `txtkit.desktop` to
  `~/.local/share/applications/` and `txtkit.png` to `~/.local/share/icons/`, and set `Exec=` to the full path.
  Needs OpenGL and, for file dialogs, an XDG desktop portal.

## Check the download

```text
sha256sum -c SHA256SUMS --ignore-missing          # Linux
shasum -a 256 -c SHA256SUMS --ignore-missing      # macOS
Get-FileHash .\txtkit-<version>-windows-x64.zip   # Windows PowerShell, compare with SHA256SUMS
```
