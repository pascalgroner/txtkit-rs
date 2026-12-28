# Testing

## Automated

`cd txtkit && cargo test` (about 250 tests, a few seconds) and `cargo clippy --all-targets` must pass; CI runs both on Windows, Linux and macOS.

| Layer | What it covers |
| --- | --- |
| Unit tests | encoding detection, line endings, text operations, search and regex translation, Markdown helpers, lint rules, themes, settings, command line, update reply parsing |
| Editor command tests | every editing command on a headless editor: text and selection in, text and selection out, undo steps |
| Property tests (`proptest`) | byte-exact load/save round trip across encodings and line-ending mixes, undo identity, random key storms without panics |
| Headless UI tests | the custom text view driven with injected key and mouse events (wrap, folding, caret movement, column mode) |
| Hot-exit tests | backup, restore and corruption handling of the session store |
| Application tests | the whole app on a temporary folder: tabs, files, session restore, keys, status bar, Markdown (`src/ui/app/tests.rs`) |
| Program tests | the built binary: `--version`, `--help`, exit code of a bad command line (`tests/cli.rs`) |
| Tool tests | release text and changelog fragments: `cd tools && python -m unittest test_release_notes` |

Rule: a bug that is found later gets a test before the fix. Performance numbers: `cargo run --release --example stage_timing -- <file>`.

## Traceability: specification to tests

Every requirement id of [SPECIFICATION.md](SPECIFICATION.md) has a row here (`tests/spec_coverage.rs` fails otherwise).
"app" tests are in `src/ui/app/tests.rs` and drive the whole application headlessly; their names start with the id.
"Manual" names the part of the checklist below that automated tests cannot reach (native dialogs, system clipboard,
window manager, real hardware).

| Id | Automated | Manual |
| --- | --- | --- |
| FIL-1 | app `fil1_*`; `cli` unit tests | C: Open dialog |
| FIL-2 | app `fil2_*`; `core::fileio` progress test | C: 100 MB timing |
| FIL-3 | `core::encoding`; app `fil3_fil4_*` | C: visual check of CJK text |
| FIL-4 | `core::encoding`, `core::document` round trips; app `fil3_fil4_*`, `fil4_*` | C: File menu, Reload as and Save with encoding |
| FIL-5 | `core::eol`, `core::document`; app `fil5_fil6_*` | C: hex check |
| FIL-6 | `core::fileio`; app `fil5_fil6_*`, `fil6_*` | C: read-only and network targets, Save As dialog |
| FIL-7 | app `fil7_*` | C: banner buttons |
| FIL-8 | `core::follow` (also `nfr1_much_*`); app `fil8_*` | C: growing log |
| FIL-9 | `cli` `location_suffixes`; app `fil9_*` | |
| FIL-10 | `core::filesearch`; app `open1_*`, `fil10_*`, `ui::app::quickopen` | D: panel on a real screen, network folder |
| FIL-11 | app `open3_*`, `open8_*`, `fil11_*` | D: Alt+1..9, greyed favourite |
| FIL-12 | `core::filesearch` (stop, unreadable folder, skipped folders); app `open3_open5_*` | D: slow network folder, Stop |
| FIL-13 | `core::grep` (hits, filter, glob, replace keeps encoding and line endings, refusals); app `fil13_*` | D: panel on a real screen (rows, marks, resize), a large folder, Stop, replace in a folder under version control |
| TAB-1 | app `tab1_tab2_*` | D: strip scrolling, tooltip |
| TAB-2 | app `tab1_tab2_*`, `fil6_tab2_*` | D: middle click, context menu |
| TAB-3 | app `tab3_*`; `core::session` | D: kill, shutdown; macOS: Cmd+Q, Dock Quit and logout with unsaved text |
| TAB-4 | app `tab3_tab4_*`, `tab4_*` | D |
| TAB-5 | `instance` unit tests; app `tab5_*` | D: two real processes |
| TAB-7 | app `r3_*`; `core::tabs`, `core::session` | D: drag feel, pin mark, overflow list |
| TAB-6 | `paths` unit tests; app `tab6_*` | G: portable folder |
| EDT-1 | `core::editor` movement and selection; `ui::editor_view` mouse tests; app `app6_*` | B |
| EDT-2 | `core::editor` undo tests, random-operation test | |
| EDT-3 | `core::editor` cut lines | A: clipboard commands and paste history (system clipboard) |
| EDT-4 | `core::editor`, `core::textops` | |
| EDT-5 | `core::textops` | |
| EDT-6 | `core::editor` comment and enclose; app `edt6_*`; `core::textops` tag pairs | Enclose and Insert Tag dialogs |
| EDT-7 | `ui::editor_view` completion test; `core::textops` candidates | |
| EDT-8 | `core::editor`, `core::textops`; app `edt8_edt10_vew4_*` | dialog fields |
| EDT-9 | `core::editor` bookmarks; app `edt9_edt11_*`, `edt_keys_with_extra_modifiers_*` | margin marks |
| EDT-10 | `core::editor` column tests; `ui::editor_view` column tests; app `edt8_edt10_vew4_*` | B: Alt+drag |
| EDT-11 | `core::editor` goto; app `edt9_edt11_*` | |
| EDT-12 | `core::editor` newline, matching brace, word delete | |
| EDT-13 | `core::textclean`; app `edt13_*` | B |
| EDT-14 | `core::sqltools`; app `edt14_*` | B: delimiter dialog |
| EDT-15 | `core::sqlconvert`; app `edt15_*` | B: run converted scripts on both servers |
| EDT-16 | `core::jsontools`; app `edt16_*` | G: action bar, menu, error tooltip, outline panel, query and compare windows |
| EDT-17 | `core::base64`, `core::jsontools`; app `edt17_*` | G: submenu |
| EDT-16 (more) | `core::jsonextra`; app `edt20_*` | G: Decode, Schema and JSON Lines commands in a JSON tab |
| EDT-22 | `core::sqlformat`, `core::sqltools`; app `edt22_*` | G: SQL menu entries on a real script, format of your own statements |
| EDT-23 | `core::linetools`; app `edt23_*` | G: Manipulation > Split, Filter and Count Lines |
| EDT-24 | `core::csvgrid`; app `edt24_*` | G: CSV > Grid or Text View; edit cells, sort by header, insert and delete rows and columns |
| EDT-28 | app `ui1_*`, `ui3_*`, `ui4_*` | G: the type menus and action bars of JSON, YAML, XML, SQL and CSV follow `UI-STANDARD.md`; a submenu lies in front of its menu |
| EDT-31 | app `edt31_*`; `core::{jsonedit,xmledit,overview}` | G: Set, Query, Go to and Compare for JSON and XML; outline tree for XML and SQL |
| EDT-32 | app `edt32_*`; `core::{csvmore,sqlformat}`; `tests/large_files.rs` | G: SQL lines underlined while typing; CSV duplicates, split, merge, compare; a 25 000 line file of each type stays quick |
| EDT-33 | app `edt33_*`; `core::textdiff` | G: check light and Format Document in the top bar; File > This File; path and word count in the status bar |
| EDT-29 | app `edt29_*`; `core::{jsontools,csvtools,sqlformat}` lint tests | G: Lint and Repair for JSON, CSV and SQL |
| EDT-30 | app `md9_*` | G: in the split view the preview follows the caret down |
| X-1 | `core::{jsontools,xmltools,csvtools,sqlformat,editor::md}` sample tests, `tests/fixtures/{json,xml,csv,sql,md}/*` | A: realistic files per type; every text function keeps the data, strings and comments; paths agree with the outline; CRLF; large files in seconds |
| UI-3 | app `ui3_*` | G: every JSON, XML, YAML, SQL and CSV command is in its menu once; at most 6 direct entries, at most 6 submenus of 2 or more entries; bars 3 to 5 buttons and no tree button |
| UI-2 | app `ui2_*`, `app_long_and_error_*` | G: an error or long note and the problem of a YAML, JSON or XML document show in the info bar above the status bar with a close button; the action bar stays clear |
| UI-1 | app `ui1_*` | A: every panel table: menu texts and bar texts are unique, the same command has the same texts everywhere, conversions are "Create X (New Tab)" in the menu and "To X" on the bar |
| EDT-26S | `core::yamltools` sample tests, `tests/fixtures/yaml/*` | A: seven realistic files and two odd ones; every text function keeps the data and the comments, paths and outline agree, set-to-same-value changes nothing, CRLF, a 25 000-line bundle |
| EDT-27 | app `edt27_*`; `core::yamltools` | G: YAML Compare with another tab, Documents Overview, environment lines both ways, Outline Tree, Query by Path, schema check, Set Value at Path |
| EDT-26 | `core::yamltools` unit tests; app `edt26_*` | G: YAML tab with its bar, errors underlined while typing, Lint report, Quote, Sort, Create JSON and Create YAML |
| EDT-25 | app `edt20_encode_*` | G: menus (new-tab icon, greyed entries in column mode and without selection), JSON Encode Value, light blue disk-change notice |
| EDT-21 | `core::xmltools`; app `edt21_*` | G: XML menu and bar, error underline in an XML file |
| EDT-18 | `core::csvtools`, `core::csvjson`, `core::xlsx`, `ui::app::csvview`; app `edt18_*` | G: CSV menu and bar, dialogs, Excel file opens in a spreadsheet program |
| SRC-1 | `ui::find_panel`; app `src1_*` | E |
| SRC-2 | `core::search` | E |
| SRC-3 | `core::search`, `ui::find_panel`; app `src3_*` | |
| SRC-4 | `ui::find_panel` | E: large file |
| VEW-1 | `core::highlight`, `core::logfmt` | B: colours |
| VEW-2 | `core::fold`; `ui::editor_view` folding tests | |
| VEW-3 | `ui::editor_view` view-marks test | B |
| VEW-4 | `ui::editor_view` wrap tests; app `edt8_edt10_vew4_*` | B |
| VEW-5 | `ui::zoom`; app `vew5_*` | B: Ctrl+wheel |
| VEW-6 | `core::theme`; app `vew6_vew7_*` | B, G: system theme |
| VEW-7 | app `vew6_vew7_*` | |
| VEW-8 | app `vew8_app1_*` | G: opening the hamburger menu |
| MD-1 | `core::editor::md`; app `md_bar_and_shortcuts_*` | F |
| MD-2 | `core::editor::md`; app `md_bar_and_shortcuts_*` | F |
| MD-3 | `core::editor::md`; app `md_bar_and_shortcuts_*` | F |
| MD-4 | `core::editor::md`, `core::mdtext`, `ui::editor_view` Enter/Tab; app `md_bar_and_shortcuts_*` | F |
| MD-5 | `core::editor::md`, `core::mdtext`; app `md5_*` | F |
| MD-6 | `core::editor::md` links and images, `core::mdtext` image paths; app `md6_*` (picker replaced) | F: Ctrl+K with a real clipboard URL; Ctrl+Shift+I on each system (dialog, filter, cancel) |
| MD-7 | app `md7_*` | F: problems list buttons |
| MD-8 | `core::mdrender` blocks, lines and link targets; app `md8_*` (split, preview only, narrow window, images, links, scroll sync, task box click), `core::highlight` fence colours | F: look of headings, tables, code and images; Ctrl+Shift+M and Ctrl+Shift+U on each system; click a web link |
| MD-9 | `core::mdtext` headings, fences, word count, reading time; app `md9_*` | F: pick a heading with the keyboard; counts while typing |
| MD-10 | `core::editor::md` `md10_*` (wrap on typing, paste URL over selection) | F: type and paste in a real window, setting off |
| MD001 | `core::mdlint` | |
| MD002 | `core::mdlint` | |
| MD003 | `core::mdlint` | |
| MD004 | `core::mdlint` | |
| MD005 | `core::mdlint` | |
| MD006 | `core::mdlint` | |
| MD007 | `core::mdlint` | |
| MD008 | `core::mdlint` | |
| APP-1 | app `vew8_app1_*`, `app1_*`; `ui::native_menu` tests (macOS) | every menu entry by click; macOS and Windows: system menu, each shortcut once, shortcut in a text field and a dialog, greyed entries, theme (Windows) |
| APP-2 | app `app2_*` | G: action bar icons |
| APP-3 | `ui::app::palette` matching; app `app3_app4_*` | |
| APP-4 | app `app3_app4_*` | |
| APP-5 | `core::settings`; app `app5_*`, `tab6_*` | G: each setting |
| APP-6 | app `app6_*` | |
| APP-7 | app `app7_upd_*` | G: third-party notices, link |
| APP-11 | `ui` unit tests (modifier signs) | G: borders and alignment in both themes |
| APP-10 | app `app10_*`, `vew8_app1_*`; `tests/installer.rs` | D: menu, bar and dialect switch |
| APP-8 | | G: icons |
| APP-9 | `tests/installer.rs` (file types, defaults) | G: install, update and uninstall with the options; right-click and double-click; PATH; newer-version prompt |
| APP-12 | `integration` `app12_*` and tests beside it (fake registry, home folder); app `app5_*` | G on Windows: each switch per user and all users (administrator prompt), update keeps the switches, silent update; G on Linux: command and Open With |
| APP-14 | `integration` `app14_*` (fake system and registry), `the_mac_bundle_offers_the_same_types` | G on macOS: switch a type on and off, confirm the system question; G on Windows: a type chosen elsewhere is marked, Open Default Apps |
| APP-13 | `core::help` (topics, archive, links, search); `core::zip`; app `help1_*`, `help2_*`; `tools/build_help.py --check` | G: F1 in each file type, grid, settings and dialogs; pictures; macOS app bundle finds the help |
| UPD | `core::update`; app `app7_upd_*` | G: real download |
| CLI | `cli` unit tests; `tests/cli.rs` | Windows file-type registration |
| NFR-1 | | H (and `examples/stage_timing`) |
| NFR-2 | `ui::editor_view` random key storm; `tests/odd_input.rs` (random text into every core function); `core::fileio` (`nfr2_temp_file_*`); app `tab3_*`, `tab4_*` | D: forced panic and kill |
| NFR-3 | | H: release binary size |
| NFR-4 | CI on Windows, Linux, macOS | G |
| NFR-5 | `core::update` https-only; `core::fileio` `nfr5_*` file rights (Linux, macOS); `instance` and `platform` `nfr5_*` | |
| NFR-6 | the whole suite and clippy in CI | |
| NFR-7 | keys of the app tests | H |

## Manual checklist (before each release)

Record: version, OS and version, keyboard layout, display scale, tester, date, notes on failures.

**A. Input**
- [ ] Typing is not dropped or doubled at speed; key repeat feels normal.
- [ ] AltGr characters (`@ # | \ { } [ ] ~ €`) type correctly in the editor and the find field (Swiss German, German, French, US-International).
- [ ] Dead keys and compose sequences work; Alt+Shift does not switch the keyboard language unintentionally (column mode).
- [ ] IME (Japanese, Chinese Pinyin, Korean): composition at the caret, Enter commits without a new line.
- [ ] Emoji and combining marks move and delete by one character.
- [ ] Shortcuts from the overview (F1) work and show the right modifier (Ctrl or Cmd).

**B. Mouse and view**
- [ ] Click, double click (word), triple click (line), Shift+click, drag; Alt+drag column selection.
- [ ] Ctrl+wheel zooms; trackpad scrolling is smooth; 100 MB file scrolls without flashes.
- [ ] Word wrap keeps indent; very long lines do not hang.
- [ ] Light and dark themes: selection, current line, squiggles, status bar, banners are readable.

**C. Files**
- [ ] Open by dialog, drag and drop (one, many), command line, double click, `file:line:col`, stdin.
- [ ] UTF-8, UTF-8 BOM, UTF-16, Windows-1252, Shift_JIS, GBK display correctly; Reload as fixes a wrong guess.
- [ ] Mixed line endings stay mixed after save (check with a hex viewer); Convert is one undo step.
- [ ] Save to a read-only file, read-only folder, network drive: clear message, original intact, no stray temp file.
- [ ] 100 MB file opens with progress and stays responsive.
- [ ] External change: banner appears; Reload / Ignore; follow mode on a growing log.

**D. Tabs and hot exit**
- [ ] Same file twice activates the tab; Ctrl+Tab order; Alt+1..9; closing the last tab leaves one empty tab.
- [ ] Change two tabs, choose Exit: the prompt names them; Save all, Don't save and Cancel each do what they say; change a tab and undo by hand: no prompt.
- [ ] With "Ask to save changes before closing" off: type in three tabs (untitled, existing file, new unsaved file), choose Exit: no prompt; restart restores all.
- [ ] Kill the process while typing; restart restores the text and says it recovered.
- [ ] Shut down or log off with unsaved tabs; restore after boot.
- [ ] Edit the file elsewhere after the backup: the banner offers Keep mine / Reload / Save mine as.
- [ ] Two instances: the second hands its file to the first; `--new-instance` opens a separate window; `--wait` returns when the tab is closed.
- [ ] Type unsaved text, quit (ask on close off), start with `-N`, type, close (it asks), start normally: the first text is back.

**E. Search**
- [ ] Find as you type highlights and counts on a large file without freezing; Esc returns to the text.
- [ ] Plain, backslash and regex modes; invalid regex shows an error; Replace All on many matches is one undo step.

**F. Markdown**
- [ ] Formatting bar buttons light up at the caret; every shortcut works; Ctrl+Enter toggles a task line.
- [ ] Lists continue and end; tables format and navigate with Tab; paste URL on Ctrl+K.
- [ ] Lint squiggles appear shortly after typing; the problems list jumps and Fix works; F8 / Shift+F8 / Ctrl+. work.
- [ ] A CRLF file keeps CRLF after smart edits.

**G. Platform**
- [ ] Windows: title bar follows light/dark, per-monitor DPI, exe icon, no console window.
- [ ] macOS: Cmd shortcuts, menu bar, Retina scaling, first start of a downloaded copy shows no security block, Cmd+Q asks about changed documents.
- [ ] Linux: X11 and Wayland start, file dialog opens through the portal, window icon shows.
- [ ] Portable mode: settings next to the program; nothing in the user profile.
- [ ] Narrow window (about 560 px): hamburger menu and the stacked status bar.
- [ ] About: version matches the release; Check new Version reports correctly for newer, equal and unreachable.

**H. Accessibility and performance**
- [ ] Every panel is usable with the keyboard; 200 % scale is not clipped; note what a screen reader announces.
- [ ] Cold start under 100 ms to first frame; idle CPU about 0 %; no memory growth over 10 minutes; binary under 8 MB.
