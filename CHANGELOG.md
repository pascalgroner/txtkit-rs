# Changelog

Versions are `0.9.<build>` until 1.0 (see README, "Version numbers"). Newest first.

## [0.9.153] - 2026-12-29

### Added
- Settings > System chooses the file types that open in txtkit on macOS too, and shows which app opens each type now.
- Windows: the file-type list includes `.text`, marks types for which another app was chosen in Windows, and opens the Default apps page.

### Changed
- macOS: the app and the disk image are signed and notarised by Apple, so the first start needs no right-click.

### Fixed
- The Settings window scrolls instead of growing past the window.
- macOS: "Open With" in Finder, double-click, dropping a file on the Dock icon and `open -a` now open the file instead of reporting that txtkit cannot open it.
- macOS: Finder offers txtkit for the same file extensions as Windows does, including `.toml`, `.ini`, `.cfg` and `.ps1`.

### Removed
- For now, releases hold Windows x64 and macOS only; Windows 32-bit, Windows on ARM and Linux downloads are paused.

### Security
- Linux: updated the library for desktop messages; a malformed message could cut txtkit off from the file dialogs.

## [0.9.143] - 2026-12-25

### Added
- Sort > Filter Single Occurrence Lines keeps only the lines that appear exactly once.

### Changed
- The Find and command palette buttons in the top bar are switches: coloured while open, a second click closes.
- The Save button left the top bar (File > Save and its key stay).
- This File and Convert line endings moved to the Manipulation menu; Reopen Closed Tab sits below Open Recent.
- Quick Open is now called Search and Open and has a Cancel button.
- The command palette has a button in the top bar; its entry left the File menu (it stays in Help).
- File > Export Spreadsheet is enabled for CSV and TSV tabs only; Open Recent has a Recent files heading.
- macOS and Windows use system menus, which may reach beyond the window; on macOS About, Settings and Quit are in the txtkit menu.
- Linux: every menu opens directly below the menu bar; a menu taller than the window scrolls.

## [0.9.135] - 2026-12-24

### Fixed
- macOS: the app in the zip download has a valid signature again; macOS rejected it as damaged.

## [0.9.134] - 2026-12-24

### Fixed
- Linux: the programs run on glibc 2.35 and newer (Ubuntu 22.04, Debian 12); 0.9.133 needed glibc 2.43.
- macOS: the licence texts are inside the app.

## [0.9.133] - 2026-12-24

### Added
- First public version of txtkit: a small, fast text editor for Windows, macOS and Linux with tools for Markdown, CSV,
  JSON, YAML, XML and SQL, Find in Files, a built-in help and an optional Windows installer.
