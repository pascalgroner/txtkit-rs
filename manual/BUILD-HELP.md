# Writing and building the help

The pages in this folder are the user manual on GitHub and the help the app opens with `F1`. One source, two uses:
write them so they read well in both.

## Folders

| Folder | Content |
| --- | --- |
| `shared/` | everything that is the same on all systems |
| `macos/`, `windows/`, `linux/` | what only one system has (install, system integration) |
| `images/` | logos and screenshots (screenshots: macOS, light theme, PNG) |

`README.md` is the index. It is generated from the page headers: do not edit it by hand.

## A page

The first line is a header; GitHub does not show it.

```markdown
<!-- doc: id=csv; type=feature; title=CSV and tables; order=30; parent=overview -->
# CSV and tables
```

| Field | Rule |
| --- | --- |
| `id` | `a-z0-9-`, unique; never change it once released (the app and links use it) |
| `type` | `overview`, `feature`, `howto`, `reference` or `faq` |
| `title` | shown in the contents tree and the window title |
| `order` | sorts the pages under the same parent |
| `parent` | id of the page above it in the tree; empty for the top |

A `feature` page starts with one paragraph on what the function is for, then `## Highlights` (three to five bullets),
then one section per part of the function. It is the page `F1` opens, so the start must answer "what can I do here".

Writing: short sentences, the names of menus and buttons as the app shows them, keys as `Ctrl+B` (the overview page
says that macOS reads `Cmd`). No other products' names. Links are relative (`csv.md#grid-view`) and work on GitHub
and in the help; `help:<id>#<anchor>` is for the app only. Unfinished text: an HTML comment
`<!-- TODO(doc): what is missing -->`; it is not shown and the build lists it.

Credits on the overview page: Pascal Groner with support by Claude Code; problems go to GitHub issues. The app
icon comes from `branding/png` (copied to `images/`); see `branding/BRAND-GUIDE.md` for its use.

## Help topics

`F1` opens the page of the function in use. The contexts and their pages are the block `doc-kit:topics` in
`txtkit/src/core/help.rs`. A new function that gets its own page adds a line there and a `HelpContext`.

## Building

```bash
python3 tools/build_help.py
```

checks the pages, writes `help/txtkit-en.dochelp` and regenerates `README.md`. `--check` only checks (the
pre-commit hook runs it when pages, `help.rs` or the tool change; CI runs it on every push). The packaging tools build
the file themselves. Errors (`HLP0xx`): header fields, duplicate ids, unknown parents, a topic without a page, a link to
a page, heading or image that does not exist, a link leaving `manual/`, `README.md` not current.

## Help file format 1

A zip file (deflate, UTF-8, LF). Readers ignore entries and fields they do not know.

| Entry | Content |
| --- | --- |
| `meta.json` | `{"format":1,"kit","product","lang","version","build","date","fallback_lang"}` |
| `toc.json` | tree `[{"id","title","path","fallback","children":[...]}]`, sorted by `order`; `path` is relative to `pages/` |
| `contexts.json` | `{"<context>":"<page id>"}` from the topics block |
| `pages/<path>` | the page Markdown without HTML comments |
| `text/<id>.txt` | title and plain text of the page, for the search |
| `images/<path>` | images at their path relative to `manual/` |

The app reads format 1 and refuses a newer one with a message.
