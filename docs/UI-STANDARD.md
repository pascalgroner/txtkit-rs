# User interface standard

How menus, bars, icons, dialogs and messages are named and arranged, so that a user who knows one part of the program
understands the next one. It applies to every file type panel (Markdown, CSV, JSON, XML, YAML, SQL, and later ones)
and to the menus of the whole program. `ui1_menus_and_bars_use_one_vocabulary` (in `ui/app/tests.rs`) enforces the
naming rules; the checklist at the end is for review.

## One panel per file type

A file type with its own functions gets, always all of these:

| Part | Rule |
| --- | --- |
| Command table | One `*_COMMANDS` table (command, menu text, bar text) drives menu, bar and palette. |
| Menu | A menu named after the type (`YAML`), shown only for tabs of that type, placed after Language-independent menus. |
| Action bar | Under the tabs, the main commands from the same table, framed buttons. |
| Palette | Every command as `TYPE: menu text` (`YAML: Sort Keys at Cursor`). |
| Help | A `HelpContext`, a topic in `core/help.rs` and a manual page with `## Highlights`. |
| Spec and test | An entry in `docs/SPECIFICATION.md`, a row in `docs/TESTING.md`, a headless test, a changelog fragment. |
| Map | The source files in `docs/doc-map.json`. |

## Names

| Rule | Example |
| --- | --- |
| Menu text: verb first, Title Case, no full stop. | `Sort Keys at Cursor` |
| `…` at the end exactly when a dialog follows. | `Query by Path…`, but `Validate` |
| A command that opens its result in a new tab has `(New Tab)` in the text; the menu shows the new-tab icon instead of the words. `…` comes after it. | `Create CSV (New Tab)…` |
| Conversion to another format: menu `Create X (New Tab)`, bar `To X`. Conversion from a source that is not the tab's type: bar `From X`. | `Create JSON (New Tab)` / `To JSON` |
| The same command has the same menu text and the same bar text in every panel. | `Validate` / `Check`; `Copy Path at Cursor` / `Path`; `Remove Comments` / `Uncomment`; `Outline Tree` / `Tree`; `Query by Path…` / `Query`; `Compare with Another Tab…` / `Compare`; `Validate Against Schema in Another Tab…` / `Schema` |
| `Format` lays out the document (indent, clean up); `Sort Keys` orders keys; `Minify` removes layout. | `Format (Indent)` / `Format` |
| Bar text is at most 11 characters and unique in its bar. Menu text is unique in its menu. | |
| Words: "key" for a mapping or object name in JSON and YAML, "name" only in XML and SQL. | |

## Bars

- A bar shows the main commands only: **3 to 5 buttons** (the commands that help most with that file type), in at most 3 groups separated by a line. Test:
  `ui3_menus_are_grouped_and_bars_are_short`.
- What belongs on the bar: the commands used in most sessions with that file type (check, format, the one or two
  things the type is for, convert to the most common target). Everything else is in the menu and the palette.
- Never on a bar: a command that a switch in the top bar already does (the tree), rare commands, commands that open
  a long dialog sequence, destructive commands.
- Order of groups: check and format, edit, navigate, convert.
- A bar holds commands only. Problems and messages go to the info bar (see Messages).
- Every function on a bar is also in the menu.

## Icons

Icons mark state or kind, never replace the name of a command.

| Icon | Meaning | Where |
| --- | --- | --- |
| Page with a plus | the result opens in a new tab | menu entries |
| Find, Command palette | switches: shown pressed while open, a second click closes | top bar, at the right |
| Tree, line numbers, wrap, whitespace, line ends, column mode | view switches; shown pressed when on; tooltip says on or off | top bar, right of Redo |
| Text and table | switch between text and grid | CSV bar |

A new icon needs one meaning, the same everywhere, and a tooltip.

## Menus

- Menus are written once against `menu::Menu` (`ui/app/menu.rs`): Linux draws them in the window, macOS and Windows
  get them as system menus. A menu body does nothing unless an entry answered that it was chosen, because the system
  menu records all entries each frame. No widgets besides entries, switches, separators, notes and submenus.

- The menu of a file type has **at most 6 direct entries** (the commands of every session) and then **submenus by task**
  (Edit, Navigate, Compare and Validate, Convert, ...), at most 6 submenus. A submenu has at least 2 entries; a single
  entry is a direct entry. Every command is in the menu exactly once. The task names are the same in every panel:

  | Submenu | Holds |
  | --- | --- |
  | Edit | commands that change the text in place |
  | Navigate | path, go to, query, outline |
  | Compare and Validate | compare with another tab, schema |
  | Convert | everything that makes another format (`Create X`, from and to) |
  | Columns, Rows, Lists, Strings and Tokens, ... | named after what the commands work on, when a type needs it |
- Entries that cannot run now are greyed (no selection where one is needed, column mode, no second tab); entries that
  work on the whole document when nothing is selected stay enabled. The same rule applies to the bar buttons.
- The last line of a type menu says what the commands work on, such as "Selection, or everything if nothing is selected".
- Menu spacing is the standard spacing; do not change it for one menu.

## Text functions and structure functions

| Kind | Behaviour |
| --- | --- |
| Text function | Works on the selection or the whole document, keeps comments, blank lines and everything it does not name, is one undo step. `Nothing to change here` when nothing changes. |
| Structure function | Reads the data, cannot keep comments or layout, therefore opens its result in a new tab and leaves the source as it is. |
| Refusal | A function that cannot run says why, with line and column where it applies, and changes nothing. |

## Commands for every file

| Place | Holds |
| --- | --- |
| Top bar | Format Document, and the check light: green without findings, red with their number; a click goes to the first |
| Manipulation > This File (first entry) | Format Document, compare with the saved file or another tab, reload, copy path, open folder; also in the palette in the group File |
| Status bar | words and characters of the selection, path at the cursor (JSON, YAML, XML), number of YAML documents |

A panel with paths (query, go to, set) uses the one path dialog (`ui/app/pathdialog.rs`) instead of its own.

## Messages and dialogs

- Success: a short note in the status bar. Errors, long notes and the problem the live check finds in a document go to
  the info bar above the status bar: full text, a coloured dot, a Go to button where there is a place, and a close
  button. Errors read `Line n, column m: reason`. Action bars never show messages, so their size stays the same.
- Dialogs are centred in the area under the menu and bars, have OK and Cancel (Enter and Esc), keep the last choices,
  show a preview box when the result is not obvious, and ask one thing; a path and a value go in one line, `path = value`.
- A document that is too large for a live function says so instead of being slow (limits for live checks: 2 MB, SQL 1 MB).

## Checklist for a new function or panel

1. The name follows the rules above and appears in the command table once.
2. Menu, bar and palette come from the table (`ui/app/panel.rs` draws the grouped menu and the bar); the menu
   lists the command once, the bar only if it is a main command; greyed when it cannot run.
3. It is a text function or a structure function, and behaves accordingly.
4. Errors and refusals name the reason and the place.
5. Manual page, specification entry, test row, changelog fragment and map entry are updated; `tools/doc_check.py status`
   shows no block.
6. A headless test covers it; for a panel, also a test on a realistic file (see `core/yamltools.rs` sample tests).
