#!/usr/bin/env python3
"""Release text: every CHANGELOG.md section since the last release, newest first.

    python tools/release_notes.py VERSION [LAST_RELEASED]
    python tools/release_notes.py --collect VERSION [DATE]
    python tools/release_notes.py --pending
    python tools/release_notes.py --check VERSION

Fragments: every change brings one small file `docs/changes/<name>.md` instead of editing CHANGELOG.md
(parallel work then never conflicts). A line with the category (Added, Changed, Fixed, Installers,
Removed, Security) is followed by its bullets; one file may hold several categories. `--collect` joins all fragments into a new section
`## [VERSION] - DATE` at the top of CHANGELOG.md and deletes them; `--pending` prints what would be joined.

Prints the sections newer than LAST_RELEASED up to VERSION (without LAST_RELEASED: VERSION
alone). "Coming next" appears once, from the newest section that has it.

`--check` ends with code 1 unless CHANGELOG.md has a section with content for VERSION and README.md the heading
"What's new in VERSION". The release workflow runs it before the build.
"""

import datetime
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FRAGMENTS = ROOT / "docs" / "changes"
ORDER = ["Added", "Changed", "Fixed", "Installers", "Removed", "Security"]


def number(version):
    return tuple(int(p) for p in version.lstrip("v").split("."))


def notes(changelog, version, last=None):
    top = number(version)
    low = number(last) if last else None
    out, planned = [], False
    for section in re.split(r"(?m)^(?=## )", changelog):
        head = re.match(r"## \[([\d.]+)\]", section)
        if not head:
            continue
        v = number(head.group(1))
        if not (low < v <= top if low else v == top):
            continue
        parts = re.split(r"(?m)^(?=### )", section.rstrip())
        kept = []
        for part in parts:
            if part.startswith("### Coming next"):
                if planned:
                    continue
                planned = True
            kept.append(part.rstrip())
        out.append("\n\n".join(kept))
    return "\n\n".join(out)


def read_fragments(folder):
    """[(file name, category, bullet lines)] for every category of every fragment, sorted by file name.
    README.md is not a fragment. A line that is neither a category, a bullet nor an indented continuation
    is refused, so that nothing reaches the changelog by accident."""
    found = []
    for f in sorted(folder.glob("*.md")):
        if f.name.lower() == "readme.md":
            continue
        blocks = []
        for n, line in enumerate(f.read_text(encoding="utf-8").splitlines(), 1):
            line = line.rstrip()
            if not line:
                continue
            word = line[4:].strip() if line.startswith("### ") else line
            if word in ORDER:
                blocks.append((word, []))
            elif blocks and (line.startswith("- ") or (line.startswith("  ") and blocks[-1][1])):
                blocks[-1][1].append(line)
            else:
                raise ValueError(f"{f.name}, line {n}: expected a category ({', '.join(ORDER)}) or a bullet below one")
        if not blocks or any(not bullets for _, bullets in blocks):
            raise ValueError(f"{f.name}: every category needs at least one bullet")
        found.extend((f.name, category, bullets) for category, bullets in blocks)
    return found


def render(version, date, fragments):
    """The CHANGELOG section for the fragments, categories in a fixed order."""
    groups = {}
    for _, category, bullets in fragments:
        groups.setdefault(category, []).extend(bullets)
    names = [c for c in ORDER if c in groups] + sorted(c for c in groups if c not in ORDER)
    parts = [f"## [{version}] - {date}"]
    for name in names:
        parts.append(f"### {name}\n" + "\n".join(groups[name]))
    return "\n\n".join(parts) + "\n"


def collect(changelog, version, date, fragments):
    """The changelog with the new section above the newest one."""
    if not fragments:
        raise ValueError("no fragments in docs/changes")
    if re.search(rf"(?m)^## \[{re.escape(version)}\]", changelog):
        raise ValueError(f"CHANGELOG.md already has a section for {version}")
    section = render(version, date, fragments)
    m = re.search(r"(?m)^## \[", changelog)
    if not m:
        return changelog.rstrip("\n") + "\n\n" + section
    return changelog[: m.start()] + section + "\n" + changelog[m.start():]


def problems(changelog, readme, version):
    """What the documents of a release of this version lack."""
    found = []
    if not re.search(r"(?m)^- ", notes(changelog, version)):
        found.append(f"CHANGELOG.md has no section with changes for {version}")
    if not re.search(rf"(?m)^## What's new in {re.escape(version)}\s*$", readme):
        found.append(f"README.md has no heading \"What's new in {version}\"")
    return found


def main(argv):
    sys.stdout.reconfigure(encoding="utf-8")
    if argv[:1] == ["--pending"]:
        for name, category, bullets in read_fragments(FRAGMENTS):
            print(f"{name}: {category}")
            print("\n".join(bullets))
        return
    if argv[:1] == ["--collect"] and len(argv) in (2, 3):
        date = argv[2] if len(argv) == 3 else datetime.date.today().isoformat()
        fragments = read_fragments(FRAGMENTS)
        path = ROOT / "CHANGELOG.md"
        text = path.read_bytes().decode("utf-8")
        eol = "\r\n" if "\r\n" in text else "\n"
        new = collect(text.replace("\r\n", "\n"), argv[1], date, fragments)
        path.write_bytes(new.replace("\n", eol).encode("utf-8"))
        names = sorted({name for name, _, _ in fragments})
        for name in names:
            (FRAGMENTS / name).unlink()
        print(f"{len(names)} fragments joined into CHANGELOG.md {argv[1]}")
        return
    if argv[:1] == ["--check"] and len(argv) == 2:
        found = problems(*((ROOT / f).read_text(encoding="utf-8") for f in ("CHANGELOG.md", "README.md")), argv[1])
        if found:
            sys.exit("\n".join(found))
        print("ok")
        return
    if len(argv) not in (1, 2):
        sys.exit(__doc__)
    log = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    text = notes(log, argv[0], argv[1] if len(argv) == 2 and argv[1] else None)
    if not text:
        sys.exit(f"no CHANGELOG.md section for {argv[0]}")
    print(text)


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except ValueError as e:
        sys.exit(str(e))
