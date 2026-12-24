#!/usr/bin/env python3
"""Write THIRD-PARTY-NOTICES.md from `cargo metadata` (the dependency list with licences).

    cd txtkit && cargo metadata --format-version 1 --locked > ../meta.json
    python tools/gen_third_party.py meta.json

Run it with the metadata of a full (all platforms) resolve before a release; with
`--filter-platform <triple>` only the crates of that platform are listed.
"""
import json
import pathlib
import sys

root = pathlib.Path(__file__).resolve().parent.parent
meta = json.load(open(sys.argv[1], encoding="utf-8"))
pkgs = sorted((p for p in meta["packages"] if p["name"] != "txtkit"), key=lambda p: p["name"].lower())

head = (root / "tools" / "third_party_head.md").read_text(encoding="utf-8")
rows = ["| Crate | Version | Licence | Source |", "| --- | --- | --- | --- |"]
for p in pkgs:
    lic = (p.get("license") or "see crate").replace("|", "/")
    src = p.get("repository") or p.get("homepage") or f"https://crates.io/crates/{p['name']}"
    rows.append(f"| {p['name']} | {p['version']} | {lic} | {src} |")
out = head.rstrip() + f"\n\n## Rust crates ({len(pkgs)})\n\n" + "\n".join(rows) + "\n"
(root / "THIRD-PARTY-NOTICES.md").write_bytes(out.encode("utf-8"))  # LF endings; also runs on Python 3.9 (macOS)
print(len(pkgs), "crates")
