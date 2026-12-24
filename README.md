<p align="center"><img src="branding/png/app-icon-128.png" width="96" alt="txtkit icon"></p>

# txtkit

A small, fast text editor for Windows, macOS and Linux. One executable, instant start, huge files, no lost work,
and first-class Markdown. Free and open source (MIT).

> Status: version 0.9.x, on the way to 1.0. No release under the name txtkit yet; build it from source. macOS is where it is tried by hand, Windows and Linux builds are made by CI and little tested.

## Why

- **Lossless.** Line endings and encodings are kept exactly as found; saving is atomic. The status bar tells what was detected and why.
- **Never lose work.** Changed documents are asked about before closing; unsaved tabs survive a crash or shutdown and come back at the next start (or, as a setting, every exit, without asking).
- **Fast.** Virtualised view on a rope buffer: a 100 MB file opens in about a second and scrolls smoothly; idle CPU is near zero.
- **Markdown at its best.** Formatting bar, shortcuts, smart lists and tables, reference links, footnotes, lint with quick fixes, live preview beside the source.
- **SQL and clean-up.** Turn lines into quoted lists, `IN` values or `INSERT` rows for seven dialects, and convert scripts between T-SQL and PostgreSQL; trim lines and normalise spaces, quotes and dashes in any file.
- **CSV and TSV**. Change delimiter and quote character, trim columns, quotes per column, column order, sort and filter rows, align columns, odd lines marked while typing, check, SQL `INSERT` and `UPDATE`, JSON both ways with nested data, Excel `.xlsx` export and import.
- **JSON**. Format, minify, sort names, validate with line and column, copy the path at the cursor, convert JSON Lines; errors marked while typing, outline tree, query by path, compare, CSV. Base64 and HTML-to-JSON-string on any file.
- **Find in Files**. Search a folder or the open tabs, see every match, preview each replacement before Replace All.
- **Tabs.** Pin, drag to reorder, reopen closed ones, pick from a list when they do not all fit.
- **Quick Open.** `Ctrl+P` finds files by name or by their text, with favourite and recent folders; slow searches show progress and can be stopped.
- **Power tools.** Column mode, sort, align, wrap, modify lines, regex search and replace, bookmarks, folding, 30 languages with highlighting, log file colouring, command palette.
- **Portable.** Settings, log and backups sit next to the program when its folder is writable.

## Download

There is no release yet. Releases will appear on the [releases page](https://github.com/pascalgroner/txtkit-rs/releases) with a Windows installer and
portable zip, a macOS disk image and a Linux archive, each with SHA256 checksums. Install steps: [docs/DOWNLOADS.md](docs/DOWNLOADS.md).

## Quick start

| | |
| --- | --- |
| Quick Open | `Ctrl+P` |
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
