<!-- doc: id=settings; type=feature; title=Settings; order=90; parent=overview -->
# Settings

`Ctrl+,` opens the settings window with the sections Files, View, Advanced and System, and a search field.
Changes apply at once and are saved to `txtkit.toml`.

## Highlights

- Restore the session, ask before closing changed tabs, backup timing.
- Theme (system, light, dark or your own), title format, line numbers, word wrap, Markdown preview mode.
- File watching: ask, reload automatically, or off.
- System: command line entry, "Open with" entries and file types.

## Open file types with txtkit

On Windows and macOS, Settings > System has one switch for each of the common text types (`.txt`, `.md`,
`.log`, `.csv`, `.json`, `.yaml` and more). Switch a type on to open such files in txtkit with a double-click.
**Known file types** lists every extension for which txtkit appears under "Open With".

- **macOS:** no administrator rights are needed. macOS asks you to confirm a change. The page shows which app
  opens each type now. Extensions of one type, such as `.yml` and `.yaml`, change together. Switching a type off
  gives it back to the app that had it, or to TextEdit. This needs macOS 12 or newer and the txtkit app; otherwise the switches are greyed and the page says why.
- **Windows:** if you chose another app for a type in Windows, the type is marked, because a program cannot
  override that choice. **Open Default Apps** opens the Windows settings where you can change it. When txtkit is
  installed for all users, a change asks for administrator rights.

## Where settings are kept

When the program folder is writable, settings, log and backups are kept next to the program, so the folder can be
copied to another computer. Otherwise they go to your user data folder.

## Themes

Your own themes are TOML files in the `themes` folder next to the settings: a base theme plus the colours you change.
View > Reload Themes reads them again.
