<!-- doc: id=xml; type=feature; title=XML; order=50; parent=overview -->
# XML

XML files (`.xml`, `.xsd`, `.xsl`, `.svg`, `.csproj`, `.config`, `.resx`) get an XML menu and an action bar.

## Highlights

- Format with an indent of 2 spaces, or minify. Text that has child elements between its words (XHTML, DocBook)
  stays as written, so Format never adds a space to your text.
- The first error is underlined while you type and shown in the info bar at the bottom; Go to jumps there.
- Copy the path at the cursor, such as `/catalog/book[2]/title`.
- Remove comments, escape and unescape text.

Configuration files in YAML form have their own tools: see [YAML](yaml.md).

## What goes wrong most often

| Problem | What happens | What helps |
| --- | --- | --- |
| A tag not closed or closed in the wrong order | the whole file is refused | the underline and the info bar name the place |
| A lone `&` or `<` in text | not well-formed | **Escape Text** |
| One long line | unreadable | **Format**, **Outline Tree** |
| Finding one value among many | scrolling | **Query by Path** (`//book[@id='b1']/title`) |
| Changing one setting | editing the wrong element | **Set Value at Path** (`/server/port = 8080`) |
| Two versions of a file | what changed? | **Compare with Another Tab** ignores layout and attribute order |

## Menu and action bar

The action bar has Check, Format, Minify, Path and Query. The XML menu has all commands.

| Menu part | Commands |
| --- | --- |
| In the menu | Validate, Format, Minify, Copy Path at Cursor, Compare with Another Tab |
| Edit | Set Value at Path, Remove Comments, Escape Text, Unescape Text |
| Navigate | Go to Path, Query by Path, Outline Tree, Overview |

## Limits

The check reads the structure only: names, attributes, nesting, comments and CDATA. It does not read DTDs,
namespaces or schemas. Text that is not well-formed stays unchanged. A file that is only well-formed once its
placeholders (`${x}`, `{{ x }}`) are filled in is named a template and is not marked as broken. Files over 2 MB
get no live check or status bar path.

## Related

[YAML](yaml.md), [JSON](json.md)
