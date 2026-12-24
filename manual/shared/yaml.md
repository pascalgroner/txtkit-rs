<!-- doc: id=yaml; type=feature; title=YAML; order=55; parent=overview -->
# YAML

YAML files (`.yml`, `.yaml`) get a YAML menu and an action bar. They are made for the traps of configuration files:
Kubernetes manifests and Helm values, Docker Compose, CI pipelines (GitHub Actions, GitLab CI), Ansible playbooks,
OpenAPI descriptions and application settings.

## Highlights

- **Validate while you type**: the first error is underlined and shown in the info bar at the bottom with a Go to button. Tabs, bad indentation,
  duplicate keys, `a: b: c` and unknown aliases are found.
- **Lint** lists values that different parsers read differently: `no` and `NO` (booleans in YAML 1.1, the
  "Norway problem"), `1.10` (becomes 1.1), `0755` (octal), `12:30` (a number in base 60) and dates.
  **Quote Risky Values** fixes them in one step and keeps your comments.
- **Format** cleans up (tabs in the indentation become spaces, trailing spaces go) and indents by 2 spaces.
  **Re-indent** in the menu changes the whole file between 2 and 4 spaces; comments and block text (`|`, `>`)
  follow. **Remove Comments** deletes comment lines and comments after values, but not text blocks or quoted `#` (with a selection: whole comment lines only).
- **Sort Keys at Cursor** sorts the keys of the mapping the cursor is in; comments above a key and its children move
  with it.
- **Copy Path at Cursor** gives `spec.template.spec.containers[0].image`.
- **Create JSON** and, in a JSON file, **Create YAML** (both in a new tab).
- **Resolve Anchors and Merge Keys** writes `&anchor`, `*alias` and `<<` out in a new tab.
- **Split Documents into Tabs** opens each `---` document of a manifest bundle in its own tab.
- **Outline Tree** (the tree icon in the top bar, or Navigate in the YAML menu) shows every key and list item as a tree beside the
  text; a click goes to the line. A bundle with several documents has one branch per document.
- **Query by Path** finds values with the same path syntax as Copy Path: `spec.containers[0].image`,
  `spec.containers[*].name` for all entries, `..image` for a key at any depth. The matches open as YAML in a new tab.
- **Set Value at Path** changes one value: the dialog starts with the path and value at the cursor
  (`spec.replicas = 3`); change the value and press Enter. If the last key does not exist, it is added under its
  parent (`spec.paused = true`). Comments and the rest of the file stay as they are, and the change is one undo step.
  It works on single values (not lists, mappings or text blocks) in a file with one document.
- **Go to Path** moves the cursor to a key or list item by its path.
- **Images and Versions** lists every `image:` of a bundle with where it is used, and the ones without a fixed
  version (no tag, or `:latest`).
- **Validate Against Schema in Another Tab** checks the file against a JSON Schema that is open in another tab
  (JSON or YAML, such as an OpenAPI or Compose schema): types, required keys, limits, patterns, `enum`, `items`.
  A file with several documents is checked document by document. The problems open as a report in a new tab.
- **Compare with Another Tab** shows what differs in the data, not in layout, key order or comments; a YAML file can
  be compared with a JSON file too.
- **Documents Overview** lists kind, name and namespace of every document of a manifest bundle and names what is
  missing (`apiVersion`, `kind`, `metadata.name`).
- **Environment lines**: `KEY=value` lines (`.env` files) to a YAML mapping, and a flat mapping or a Compose
  `environment:` list back to lines.
- **Secrets**: a Kubernetes Secret's `data:` (Base64) shown as readable `stringData:`, and back.

## Menu and action bar

The action bar has the five commands that help most: Check, Format, Lint, Quote and Query. The YAML menu
has all of them, in submenus by task.

| Menu part | Commands |
| --- | --- |
| In the menu | Validate, Lint, Format |
| Edit | Sort Keys, Quote Risky Values, Remove Comments, Clean Up, Re-indent to 2 or 4 Spaces, Set Value at Path |
| Navigate | Copy Path, Go to Path, Query by Path, Outline Tree |
| Compare and Validate | Compare with Another Tab, Validate Against Schema |
| Convert | Create JSON, Resolve Anchors and Merge Keys, Environment Lines to YAML, YAML to Environment Lines |
| Documents and Kubernetes | Split Documents, Documents Overview, Images and Versions, Secret Decode and Encode |

The status bar shows the path at the cursor and, in a file with several documents, their number. Query by Path,
Go to Path and Set Value at Path share one dialog.

## What goes wrong most often

| Problem | What happens | What helps |
| --- | --- | --- |
| Tab in the indentation | the parser stops | Validate, Clean Up |
| Wrong indentation after pasting | a key lands in the wrong block or the file is refused | Validate, Re-indent |
| `no`, `off`, `y` as text | read as `false` or `true` | Lint, Quote Risky Values |
| `version: 3.10`, `mode: 0644`, `time: 12:30` | read as another number | Lint, Quote Risky Values |
| The same key twice | most parsers keep the last one without a message | Validate |
| `value: a: b` or a `#` in text | error or the rest is cut off as a comment | Validate, quote the text |
| Anchors and merge keys | the real value is hard to see | Resolve Anchors |
| Many documents in one file | hard to navigate | Split Documents |
| Secrets in Base64 | unreadable in review | Secrets: Decode |

## Limits

- Comments are kept by the functions that change the text in place (Clean Up, Re-indent, Quote, Sort, Secrets).
  Functions that read the structure (JSON, Resolve) cannot keep them, so their result opens in a new tab.
- Files that are not valid YAML because of template markers (`{{ ... }}`, `{% ... %}`, as in Helm charts) are not
  reported as errors; Clean Up, Quote and the outline still work, but Re-indent is refused, because the layout
  depends on the template. A file that is valid YAML with markers inside quotes or values, such as a GitHub workflow
  with `${{ matrix.os }}`, is checked like any other file.
- Sort Keys refuses when sorting would put an alias before its `&anchor`.
- Not supported: complex keys (`? key`), tags other than `!!str`.
- A decoded Secret is shown in clear text in a new tab; close the tab when you are done.

## Related

- [JSON](json.md) for the same file in JSON form.
- [Conversion](convert.md) for CSV, SQL and Excel conversions.
