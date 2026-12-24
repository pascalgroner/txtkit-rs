# txtkit: instructions for Claude Code

Rust text editor (egui/eframe), Windows/macOS/Linux, first-class Markdown. Docs: `docs/PRD.md`, `docs/SPECIFICATION.md`.

## Commands
- Build: `cd txtkit && cargo build --release`; test: `cargo test`; lint: `cargo clippy --all-targets` (must be clean).
- On Windows run cargo inside the Visual Studio developer environment (`VsDevCmd.bat -arch=x64`), not from a plain Git Bash.
- Version `0.9.<build>`: `BUILD` + `tools/bump_build.py`; the pre-commit hook (`git config core.hooksPath .githooks`) bumps it per commit.

## Structure
- `txtkit/src/core`: editor model, encoding, search, text operations, Markdown helpers and lint, settings, themes, session store. No UI code, testable headless.
- `txtkit/src/ui`: custom text view (`editor_view.rs`), app shell (`app.rs`, `app/*.rs`), find panel, viewer.
- `branding/`: logo kit and tools. `docs/`: specification and guides. `tools/`: release and maintenance scripts. `packaging/`: macOS and Linux files.

## Rules
- One commit per work round, ultra-short message, no push, no repository creation or release without the owner's explicit go-ahead.
- Behaviour changes update `docs/SPECIFICATION.md` and add a changelog fragment `docs/changes/<name>.md` (see its README; `tools/release_notes.py --collect` joins them into `CHANGELOG.md` at release time); new behaviour gets a headless test.
- Parallel agents: branch from the integration branch (not `main`), touch only their own files plus their fragment, no edits to shared docs (SPECIFICATION, TESTING, CHANGELOG, `tests.rs` sections are added by the integrator); merge one branch at a time and run `cargo test` after each.
- Documentation: `docs/DOCUMENTATION.md` is the standard (manual, help, technical docs, languages, screenshots, tasks). Before a commit run `python3 tools/doc_check.py status`; the pre-commit hook writes missing-documentation tasks to `docs/doc-tasks/` (never blocks on tasks, only on broken help). New source files go into `docs/doc-map.json`.
- UI: `docs/UI-STANDARD.md` defines names, bars, icons, menus and messages for every panel; `ui1_*` in `ui/app/tests.rs` enforces the naming. A new panel or command follows it.
- Menus stay thematic and separate (File, Edit, Lines, ...); every command is also in the command palette and the shortcut overview.
- Do not mention other editors' names or code origins in code, comments or docs; keep dependencies and binary size small and record dependency licences (`tools/gen_third_party.py`).
- Source files may use CRLF on Windows; edit with tools that preserve line endings.
- Never store secrets or personal data in files or notes.
- The project is published by Pascal Groner: no company names, company mail addresses or private contact data anywhere.

More: `docs/AI-DEVELOPMENT.md`.
