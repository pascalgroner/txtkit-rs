# Markdown preview and experimental WYSIWYG mode: analysis

Status: the preview (P1 and P2) is built, see MD-8 in [SPECIFICATION.md](SPECIFICATION.md). Differences from the plan below: no bold font was added (bold text is painted twice, half a pixel apart), and highlighting, task boxes and tables are drawn by the preview itself. The live view (L1 to L3) starts after the preview has been tried.

The analysis below is the plan as written before the preview was built; the live view is still a proposal. It relates to request R-10 in [SPECIFICATION.md](SPECIFICATION.md).
[PRD.md](PRD.md) lists a WYSIWYG mode as a non-goal for 1.0, so starting it means changing that line.

## What is wanted

For Markdown documents, two switches on the formatting bar (also in the menu and command palette):

1. **Preview**: the rendered document, beside the source or instead of it.
2. **Live (experimental)**: edit in a formatted view, on or off.

## What the code gives us today

| Area | Today | Effect |
| --- | --- | --- |
| Text model | A plain text rope is the only truth; all Markdown commands edit that text | Both features can be views of it. Undo, save, encodings and backups stay as they are. |
| Editor view (`ui/editor_view.rs`) | Own painter. **Every row has the same height**, wrapping counts fixed-width columns | A preview does not touch it. Scaled headings and images inside the editor do. |
| Source to screen | Each displayed line keeps a map from source characters to shown characters (for tabs) | The same map can carry hidden Markdown markers. |
| Markdown knowledge (`core`) | Lists, tables, headings, inline state, lint; line based, no full parser | Enough for styling while typing, not for correct rendering of nested blocks. |
| Fonts | Embedded Hack Regular; on Windows also Segoe UI; **no bold face**; system fonts are only looked up in Windows folders | The toolkit can slant text but cannot fake bold. A bold face is needed on every system. |
| Images | The `image` library is already linked (PNG) | PNG costs little; each further format adds code. |
| Size | Release executable about 6 MB, limit 8 MB (NFR-3) | Room for a parser and a font, not for a browser engine. |

## Options

### Preview

| Option | Verdict |
| --- | --- |
| **A. Own renderer on the `pulldown-cmark` parser** (MIT, no default features), drawn with the toolkit's text layouts | **Recommended.** Small, full CommonMark with tables, task lists and footnotes, under our control. |
| B. A ready-made Markdown widget for the toolkit | Faster start, but tied to the toolkit version, more dependencies, less control over links, images and theme. Check its current version before ruling it out. |
| C. HTML in the system web view | Best looking, but a large new dependency with a different behaviour per system, and it can run content. Rejected. |

### Editing in a formatted view

| Option | What the user sees | Verdict |
| --- | --- | --- |
| 1. Styled source | All characters stay; markers dimmed; bold, italic, code and headings coloured or bold | Low risk, useful on its own. |
| 2. **Live view** | As 1, markers hidden except on the line with the caret; headings larger; images and rules drawn | **Recommended as the experimental mode.** The file is never rewritten. |
| 3. True rich-text editor with its own document model | No markers at all | Rejected: converting back to Markdown changes the author's file, and it is a second editor to maintain. |

## Design

- **Switches** belong to the tab: `Source`, `Source + Preview`, `Preview`; `Live` is a separate on/off button marked
  "experimental". A setting remembers the choice; Live is off by default.
- **Core (no UI):** `core/mdrender.rs` turns text into a list of blocks (heading, paragraph, list, quote, code, table,
  image, rule), each with its source line range. Testable headless, and used by scroll sync.
- **Preview (UI):** `ui/preview.rs` draws the visible blocks only; re-parsed when the text revision changes, after a
  short pause while typing. Code blocks reuse the existing highlighter and theme.
- **Scroll sync:** by the source line of the topmost block, in both directions. Double-clicking a block moves the caret there. The preview also follows the caret, upwards as well as downwards; when the source scrolls by itself only to keep the caret in view, that movement does not pull the preview back.
- **Live view:** replace "row height times row number" by a table of row positions, then let a line have its own height
  and a hidden-marker map. Column mode and folding markers stay in the source view.

## Safety and privacy

- No network access: images from web addresses show a placeholder with the address (NFR-5).
- Local images only from paths in the document, decoded with a size limit.
- Raw HTML is shown as text. Links open only on click, and only `http`, `https`, `mailto` and files.

## Plan

| Step | Content | Effort (work rounds, estimate) | Risk |
| --- | --- | --- | --- |
| P1 | Parser, blocks, Preview with split and toggle button: headings, emphasis, lists, tasks, quotes, code, tables, links | 2 | low |
| P2 | Bold face on all systems, local images, scroll sync | 1 | low |
| L1 | Styled source (option 1) behind the Live button | 1 | medium |
| L2 | Variable row heights in the editor view, with tests for caret, selection, wrap and scrolling | 2 | **high**: touches the core of the editor |
| L3 | Hidden markers, headings, inline images (option 2) | 2 | high: caret movement over hidden text |

P1 and P2 are useful without the rest. Stop after L1 if L2 costs too much speed (NFR-1: under 1 ms per frame when scrolling).

Added size, estimated and to be measured in P1: parser 0.2 MB, bold font 0.3 MB if embedded, JPEG/GIF/WebP decoders
0.1 to 0.4 MB.

## Decisions needed

1. Start with the preview (P1, P2) and decide about Live afterwards?
2. Preview default: beside the source on wide windows, instead of it on narrow ones?
3. Embed a bold font (same look everywhere, larger file) or use each system's font?
4. Which image formats besides PNG?

Recommendation: 1 yes, 2 yes, 3 embed, 4 JPEG and GIF.
