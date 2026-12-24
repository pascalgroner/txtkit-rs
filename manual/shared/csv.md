<!-- doc: id=csv; type=feature; title=CSV and tables; order=30; parent=overview -->
# CSV and tables

Files ending in `.csv`, `.tsv`, `.tab` or `.psv` get a CSV menu and an action bar. Every column has its own colour.
The commands also work on any other document: on the selection, else on the whole text.

## Highlights

- Grid view: see the file as a table, edit cells, copy and paste blocks, sort by a column.
- Delimiter and quote character are detected; each dialog shows a preview of the result.
- Lines with the wrong number of fields are underlined while you type.
- Convert to SQL, JSON and Excel files (see [Conversion](convert.md)).

## Grid view

Choose CSV > Grid or Text View, or Grid in the action bar.

- Arrow keys, `Tab` and `Enter` move; typing, `F2` or a double click edits a cell.
- Select a block with `Shift`+arrows or by dragging; a click on a row number or header selects the row or column.
- `Ctrl+C`, `Ctrl+X` and `Ctrl+V` copy, cut and paste blocks as tab-separated text.
- Row and column buttons insert and delete next to the selected cell. Shading marks every second row or column.
- Every change goes back into the text as one undo step.

## What goes wrong most often

| Problem | What happens | What helps |
| --- | --- | --- |
| The wrong delimiter (`;` in Europe, tab, `|`) | everything lands in one column | **Change Delimiter and Quote** detects it and shows a preview |
| A line with too many or too few fields | columns shift, imports fail | **Check** goes to the first bad line; **Lint** lists all of them |
| Quotes, delimiters or line breaks inside a field | the file breaks when edited by hand | the reader follows the quotes; the **Grid** edits cells safely |
| Field starts with `=`, `+`, `-` or `@` | a spreadsheet runs it as a formula (CSV injection) | **Lint** finds them before you send the file on |
| Ids such as `007` | a spreadsheet drops the zeros | **Lint** reports leading zeros; **Quote Columns** keeps them as text |
| Spaces or invisible characters around values | values do not match | **Trim Columns** (also inside fields and invisible marks) |
| Repeated column names, empty headers, the same row twice | silent wrong results | **Lint** |
| Messy columns | hard to read | **Align Columns**, the column colours, the **Grid** |
| Data for another system | retyping | **Create JSON**, **Create SQL INSERT/UPDATE**, **Export to Excel** |

## Menu and action bar

The action bar (text mode) has the five commands that help most: Check, Delimiter, Sort, Filter and Align; in grid mode it has the grid commands.
The CSV menu has all commands. File > Export Spreadsheet is available in CSV and TSV tabs only.

| Menu part | Commands |
| --- | --- |
| In the menu | Grid or Text View, Check Fields per Line, Lint, Change Delimiter and Quote, Overview, Compare with Another Tab |
| Columns | Trim Columns, Quote Columns On or Off, Move and Remove Columns, Align Columns, Split Column, Merge Columns |
| Rows | Sort Rows by Column, Keep or Remove Rows, Find or Remove Duplicate Rows |
| Convert | Create SQL INSERT/UPDATE, Create JSON, Export to Excel File, Import Spreadsheet |

## Commands

| Command | What it does |
| --- | --- |
| Change Delimiter and Quote | Writes the table with another delimiter or quote character |
| Trim Columns | Removes spaces and invisible characters at both ends of the fields |
| Quote Columns On or Off | Quotes chosen columns, or only where needed |
| Move and Remove Columns | Changes the column order |
| Sort Rows by Column | Sorts as text or as numbers; the header can stay on top |
| Keep or Remove Rows | Keeps rows where a column contains, is, starts or ends with a text |
| Align Columns | Pads the fields so the columns line up |
| Check | Goes to the first line with a different number of fields |

## Duplicates, columns and compare

- **Find or Remove Duplicate Rows**: choose the columns that make two rows the same; list them or remove them.
- **Split Column** at a text, **Merge Columns** into the first chosen one.
- **Compare with Another Tab**: rows pair up by the key column, so their order does not matter.
- **Overview**: type, empty, distinct, smallest and largest value of every column, and the values that do not fit.

## Limits

The column types are read from the values, not from a schema. Files over 2 MB get no live marks.

## Related

[Conversion](convert.md), [SQL](sql.md), [JSON](json.md)
