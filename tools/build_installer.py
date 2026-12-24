#!/usr/bin/env python3
"""Build the Windows installer: txtkit-<version>-windows-<arch>-setup.exe in <outdir>.

    python tools/build_installer.py <x64|x86|arm64> <txtkit.exe> <outdir>

Needs Inno Setup 6 or newer (ISCC.exe on PATH, in its default folder, or named by the ISCC variable).
The version comes from txtkit/Cargo.toml and the update address from the program's own
default (DEFAULT_UPDATE_URL), so the installer and the About dialog always ask the same place.
"""
import os
import pathlib
import re
import shutil
import subprocess
import sys

root = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(root / "tools"))
import build_help  # noqa: E402

arch, binary, outdir = sys.argv[1], pathlib.Path(sys.argv[2]).resolve(), pathlib.Path(sys.argv[3]).resolve()
if arch not in ("x64", "x86", "arm64"):
    sys.exit("arch must be x64, x86 or arm64")


def find(pattern, path):
    return re.search(pattern, (root / path).read_text(encoding="utf-8")).group(1)


version = find(r'(?m)^version = "([^"]+)"', "txtkit/Cargo.toml")
url = find(r'DEFAULT_UPDATE_URL: &str = "([^"]+)"', "txtkit/src/core/settings.rs")

candidates = [os.environ.get("ISCC"), shutil.which("ISCC")]
for base in ("ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"):
    if os.environ.get(base):
        parent = pathlib.Path(os.environ[base]) / ("Programs" if base == "LOCALAPPDATA" else "")
        candidates += [str(parent / f"Inno Setup {v}" / "ISCC.exe") for v in (6, 7)]
iscc = next((c for c in candidates if c and pathlib.Path(c).is_file()), None)
if not iscc:
    sys.exit("Inno Setup was not found (https://jrsoftware.org/isinfo.php); or set ISCC to ISCC.exe")

outdir.mkdir(parents=True, exist_ok=True)
build_help.ensure()  # the installer takes help/txtkit-en.dochelp
subprocess.run([iscc, "/Qp", f"/DAppVersion={version}", f"/DArch={arch}", f"/DBinary={binary}", f"/DOutDir={outdir}",
                f"/DUpdateUrl={url}", str(root / "packaging/windows/installer.iss")], check=True)
print(outdir / f"txtkit-{version}-windows-{arch}-setup.exe")
