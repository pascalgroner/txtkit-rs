<!-- doc: id=markdown; type=feature; title=Markdown; order=20; parent=overview -->
# Markdown

Markdown files (`.md`) get a formatting bar below the menu, a Markdown menu, a live preview and a check that marks
problems while you type.

## Highlights

- Formatting bar and shortcuts: bold `Ctrl+B`, italic `Ctrl+I`, link `Ctrl+K`, headings `Ctrl+1` to `Ctrl+6`.
- Lists, task lists and quotes continue with `Enter`; tables are formatted and aligned with one command.
- Preview beside the source (`Ctrl+Shift+M`) or alone (`Ctrl+Shift+U`), drawn by the program, with local images.
- Problems are underlined; `F8` goes to the next one and `Ctrl+.` fixes it.

## Writing

- Commands work on the selection, or on the word at the caret. A second press removes the format.
- Typing `*`, `_`, `` ` ``, `[`, `(` or `~` with text selected wraps the selection.
- Pasting a web address over selected text makes a link.
- Insert Image (`Ctrl+Shift+I`) picks a file and writes a relative path.

## Tables

- Insert a table with `Ctrl+Alt+T`. In a table, `Tab` moves to the next cell and adds a row at the end.
- Format & Align Table lines up the columns of the table at the cursor. **Format Document** in the top bar or in
  Manipulation > This File does it for every table outside code blocks.

## Preview

In the split view the preview follows you: when the cursor moves up or down (typing, arrow keys, a click) the preview
scrolls to the same place, and when you scroll the text the preview scrolls with it. When you scroll the text while the mouse is over the
preview, the preview stays; a cursor move always takes it along.

- A double click on a block moves the caret to its line.
- Links open with a click: web addresses in the browser, files in a tab, `#name` at the heading.
- Nothing is loaded from the network. Documents over 2 MB have no preview.

## Problems

The check reports skipped heading levels, unclosed code blocks, missing link targets, broken tables and similar
problems. The list under the editor has a Fix button where a fix is known.
