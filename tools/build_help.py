#!/usr/bin/env python3
"""Build the help file (help archive format 1) from the user manual in `manual/`, and check it.

    python3 tools/build_help.py            check, then write help/txtkit-en.dochelp and manual/README.md
    python3 tools/build_help.py --check    check only, write nothing (pre-commit, CI)

A page is a Markdown file whose first line is a header:

    <!-- doc: id=csv; type=feature; title=CSV and tables; order=30; parent=overview -->

Checks (exit 1 on an error): header fields, unique ids, known parents, a page for every help topic of
`txtkit/src/core/help.rs`, relative links to pages, anchors and images that exist. `TODO(doc)` lines are
reported as notes. The format is described in `manual/BUILD-HELP.md`. Python 3.9+, standard library only.
"""

from __future__ import annotations

import argparse
import datetime as _dt
import json
import os
import re
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FORMAT = 1
TOOL = "build_help 1"
PRODUCT = "txtkit"
TYPES = {"overview", "feature", "howto", "reference", "faq"}
HEADER = re.compile(r"^﻿?<!--\s*doc:(.*?)-->\s*$")
COMMENT = re.compile(r"<!--.*?-->\s*\n?", re.S)
LINK = re.compile(r"(!?)\[((?:[^\]\\]|\\.)*)\]\(\s*<?([^)\s>]+)>?(?:\s+\"[^\"]*\")?\s*\)")
FENCE = re.compile(r"^\s*(```|~~~)")
TOPICS = re.compile(r'\(\s*"([a-z0-9-]+)"\s*,\s*"([a-z0-9-]+)"\s*\)')


def slug(title: str) -> str:
    """Anchor of a heading, as the app and GitHub make it."""
    out = []
    for c in title.strip().lower():
        if c.isalnum() or c in " -_":
            out.append("-" if c == " " else c)
    return "".join(out)


def is_web(url: str) -> bool:
    return url.lower().startswith(("http://", "https://", "mailto:"))


class Page:
    def __init__(self, path: Path, rel: str, fields: dict[str, str], body: str):
        self.path, self.rel, self.body = path, rel, body
        self.id = fields.get("id", "")
        self.type = fields.get("type", "")
        self.title = fields.get("title", "")
        self.parent = fields.get("parent", "")
        self.order = int(fields["order"]) if fields.get("order", "").lstrip("-").isdigit() else 1000
        self.children: list[Page] = []

    def headings(self) -> set[str]:
        out, fenced = set(), False
        for line in self.body.splitlines():
            if FENCE.match(line):
                fenced = not fenced
            elif not fenced and re.match(r"^#{1,6}\s", line):
                out.add(slug(re.sub(r"^#+\s*|\s*#*\s*$", "", line)))
        return out

    def links(self):
        """(line number, is image, url) of every link outside code."""
        fenced = False
        for n, line in enumerate(self.body.splitlines(), 2):
            if FENCE.match(line):
                fenced = not fenced
                continue
            if fenced:
                continue
            for m in LINK.finditer(re.sub(r"`[^`]*`", "", line)):
                yield n, m.group(1) == "!", m.group(3)


def read_pages(manual: Path, errors: list[str]) -> list[Page]:
    pages = []
    for path in sorted(manual.rglob("*.md")):
        rel = path.relative_to(manual).as_posix()
        if re.match(r"^[a-z]{2}/", rel):
            continue  # translations live in manual/<lang>/ and are built per language later
        text = path.read_text(encoding="utf-8").replace("\r\n", "\n")
        first, _, body = text.partition("\n")
        m = HEADER.match(first)
        if not m:
            continue  # README.md and other files without a header are not help pages
        fields = {}
        for part in m.group(1).split(";"):
            if "=" in part:
                k, v = part.split("=", 1)
                fields[k.strip()] = v.strip()
        page = Page(path, rel, fields, body)
        where = f"manual/{rel}:1"
        if not re.fullmatch(r"[a-z0-9-]+", page.id):
            errors.append(f"HLP001 error {where} id missing or not a-z0-9-")
        if page.type not in TYPES:
            errors.append(f"HLP002 error {where} type must be one of {', '.join(sorted(TYPES))}")
        if not page.title:
            errors.append(f"HLP003 error {where} title missing")
        pages.append(page)
    return pages


def resolve(page: Page, url: str) -> str | None:
    """Path of `url` relative to the manual root, or None when it leaves the manual."""
    target = url.split("#", 1)[0].split("?", 1)[0]
    parts = [] if target.startswith("/") else page.rel.split("/")[:-1]
    for seg in target.replace("\\", "/").split("/"):
        if seg in ("", "."):
            continue
        if seg == "..":
            if not parts:
                return None
            parts.pop()
        else:
            parts.append(seg)
    return "/".join(parts)


def check(manual: Path, topics_file: Path) -> tuple[list[Page], list[Page], dict[str, str], list[str], list[str]]:
    errors: list[str] = []
    notes: list[str] = []
    pages = read_pages(manual, errors)
    by_id: dict[str, Page] = {}
    for p in pages:
        if p.id in by_id:
            errors.append(f"HLP004 error manual/{p.rel}:1 id {p.id} also used by manual/{by_id[p.id].rel}")
        by_id.setdefault(p.id, p)
    by_path = {p.rel: p for p in pages}
    roots = []
    for p in pages:
        if not p.parent:
            roots.append(p)
        elif p.parent in by_id:
            by_id[p.parent].children.append(p)
        else:
            errors.append(f"HLP005 error manual/{p.rel}:1 parent {p.parent} is no page")
    for p in pages:
        for n, image, url in p.links():
            if is_web(url) or url.startswith("help:"):
                continue
            where = f"manual/{p.rel}:{n}"
            if url.startswith("#"):
                if url[1:] not in p.headings():
                    errors.append(f"HLP006 error {where} no heading for {url}")
                continue
            rel = resolve(p, url)
            if rel is None:
                errors.append(f"HLP007 error {where} {url} leads outside manual/")
                continue
            if image:
                if not (manual / rel).is_file():
                    errors.append(f"HLP008 error {where} image {url} not found")
                continue
            target = by_path.get(rel)
            if target is None:
                errors.append(f"HLP009 error {where} {url} is no help page")
            elif "#" in url and url.split("#", 1)[1] not in target.headings():
                errors.append(f"HLP006 error {where} no heading for {url}")
        for n, line in enumerate(p.body.splitlines(), 2):
            if "TODO(doc)" in line:
                notes.append(f"HLP100 note manual/{p.rel}:{n} {line.strip()}")
    contexts: dict[str, str] = {}
    src = topics_file.read_text(encoding="utf-8")
    block = re.search(r"doc-kit:topics:start(.*?)doc-kit:topics:end", src, re.S)
    if not block:
        errors.append(f"HLP010 error {topics_file.relative_to(ROOT)} has no topics block")
    else:
        for ctx, topic in TOPICS.findall(block.group(1)):
            contexts[ctx] = topic
            if topic not in by_id:
                errors.append(f"HLP011 error {topics_file.relative_to(ROOT)} topic {topic} (context {ctx}) has no page")
    if "overview" not in by_id:
        errors.append("HLP012 error manual/ has no page with id overview")

    def sort(nodes: list[Page]) -> list[Page]:
        nodes.sort(key=lambda q: (q.order, q.title.lower()))
        for q in nodes:
            sort(q.children)
        return nodes

    return pages, sort(roots), contexts, errors, notes


def plain(md: str) -> str:
    """Text of a page for the search."""
    md = COMMENT.sub("", md)
    md = re.sub(r"^\s*(```|~~~).*$", "", md, flags=re.M)
    md = LINK.sub(lambda m: "" if m.group(1) else m.group(2), md)
    md = re.sub(r"^\s{0,3}(#{1,6}|>|[-*+]|\d+\.)\s+", "", md, flags=re.M)
    md = re.sub(r"^\s*\|?\s*-{3,}.*$", "", md, flags=re.M)
    md = md.replace("|", " ").replace("`", "").replace("**", "").replace("__", "")
    return re.sub(r"[ \t]+", " ", re.sub(r"\n{3,}", "\n\n", md)).strip() + "\n"


def toc(nodes: list[Page]) -> list[dict]:
    return [{"id": p.id, "title": p.title, "path": p.rel, "fallback": False, "children": toc(p.children)} for p in nodes]


def version() -> tuple[str, str]:
    cargo = (ROOT / "txtkit" / "Cargo.toml").read_text(encoding="utf-8")
    m = re.search(r'^version\s*=\s*"([^"]+)"', cargo, re.M)
    build = (ROOT / "BUILD").read_text(encoding="utf-8").strip() if (ROOT / "BUILD").is_file() else ""
    return (m.group(1) if m else ""), build


def build(manual: Path, pages: list[Page], roots: list[Page], contexts: dict[str, str], lang: str, out: Path) -> None:
    ver, build_no = version()
    epoch = int(os.environ.get("SOURCE_DATE_EPOCH", "0")) or None
    day = (_dt.datetime.fromtimestamp(epoch, _dt.timezone.utc) if epoch else _dt.datetime.now(_dt.timezone.utc)).strftime("%Y-%m-%d")
    meta = {"format": FORMAT, "kit": TOOL, "product": PRODUCT, "lang": lang, "version": ver, "build": build_no, "date": day, "fallback_lang": lang}
    images = set()
    for p in pages:
        for _, image, url in p.links():
            if image and not is_web(url):
                rel = resolve(p, url)
                if rel:
                    images.add(rel)
    out.parent.mkdir(parents=True, exist_ok=True)
    tmp = out.with_suffix(".tmp")

    def put(z: zipfile.ZipFile, name: str, data: bytes) -> None:
        info = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_DEFLATED
        z.writestr(info, data)

    with zipfile.ZipFile(tmp, "w") as z:
        put(z, "meta.json", json.dumps(meta, ensure_ascii=False, indent=1).encode())
        put(z, "toc.json", json.dumps(toc(roots), ensure_ascii=False, indent=1).encode())
        put(z, "contexts.json", json.dumps(contexts, ensure_ascii=False, indent=1, sort_keys=True).encode())
        for p in sorted(pages, key=lambda q: q.rel):
            put(z, f"pages/{p.rel}", COMMENT.sub("", p.body).lstrip("\n").encode())
            put(z, f"text/{p.id}.txt", (p.title + "\n" + plain(p.body)).encode())
        for rel in sorted(images):
            put(z, f"images/{rel}", (manual / rel).read_bytes())
    os.replace(tmp, out)


def index(manual: Path, roots: list[Page]) -> str:
    lines = [
        "# txtkit user manual",
        "",
        "Help pages of the app. `F1` in the app opens them at the start page of the current function.",
        "Generated by `python3 tools/build_help.py` from the page headers; do not edit by hand.",
        "",
    ]

    def walk(nodes: list[Page], depth: int) -> None:
        for p in nodes:
            lines.append(f"{'  ' * depth}- [{p.title}]({p.rel})")
            walk(p.children, depth + 1)

    walk(roots, 0)
    lines += ["", "How pages are written and built: [BUILD-HELP.md](BUILD-HELP.md).", ""]
    return "\n".join(lines)


def ensure(lang: str = "en") -> Path:
    """Build the help file for packaging; exits when the manual has errors."""
    out = ROOT / "help" / f"txtkit-{lang}.dochelp"
    if main(["--lang", lang, "--out", str(out)]) != 0:
        sys.exit("the help file could not be built (see above)")
    return out


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--check", action="store_true", help="check only, write nothing")
    ap.add_argument("--manual", type=Path, default=ROOT / "manual")
    ap.add_argument("--topics", type=Path, default=ROOT / "txtkit" / "src" / "core" / "help.rs")
    ap.add_argument("--lang", default="en")
    ap.add_argument("--out", type=Path, help="help file (default help/txtkit-<lang>.dochelp)")
    a = ap.parse_args(argv)
    pages, roots, contexts, errors, notes = check(a.manual, a.topics)
    readme = index(a.manual, roots)
    readme_path = a.manual / "README.md"
    current = readme_path.read_text(encoding="utf-8").replace("\r\n", "\n") if readme_path.is_file() else ""
    if a.check and current != readme:
        errors.append("HLP013 error manual/README.md is not current: run python3 tools/build_help.py")
    for line in errors + notes:
        print(line)
    if errors:
        print(f"next: fix {len(errors)} error(s) above")
        return 1
    if a.check:
        print(f"ok {len(pages)} pages, {len(contexts)} contexts")
        return 0
    out = a.out or ROOT / "help" / f"txtkit-{a.lang}.dochelp"
    build(a.manual, pages, roots, contexts, a.lang, out)
    if current != readme:
        readme_path.write_text(readme, encoding="utf-8", newline="\n")
    print(f"ok {len(pages)} pages -> {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
