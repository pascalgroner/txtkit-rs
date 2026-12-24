#!/usr/bin/env python3
"""Build number: the third part of the version (0.9.<build>).

    python tools/bump_build.py          add 1 (done by the pre-commit hook, once per development round)
    python tools/bump_build.py --set N  set the build number
    python tools/bump_build.py --show   print the current version

The number lives in BUILD; the script writes major.minor.build into txtkit/Cargo.toml and the
txtkit entry of txtkit/Cargo.lock. Major.minor is whatever Cargo.toml has now.
"""
import pathlib
import re
import sys

root = pathlib.Path(__file__).resolve().parent.parent
build_file = root / "BUILD"
cargo = root / "txtkit" / "Cargo.toml"
lock = root / "txtkit" / "Cargo.lock"


def read(p):
    return p.read_bytes().decode("utf-8")


def write(p, s):
    p.write_bytes(s.encode("utf-8"))  # keeps the line endings of the file as they are


def main(argv):
    toml = read(cargo)
    m = re.search(r'(?m)^version = "(\d+)\.(\d+)\.(\d+)"', toml)
    if not m:
        sys.exit("version line not found in Cargo.toml")
    major, minor = m.group(1), m.group(2)
    build = int(build_file.read_text().strip() or 0)
    if "--show" in argv:
        print(f"{major}.{minor}.{build}")
        return
    if "--set" in argv:
        build = int(argv[argv.index("--set") + 1])
    else:
        build += 1
    version = f"{major}.{minor}.{build}"
    build_file.write_text(f"{build}\n")
    toml = re.sub(r'(?m)^version = "\d+\.\d+\.\d+"', f'version = "{version}"', toml, count=1)
    write(cargo, toml)
    if lock.exists():
        s = read(lock)
        s, n = re.subn(r'(name = "txtkit"\r?\nversion = )"[^"]*"', rf'\1"{version}"', s, count=1)
        if n:
            write(lock, s)
    print(version)


main(sys.argv[1:])
