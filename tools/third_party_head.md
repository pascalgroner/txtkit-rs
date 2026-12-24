# Third-party notices

txtkit itself is licensed under the MIT licence (see `LICENSE`). It includes or links the following
third-party software. Every licence listed here allows use, copying and redistribution in a
binary together with the notice; the full licence texts are in the source packages named below.

## Bundled font

**Hack Regular** (`txtkit/assets/fonts/Hack-Regular.ttf`), the editor font.
Copyright (c) 2018 Source Foundry Authors; portions derived from DejaVu Fonts and Bitstream Vera Fonts,
Copyright (c) 2003 Bitstream, Inc. Licensed under the MIT licence for the Hack changes and the
Bitstream Vera / DejaVu font licence for the derived glyphs. Full text:
https://github.com/source-foundry/Hack/blob/master/LICENSE.md

Segoe UI and other system fonts are only loaded from the user's computer at run time; they are never
part of this repository or its releases.

## Syntax definitions

Syntax highlighting uses the `syntect` library with its bundled default syntax set (derived from the
Sublime Text packages repository). Those definitions are distributed under permissive licences; see
https://github.com/trishume/syntect and https://github.com/sublimehq/Packages for the per-language terms.

## Notes on the crate list

- `option-ext` (MPL-2.0, used by `directories`) is the only weak-copyleft crate. It is linked unmodified; the
  MPL applies to that crate's own files only, its source is at the address in the table, and it does not
  affect the licence of txtkit.
- The list below is the resolved dependency set of the Windows build. `tools/gen_third_party.py` regenerates it
  (run it with the metadata of every platform before a release).

## Logo and icon

The txtkit logo and app icon (folder `branding/`) are part of this project and covered by the
same MIT licence for the files; the name and logo may not be used to suggest endorsement of a
modified distribution.

