# Contributing

Thanks for helping. The project is MIT licensed; by contributing you agree that your work is under the same licence.

## Setup

```text
git clone https://github.com/pascalgroner/txtkit-rs.git
cd txtkit-rs
git config core.hooksPath .githooks     # build number and pre-push lint hooks (optional for contributors)
cd txtkit
cargo test
cargo clippy --all-targets
cargo run --release
```

Platform notes: [docs/BUILDING.md](docs/BUILDING.md). Working with Claude Code: [docs/AI-DEVELOPMENT.md](docs/AI-DEVELOPMENT.md).

## Rules of the road

1. `cargo test` passes and `cargo clippy --all-targets` is clean (CI enforces `-D warnings`).
2. New behaviour comes with a headless test (see `txtkit/src/core` for the style: text in, text out).
3. The core (`src/core`) has no UI code; the UI (`src/ui`) has no business logic that could be tested without a window.
4. Keep the binary small: add a dependency only with a good reason, and record its licence in `THIRD-PARTY-NOTICES.md` (`tools/gen_third_party.py`).
5. Keep menus thematic: every command lives in a menu, the command palette and the shortcut overview.
6. Specification changes go into `docs/SPECIFICATION.md` in the same pull request (and the changelog).
7. One topic per pull request; describe what you tested and on which OS.

## Version numbers

Maintainers bump the build number automatically with the pre-commit hook. In a pull request you do not need to touch
`BUILD` or the version in `Cargo.toml`.

## Reporting bugs

Use the issue template. Please include version (File > About), operating system, steps, and `txtkit.log` if the app crashed.
