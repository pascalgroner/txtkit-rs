<!-- doc: id=editor; type=feature; title=Editing text; order=10; parent=overview -->
# Editing text

txtkit edits any text file. It keeps the file as it was found: encoding, byte order mark and line endings stay
unchanged unless you change them. Every command is one undo step.

## Highlights

- Opens files of 100 MB in about a second; scrolling stays smooth.
- Tabs that you did not save come back after a crash or the next start.
- Column mode (`Alt+C` or `Alt`+drag) types on many lines at once.
- Command palette (`Ctrl+Shift+P`) finds every command by name.

## Files and tabs

- Open with `Ctrl+O`, Search and Open with `Ctrl+P` (by file name or by text inside the files), or drop files on the window.
- The status bar shows encoding, line ending and language. File > Reload as, Save with encoding and Convert line
  endings change them.
- Save writes a temporary file first, so a failed save leaves the original untouched.
- Tabs can be pinned, dragged and reopened (`Ctrl+Shift+T`).
- A big file (5 MB and more) shows a spinner with `Loading big file` and the progress, then `Preparing big file`
  until the text appears. A large file that is one single line (for example minified JSON) can keep the window
  busy for a long time.

## Top bar and This File

- macOS: the menus are in the menu bar at the top of the screen; About, Settings and Quit are in the **txtkit** menu.
- Windows: the menu bar of the window is a system menu; its lists may reach beyond the window.
- Linux: the menus open inside the window; in a small window a long menu scrolls.
- In the system menus of macOS and Windows, **↗** marks an entry that opens its result in a new tab.
- The **Find** button and the button with the prompt sign (command palette, `Ctrl+Shift+P`) in the top bar are switches:
  coloured while open, a second click closes. Save with `Ctrl+S` or File > Save.
- **Format Document** lays out JSON, XML, YAML and SQL, and aligns Markdown tables.
- The **check light** is green when the file has no findings and red with their number; a click goes to the first.
- Manipulation > This File: compare with the saved file or with another tab line by line, reload from disk (asks before it
  discards changes), copy the file path, open the containing folder.
- The status bar shows words and characters of the selection, the path at the cursor in JSON, YAML and XML files,
  and the number of documents in a YAML file.

## Lines and text

- Lines menu: duplicate, delete, move, indent and join. Sort menu: sort, remove duplicate lines, and **Filter Single Occurrence Lines**, which keeps only the
  lines that appear once (from `1 2 2 3 3 4 5`, one per line, `1 4 5` stay).
- Formatting menu: modify lines with numbering, align, wrap, trim trailing whitespace.
- Manipulation menu: case, split, filter and count lines.
- Text clean-up for all file types: trim lines, normalise spaces, quotes and dashes, remove invisible characters.
- Bookmarks: `Ctrl+F2` sets one, `F2` goes to the next.

## Messages

- A short note ("Saved") appears in the status bar.
- Errors, long notes and the problem found in a JSON, XML, YAML, CSV or SQL file appear in the info bar above the status bar,
  in full. **Go to** jumps to the place, **✕** closes the bar. The bar is there only when there is something to show;
  the action bars never show messages.

## View

- Word wrap `Alt+Z`, zoom `Ctrl+wheel`, folding, line numbers, whitespace and line endings shown on request.
- The switches are icons in the top bar, right of Redo: the tree (JSON, YAML, XML and SQL files), line numbers, word
  wrap, whitespace and line endings. Column mode sits beside Follow and Find. A pressed icon is on; the tooltip says on or off.
- 30 languages are highlighted; log files get colours for levels and times.
- **Follow** `Ctrl+Shift+F` shows what another program appends to a file, like `tail -f`. From a terminal,
  `txtkit --follow app.log` opens the file that way.
