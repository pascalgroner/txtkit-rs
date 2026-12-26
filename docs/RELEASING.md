# Releasing

## Version numbers

`<major>.<minor>.<build>`, currently `0.9.<build>`.

- **Decision: one way to bump, the hook.** Every clone enables it once (`git config core.hooksPath .githooks`);
  check with `git config core.hooksPath`. Do not bump by hand; a section of the changelog is made per build that is pushed.
- The **build number** counts development rounds. It is stored in `BUILD` and increases by one with every commit
  through the pre-commit hook (`.githooks/pre-commit`, enable once with `git config core.hooksPath .githooks`).
  `tools/bump_build.py` writes `major.minor.build` into `txtkit/Cargo.toml` and `Cargo.lock`.
- `SKIP_BUMP=1 git commit ...` skips the bump for one commit; `python tools/bump_build.py --set N` sets the number;
  `--show` prints the current version.
- Major and minor are changed by hand in `txtkit/Cargo.toml` (for 1.0: set `1.0.<build>`).
- The number shown in File > About comes from `Cargo.toml`.

## Making a release

0. Join the changelog fragments: `python tools/release_notes.py --pending` shows them, `python tools/release_notes.py --collect <version>` writes the
   section `## [<version>] - <date>` into `CHANGELOG.md` and deletes the fragments ([docs/changes](changes/README.md)). Commit that with the version.
1. `CHANGELOG.md` has one section `## [<version>] - <date>` per build that was pushed or merged (not per commit), newest on top;
   earlier sections stay. The release text is all sections since the last published release; preview it with
   `python tools/release_notes.py <version> <last released version>`.
2. Regenerate `THIRD-PARTY-NOTICES.md` if dependencies changed: `cd txtkit && cargo metadata --format-version 1 --locked > ../meta.json`, then `python tools/gen_third_party.py meta.json` (delete `meta.json` afterwards).
3. Make sure `python3 tools/build_help.py --check` reports no error (the help pages match the release), `cargo test` and `cargo clippy --all-targets` pass and CI on `main` is green; run the [manual checklist](TESTING.md) for the platforms you can.
   The hook `.githooks/pre-push` lints for macOS, Linux and Windows before a push that changes the program.
4. **Dry run first.** Start the `Release` workflow by hand (Actions > Release > Run workflow, branch `main`; or
   `gh workflow run release.yml --ref main`) and wait until every required build job is green. The dry run builds
   all platforms and installers but has no release step. Pull requests that change `tools/make_dmg.py`,
   `tools/build_installer.py`, `tools/package.py`, `packaging/**`, `branding/**` or the workflow run it on their own.
   Never tag before the dry run of the commit to be tagged is green (release 0.9.67 failed on CI because a tool
   existed only on the developer's Mac).
   Then check its packages, preferably on a Mac: `gh run download <run id> --dir dist/dry` and
   `python3 tools/check_release.py dist/dry`. A green build does not prove that the packages work.
5. Tag the commit that carries the version and push the tag:
   `git tag v0.9.41 && git push origin v0.9.41`. The tag must equal `v` + the version in `Cargo.toml`; the workflow checks this.
6. The `Release` workflow creates a release only for such a tag. It builds all platforms, creates the GitHub release **v<version>** with one archive per platform plus
   `SHA256SUMS`, and writes `version.json` on the default branch (that is what File > About > Check new Version reads).
   If branch protection forbids the bot's push, merge a small pull request with the new `version.json` instead.
7. Open the release page and check the text. Check the published files too:
   `gh release download v<version> --dir dist/<version>` and `python3 tools/check_release.py dist/<version> --version <version>`.

## Download layout on GitHub

Every version is one **GitHub release** (tag `v<version>`), so downloads are grouped by version and old versions stay available:

```text
releases/tag/v0.9.41
  txtkit-0.9.41-windows-x64-setup.exe
  txtkit-0.9.41-windows-setups.zip      all Windows installers in one zip (for networks that block .exe)
  txtkit-0.9.41-windows-x64.zip
  txtkit-0.9.41-windows-x86.zip
  txtkit-0.9.41-windows-arm64.zip
  txtkit-0.9.41-macos-universal.dmg
  txtkit-0.9.41-macos-universal.zip
  txtkit-0.9.41-linux-x64.tar.gz
  txtkit-0.9.41-linux-x86.tar.gz
  txtkit-0.9.41-linux-arm64.tar.gz
  SHA256SUMS
```

[DOWNLOADS.md](DOWNLOADS.md) explains the archives for users. Binaries are never committed to the repository.

## Windows installer

The workflow builds one per Windows architecture. Locally, with [Inno Setup 6](https://jrsoftware.org/isinfo.php):
`python tools/build_installer.py x64 txtkit/target/release/txtkit.exe dist`.
The installer and File > About use one update address, `DEFAULT_UPDATE_URL` in `txtkit/src/core/settings.rs`.
**Before the first push**, check that it names the repository you actually created.

## What is not automated

- Signing: Windows executables are signed with Azure signing when the repository has the variables `AZURE_SIGNING_ACCOUNT`, `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_PROFILE` and the secrets `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET` (a service principal with the signing role). The program is signed before it is packed, the installers after they are built. Without the variables the steps are skipped and the files stay unsigned (SmartScreen may warn). These steps have not run yet: check the input names of the action against its documentation at the first signed run. macOS builds are ad-hoc signed only, not notarised.
  Windows x86/ARM64, Linux x86/ARM64 builds are untested by the maintainer, may need rework, and are marked optional in the workflow.
- The update check shows the newest version; nothing is downloaded or installed automatically.
