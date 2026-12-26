<!-- doc: id=sql; type=feature; title=SQL; order=60; parent=overview -->
# SQL

SQL files (`.sql`, `.ddl`, `.dml`, `.tsql`, `.pgsql` and others) get an SQL menu and an action bar. The status bar names
the dialect (T-SQL, PostgreSQL, Oracle, MySQL, MariaDB, SQLite, ANSI SQL); click it to change it.

## Highlights

- Turn lines into a quoted list, a number list, `IN` values or `INSERT` rows, escaped for the dialect.
- Format statements, change keyword case, remove comments, quote names.
- Convert a script between T-SQL and PostgreSQL into a new tab.
- Turn a script into a string for C#, Java, JavaScript or Python, and back.

## Lists and rows

The tools work on the selected lines, or on all lines. A column without quotes is written only when all its values are
plain numbers. `'` is doubled; `NULL` stays. Insert Rows and INSERT Statement ask for the delimiter (comma, semicolon or tab); Rows as
SELECT UNION ALL finds it itself.

```text
Abc        'Abc',          1        1,
Efg   ->   'Efg',          2   ->   2,
Xyz        'Xyz'           3        3
```

## Converting scripts

Row limits, quoted names, common functions, casts, data types, `APPLY` and `LATERAL`, `PIVOT` and JSON functions are
converted. What cannot be converted gets a `TODO` comment, and the status bar counts them.

## What goes wrong most often

| Problem | What happens | What helps |
| --- | --- | --- |
| `UPDATE` or `DELETE` without `WHERE` | every row changes | **Lint** warns before you run it |
| `= NULL` or `<> NULL` | the condition is never true | **Lint** says to use `IS NULL` |
| `SELECT *` | slow, and breaks when a column is added | **Lint** |
| `DROP` or `TRUNCATE` in a script | data is gone | **Lint** lists every one |
| A string, bracket or comment never closed | the rest of the script is swallowed | **Lint** names the line |
| A list from a spreadsheet or a mail | retyping quotes and commas | **Quoted List**, **Number List**, **Values for IN**, **List on One Line** |
| One long line of SQL | unreadable | **Format Statement** |
| Rows to insert | retyping | **Insert Rows**, **INSERT Statement from Header and Rows** |
| A script for another database | syntax differs (TOP and LIMIT, brackets and quotes) | **Convert T-SQL and PostgreSQL**; the status bar counts the places for manual work |
| SQL inside program code | quotes and escapes | **Script to String** and **String in Program Code to Script** |

## Menu and action bar

The action bar has the five commands that help most: the quoted list (`'a',`), `IN ( )`, Format, UPPER and Convert. The SQL menu has all of them.

| Menu part | Commands |
| --- | --- |
| In the menu | Lint, Format Statement, Remove Comments |
| Lists | Quoted List, Number List, Values for IN, List on One Line, Back to Plain Lines, Quote Every Name in a List |
| Rows and Statements | Insert Rows, INSERT Statement from Header and Rows, Rows as SELECT UNION ALL |
| Names and Keywords | Keywords to UPPER or lower case, Remove Quotes Around Names, Names in the Quotes of This Dialect |
| Convert | Convert T-SQL and PostgreSQL, Script to String (three forms), String in Program Code to Script |
| Navigate | Outline Tree, Overview, Copy Statement on One Line |

## Checking and finding your way

Risky lines are underlined while you type; a string, comment or bracket that is never closed also shows in the info
bar. **Outline Tree** lists the statements, a click goes there. **Overview** counts them by kind.
**Copy Statement on One Line** copies the statement at the cursor without comments.

## Limits

The checks read words, strings and brackets, not the full grammar of a database: a statement with unusual syntax can
pass or be reported without reason. Statements must end with `;`: what follows a statement without it (before `GO`,
for example) is read as part of it and is not checked on its own. Files over 1 MB get no live marks.

## Related

[CSV](csv.md), [Conversion](convert.md)
