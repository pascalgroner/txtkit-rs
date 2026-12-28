#!/usr/bin/env python3
"""Check the release packages: the files of a dry run or of a published release.

    python3 tools/check_release.py <folder> [--version X]

<folder> holds the downloads, flat or in subfolders (`gh run download <id> --dir <folder>` or
`gh release download v<version> --dir <folder>`). The version comes from txtkit/Cargo.toml unless given.

Checked everywhere: every expected package is there, checksums match SHA256SUMS (when present), each archive
holds the program, licence, third-party notices and help, VERSION.txt names the version, and the Linux
programs need no newer glibc than 2.35. Checked on macOS only: the signature and the notarisation of the
disk image and of the app in it and in the zip, both processor types, and `--version`. Ends with code 1 when something is wrong.
"""
import hashlib
import pathlib
import re
import subprocess
import sys
import tarfile
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
GLIBC_MAX = (2, 35)
REQUIRED = ["windows-x64.zip", "windows-x64-setup.exe", "macos-universal.zip", "macos-universal.dmg"]
# Paused builds (release.yml): checked when they are there.
OPTIONAL = ["windows-x86.zip", "windows-x86-setup.exe", "windows-arm64.zip", "windows-arm64-setup.exe",
            "linux-x64.tar.gz", "linux-x86.tar.gz", "linux-arm64.tar.gz"]


def glibc_needed(program):
    """Newest GLIBC version the program asks for, as a tuple; None when it names none."""
    found = [tuple(int(p) for p in v.split(b".")) for v in re.findall(rb"GLIBC_(\d+(?:\.\d+)+)", program)]
    return max(found, default=None)


def missing_entries(names, os_name, prefix):
    """What an archive with these entry names lacks. `prefix` is its top folder."""
    if os_name == "macos":
        res = "txtkit.app/Contents/Resources/"
        wanted = ["txtkit.app/Contents/MacOS/txtkit", "txtkit.app/Contents/Info.plist", res + "LICENSE",
                  res + "THIRD-PARTY-NOTICES.md", "LICENSE", "THIRD-PARTY-NOTICES.md", "VERSION.txt"]
        help_at = res + "help/"
    else:
        program = "txtkit.exe" if os_name == "windows" else "txtkit"
        wanted = [prefix + n for n in (program, "LICENSE", "THIRD-PARTY-NOTICES.md", "VERSION.txt")]
        if os_name == "linux":
            wanted += [prefix + "txtkit.desktop", prefix + "txtkit.png"]
        help_at = prefix + "help/"
    lacks = [w for w in wanted if w not in names]
    if not any(n.startswith(help_at) and n != help_at for n in names):
        lacks.append(help_at + "*")
    return lacks


def check_archive(path, package, version, problems):
    os_name = package.split("-")[0]
    prefix = "" if os_name == "macos" else path.name.removesuffix(".zip").removesuffix(".tar.gz") + "/"
    if path.name.endswith(".zip"):
        with zipfile.ZipFile(path) as z:
            names = z.namelist()
            read = {n: z.read(n) for n in names if n.endswith("VERSION.txt")}
    else:
        with tarfile.open(path) as t:
            names = t.getnames()
            read = {n: t.extractfile(n).read() for n in (prefix + "VERSION.txt", prefix + "txtkit") if n in names}
    problems += [f"{path.name}: missing {m}" for m in missing_entries(names, os_name, prefix)]
    note = read.get(prefix + "VERSION.txt")
    if note is not None and not note.startswith(f"txtkit {version} ".encode()):
        problems.append(f"{path.name}: VERSION.txt does not name {version}")
    if os_name == "linux" and prefix + "txtkit" in read:
        need = glibc_needed(read[prefix + "txtkit"])
        if need is None or need > GLIBC_MAX:
            shown = ".".join(map(str, need)) if need else "unknown"
            problems.append(f"{path.name}: needs glibc {shown}, at most 2.35 is allowed")
        else:
            print(f"  {path.name}: glibc {'.'.join(map(str, need))}")


def run(*command):
    return subprocess.run([str(c) for c in command], capture_output=True, text=True, timeout=120)


def check_ticket(path, where, problems):
    if run("xcrun", "stapler", "validate", path).returncode != 0:
        problems.append(f"{where}: {path.name} is not notarised (no ticket attached)")


def check_app(app, where, version, problems):
    if run("codesign", "--verify", "--deep", "--strict", app).returncode != 0:
        problems.append(f"{where}: the signature of the app is not valid")
    check_ticket(app, where, problems)
    program = app / "Contents/MacOS/txtkit"
    archs = run("lipo", "-archs", program).stdout.split()
    if sorted(archs) != ["arm64", "x86_64"]:
        problems.append(f"{where}: processor types are {archs}, expected arm64 and x86_64")
    said = run(program, "--version").stdout
    if version not in said.split():
        problems.append(f"{where}: --version does not report {version}")


def check_macos(packages, version, problems):
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        if "macos-universal.zip" in packages:
            path = packages["macos-universal.zip"]
            run("ditto", "-x", "-k", path, tmp / "zip")
            check_app(tmp / "zip/txtkit.app", path.name, version, problems)
        if "macos-universal.dmg" in packages:
            path, mount = packages["macos-universal.dmg"], tmp / "dmg"
            check_ticket(path, path.name, problems)
            if run("hdiutil", "attach", "-nobrowse", "-readonly", "-mountpoint", mount, path).returncode != 0:
                problems.append(f"{path.name}: the disk image cannot be opened")
                return
            try:
                check_app(mount / "txtkit.app", path.name, version, problems)
            finally:
                run("hdiutil", "detach", mount)


def check_sums(sums, files, problems):
    by_name = {f.name: f for f in files}
    for line in sums.read_text(encoding="utf-8").split("\n"):
        if not line.strip():
            continue
        digest, name = line.split(maxsplit=1)
        name = name.strip().lstrip("*")
        if name not in by_name:
            problems.append(f"SHA256SUMS: {name} is not in the folder")
        elif hashlib.sha256(by_name[name].read_bytes()).hexdigest() != digest:
            problems.append(f"{name}: checksum does not match SHA256SUMS")


def check(folder, version):
    """The list of problems found."""
    files = [f for f in sorted(folder.rglob("*")) if f.is_file()]
    by_name = {f.name: f for f in files}
    problems, packages = [], {}
    for package in REQUIRED + OPTIONAL:
        path = by_name.get(f"txtkit-{version}-{package}")
        if path:
            packages[package] = path
        elif package in REQUIRED:
            problems.append(f"missing package: txtkit-{version}-{package}")
        else:
            print(f"  note: no {package} (optional)")
    if "SHA256SUMS" in by_name:
        check_sums(by_name["SHA256SUMS"], files, problems)
    else:
        print("  note: no SHA256SUMS (a dry run has none)")
    for package, path in packages.items():
        if package.endswith((".zip", ".tar.gz")):
            check_archive(path, package, version, problems)
    if sys.platform == "darwin":
        check_macos(packages, version, problems)
    else:
        print("  note: signatures and processor types are checked on macOS only")
    return problems


def main(argv):
    if len(argv) not in (1, 3) or (len(argv) == 3 and argv[1] != "--version"):
        sys.exit(__doc__)
    if len(argv) == 3:
        version = argv[2]
    else:
        cargo = (ROOT / "txtkit/Cargo.toml").read_text(encoding="utf-8")
        version = re.search(r'(?m)^version = "([^"]+)"', cargo).group(1)
    problems = check(pathlib.Path(argv[0]), version)
    for p in problems:
        print("FAIL " + p)
    print(f"{len(problems)} problems in the {version} packages")
    sys.exit(1 if problems else 0)


if __name__ == "__main__":
    main(sys.argv[1:])
