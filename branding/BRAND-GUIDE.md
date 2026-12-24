# txtkit: logo and brand guide

A text and data file editor. Author: Pascal Groner. Supported by Claude Code.

## The idea

A lower case **t** hangs over an outlined page. The teal t is the identifier; the thin grey page stays quiet and says
"document". The wordmark is set in **Hack**, the editor font that is also used inside the app.

## Files

| Folder | Content |
| --- | --- |
| `svg/` | Masters: `app-icon.svg` (tile), `app-icon-small.svg` (cut for 16 to 32 px), `symbol-*.svg`, `lockup-*.svg`, `wordmark-navy.svg` |
| `png/` | App icon 16 to 512 px, `app-icon.ico`, `favicon.ico`, `apple-touch-icon-180.png`, `icon-192.png`, `icon-512.png`, raw 128 px RGBA |
| `tools/` | `build_all.py` rebuilds everything, also the icons of the app (needs `rsvg-convert`); `kit.py` draws the SVGs; `ttf.py` outlines the wordmark |

## Colour

| Role | HEX |
| --- | --- |
| Ink (tile, text on light) | `#14212B` |
| Teal (t on dark) | `#35C9A5` |
| Teal on light | `#0E8A6D` |
| Grey-blue (page on dark) | `#8A9BA8` |
| Grey-blue on light | `#536470` |

On light backgrounds use the "light" files, on dark ones the "dark" files. For 16 to 32 px use the small cut.
Do not recolour, outline, tilt or stretch the mark.

The Hack font is under the MIT and Bitstream Vera licences (see THIRD-PARTY-NOTICES.md).
