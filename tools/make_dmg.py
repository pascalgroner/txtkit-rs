#!/usr/bin/env python3
"""Build the macOS disk image: txtkit-<version>-macos-<arch>.dmg in <outdir> (run it on a Mac).

    python tools/make_dmg.py <binary> <outdir> [--arch universal] [--version X]

The binary is wrapped in "txtkit.app" (ad-hoc signed, not notarised), placed in a disk image with
a branded install page: a light background (Finder draws the labels black), the app icon, an arrow and the Applications folder to drag it to,
plus "Open first time.txt" for the Gatekeeper prompt. Needs hdiutil, codesign, osascript (all part of macOS)
and rsvg-convert or magick for the background picture; without a window server (CI over ssh) the icon layout
step is skipped and the image still works, only without the arranged window.
"""
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

root = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(root / "tools"))
import build_help  # noqa: E402

args = [a for a in sys.argv[1:]]


def option(name, default):
    if name in args:
        i = args.index(name)
        v = args[i + 1]
        del args[i:i + 2]
        return v
    return default


version = option("--version", re.search(r'(?m)^version = "([^"]+)"', (root / "txtkit/Cargo.toml").read_text(encoding="utf-8")).group(1))
arch = option("--arch", "universal")
if len(args) != 2:
    sys.exit(__doc__)
binary, outdir = pathlib.Path(args[0]).resolve(), pathlib.Path(args[1]).resolve()
if sys.platform != "darwin":
    sys.exit("make_dmg.py runs on macOS only")
outdir.mkdir(parents=True, exist_ok=True)

WIDTH, HEIGHT = 660, 420
APP_POS, APPS_POS = (170, 205), (490, 205)
VOL = "txtkit"
NAVY, ORANGE, GREY = "#14212B", "#35C9A5", "#8A9BA8"


def run(*cmd, check=True):
    return subprocess.run([str(c) for c in cmd], check=check, capture_output=True, text=True)


def make_app(dest):
    """txtkit.app inside dest."""
    contents = dest / "txtkit.app/Contents"
    (contents / "MacOS").mkdir(parents=True)
    (contents / "Resources").mkdir()
    shutil.copy2(binary, contents / "MacOS/txtkit")
    (contents / "MacOS/txtkit").chmod(0o755)
    plist = (root / "packaging/macos/Info.plist").read_text(encoding="utf-8").replace("@VERSION@", version)
    (contents / "Info.plist").write_text(plist, encoding="utf-8")
    shutil.copy2(root / "txtkit/assets/icon/txtkit.icns", contents / "Resources/txtkit.icns")
    (contents / "Resources/help").mkdir()
    help_file = build_help.ensure()
    shutil.copy2(help_file, contents / "Resources/help" / help_file.name)
    for notice in ("LICENSE", "THIRD-PARTY-NOTICES.md"):
        shutil.copy2(root / notice, contents / "Resources" / notice)
    run("codesign", "--force", "--deep", "-s", "-", dest / "txtkit.app")
    return dest / "txtkit.app"


def background(path):
    """660x420 picture and a 2x copy, combined into one multi-resolution TIFF so Retina shows it sharp."""
    icon = root / "branding/png/app-icon-128.png"
    svg = f"""<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}">
  <defs>
    <linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#FAFBFE"/><stop offset="1" stop-color="#DDE3F0"/></linearGradient>
    <radialGradient id="glow" cx="0.5" cy="0.55" r="0.55"><stop offset="0" stop-color="{ORANGE}" stop-opacity="0.07"/><stop offset="1" stop-color="{ORANGE}" stop-opacity="0"/></radialGradient>
  </defs>
  <rect width="{WIDTH}" height="{HEIGHT}" fill="url(#bg)"/>
  <rect width="{WIDTH}" height="{HEIGHT}" fill="url(#glow)"/>
  <text x="{WIDTH/2}" y="62" text-anchor="middle" font-family="Helvetica Neue, Helvetica, Arial, sans-serif" font-size="26" font-weight="600" fill="{NAVY}">txtkit</text>
  <text x="{WIDTH/2}" y="88" text-anchor="middle" font-family="Helvetica Neue, Helvetica, Arial, sans-serif" font-size="13" fill="#536470">Version {version}  ·  Text and data file editor</text>
  <path d="M {APP_POS[0]+82} {APP_POS[1]-4} H {APPS_POS[0]-86}" stroke="#0E8A6D" stroke-width="5" stroke-linecap="round" stroke-dasharray="1 12" fill="none"/>
  <path d="M {APPS_POS[0]-100} {APP_POS[1]-24} L {APPS_POS[0]-72} {APP_POS[1]-4} L {APPS_POS[0]-100} {APP_POS[1]+16}" stroke="#0E8A6D" stroke-width="6" stroke-linecap="round" stroke-linejoin="round" fill="none"/>
  <text x="{WIDTH/2}" y="{HEIGHT-70}" text-anchor="middle" font-family="Helvetica Neue, Helvetica, Arial, sans-serif" font-size="15" fill="{NAVY}">Drag txtkit into the Applications folder</text>
  <text x="{WIDTH/2}" y="{HEIGHT-44}" text-anchor="middle" font-family="Helvetica Neue, Helvetica, Arial, sans-serif" font-size="12" fill="#536470">First start: right-click the app, choose Open, confirm (the app is not notarised).</text>
</svg>"""
    tmp = path.parent
    (tmp / "bg.svg").write_text(svg, encoding="utf-8")
    renderer = shutil.which("rsvg-convert")
    for scale, name in ((1, "bg.png"), (2, "bg@2x.png")):
        if renderer:
            run(renderer, "-z", scale, tmp / "bg.svg", "-o", tmp / name)
        elif shutil.which("magick"):
            run("magick", "-background", "none", "-density", 72 * scale, tmp / "bg.svg", tmp / name)
        else:
            sys.exit("rsvg-convert or magick is needed for the background picture (brew install librsvg)")
    run("tiffutil", "-cathidpicheck", tmp / "bg.png", tmp / "bg@2x.png", "-out", path)


def layout(volume):
    """Arrange the window with Finder; returns False when Finder cannot be driven (no window server)."""
    script = f'''
tell application "Finder"
  tell disk "{volume}"
    open
    set current view of container window to icon view
    set toolbar visible of container window to false
    set statusbar visible of container window to false
    set the bounds of container window to {{200, 120, {200 + WIDTH}, {120 + HEIGHT + 95}}}
    set opts to the icon view options of container window
    set arrangement of opts to not arranged
    set icon size of opts to 112
    set text size of opts to 13
    set background picture of opts to file ".background:bg.tiff"
    set position of item "txtkit.app" of container window to {{{APP_POS[0]}, {APP_POS[1]}}}
    set position of item "Applications" of container window to {{{APPS_POS[0]}, {APPS_POS[1]}}}
    set position of item "Open first time.txt" of container window to {{{WIDTH - 62}, {HEIGHT - 70}}}
    repeat with hiddenName in {{".background", ".fseventsd", ".VolumeIcon.icns"}}
      try
        set position of item hiddenName of container window to {{1200, 1200}}
      end try
    end repeat
    close
    open
    update without registering applications
    delay 2
    close
  end tell
end tell'''
    r = run("osascript", "-e", script, check=False)
    if r.returncode:
        print("window layout skipped:", r.stderr.strip(), file=sys.stderr)
    return r.returncode == 0


FIRST_START = f"""txtkit {version}

1. Drag "txtkit" into the Applications folder.
2. First start: right-click (or Control-click) txtkit in Applications, choose Open, then Open again.
   The app is not notarised by Apple, so macOS asks once. Afterwards it starts like any other app.

If macOS says the app is damaged, open Terminal and run:
   xattr -dr com.apple.quarantine "/Applications/txtkit.app"

Settings, log and backups are kept in your user folder (~/Library/Application Support), so replacing the app keeps them.
To remove txtkit, drag it to the Bin.

https://github.com/pascalgroner/txtkit-rs
"""

final = outdir / f"txtkit-{version}-macos-{arch}.dmg"
with tempfile.TemporaryDirectory(prefix="txtkit-dmg-") as t:
    work = pathlib.Path(t)
    stage = work / "stage"
    stage.mkdir()
    make_app(stage)
    (stage / ".background").mkdir()
    background(stage / ".background/bg.tiff")
    for leftover in (".background/bg.svg", ".background/bg.png", ".background/bg@2x.png"):
        (stage / leftover).unlink(missing_ok=True)
    # the pictures were written next to bg.tiff; keep only the tiff
    for p in (stage / ".background").iterdir():
        if p.name != "bg.tiff":
            p.unlink()
    (stage / "Applications").symlink_to("/Applications")
    (stage / "Open first time.txt").write_text(FIRST_START, encoding="utf-8")

    rw = work / "rw.dmg"
    run("hdiutil", "create", "-srcfolder", stage, "-volname", VOL, "-fs", "HFS+", "-format", "UDRW", "-ov", rw)
    # a leftover mount of an earlier run would take the name
    run("hdiutil", "detach", f"/Volumes/{VOL}", "-force", check=False)
    attach = run("hdiutil", "attach", "-readwrite", "-noverify", "-noautoopen", rw)
    mount = next(line.split("\t")[-1].strip() for line in attach.stdout.splitlines() if "/Volumes/" in line)
    try:
        shutil.copy2(root / "txtkit/assets/icon/txtkit.icns", pathlib.Path(mount) / ".VolumeIcon.icns")
        run("SetFile", "-a", "C", mount, check=False)  # use .VolumeIcon.icns
        layout(pathlib.Path(mount).name)
        run("sync")
    finally:
        for _ in range(5):
            if run("hdiutil", "detach", mount, check=False).returncode == 0:
                break
            run("sleep", "2")
        else:
            run("hdiutil", "detach", mount, "-force")
    final.unlink(missing_ok=True)
    run("hdiutil", "convert", rw, "-format", "UDZO", "-imagekey", "zlib-level=9", "-o", final)
run("codesign", "--force", "-s", "-", final, check=False)
print(final)
