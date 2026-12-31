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
   `git tag v0.9.41 <commit> && git push origin v0.9.41`. Name the commit of the dry run: the newest local commit may be
   an untested one. The tag must equal `v` + the version in `Cargo.toml`, `README.md` needs the heading
   "What's new in <version>" and `CHANGELOG.md` a section for it. The workflow checks all three before it builds
   (`python3 tools/release_notes.py --check <version>`); the dry run only reports the last two.
6. The `Release` workflow creates a release only for such a tag. It builds all platforms, creates the GitHub release **v<version>** with one archive per platform plus
   `SHA256SUMS`, and writes `version.json` on the default branch (that is what File > About > Check new Version reads).
   If branch protection forbids the bot's push, merge a small pull request with the new `version.json` instead.
7. Open the release page and check the text. Check the published files too:
   `gh release download v<version> --dir dist/<version>` and `python3 tools/check_release.py dist/<version> --version <version>`.

## macOS signing and notarising

The release workflow signs `txtkit.app` and the disk image with a Developer ID certificate, has Apple notarise both and
attaches the tickets (`tools/macos_sign.py`). It needs one repository variable and four secrets. The secrets belong to the
environment `signing` (Settings > Environments), which admits only the branch `main` and tags `v*`: a workflow on
another branch cannot read them. Do not store them as repository secrets too, every branch could read those.

| Name | Kind | Content |
|---|---|---|
| `MACOS_SIGN_IDENTITY` | repository variable | `Developer ID Application: <name> (<team id>)`, as `security find-identity -v -p codesigning` shows it |
| `MACOS_CERTIFICATE_P12` | secret of `signing` | that certificate with its private key, exported from Keychain Access as `.p12`, base64 encoded |
| `MACOS_CERTIFICATE_PASSWORD` | secret of `signing` | the password of the export |
| `APPLE_ID` | secret of `signing` | the Apple ID of the developer account |
| `APPLE_APP_PASSWORD` | secret of `signing` | an app-specific password of that Apple ID (account.apple.com) |

Set them with `gh`, which asks for each secret value without showing it:

```sh
gh variable set MACOS_SIGN_IDENTITY --body "Developer ID Application: <name> (<team id>)"
test -s certificate.p12 && base64 -i certificate.p12 | gh secret set MACOS_CERTIFICATE_P12 --env signing
gh secret set MACOS_CERTIFICATE_PASSWORD --env signing
```

The Apple login is tried on the Mac first and stored only when Apple accepts it:

```sh
(
  printf 'Apple ID: '; read -r id
  printf 'App-specific password (not shown): '; read -rs pw; echo
  if xcrun notarytool history --apple-id "$id" --password "$pw" --team-id <team id> > /dev/null; then
    printf %s "$id" | gh secret set APPLE_ID --env signing
    printf %s "$pw" | gh secret set APPLE_APP_PASSWORD --env signing
  else
    echo "Apple refused the login, nothing stored"
  fi
)
```

Use the app-specific password, not the normal Apple password. Changing the Apple password revokes it: create a new one
and run this again.

Without `test -s` in the certificate command, a missing file stores an empty secret and `gh` still reports success. Delete `certificate.p12`
afterwards. A manual dry run of `main` and a tag sign; a dry run of another branch and a pull request build ad-hoc
signed packages. A tag fails when the variable is missing.

Before the macOS build, `tools/ci_signing.sh check` tries the certificate and the Apple login and names the setting
that is wrong. Only one manual dry run runs at a time: a new one cancels the old one. A tag is never cancelled.

A signed package built on a Mac, with a profile stored once by `xcrun notarytool store-credentials <profile>`:

```sh
export MACOS_SIGN_IDENTITY="Developer ID Application: <name> (<team id>)" MACOS_NOTARY_PROFILE=<profile>
python3 tools/package.py macos universal <universal binary> dist
python3 tools/make_dmg.py dist/txtkit-<version>-macos-universal.zip dist
```

## Which platforms are built

For now only **Windows x64** and **macOS universal** are built, by CI and by the release workflow. The other rows
are commented out in `.github/workflows/release.yml`; to build everything again, restore them, the Ubuntu runner in
`ci.yml`, the checksum list of the release job and `REQUIRED` in `tools/check_release.py`.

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

- Signing: Windows executables are signed with Azure signing when the repository has the variables `AZURE_SIGNING_ACCOUNT`, `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_PROFILE` and the environment `signing` the secrets `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET` (a service principal with the signing role). The program is signed before it is packed, the installers after they are built. Without the variables the steps are skipped and the files stay unsigned (SmartScreen may warn). These steps have not run yet; their input names match the pinned version of the action. Microsoft gives publicly trusted certificates to individuals only in the USA and Canada, elsewhere to organisations of [listed countries](https://learn.microsoft.com/azure/artifact-signing/quickstart).
- The dry run of a pull request: its macOS packages are ad-hoc signed, not notarised.
  Windows x86/ARM64 and Linux builds are paused (above); they are untested by the maintainer and may need rework.
- The update check shows the newest version; nothing is downloaded or installed automatically.
