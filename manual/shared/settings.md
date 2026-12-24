<!-- doc: id=settings; type=feature; title=Settings; order=90; parent=overview -->
# Settings

`Ctrl+,` opens the settings window with the sections Files, View, Advanced and System, and a search field.
Changes apply at once and are saved to `txtkit.toml`.

## Highlights

- Restore the session, ask before closing changed tabs, backup timing.
- Theme (system, light, dark or your own), title format, line numbers, word wrap, Markdown preview mode.
- File watching: ask, reload automatically, or off.
- System: command line entry, "Open with" entries and file types.

## Where settings are kept

When the program folder is writable, settings, log and backups are kept next to the program, so the folder can be
copied to another computer. Otherwise they go to your user data folder.

## Themes

Your own themes are TOML files in the `themes` folder next to the settings: a base theme plus the colours you change.
View > Reload Themes reads them again.
