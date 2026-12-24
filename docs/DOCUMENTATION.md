# Documentation standard

How this repository is documented, and how the documentation is kept current. Everything needed is in this
repository: the pages, the checker `tools/doc_check.py`, the help build `tools/build_help.py` and the pre-commit hook.

## Three kinds of documents

| Kind | Where | Reader | Written in |
| --- | --- | --- | --- |
| User manual and in-app help | `manual/` (`shared/`, `macos/`, `windows/`, `linux/`, `images/`) | users | every language of the app |
| Technical documents | `docs/` (`SPECIFICATION.md`, `TESTING.md`, ...) | developers, agents | English |
| Change notes | `docs/changes/<name>.md`, joined into `CHANGELOG.md` at release | users, owner | English |

The manual is the single source for GitHub and for the help the app opens with `F1`. How a page is built:
`manual/BUILD-HELP.md`.

## How to write a user page

- One page per function or task. First line is the header (`manual/BUILD-HELP.md`); the page `type` decides the sections.
- A `feature` page: one paragraph on what the function is for, `## Highlights` (three to five bullets), then one section
  per part, ending with related pages. `F1` opens this page, so the top must answer "what can I do here".
- Short sentences, active voice, present tense. Name menus, buttons and dialogs exactly as the app shows them.
  Keys as `Ctrl+B`; the overview page says that macOS reads `Cmd`.
- Say what the user gets, then how. One way to do a thing; mention alternatives only when they differ in effect.
- Never name other products or where code came from. No promises about future versions.
- Links are relative and work on GitHub and in the help. Unfinished text: `<!-- TODO(doc): what is missing -->`.

### Page of a file type panel

A page for JSON, YAML, XML, SQL or CSV has these sections, in this order (others may sit between them):
`## Highlights`, `## What goes wrong most often` (a table: problem, what happens, what helps), `## Menu and action bar`,
`## Limits`, `## Related`.

## Images, logos and diagrams

- The app icon and logos come from `branding/png` and `branding/svg`, used as `branding/BRAND-GUIDE.md` says; the
  manual uses copies in `manual/images/`. Never redraw or recolour the logo.
- Screenshots: macOS, light theme, PNG under 1 MB, in `manual/images/screenshots/`, with alt text. The line below an
  image reads `*Build <n>*` (the build it was taken in). A screenshot older than 50 builds becomes a task.
- Diagrams: keep the source (`.mmd` or `.drawio`) beside the exported `.svg` or `.png`; both are committed.

## Credits and legal

The overview page names the author (Pascal Groner, with support by Claude Code), the licence, the GitHub issues page and
the link to the manual on GitHub. No company or private contact data. The About window shows the same
(version and build come from the build, never typed by hand).

## Languages

The app is English only today. The configuration is `languages` and `primary` in `docs/doc-map.json`.

- Write every page first in the primary language. Other languages live in `manual/<lang>/` with the same relative
  paths and the same ids; the first line of a translation adds `source=<12 characters of the SHA-256 of the primary
  page>`. A missing or stale translation is a task (priority 3).
- Translate in one pass before a release, not after every edit. This keeps the effort low; the release check
  (`check --release`) blocks while translation tasks are open.
- The app's own texts (menus, dialogs) follow the same set of languages.

## What must be updated when

| You change | Update in the same commit |
| --- | --- |
| a function, menu, dialog or shortcut | its manual page, `docs/SPECIFICATION.md`, a fragment in `docs/changes/`, tests |
| a screenshot's subject | the screenshot and its `*Build <n>*` line |
| a diagram's subject | the diagram source and its export |
| the page structure, a title or an id | `python3 tools/build_help.py` (index), links to the page, help topics in `core/help.rs` |
| a new source file | its line in `docs/doc-map.json` (page refs, or `internal`) |

## The task list

`docs/doc-tasks/` holds one file per open piece of documentation work. The checker writes them; nobody edits the header
by hand. Tasks never stop a commit: the developer or product owner decides when to do them.

| Field | Values |
| --- | --- |
| `kind` | `create` (page missing), `update` (source changed, page not), `translate`, `screenshot`, `map` (source not in the map), `fix` |
| `priority` | 1 before the next commit, 2 this work round, 3 before release, 4 some day |
| `state` | `open` → `drafted` (author set) → `reviewed` (another reviewer) → removed with `task done` |

```bash
python3 tools/doc_check.py status                 # all checks, writes nothing
python3 tools/doc_check.py check --staged --write-tasks   # what the pre-commit hook runs
python3 tools/doc_check.py task list
python3 tools/doc_check.py task set <name> state=drafted author=<agent>:<model>
python3 tools/doc_check.py task set <name> state=reviewed reviewer=<agent>:<model>
python3 tools/doc_check.py task done <name>
python3 tools/doc_check.py check --release        # open priority-1 and translate tasks, unreviewed drafts block
```

When the checker reports tasks, the developer is asked once whether to do them now or later; "later" leaves the files in
place. The same task for the same page is always the same file, so parallel branches do not duplicate work.

## Checks (stable ids)

| Id | Level | Meaning |
| --- | --- | --- |
| DOC013 | block | a `feature` page has no `## Highlights` section |
| DOC041 | task | listed task, with priority, kind and state |
| DOC042 | warn | map entry matches no file |
| DOC060 | todo | `TODO(doc)` left in a page |
| DOC061 | warn | screenshot without a `*Build <n>*` line |
| DOC070 | block | task file invalid |
| DOC071 | block | map names a page that does not exist |
| DOC090 | block | help build problem (id in brackets, see `manual/BUILD-HELP.md`: header, links, anchors, images, topics, index) |
| DOC091 | block | open task blocks the release |
| DOC092 | block | draft is not reviewed |
| DOC099 | warn | internal fault of the checker (the commit goes on) |

Exit codes: 0 ok, 1 a block finding, 2 usage error, 3 internal fault. Output is `DOC### level path reason`, and on
success one `ok` line.

## Checks before every commit

The pre-commit hook (`git config core.hooksPath .githooks`) runs the build bump and then
`tools/doc_check.py check --staged --write-tasks`: help pages and index valid, links, anchors, images and help topics
correct, every source file mapped, changed sources matched to their pages, tasks written and staged. CI runs the help
check on every push.

## Definition of done for documentation

The page exists and is linked from the index; text matches what the app does now; screenshots and diagrams match;
`status` shows no `block`; open tasks are named in the reply to the owner.
