<!-- doc: id=json; type=feature; title=JSON; order=40; parent=overview -->
# JSON

JSON files (`.json`, `.jsonc`, `.jsonl`, `.ndjson`) get a JSON menu and an action bar. Values are kept as written:
digits, escapes and the order of names stay unless you sort them.

## Highlights

- Format, minify and sort names, on the selection or the whole document.
- Errors are underlined while you type; the info bar at the bottom names line, column and reason, and a click on Go to jumps there.
- Outline tree beside the text; a click goes to the value.
- Query by path (`$.items[0].name`, `..price`), compare two documents (a YAML tab can be one of them), check against a JSON Schema.
- JSON menu > Create YAML (New Tab) writes the document as [YAML](yaml.md); the YAML menu has the way back.

## What goes wrong most often

| Problem | What happens | What helps |
| --- | --- | --- |
| Trailing comma, comment, single quotes or an unquoted name (copied from code or a config) | the parser refuses the file | Validate names the place; **Repair** fixes quotes, names, `True`, `False`, `None`, comments and trailing commas |
| A name twice in one object | most readers keep only the last value, without a message | **Lint** lists it with line and column |
| An id such as `12345678901234567890` | JavaScript rounds it | **Lint** finds integers beyond 2^53; keep them as strings |
| A byte order mark at the start | some readers refuse the file | the status bar shows the BOM, and File > Save with encoding saves without it |
| A huge file on one line | impossible to read | **Format**, then **Outline Tree** and **Query by Path** |
| JSON inside a JSON string (double encoded) | backslashes everywhere | **Unescape String**, and **Escape as String** to go back |
| Two versions of a config | what changed? | **Compare with Another Tab** ignores layout and key order |
| Data for a spreadsheet or a database | retyping | **Create CSV**, **Create SQL INSERT/UPDATE**, **Create YAML** |
| A token or a timestamp | unreadable numbers | **Decode Value** shows the time or the token's header and claims |

## Menu and action bar

The action bar has the five commands that help most: Check, Format, Minify, Sort and Query. The JSON menu has all of them.

| Menu part | Commands |
| --- | --- |
| In the menu | Validate, Lint, Format, Minify, Sort Keys and Format, Remove Comments and Trailing Commas |
| Edit | Set Value at Path, Sort Keys at Cursor, Repair Python and JavaScript Syntax |
| Navigate | Copy Path at Cursor, Go to Path, Query by Path, Outline Tree, Overview |
| Compare and Validate | Compare with Another Tab, Validate Against Schema |
| Strings and Tokens | Escape, Unescape, Decode Value, Encode Value |
| Lines | JSON Lines to Array, Array to JSON Lines, Flatten, Unflatten |
| Convert | Create CSV, Create YAML, Create SQL INSERT/UPDATE (each in a new tab) |

## Commands

| Command | What it does |
| --- | --- |
| Format, Minify, Sort Keys | Lays out the document; sort orders the names of objects |
| Validate | Goes to the first error and names it |
| Copy Path | Copies the path of the value at the cursor |
| Query by Path | Opens the matches in a new tab |
| Compare with Another Tab | Lists removed, added and changed paths |
| Validate Against Schema | Checks against a schema held in another tab |
| Decode Value at Cursor | Shows a Unix time as a date, opens a token with its parts |
| JSON Lines | Converts between JSON Lines and an array |

Array of objects to CSV and to SQL: see [Conversion](convert.md).

## Work by path

- **Go to Path** jumps to a value, **Set Value at Path** (`server.port = 8080`) changes it or adds the name. Comments in `.jsonc` files stay.
- **Sort Keys at Cursor** sorts only the object around the cursor.
- **Flatten** writes one `path=value` line per value; **Unflatten** makes the JSON again.
- **Overview** lists up to 200 paths with its types and the size of its arrays.

## Limits

The check follows strict JSON (the live check accepts comments in `.jsonc`, while Validate, Format, Minify and Sort need them removed first). A file with placeholders such as `${PORT}` or `{{ name }}`
is named a template and is not checked further. Files over 2 MB get no live check, outline or status bar path.

## Related

[YAML](yaml.md), [CSV](csv.md), [Conversion](convert.md)
