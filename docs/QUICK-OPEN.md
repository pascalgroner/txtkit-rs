# Search and Open: favourite folders and file search

Status: **built** in 0.9.59 (FIL-10 to FIL-12 in [SPECIFICATION.md](SPECIFICATION.md)); what is still open is
request R-16 and section 3; regular expressions and replace in files are in Find in Files (FIL-13, Ctrl+Shift+H).

Requested: favourite folders marked with a star on a folder or on the folder that contains a file; search a file by
name with completion; a checkbox to include subfolders; compact and complete in its use.

## 1. Recommendation: beside the system dialog, not instead of it

The system's Open dialog cannot take stars or checkboxes. Rebuilding it means drives, network shares, cloud folders,
permissions and macOS access rules on three systems, and users lose what they know. So: `Ctrl+O` stays the system
dialog, and a small **Search and Open** panel on `Ctrl+P` does what the system dialog does badly. It looks and works like
the command palette.

```text
+--------------------------------------------------------------------+
| [ inv                        ] [x] Include subfolders [ ] Text in files |
| * D:\work\sql                                  [Up] [Change...] [Recent] |
| * sql   logs   docs                                                    |
+------------------------------------------------------------------------+
| Recent files                                                           |
| > invoice_2026.sql          D:\work\sql\reports\2026                    |
| In this folder                                                         |
|   invoice_2026_fix.sql      reports\2026\fixes                       *  |
|   inventory.csv                                                    *   |
+------------------------------------------------------------------------+
| (o) Searching... 1 204 files in 37 folders  \\server\share\x  [Stop]    |
| Enter open . Ctrl+Enter open and stay . Tab complete . Alt+1..9 . Esc  |
|                                                             [Cancel]   |
```

## 2. Behaviour

- **Empty field:** recent files first (up to 8), then the files of the folder. Typing keeps the best 3 recent files on top.
- **Typing:** fuzzy match on the file name; the folder path counts less. `Tab` completes the selected name, or a
  typed path to the longest shared start (a single folder gets its separator). A typed path (`D:\work\`, `..\`)
  switches the folder. `name:12` opens at line 12.
- **Text in files:** the same field searches the text inside the files (case ignored). Rows show the file, the line
  number and the line. Binary files (a zero byte at the start) and files over 20 MB are skipped; UTF-16 with a
  byte-order mark is read.
- **Folder:** starts at the folder of the current file, else the last recent folder. Up, Change... (system folder
  picker), Recent (folders of recently opened files), a favourite chip or `Alt+1..9` switch it.
- **Star:** on the folder line and at the end of each result row (stars the containing folder; shown on hover and on
  the selected row, always when it is a favourite). Click again removes it. At most 30, kept in the settings file; a
  missing folder is greyed. Right-click a chip to remove it.
- **Include subfolders / Text in files:** beside the field, remembered.
- **Progress:** spinner, files and folders so far, the folder being read (shortened, full path on hover), Stop. The
  result line: found, searched, "(stopped)", "(limit reached)", "n not readable". With nothing found and subfolders
  off it offers "Include subfolders". A new question stops the old search; closing the panel stops it too.
- **Limits:** 50 000 files and 2 000 results; `.git`, `.svn`, `.hg`, `node_modules`, `target`, `__pycache__`, `.vs`,
  `.idea` are skipped; linked folders are not followed.
- **Keyboard first:** every action works without the mouse; Esc stops a search, a second Esc closes and the text gets
  the focus back. **Cancel** closes without opening; a click outside closes too.
- **File > Open Recent:** last 10 files, favourite folders, recent folders (open the system dialog there), Clear Recent.

## 3. Tasks

- [x] OPEN-1 Search and Open panel on `Ctrl+P`, File menu and command palette
- [x] OPEN-2 Recent files and recent folders (part of R-3)
- [x] OPEN-3 Favourite folders with stars, kept in settings
- [x] OPEN-4 Search by file name with completion
- [x] OPEN-5 "Include subfolders", background search with progress, limits and stop
- [x] OPEN-6 Folder path typing and completion
- [x] OPEN-7 `name:line` opens at that line
- [x] OPEN-8 File > Open Recent with favourites (open the system dialog there)
- [x] OPEN-9 Text in files, with line and the matching line
- [ ] OPEN-10 Rename and reorder favourites
- [ ] OPEN-11 Favourites in Save As
- [ ] OPEN-12 Regular expressions and whole words in the text search; replace in files (R-7)
- [ ] OPEN-13 Search all open tabs too (R-7)

## 4. Decisions

1. Beside `Ctrl+O`, not instead of the system dialog (section 1). Decided.
2. Recent files and recent folders are included. Decided.
3. Stars on folders only; recent files cover single files. Decided.
4. Text search is in the same panel, as a checkbox beside "Include subfolders". Decided.
5. Slow network folders: progress, Stop and limits, no index. Decided.
6. Save As with favourites: later (OPEN-11).
