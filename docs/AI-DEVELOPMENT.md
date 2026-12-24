# AI-assisted development with Claude Code

txtkit was built with AI support: the developer decides and reviews, [Claude Code](https://claude.com/claude-code)
writes, tests and documents. This page describes the setup so that a contributor (or a new machine) can work the same way.
Using AI is optional; everything also builds and tests with plain `cargo`.

## 1. Preparation

1. Install the Rust toolchain and the platform build tools: [BUILDING.md](BUILDING.md). On Windows run cargo through the Visual Studio developer environment (`VsDevCmd.bat -arch=x64`), never from a shell where Git's `link.exe` shadows MSVC.
2. Install Claude Code (CLI, desktop app or IDE extension) and sign in.
3. Open the repository root as the working folder. Claude Code reads `CLAUDE.md` there (project rules, commands, conventions).
4. Enable the build-number hook once: `git config core.hooksPath .githooks` ([RELEASING.md](RELEASING.md)).
5. Install the plugins and skills below (user level, they are not stored in the repository).
6. Optional: connect a long-term memory MCP server so that decisions survive between sessions (any memory server works; the project does not depend on one).

## 2. Recommended plugins

Install through the plugin manager of Claude Code (`/plugin`). Names only; take the current version.

| Plugin | Use in this project |
| --- | --- |
| `rust-cli-skills` | Rust build, implementation, testing, debugging, performance and distribution guidance (the skills listed in section 3). |
| `logo-design` (logo design skill) | Logo kit, icon variants, brand guide, presentation board (`branding/`). |
| `code-review` | Review of a diff or pull request for correctness bugs before merging. |
| `ui-ux-behaves` | Review of screens, dialogs, forms and flows against UI behaviour rules. |
| `frontend-design` | Visual design guidance when changing the look of the app or the website material. |

## 3. Recommended skills

Invoke a skill with `/<name>` or let Claude pick it from the task.

| Skill | Use |
| --- | --- |
| `rust-build` | Cargo profiles, toolchains, features, linker problems, cross targets. |
| `rust-implement`, `rust-idiomatic`, `rust-design` | Implementing a change inside the existing module structure (`core` without UI, `ui` without logic). |
| `rust-testing`, `rust-cli-testing` | Headless command tests, property tests, command-line behaviour tests. |
| `rust-debugging`, `rust-performance`, `rust-memory` | Panics and hangs, frame time, large-file behaviour, allocations. |
| `rust-errors`, `rust-filesystem`, `rust-io` | Atomic save, backups, encodings, byte-exact round trips. |
| `rust-distribution` | Release archives, checksums, platform packaging. |
| `logo-design` | Changes to the logo or icon set. |
| `code-review` | Review the working tree or a pull request. |
| `simplify` | Tidy changed code (reuse, simplification) after a feature works. |
| `security-review` | Security pass over pending changes before a release. |
| `run` | Start the app and check a change in the real window. |
| `ui-ux-behaves:review`, `ui-ux-behaves:walkthrough` | Review a screen or walk through a task as a newcomer. |

## 4. Working rhythm used here

1. State the goal in a sentence; Claude makes a short task list and starts.
2. Every round ends with `cargo test` and `cargo clippy --all-targets` clean, then **one commit per round** with a very short message (the hook raises the build number).
3. Behaviour changes update `docs/SPECIFICATION.md` in the same round and add a changelog fragment in `docs/changes/` ([README](changes/README.md)); `CHANGELOG.md` itself is written at release time.
4. GUI changes are checked with a real window (screenshot of the app window, never by driving other applications).
5. Outward-facing steps (creating the public repository, pushing, tagging a release, publishing) are done only on the owner's explicit go-ahead.
6. Trademark and registration checks start with [TMview](https://www.tmdn.org/tmview) in the browser; no plugin or account is needed.

## 5. Safety notes for AI sessions

- Do not put credentials, tokens or private data into the repository, issues or memory notes.
- Do not install tools from the network without asking; prefer what the repository already uses (pure Python helpers in `tools/` and `branding/tools/`).
- The folder `_archive/` is private and ignored by git; do not copy its content into public files.
- Stop only processes that the session started itself.
