# Building from source

Rust 1.89 or newer (`rustup`), then `cd txtkit && cargo build --release`. The binary is `target/release/txtkit`
(`.exe` on Windows). `cargo test` runs the whole automated suite without opening a window.

## GUI libraries per platform

The GUI is [egui](https://github.com/emilk/egui) through `eframe`, drawing with OpenGL (`glow`). No web view, no GTK/Qt.

| Platform | Window and input | OpenGL | File dialogs | Clipboard | System packages to build |
| --- | --- | --- | --- | --- | --- |
| Windows | Win32 (winit) | WGL (opengl32, ships with Windows) | native Win32 (rfd) | Win32 (arboard) | Visual Studio Build Tools (MSVC) with the Windows SDK; `rc.exe` from the SDK gives the exe its icon |
| macOS | Cocoa (winit) | system OpenGL framework | native Cocoa (rfd) | NSPasteboard (arboard) | Xcode command line tools |
| Linux | X11 or Wayland (winit, libraries loaded at run time) | libGL (Mesa or vendor driver) | XDG desktop portal (rfd) | X11 (arboard) | see below |

Linux packages (Debian/Ubuntu names):

```text
sudo apt-get install build-essential libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libgl1-mesa-dev
```

At run time a Linux desktop needs a working OpenGL 2.1 driver and, for file dialogs, an XDG desktop portal
(`xdg-desktop-portal` with a GTK, KDE or GNOME backend). The update check needs `curl`.

## Target platforms

| Release archive | Rust target | Built on (CI) |
| --- | --- | --- |
| windows-x64 | `x86_64-pc-windows-msvc` | windows-latest |
| windows-x86 | `i686-pc-windows-msvc` | windows-latest (cross) |
| windows-arm64 | `aarch64-pc-windows-msvc` | windows-latest (cross) |
| macos-universal | `x86_64-apple-darwin` + `aarch64-apple-darwin`, joined with `lipo` | macos-latest |
| linux-x64 | `x86_64-unknown-linux-gnu` | ubuntu-latest |
| linux-x86 | `i686-unknown-linux-gnu` | ubuntu-latest (needs `gcc-multilib` and 32-bit libraries) |
| linux-arm64 | `aarch64-unknown-linux-gnu` | ubuntu-24.04-arm |

**Status of the targets:** Windows x64 is developed and tested on real hardware. Windows x86 and ARM64, macOS universal and all Linux targets are built by the CI workflow only; the 32-bit and ARM targets (Windows x86, Windows ARM64, Linux x86, Linux ARM64) are **untested and may need rework**, and are marked optional in the workflow (a failing optional build does not stop a release). Reports and fixes for these are welcome.

Windows builds link the C runtime statically (`txtkit/.cargo/config.toml`), so no Visual C++ redistributable is needed.
Cross builds locally: `rustup target add <target>` then `cargo build --release --target <target>`.

## Windows tips

Run cargo from a "Developer Command Prompt" or after `VsDevCmd.bat -arch=x64`, so the MSVC linker is found (Git's `link.exe` must not shadow it).

## Release profile

`opt-level = "z"`, LTO, one codegen unit; `panic = "unwind"` (a panic in one frame is caught and logged) and line tables are kept so that
crash backtraces are readable when `txtkit.pdb` sits next to the exe. Typical size: about 6 MB.

## Test run

`./test-run.sh` (macOS, Linux) or `test-run.cmd` (Windows; it runs `test-run.ps1`, and can be started with a double-click) in the project root starts the newest build under
`txtkit/target` and follows its log. Build first with `cargo build --release`. The copy runs from
`txtkit/target/test-run` with its help file, and keeps settings, log and unsaved tabs in `~/txtkit-test`, so
the real ones are not touched. `--logs-only` (`-LogsOnly`) only follows the log.

## Packaging

`python tools/package.py <os> <arch> <binary> <outdir>` creates the archive of a release (see [RELEASING.md](RELEASING.md)).
`python3 tools/build_help.py` builds the help file `help/txtkit-en.dochelp` from `manual/` (the folder is not in git);
`package.py`, `make_dmg.py` and `build_installer.py` build it themselves and place it in `help/` beside the program
(macOS: `txtkit.app/Contents/Resources/help/`). A debug build also finds it in the repository's `help/` folder.
`--check` only checks the pages (pre-commit hook and CI). Format and rules: [manual/BUILD-HELP.md](../manual/BUILD-HELP.md).
`python tools/make_icns.py branding/png txtkit/assets/icon/txtkit.icns` rebuilds the macOS icon;
`python branding/tools/build_all.py` rebuilds the whole logo kit (needs the logo-design skill's renderer, see `branding/BRAND-GUIDE.md`).
