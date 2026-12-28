#!/usr/bin/env python3
"""Pack one release archive: txtkit-<version>-<os>-<arch>.(zip|tar.gz) in <outdir>.

    python tools/package.py <os> <arch> <binary> <outdir> [--version X]

os: windows | macos | linux.  macOS: the binary is wrapped in txtkit.app, which is signed and notarised as macos_sign.py describes.
The version comes from txtkit/Cargo.toml unless given.
"""
import io
import pathlib
import re
import sys
import tarfile
import tempfile
import zipfile

root = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(root / "tools"))
import build_help  # noqa: E402
import macos_sign  # noqa: E402

os_name, arch, binary, outdir = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]), pathlib.Path(sys.argv[4])
version = re.search(r'(?m)^version = "([^"]+)"', (root / "txtkit/Cargo.toml").read_text(encoding="utf-8")).group(1)
if "--version" in sys.argv:
    version = sys.argv[sys.argv.index("--version") + 1]
outdir.mkdir(parents=True, exist_ok=True)
base = f"txtkit-{version}-{os_name}-{arch}"
docs = ["LICENSE", "THIRD-PARTY-NOTICES.md", "README.md"]
exe_name = "txtkit.exe" if os_name == "windows" else "txtkit"
readme = f"txtkit {version} ({os_name} {arch})\n\nRun {exe_name}. Settings, log and backups are kept next to the program when its folder is writable.\nhttps://github.com/pascalgroner/txtkit-rs\n"

files = []  # (archive path, bytes, mode)
if os_name == "macos":
    app = "txtkit.app/Contents"
    plist = (root / "packaging/macos/Info.plist").read_text(encoding="utf-8").replace("@VERSION@", version)
    files += [(f"{app}/MacOS/txtkit", binary.read_bytes(), 0o755), (f"{app}/Info.plist", plist.encode(), 0o644),
              (f"{app}/Resources/txtkit.icns", (root / "txtkit/assets/icon/txtkit.icns").read_bytes(), 0o644)]
else:
    files.append((exe_name, binary.read_bytes(), 0o755))
    pdb = binary.with_suffix(".pdb")
    if os_name == "windows" and pdb.exists():
        files.append(("txtkit.pdb", pdb.read_bytes(), 0o644))  # readable crash traces
    if os_name == "linux":
        files += [("txtkit.desktop", (root / "packaging/linux/txtkit.desktop").read_bytes(), 0o644),
                  ("txtkit.png", (root / "txtkit/assets/icon/txtkit-256.png").read_bytes(), 0o644)]
# The help file (F1), built from manual/.
help_file = build_help.ensure()
help_at = "txtkit.app/Contents/Resources/help" if os_name == "macos" else "help"
files.append((f"{help_at}/{help_file.name}", help_file.read_bytes(), 0o644))
for d in docs:
    files.append((d, (root / d).read_bytes(), 0o644))
if os_name == "macos":  # the licence texts travel with the app when it is copied away from the archive
    files += [(f"txtkit.app/Contents/Resources/{d}", (root / d).read_bytes(), 0o644) for d in docs[:2]]
files.append(("VERSION.txt", readme.encode(), 0o644))

if os_name == "macos" and sys.platform == "darwin":
    # Sign the finished bundle: a signature on the program alone does not cover the resources, and macOS
    # then calls a downloaded app damaged.
    with tempfile.TemporaryDirectory() as tmp:
        stage = pathlib.Path(tmp)
        in_app = [f for f in files if f[0].startswith("txtkit.app/")]
        for name, data, mode in in_app:
            (stage / name).parent.mkdir(parents=True, exist_ok=True)
            (stage / name).write_bytes(data)
            (stage / name).chmod(mode)
        macos_sign.sign(stage / "txtkit.app")
        macos_sign.notarise(stage / "txtkit.app")
        signed = [(f.relative_to(stage).as_posix(), f.read_bytes(), 0o755 if f.parent.name == "MacOS" else 0o644)
                  for f in sorted((stage / "txtkit.app").rglob("*")) if f.is_file()]
    files = signed + [f for f in files if not f[0].startswith("txtkit.app/")]

if os_name == "linux":
    path = outdir / f"{base}.tar.gz"
    with tarfile.open(path, "w:gz") as t:
        for name, data, mode in files:
            ti = tarfile.TarInfo(f"{base}/{name}")
            ti.size, ti.mode = len(data), mode
            t.addfile(ti, io.BytesIO(data))
else:
    path = outdir / f"{base}.zip"
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data, mode in files:
            zi = zipfile.ZipInfo(f"{base}/{name}" if os_name == "windows" else name)
            zi.external_attr = (0o100000 | mode) << 16
            zi.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(zi, data)
print(path)
