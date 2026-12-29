<p align="center"><img src="branding/png/app-icon-128.png" width="96" alt="txtkit icon"></p>

# txtkit

**The text editor with data tools built in.** Markdown, CSV, JSON, YAML, XML and SQL work out of the box, with no
plugins to find or keep up to date. One program file, the same on Windows, macOS and Linux. Free and open source (MIT).

[**Download the latest release**](https://github.com/pascalgroner/txtkit-rs/releases/latest) · [User manual](manual/README.md) ·
[All downloads and install steps](docs/DOWNLOADS.md)

## What's new in 0.9.153

- **macOS: signed and notarised.** The app and the disk image are checked by Apple; the first start needs no right-click.
- **macOS: works with Finder.** "Open With", double-click and dropping a file on the Dock icon open the file.
- **Choose your file types.** Settings > System sets which types open in txtkit, now on macOS too, and shows which app opens each type today.
- **Downloads for now: Windows x64 and macOS.** Windows 32-bit, Windows on ARM and Linux are paused; their last packages are in
  [0.9.143](https://github.com/pascalgroner/txtkit-rs/releases/tag/v0.9.143).

All changes: [Changelog](CHANGELOG.md).

## What sets txtkit apart

| | What you get |
| --- | --- |
| **SQL helpers** | Turn a pasted column into `IN` values or `INSERT` rows for seven dialects, format and check scripts, warn about `UPDATE` without `WHERE`, convert T-SQL and PostgreSQL both ways. |
| **Tree views** | An outline tree beside JSON, YAML and XML: click a key and you are there. Query and set values by path. SQL files get a statement outline. |
| **Preview beside the text** | Live Markdown preview that follows the cursor, drawn by the program itself; nothing is loaded from the network. |
| **CSV as a table** | Grid view with cell editing, sort, filter and duplicates; Excel `.xlsx` in and out; JSON and SQL export. |
| **At home on your system** | Windows: installer, "Open with txtkit" in Explorer and file types to pick. macOS: universal app for Intel and Apple silicon. Command line with `file:line:column` and `--wait` for `$EDITOR`. |
| **One file, one config** | A single executable. Settings are one readable `txtkit.toml` next to it, so copying the folder moves your whole setup. |
| **Your text stays yours** | No account, no telemetry, no AI. The program looks for a new version only when you press the button (the Windows setup also checks once when it starts). Line endings and encodings are kept as found; unsaved tabs survive a crash. |

> Status: version 0.9.x, on the way to 1.0. macOS is where it is tried by hand; the Windows build is made by CI and little
> tested. The macOS app is notarised by Apple; the Windows installer is not signed, so Windows asks for confirmation on first start.

## Also in the box

- **Big files.** A rope buffer and a virtualised view: a 100 MB log opens in about a second and scrolls smoothly. One
  extremely long line (minified data) is slow; format it first.
- **Search.** Regular expressions, find and replace in files or open tabs with a preview before Replace All, Search and Open (`Ctrl+P`).
- **Editing.** Column mode, sort, align, wrap, bookmarks, folding, 30 languages with highlighting, command palette.
- **Tabs.** Pin, reorder, reopen closed ones, compare with the saved file or another tab.

## Quick start

| | |
| --- | --- |
| Search and Open | `Ctrl+P` |
| Command palette | `Ctrl+Shift+P` |
| Help for the current function | `F1` |
| All shortcuts | Help > Keyboard Shortcuts |
| Find / replace | `Ctrl+F` / `Ctrl+H` (plain, backslash escapes, regular expressions) |
| Find / replace in files | `Ctrl+Shift+H` (a folder or the open tabs, preview before replacing) |
| Column mode | `Alt+C` or `Alt+drag` |
| Markdown preview: beside the source / alone | `Ctrl+Shift+M` / `Ctrl+Shift+U` |
| Markdown formatting | bar below the menu, or `Ctrl+B`, `Ctrl+I`, `Ctrl+K`, `Ctrl+1..6` |
| Settings | `Ctrl+,` |

On macOS read `Cmd` for `Ctrl`; a few keys differ ([table](docs/SPECIFICATION.md#keys-that-differ-on-macos)).

Command line: `txtkit [options] [file[:line[:col]] ...]`, `-` reads standard input, `--wait` makes it usable as `$EDITOR`
(see `txtkit --help`).

## Documentation

- [User manual](manual/README.md): the help pages, also built into the help file the app opens with `F1`
- [Product requirements](docs/PRD.md) and [detailed specification](docs/SPECIFICATION.md) for version 1.0, including the requests for later versions
- [Building from source](docs/BUILDING.md) (platforms, GUI libraries)
- [Releasing](docs/RELEASING.md) (version and build number, workflow, download layout)
- [Testing](docs/TESTING.md) (automated tests, manual checklist)
- [AI-assisted development](docs/AI-DEVELOPMENT.md) (Claude Code setup, recommended plugins and skills)
- [Changelog](CHANGELOG.md), [Contributing](CONTRIBUTING.md), [Security](SECURITY.md)
- [Logo and brand guide](branding/BRAND-GUIDE.md)

## Build

```text
cd txtkit
cargo build --release      # target/release/txtkit
cargo test
```

Rust 1.89 or newer. Linux needs a few system libraries, see [docs/BUILDING.md](docs/BUILDING.md).

## Version numbers

`0.9.<build>`: the build number grows by one with every development round (commit). `BUILD` holds it, `tools/bump_build.py` and
the pre-commit hook in `.githooks/` keep `txtkit/Cargo.toml` in step. Version 1.0 will reset the scheme to `1.0.<build>`.

## Licence

MIT, see [LICENSE](LICENSE). Third-party components and their licences: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
Author: Pascal Groner. Supported by [Claude Code](https://claude.com/claude-code).
