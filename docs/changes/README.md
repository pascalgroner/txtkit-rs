# Changelog fragments

Every change that users should read about brings **one small file here** instead of editing `CHANGELOG.md`, so work done
in parallel never conflicts. Name it after the feature (`find-in-files.md`). Format:

```text
Added
- One bullet per change, written for users.
```

A category line is `Added`, `Changed`, `Fixed`, `Installers`, `Removed` or `Security`, followed by its bullets. One file may
hold several categories. Any other line is refused; CI checks this on every push.

Before a release: `python tools/release_notes.py --pending` shows what is waiting; `python tools/release_notes.py --collect <version>`
joins the fragments into a new `## [<version>]` section of `CHANGELOG.md` and deletes them. Commit that with the version bump.
