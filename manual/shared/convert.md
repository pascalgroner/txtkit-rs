<!-- doc: id=convert; type=feature; title=Conversion; order=70; parent=overview -->
# Conversion

txtkit converts between CSV, JSON, SQL and Excel. Most conversions open the result in a new tab, so the source
stays as it is; menu entries with a page-with-plus icon do that.

## Highlights

- CSV to JSON with nested objects (`a.b` columns) and arrays; JSON to CSV with a choice for nested data.
- CSV and JSON arrays to SQL `INSERT` or `UPDATE` statements for seven dialects.
- Excel `.xlsx`: export the text as a sheet, import a sheet into a new CSV tab.
- Base64 and JSON strings on any file (Edit > Encode and Convert).

## CSV to SQL

Choose `INSERT` or `UPDATE`, the dialect and the table name. The first line names the columns. For `UPDATE`, the key
columns you choose form the `WHERE` part. Empty fields and `NULL` become `NULL`.

## CSV and JSON

- CSV to JSON: columns named `outer.inner` can become nested objects; fields with a separator can become arrays.
- JSON to CSV: nested objects as columns or as JSON text; arrays as JSON text, joined values, or one line per element.
- Strings that would read back as numbers or `true` are quoted, so the way back keeps them.

## Excel files

- Export: File > Export Spreadsheet, available in a CSV or TSV tab. Plain numbers become numbers, quoted fields and leading zeros stay text.
- Import: File > Import Spreadsheet. Choose the sheet and the delimiter. Formulas give their last result, dates come as
  Excel serial numbers.
