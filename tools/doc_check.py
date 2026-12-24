#!/usr/bin/env python3
"""Documentation check and task list for this repository.

    python3 tools/doc_check.py status                  all checks, writes nothing (what an agent runs)
    python3 tools/doc_check.py check --staged --write-tasks   pre-commit: checks the staged change, writes tasks
    python3 tools/doc_check.py check --since <ref>     same for the commits since <ref>
    python3 tools/doc_check.py check --release         release gate: open tasks and unreviewed drafts block
    python3 tools/doc_check.py task list|show|set|done
    python3 tools/doc_check.py unmapped                source files that are neither mapped nor internal
    python3 tools/doc_check.py report                  tasks by state, priority and kind

What it does: the map `docs/doc-map.json` says which pages describe which source files. A changed source file whose
pages did not change becomes a task in `docs/doc-tasks/`; so does a source file without a map entry, a missing or stale
translation and an old screenshot. The help pages are checked by `tools/build_help.py`. Findings print as
`DOC### level path reason`; only `block` stops a commit. Tasks never stop it: the developer or product owner decides
when to do them. The rules for writing are in `docs/DOCUMENTATION.md`. Python 3.9+, standard library only.
"""

from __future__ import annotations

import argparse
import datetime as _dt
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_help  # noqa: E402

MAP_FILE = ROOT / "docs" / "doc-map.json"
TASKS = ROOT / "docs" / "doc-tasks"
MANUAL = ROOT / "manual"
DOCS = ROOT / "docs"
TASK_HEADER = re.compile(r"^<!--\s*doc-task:(.*?)-->\s*$")
STATES = ["open", "drafted", "reviewed"]
KINDS = {"create", "update", "translate", "screenshot", "map", "fix"}
BUILD_TAG = re.compile(r"^\*Build (\d+)\*\s*$")
IMAGE = re.compile(r"^!\[[^\]]*\]\(([^)\s]+)\)")


def git(*args: str) -> list[str]:
    try:
        out = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=True).stdout
    except (OSError, subprocess.CalledProcessError):
        return []
    return [line for line in out.splitlines() if line]


def glob_re(pattern: str) -> re.Pattern:
    out, i = "", 0
    while i < len(pattern):
        if pattern.startswith("**/", i):
            out += "(?:.*/)?"
            i += 3
        elif pattern.startswith("**", i):
            out += ".*"
            i += 2
        elif pattern[i] == "*":
            out += "[^/]*"
            i += 1
        elif pattern[i] == "?":
            out += "[^/]"
            i += 1
        else:
            out += re.escape(pattern[i])
            i += 1
    return re.compile(out + r"\Z")


def specificity(pattern: str) -> tuple[int, int]:
    """Longer literal start wins, then fewer wildcards."""
    literal = re.split(r"[*?]", pattern, maxsplit=1)[0]
    return (len(literal), -len(re.findall(r"[*?]", pattern)))


class Config:
    def __init__(self) -> None:
        self.data = json.loads(MAP_FILE.read_text(encoding="utf-8"))
        self.languages = self.data.get("languages", ["en"])
        self.primary = self.data.get("primary", "en")
        self.map = sorted(self.data.get("map", {}).items(), key=lambda kv: specificity(kv[0]), reverse=True)
        self.map_re = [(glob_re(k), k, v) for k, v in self.map]
        self.internal = [glob_re(g) for g in self.data.get("internal", [])]
        self.ignore = [glob_re(g) for g in self.data.get("ignore", [])]
        self.block_priorities = set(self.data.get("block_priorities", [1]))

    def is_source(self, path: str) -> bool:
        roots = self.data.get("source_roots", [])
        suffixes = tuple(self.data.get("source_suffixes", []))
        return (
            any(path.startswith(r.rstrip("/") + "/") for r in roots)
            and path.endswith(suffixes)
            and not any(g.match(path) for g in self.ignore)
        )

    def pages_of(self, path: str) -> list[str] | None:
        """Page refs of a source file; [] when internal; None when unmapped."""
        if any(g.match(path) for g in self.internal):
            return []
        for rx, _key, refs in self.map_re:
            if rx.match(path):
                return list(refs)
        return None


class Task:
    def __init__(self, path: Path, fields: dict[str, str], body: str):
        self.path, self.f, self.body = path, fields, body

    @property
    def name(self) -> str:
        return self.path.name

    def get(self, key: str) -> str:
        return self.f.get(key, "")

    def save(self) -> None:
        keys = ["kind", "state", "priority", "set", "lang", "pages", "sources", "created", "author", "reviewer"]
        head = "; ".join(f"{k}={self.f.get(k, '')}" for k in keys)
        self.path.write_text(f"<!-- doc-task: {head} -->\n{self.body}", encoding="utf-8", newline="\n")


def read_tasks(findings: list[str]) -> list[Task]:
    tasks = []
    for path in sorted(TASKS.glob("*.md")) if TASKS.is_dir() else []:
        text = path.read_text(encoding="utf-8").replace("\r\n", "\n")
        first, _, body = text.partition("\n")
        m = TASK_HEADER.match(first)
        rel = path.relative_to(ROOT).as_posix()
        if not m:
            findings.append(f"DOC070 block {rel}:1 task header missing")
            continue
        fields = {}
        for part in m.group(1).split(";"):
            if "=" in part:
                k, v = part.split("=", 1)
                fields[k.strip()] = v.strip()
        if fields.get("kind") not in KINDS or fields.get("state") not in STATES or not fields.get("priority", "").isdigit():
            findings.append(f"DOC070 block {rel}:1 task kind, state or priority invalid")
            continue
        tasks.append(Task(path, fields, body))
    return tasks


def slugify(text: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")


class Proposal:
    """A task the checks want to exist."""

    def __init__(self, kind: str, prio: int, doc_set: str, lang: str, key: str, pages: list[str], sources: list[str], why: str):
        self.kind, self.prio, self.set, self.lang, self.key = kind, prio, doc_set, lang, key
        self.pages, self.sources, self.why = pages, sources, why
        self.file = f"{kind}-{doc_set}-{lang}-{slugify(key)}.md"


def page_files(cfg: Config) -> dict[str, str]:
    """Page ref -> repository path, for every help page and every technical document."""
    refs = {}
    errors: list[str] = []
    for p in build_help.read_pages(MANUAL, errors):
        refs[f"user:{p.id}"] = f"manual/{p.rel}"
    for f in sorted(DOCS.glob("*.md")):
        refs[f"tech:{f.stem}"] = f"docs/{f.name}"
    return refs


def changed_files(scope: str, ref: str) -> set[str] | None:
    if scope == "staged":
        return set(git("diff", "--cached", "--name-only"))
    if scope == "since":
        return set(git("diff", "--name-only", f"{ref}...HEAD")) | set(git("diff", "--name-only", "HEAD"))
    if scope == "work":
        return set(git("diff", "--name-only", "HEAD")) | set(git("ls-files", "--others", "--exclude-standard"))
    return None


def check_all(cfg: Config, scope: str, ref: str) -> tuple[list[str], list[Proposal]]:
    findings: list[str] = []
    props: list[Proposal] = []
    files = page_files(cfg)

    # Help pages: headers, links, anchors, images, topics, index (tools/build_help.py).
    _pages, _roots, _ctx, errors, notes = build_help.check(MANUAL, ROOT / "txtkit" / "src" / "core" / "help.rs")
    readme = MANUAL / "README.md"
    cur = readme.read_text(encoding="utf-8").replace("\r\n", "\n") if readme.is_file() else ""
    if cur != build_help.index(MANUAL, _roots):
        errors.append("HLP013 error manual/README.md is not current: run python3 tools/build_help.py")
    for line in errors:
        findings.append("DOC090 block " + line.split(" ", 2)[2] + f" [{line.split()[0]}]")
    for line in notes:
        findings.append("DOC060 todo " + line.split(" ", 2)[2])

    # A feature page starts with a paragraph and has "## Highlights" (docs/DOCUMENTATION.md).
    for p in build_help.read_pages(MANUAL, []):
        if p.type == "feature" and not any(line.strip() == "## Highlights" for line in p.body.splitlines()):
            findings.append(f"DOC013 block manual/{p.rel}:1 feature page has no ## Highlights section")

    # Source files: mapped or internal.
    sources = [p for p in git("ls-files") if cfg.is_source(p)]
    unmapped = [p for p in sources if cfg.pages_of(p) is None]
    for p in unmapped:
        props.append(Proposal("map", 2, "tech", "en", p, [], [p], "source file is neither mapped nor internal in docs/doc-map.json"))
    for rx, key, refs in cfg.map_re:
        if not any(rx.match(p) for p in sources):
            findings.append(f"DOC042 warn docs/doc-map.json map entry {key} matches no file")
        for r in refs:
            if r not in files:
                findings.append(f"DOC071 block docs/doc-map.json {key} names page {r} that does not exist")

    # Changed sources whose pages did not change.
    changed = changed_files(scope, ref)
    if changed is not None:
        wanted: dict[str, list[str]] = {}
        for path in sorted(changed):
            if not cfg.is_source(path):
                continue
            for r in cfg.pages_of(path) or []:
                wanted.setdefault(r, []).append(path)
        for r, srcs in sorted(wanted.items()):
            target = files.get(r, "")
            if target and target not in changed:
                doc_set, _, page = r.partition(":")
                props.append(Proposal("update", 2, doc_set, cfg.primary, page, [r], srcs,
                                      "source changed, page not changed: " + ", ".join(srcs[:4])))

    # Translations: other languages live in manual/<lang>/ with the same relative path.
    for lang in [x for x in cfg.languages if x != cfg.primary]:
        for p in build_help.read_pages(MANUAL, []):
            tpath = MANUAL / lang / p.rel
            if not tpath.is_file():
                props.append(Proposal("translate", 3, "user", lang, p.id, [f"user:{p.id}"], [f"manual/{p.rel}"], "translation missing"))
                continue
            digest = hashlib.sha256(p.path.read_text(encoding="utf-8").replace("\r\n", "\n").encode()).hexdigest()[:12]
            first = tpath.read_text(encoding="utf-8").split("\n", 1)[0]
            if f"source={digest}" not in first:
                props.append(Proposal("translate", 3, "user", lang, p.id, [f"user:{p.id}"], [f"manual/{p.rel}"], "translation is not based on the current page"))

    # Screenshots: the line below an image says in which build it was taken.
    build_no = int(build_help.version()[1] or 0)
    limit = int(cfg.data.get("screenshot_max_builds", 50))
    for p in build_help.read_pages(MANUAL, []):
        lines = p.body.splitlines()
        for i, line in enumerate(lines):
            m = IMAGE.match(line)
            if m and "/screenshots/" in m.group(1):
                tag = BUILD_TAG.match(lines[i + 1]) if i + 1 < len(lines) else None
                if not tag:
                    findings.append(f"DOC061 warn manual/{p.rel}:{i + 2} screenshot without a *Build <n>* line")
                elif build_no - int(tag.group(1)) > limit:
                    props.append(Proposal("screenshot", 4, "user", cfg.primary, f"{p.id}-{Path(m.group(1)).stem}", [f"user:{p.id}"],
                                          [f"manual/{p.rel}"], f"screenshot is {build_no - int(tag.group(1))} builds old"))
    return findings, props


def sync_tasks(cfg: Config, props: list[Proposal], write: bool, staged_pages: set[str], findings: list[str]) -> list[Task]:
    """Create or extend task files; a changed page moves its open update task to drafted. Returns all tasks."""
    findings_tasks: list[str] = []
    tasks = read_tasks(findings_tasks)
    findings.extend(findings_tasks)
    by_name = {t.name: t for t in tasks}
    files = page_files(cfg)
    today = _dt.date.today().isoformat()
    for t in tasks:  # a task whose page changed in this commit is a draft now
        if t.get("kind") == "update" and t.get("state") == "open" and any(files.get(r) in staged_pages for r in t.get("pages").split(",")):
            t.f["state"] = "drafted"
            t.f["author"] = t.get("author") or "unknown"
            if write:
                t.save()
    wanted = {pr.file for pr in props}
    for pr in props:
        t = by_name.get(pr.file)
        if t is None:
            f = {"kind": pr.kind, "state": "open", "priority": str(pr.prio), "set": pr.set, "lang": pr.lang,
                 "pages": ",".join(pr.pages), "sources": ",".join(pr.sources), "created": today, "author": "", "reviewer": ""}
            body = f"# {pr.kind.capitalize()} {pr.pages[0] if pr.pages else pr.key} ({pr.lang})\n\n{pr.why}\n\n## Notes\n"
            t = Task(TASKS / pr.file, f, body)
            by_name[pr.file] = t
            tasks.append(t)
            if write:
                TASKS.mkdir(parents=True, exist_ok=True)
                t.save()
        elif t.get("state") == "open":
            have = [s for s in t.get("sources").split(",") if s]
            merged = have + [s for s in pr.sources if s not in have]
            if merged != have:
                t.f["sources"] = ",".join(merged)
                if write:
                    t.save()
    if write:  # a map, translate or screenshot task whose cause is gone is removed
        for t in list(tasks):
            if t.get("kind") in ("map", "translate", "screenshot") and t.get("state") == "open" and t.name not in wanted:
                t.path.unlink()
                tasks.remove(t)
    return tasks


def report_tasks(tasks: list[Task], findings: list[str], release: bool, cfg: Config) -> None:
    for t in sorted(tasks, key=lambda x: (int(x.get("priority")), x.name)):
        rel = t.path.relative_to(ROOT).as_posix()
        findings.append(f"DOC041 task {rel} p{t.get('priority')} {t.get('kind')} {t.get('state')} {t.get('pages') or t.get('sources')}")
        if release:
            if t.get("state") == "open" and (int(t.get("priority")) in cfg.block_priorities or t.get("kind") == "translate"):
                findings.append(f"DOC091 block {rel} open task blocks the release")
            if t.get("state") == "drafted":
                findings.append(f"DOC092 block {rel} draft is not reviewed")


def cmd_check(a: argparse.Namespace, status: bool = False) -> int:
    cfg = Config()
    scope = "staged" if a.staged else "since" if a.since else "work"
    findings, props = check_all(cfg, scope, a.since or "")
    staged = set(git("diff", "--cached", "--name-only")) if a.staged else set()
    tasks = sync_tasks(cfg, props, a.write_tasks and not status, staged, findings)
    report_tasks(tasks, findings, getattr(a, "release", False), cfg)
    for line in findings:
        print(line)
    blocks = sum(1 for line in findings if " block " in line)
    p1 = sum(1 for t in tasks if t.get("priority") == "1")
    if a.write_tasks and not status and TASKS.is_dir() and a.staged:
        subprocess.run(["git", "add", "-A", "docs/doc-tasks"], cwd=ROOT, capture_output=True)
    if blocks:
        print(f"next: fix the {blocks} block line(s); tasks: python3 tools/doc_check.py task list")
        return 1
    print(f"ok {len(tasks)} task(s), {p1} of priority 1" + ("; next: ask the owner whether to do the open tasks now or later" if tasks else ""))
    return 0


def find_task(name: str) -> Task | None:
    for t in read_tasks([]):
        if t.name == name or t.name == name + ".md" or t.name.removesuffix(".md").endswith(name):
            return t
    return None


def cmd_task(a: argparse.Namespace) -> int:
    if a.action == "list":
        for t in sorted(read_tasks([]), key=lambda x: (int(x.get("priority")), x.name)):
            print(f"p{t.get('priority')} {t.get('state'):8} {t.get('kind'):10} {t.name} {t.get('pages')}")
        return 0
    t = find_task(a.name or "")
    if t is None:
        print(f"DOC070 block task {a.name} not found")
        return 1
    if a.action == "show":
        print(t.path.read_text(encoding="utf-8"))
    elif a.action == "set":
        for kv in a.fields:
            k, _, v = kv.partition("=")
            if k not in ("state", "author", "reviewer", "priority"):
                print(f"DOC070 block only state, author, reviewer and priority can be set, not {k}")
                return 1
            if k == "state" and v not in STATES:
                print(f"DOC070 block state must be one of {', '.join(STATES)}")
                return 1
            t.f[k] = v
        if t.get("state") == "reviewed" and (not t.get("reviewer") or t.get("reviewer") == t.get("author")):
            print("DOC092 block a reviewer other than the author is needed (reviewer=<agent>:<model>)")
            return 1
        t.save()
        print(f"ok {t.name} {t.get('state')}")
    elif a.action == "done":
        if t.get("state") != "reviewed" and t.get("kind") not in ("map",):
            print("DOC092 block only a reviewed task can be done")
            return 1
        t.path.unlink()
        print(f"ok {t.name} removed")
    return 0


def cmd_unmapped(_a: argparse.Namespace) -> int:
    cfg = Config()
    bad = [p for p in git("ls-files") if cfg.is_source(p) and cfg.pages_of(p) is None]
    for p in bad:
        print(p)
    print(f"ok {len(bad)} unmapped")
    return 0


def cmd_report(_a: argparse.Namespace) -> int:
    tasks = read_tasks([])
    for key in ("state", "priority", "kind"):
        counts: dict[str, int] = {}
        for t in tasks:
            counts[t.get(key)] = counts.get(t.get(key), 0) + 1
        print(f"{key}: " + ", ".join(f"{k}={v}" for k, v in sorted(counts.items())) if counts else f"{key}: none")
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("status", "check"):
        p = sub.add_parser(name)
        p.add_argument("--staged", action="store_true")
        p.add_argument("--since")
        p.add_argument("--write-tasks", action="store_true")
        p.add_argument("--release", action="store_true")
    t = sub.add_parser("task")
    t.add_argument("action", choices=["list", "show", "set", "done"])
    t.add_argument("name", nargs="?")
    t.add_argument("fields", nargs="*")
    sub.add_parser("unmapped")
    sub.add_parser("report")
    a = ap.parse_args(argv)
    try:
        if a.cmd == "status":
            return cmd_check(a, status=True)
        if a.cmd == "check":
            return cmd_check(a)
        return {"task": cmd_task, "unmapped": cmd_unmapped, "report": cmd_report}[a.cmd](a)
    except Exception as e:  # a fault of this tool never blocks work
        print(f"DOC099 warn tools/doc_check.py internal error: {e}")
        return 3


if __name__ == "__main__":
    sys.exit(main())
