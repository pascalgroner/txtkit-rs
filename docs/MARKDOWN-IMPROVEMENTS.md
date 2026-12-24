# Markdown editing: improvement tasks

Status: proposal. Built from a read of MD-1 to MD-8 in [SPECIFICATION.md](SPECIFICATION.md), the lint table and the
sources (`core/mdtext.rs`, `core/mdlint.rs`, `core/mdrender.rs`, `ui/preview.rs`, `ui/app/markdown.rs`), measured against
what writers expect from a mature Markdown editor with built-in preview. Items marked "check" were not verified in the
running program yet. Order inside a group is the suggested order; sizes are S (a day or less), M (a few days), L (a week or more).

What is already strong: formatting commands with shortcuts, smart lists and tables, table formatting, reference links and
footnotes, lint with quick fixes, split preview with scroll sync and double-click to source, no network access.

## A. Navigation and structure (biggest gap)

| Id | Task | Size | Notes |
| --- | --- | --- | --- |
| MDI-1 | Outline panel: headings of the document as a tree, click goes to the heading, follows the caret | M | `mdrender`/`mdlint` already know the headings. Overlaps R-13 (symbol outline). |
| MDI-2 | Go to Heading in the command palette (fuzzy, like Quick Open) | S | Cheap first step before MDI-1. |
| MDI-3 | Fold and unfold sections by heading and list item in the source | M | `core/fold` exists; add a Markdown provider. |
| MDI-4 | Insert / update table of contents command (between marker comments) | S | Uses the same heading list. |

## B. Writing flow

| Id | Task | Size | Notes |
| --- | --- | --- | --- |
| MDI-5 | Paste a URL over a selection makes `[selection](url)`; paste a plain URL stays text | S | Insert Link already reads the clipboard. |
| MDI-6 | Paste an image from the clipboard or drop an image file: save next to the document (folder configurable) and insert the link | M | Needs the clipboard image API of the existing clipboard crate; ask before writing. |
| MDI-7 | Drop a file or a tab onto the editor inserts a relative link | S | Shares path code with Insert Image. |
| MDI-8 | Typing a marker around a selection wraps it (`*`, `_`, `` ` ``, `[`, `(`, `~`); auto-pair and skip-over for backticks and brackets (check what exists) | S | Setting to turn off. |
| MDI-9 | Enter continues a block quote (`> `) and ends it on an empty line (check; lists and tables already do) | S | |
| MDI-10 | Completion for link targets: file paths after `](`, heading anchors after `#`, reference names after `][` | M | Small popup, no new dependency. |
| MDI-11 | Insert-table size picker, add/remove column left, column alignment cycling | M | Already R-5. |
| MDI-12 | Format Document for Markdown: format all tables, renumber lists, normalise list markers and trailing spaces; optional on save | M | Builds on table format and Renumber. |

## C. Preview

| Id | Task | Size | Notes |
| --- | --- | --- | --- |
| MDI-13 | Syntax colours in fenced code blocks (the editor already highlights many languages) | S | Reuse `core/highlight`. |
| MDI-14 | Click a task box in the preview toggles it in the source | S | Check whether it exists. |
| MDI-15 | Preview zoom (own or following the text zoom) and a find box in the preview | S | |
| MDI-16 | Copy button on code blocks; click on an image opens it larger | S | |
| MDI-17 | Front matter shown as a quiet block; footnotes rendered at the end with back links instead of `[^1]` text | M | The parser already reads metadata and footnotes. |
| MDI-18 | Inline HTML subset: `<br>`, `<kbd>`, `<sub>`, `<sup>`, `<details>`, `<img>` with width; everything else stays text | M | Never scripts or network. |
| MDI-19 | Math (`$...$`) and diagrams as an option | L | Large dependency risk against NFR-3 (8 MB); decide after measuring. Could stay a non-goal. |
| MDI-20 | Export to HTML and PDF, print | L | Already R-12; HTML export is the small first step. |
| MDI-21 | Live (hybrid) view | L | Already R-10, design in [MARKDOWN-PREVIEW.md](MARKDOWN-PREVIEW.md). |

## D. Checking

| Id | Task | Size | Notes |
| --- | --- | --- | --- |
| MDI-22 | Lint: link to a missing heading anchor (`#name`), duplicate heading names, more than one level 1 heading, bare URLs, trailing spaces, mixed list markers | M | New ids from MD009. |
| MDI-23 | Lint settings: turn rules on and off, severity, per project file | M | Already R-6 (with hover text for squiggles). |
| MDI-24 | Fix all fixable problems in the document in one command | S | Quick fixes exist per problem. |
| MDI-25 | Spell check for prose, skipping code and URLs | L | Already R-13; dictionary size against NFR-3. |
| MDI-26 | Status bar for Markdown: words, reading time, selection counts | S | |

## Suggested order

1. Quick wins that change daily use: MDI-2, MDI-5, MDI-8, MDI-13, MDI-14, MDI-26.
2. Structure: MDI-1, MDI-3, MDI-4, then MDI-22 and MDI-24.
3. Media and links: MDI-6, MDI-7, MDI-10.
4. Larger items by demand: MDI-12, MDI-17, MDI-18, MDI-20, MDI-21, MDI-25; MDI-19 only after a size check.

Each task follows the project rules: a headless test first, specification and changelog updated, command in the palette and
the shortcut overview.
