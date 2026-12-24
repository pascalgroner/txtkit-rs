<!-- doc: id=search; type=feature; title=Search and replace; order=80; parent=overview -->
# Search and replace

## Highlights

- `Ctrl+F` finds, `Ctrl+H` replaces (macOS: `Cmd+Option+F`), in a panel that keeps the text visible.
- Plain text, backslash escapes (`\n`, `\t`) or regular expressions.
- Live count and highlight of all matches.
- Find in Files (`Ctrl+Shift+H`) searches a folder or the open tabs and shows each replacement before it is made.

## Find panel

- `F3` and `Shift+F3` find the next and previous match; `Esc` closes the panel.
- Options: match case, whole word, no wrap.
- In a regular expression replacement, `$1` or `${name}` inserts a group.
- Replace All and Replace in Selection are one undo step.

## Find in Files

- Scope: a folder (with subfolders and a file filter such as `*.rs, *.md, !*.min.js`) or the open tabs.
- Results are grouped by file; a click opens the file at the line.
- Replace All changes the ticked files after one more question. Open tabs are changed in the tab, not saved.
- Binary files, files over 20 MB and folders such as `.git` are skipped.

## Search and Open

`Ctrl+P` (File > Search and Open) finds a file by its name or by the text inside it and opens it. An empty field
lists the recent files. `Enter` opens, `Ctrl+Enter` opens and keeps the panel, and **Cancel** or `Esc` closes it.

