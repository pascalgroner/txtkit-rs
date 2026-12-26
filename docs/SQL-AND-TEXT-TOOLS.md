# File-type tools: SQL and text clean-up

Requirements EDT-13, EDT-14, EDT-15 and APP-10 in [SPECIFICATION.md](SPECIFICATION.md) say what is built.
This page records the decisions and the open tasks.

## Decisions

| Topic | Decision |
| --- | --- |
| Menu and bar | Follow the tab's language: Markdown, SQL, JSON, XML, YAML, CSV. Other languages show neither. |
| Dialects | T-SQL, PostgreSQL, Oracle, MySQL, MariaDB, SQLite, ANSI SQL; chosen per tab in the status bar. |
| Initial dialect | `.pgsql`, `.psql`: PostgreSQL. `.pks`, `.pkb`, `.pls`, `.plsql`: Oracle. `.mysql`: MySQL. `.mariadb`: MariaDB. `.sql`, `.ddl`, `.dml`, `.tsql` and others: T-SQL. |
| Scope of a tool | The selected lines, or all lines without a selection. One undo step. |
| Escaping | A comma is never escaped. `'` is doubled; `\` is doubled for MySQL and MariaDB. |
| Splitting | Only insert rows and `INSERT` split; they ask for comma, semicolon or tab (preselected from the text). |
| Numbers | No quotes when every value of a column is a plain number without a leading zero; `NULL` stays; empty lines are skipped. |
| `IN` | Only the bracketed values are written, without column name, `IN` or `NOT IN`. |
| Trim | Both ends of each line, so indentation goes too. All file types. |
| Spaces | Tabs stay; zero-width characters are removed (joiners inside emoji stay). |
| Quotes | In SQL the backtick stays and a converted apostrophe inside a string is doubled; in other text the backtick is converted too. |
| Dashes | Every dash or minus becomes `-`, every underscore look-alike `_`; a dash never becomes an underscore. |

## Examples

```text
Abc        'Abc',          1        1,          Abc,cde    ('Abc','cde'),
Efg   ->   'Efg',          2   ->   2,          Xyz,g4d    ('Xyz','g4d')
Xyz        'Xyz'           3        3
```

## Tasks

### Done
- [x] APP-a Tool menu and action bar by the tab's language
- [x] APP-b Dialect switch in the status bar (kept while the tab is open)
- [x] SQL-1 Quoted list
- [x] SQL-2 Number list
- [x] SQL-3 Values that contain commas
- [x] SQL-4 Insert rows
- [x] SQL-5 Values for `IN`
- [x] SQL-6 Convert between T-SQL and PostgreSQL, result in a new tab
- [x] SQL-7 List back to plain lines
- [x] SQL-8 List on one line
- [x] SQL-9 `INSERT` statement from a header and rows (1000 rows each for T-SQL, one per row for Oracle)
- [x] TXT-1 Trim lines
- [x] TXT-2 Normalise spaces
- [x] TXT-3 Normalise apostrophes and quotes
- [x] TXT-4 Normalise dashes and underscores
- [x] TXT-5 Remove invisible and control characters
- [x] TXT-6 Typographic characters to plain

### Open
- [ ] SQL-18 Backlog: conversion for Oracle, MySQL, MariaDB, SQLite and ANSI SQL
- [ ] SQL-19 Better conversion: `DATEDIFF`, variables and `IF`, procedures and functions, temporary tables to `#name`, `UNPIVOT`, `OPENJSON` and `JSON_MODIFY`, `PIVOT` over a table without a source query, review with your scripts
- [x] SQL-10 `UPDATE` statements from rows with a key column (done with the CSV tools, EDT-18)
- [x] SQL-11 `IN` lists split at 1000 values for Oracle (EDT-22)
- [x] SQL-12 Rows as `SELECT ... UNION ALL` (EDT-22)
- [x] SQL-13 Quote and unquote identifiers (EDT-22)
- [x] SQL-14 Keywords to upper or lower case (EDT-22)
- [x] SQL-15 Format (indent) a statement (EDT-22)
- [x] SQL-16 Remove comments (EDT-22)
- [x] SQL-17 Script to program string and back (EDT-22)
- [x] TXT-7 Split lines at a delimiter; join lines (EDT-23)
- [x] TXT-8 Keep or delete lines that contain a text (EDT-23)
- [x] TXT-9 Count how often each line occurs (EDT-23)
- [x] TXT-10 Report of unusual characters (EDT-23)
- [x] TXT-11 Sort > Filter Single Occurrence Lines: keep only the lines that appear exactly once (EDT-8)
- [x] XML tools: format, minify, validate with place, path at cursor, remove comments, escape (EDT-21)
- [x] CSV-1 CSV and TSV tools: format, trim, quotes per column, column order, check, SQL INSERT and UPDATE, JSON both ways, Excel files (EDT-18)
- [x] CSV-2 Sort rows by a column, keep or remove rows, align columns, lines with a wrong number of fields marked while typing (EDT-18)
- [x] CSV-3 Table view (grid) of a CSV tab with cell editing
- [x] YAML-1 YAML panel: validate while typing, lint of risky values, clean up, re-indent, quote, sort keys, path, to/from JSON, resolve anchors, split documents, Secret decode/encode
- [x] YAML-2 Compare two YAML files (structure, ignoring order and comments)
- [x] YAML-3 Outline tree of a YAML file, like the JSON tree
- [x] YAML-4 Query by path (`spec.containers[*].image`)
- [x] YAML-4b Set a value at a path (text edit that keeps comments); a missing last key is added
- [x] YAML-5 Check against a schema (JSON Schema in a JSON or YAML tab; the Kubernetes and Compose schemas are not shipped)
- [ ] YAML-6 Kubernetes helpers (done: kinds, names and missing fields, image list; open: ConfigMap binary data, label and selector checks)
- [x] YAML-7 Environment lists: `KEY=value` lines to a YAML map or Compose `environment:` and back; sort and de-duplicate
- [ ] YAML-8 Folding of blocks (Go to Path is done)
- [ ] YAML-9 Remove or add comments for a selection; convert between block and flow style
- [ ] CSV-4 Later: find duplicate rows, split or merge columns
- [x] JSON-1 Format, minify, sort names, validate, path, string escaping, comments, JSON Lines (EDT-16)

### JSON proposals
- [x] JSON-2 Errors marked while typing, with the reason on hover
- [x] JSON-3 Outline tree of the document; click goes to the value
- [x] JSON-4 Array of objects to CSV and back
- [x] JSON-5 Rows of an array as SQL `INSERT` or `UPDATE` (the `IN` values come from the SQL tools after a query by path)
- [x] JSON-6 Query by path, result in a new tab
- [x] JSON-7 Decode the value at the cursor: three-part token, Unix time (Base64 is done, EDT-17)
- [x] JSON-8 Compare two documents regardless of order and layout
- [x] JSON-9 `.jsonl` files as JSON Lines
- [x] JSON-10 Validate against a JSON Schema (own checker for the common keywords)

## Cross-panel improvements (from the YAML work, proposed 2026-12-21)

Lessons learned while building the YAML panel, and what they mean for the other panels. Size: S under a day, M a
few days, L more. The rules they rest on are in [UI-STANDARD.md](UI-STANDARD.md).

| ID | Task | Size |
| --- | --- | --- |
| X-1 | Tests on realistic files, as for YAML (fixtures, round trips, comments kept, paths agree, CRLF, large files). Done 2026-12-21 for JSON (found: query by path failed on names with escaped quotes), XML (found: Format added a space inside mixed content), CSV and SQL (no bugs). Markdown (2026-12-21): found that the quick fix "Add a stub definition" did nothing after a fence that is never closed (the stub became code, so every click added another line); it now closes the fence first. Done for all five types. | M each |
| X-2 | Done (2026-12-23): bar buttons are greyed by the menu rule. Was: Bar buttons follow the same enabled rules as the menu (greyed in column mode, without a second tab): one `enabled(cmd)` per panel used by both. | S |
| X-3 | One panel specification (table, language, enabled, action, live check, help topic) instead of five copies of menu, bar, palette and `refresh_*_check` code; a new panel then needs one file. YAML touched eight places. | L |
| X-4 | Done (UX round, 2026-12-21): bars show at most 8 main buttons; menus have submenus by task; the rules are in UI-STANDARD.md and enforced by `ui3_*`. | S |
| X-5 | Done (2026-12-23): JSON Set, Go to, sort at cursor, Remove Comments as a direct entry. Was: JSON: Set Value at Path (adds a missing key, keeps comments in `.jsonc`), Go to Path, Sort Keys at cursor level next to the whole-document sort, Remove Comments in the menu and bar like the other panels. | M |
| X-6 | Done (2026-12-21): JSON Lint (duplicate names, integers beyond 2^53, byte order mark) and JSON Repair. Done (2026-12-23): Lint names numbers such as `1.0`. | M |
| X-7 | Done (2026-12-23): Overview for JSON, XML, CSV, SQL. Was: Overview for every panel: JSON structure summary (types, depth, array sizes), SQL statements (kind, table, lines), CSV column profile (type, empty, distinct, min, max), XML element summary (paths with counts). | M |
| X-8 | Done (2026-12-23): XML outline, query, set, compare; Format already kept comments. Was: XML: Outline Tree, Query by Path (a small XPath), Set Value at Path, Compare, Format keeping comments. | M |
| X-9 | Done (2026-12-23): SQL live marks, comma joins, reserved names, statement outline. Was: SQL: Lint done (`UPDATE` or `DELETE` without `WHERE`, `= NULL`, `SELECT *`, `DROP`, unclosed string, comment or bracket). Open: live error marks, implicit joins, reserved words as names, statement outline with Go to. | M |
| X-10 | Done (2026-12-23): CSV compare by key, column types, duplicates. Was: CSV: Compare two files by key column, check column types, find duplicate rows (CSV-4). | M |
| X-11 | Done (2026-12-23): JSON and XML name templates. Was: Tolerate foreign placeholders in all panels (`${var}`, `:param`, `{{ }}`): a message instead of an error, text functions still work. YAML already does this for templates. | S |
| X-12 | Done (2026-12-23): template in DOCUMENTATION.md, pages follow it. Was: One page template for panel manuals (Highlights, What goes wrong most often, Limits, Related); `doc_check` already requires Highlights. | S |
| X-13 | Done (2026-12-23): tests/large_files.rs; it found quadratic XML and SQL outlines; the mdlint sum is in test code only. Was: Performance guard test on a 25 000 line file for the live check, outline and format of every panel (the YAML outline was quadratic). Audit `core/mdlint.rs` (`pos` sums all earlier lines per diagnostic). | S |
| X-14 | Done (2026-12-23): Encode/Decode for Base64, Escape/Unescape for strings. Was: Names across menus: Escape and Unescape for string escaping, Encode and Decode for Base64 and tokens; the same words in the type menus, `Manipulation > Encode and Convert` and `Edit`; remove double entries (Remove Comments here and as a toggle in Edit). | S |
| X-15 | Done (2026-12-23): one path dialog. Was: One shared dialog for "path" and "path = value" (JSON query, YAML query, set value, go to) for JSON, YAML and XML. | S |
| X-16 | Done (2026-12-23): CSV and SQL problems in the info bar. Was: Show the live problem in the info bar for CSV (field count, unclosed quote) and SQL (once X-9 gives it live checks) as JSON, XML and YAML do. | S |
| X-17 | Done (2026-12-23): Format Document and check light. Was: Top bar (all file types): a "Format Document" button that runs the Format of the file type (JSON, XML, YAML, SQL, Markdown tables) and a "Check" light that shows the state of the live check (green, red with the count). | M |
| X-18 | Done (2026-12-23): Manipulation > This File (pin stays on the tab). Was: Top bar: Reload from disk, Pin tab, Copy file path, Open containing folder as icons or in one "File" drop-down. | S |
| X-19 | Done (2026-12-23): compare with saved and with a tab. Was: Top bar: Compare with the saved file (diff of unsaved changes) and Compare with another tab for every file type. | M |
| X-20 | Done (2026-12-23): status bar facts. Was: Status bar: word and character count for the selection, the path at the caret (JSON, YAML, XML) and the number of documents (YAML). | S |
| X-21 | Done (2026-12-23): CSV duplicates, split, merge; JSON flatten; SQL one line. Was: CSV: find duplicate rows by chosen columns and remove them; split and merge columns (CSV-4). JSON: Flatten and Unflatten (`a.b.c=value`), Set Value at Path like YAML. SQL: lint for implicit joins, statement outline, copy a statement as one line. | M |
