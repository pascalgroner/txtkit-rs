<!-- doc: id=overview; type=overview; title=txtkit; order=1 -->
# txtkit

![txtkit](../images/app-icon-128.png)

txtkit is a small, fast text editor for Windows, macOS and Linux. It starts at once, opens very large files,
keeps line endings and encodings exactly as found, and never loses unsaved work. It has first-class tools for
Markdown, CSV, JSON, YAML, XML and SQL.

Key names in this help use `Ctrl`. On macOS read `Cmd`, and `Option` for `Alt`.

## Highlights

| Function | What it does | Start here |
| --- | --- | --- |
| Markdown | Formatting bar and shortcuts, smart lists and tables, lint with quick fixes, live preview | [Markdown](markdown.md) |
| CSV and tables | Grid view with cell editing, change delimiter, trim, sort, filter, duplicates, split and merge columns, compare, Excel import and export | [CSV and tables](csv.md) |
| JSON | Format, validate while typing, outline tree, query and set by path, compare, check against a schema | [JSON](json.md) |
| SQL | Lists and `IN` values, `INSERT` and `UPDATE` rows for seven dialects, format, problems marked while typing, convert T-SQL and PostgreSQL | [SQL](sql.md) |
| Conversion | CSV to JSON and back, CSV and JSON to SQL, Excel files, Base64, JSON strings | [Conversion](convert.md) |
| YAML | Validate, lint the classic traps (`no`, `1.10`, `0755`), clean up, re-indent, sort keys, secrets, to and from JSON | [YAML](yaml.md) |
| XML | Format, minify, validate while typing, outline tree, query and set by path, compare | [XML](xml.md) |
| Search | Find and replace with regular expressions, find and replace in files | [Search](search.md) |
| Every file | Check light and Format Document in the top bar, compare with the saved file or another tab | [Editing text](editor.md) |

## Help in the app

- `F1` opens this help at the start page of what you are working on: in a CSV file the CSV page, in a YAML file the YAML
  page, in the settings the settings page.
- The tree on the left lists all pages. Type in the search field above it to find pages by their words.
- Links between pages work as in a browser; the arrows go back and forward.
- [Keyboard shortcuts](shortcuts.md) lists every command with its key.

## About

txtkit is written by Pascal Groner, with support by Claude Code. It is free and open source under the MIT licence.
Problems and ideas: [GitHub issues](https://github.com/pascalgroner/txtkit-rs/issues).
The manual is also online: [github.com/pascalgroner/txtkit-rs](https://github.com/pascalgroner/txtkit-rs/tree/main/manual).
