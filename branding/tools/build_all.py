"""Rebuild the whole kit: SVGs (kit.py), PNG sizes, the .ico files and the app's own icon files.

    python branding/tools/build_all.py          (needs rsvg-convert, run from the project root)
"""
import pathlib, shutil, struct, subprocess, sys, zlib

here = pathlib.Path(__file__).resolve().parent
brand = here.parent
root = brand.parent
png = brand / "png"
png.mkdir(exist_ok=True)

subprocess.run([sys.executable, str(here / "kit.py"), str(brand), str(root / "txtkit/assets/fonts/Hack-Regular.ttf")], check=True)


def render(svg, size, out):
    subprocess.run(["rsvg-convert", "-w", str(size), "-h", str(size), str(brand / "svg" / svg), "-o", str(out)], check=True)


for s in (16, 24, 32):
    render("app-icon-small.svg", s, png / f"app-icon-{s}.png")
for s in (48, 64, 128, 256, 512):
    render("app-icon.svg", s, png / f"app-icon-{s}.png")
render("app-icon.svg", 180, png / "apple-touch-icon-180.png")
render("app-icon.svg", 192, png / "icon-192.png")
render("app-icon.svg", 512, png / "icon-512.png")


def ico(sizes, out):
    data = [(s, (png / f"app-icon-{s}.png").read_bytes()) for s in sizes]
    head, entries, blob = struct.pack("<HHH", 0, 1, len(data)), b"", b""
    offset = 6 + 16 * len(data)
    for s, d in data:
        entries += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(d), offset + len(blob))
        blob += d
    out.write_bytes(head + entries + blob)


ico([16, 24, 32, 48, 64, 128, 256], png / "app-icon.ico")
ico([16, 32, 48], png / "favicon.ico")


def rgba(path):
    """The pixels of an 8 bit RGBA PNG, for the window icon."""
    d, pos, idat, w, h = path.read_bytes(), 8, b"", 0, 0
    while pos < len(d):
        n, kind = struct.unpack(">I4s", d[pos:pos + 8])
        body = d[pos + 8:pos + 8 + n]
        if kind == b"IHDR":
            w, h, depth, colour = struct.unpack(">IIBB", body[:10])
            assert (depth, colour) == (8, 6), "8 bit RGBA expected"
        elif kind == b"IDAT":
            idat += body
        pos += 12 + n
    raw, stride, prev, out, i = zlib.decompress(idat), w * 4, bytearray(w * 4), b"", 0
    for _ in range(h):
        f, line = raw[i], bytearray(raw[i + 1:i + 1 + stride])
        i += 1 + stride
        for x in range(stride):
            a, b, c = line[x - 4] if x >= 4 else 0, prev[x], prev[x - 4] if x >= 4 else 0
            p = a + b - c
            paeth = a if abs(p - a) <= abs(p - b) and abs(p - a) <= abs(p - c) else (b if abs(p - b) <= abs(p - c) else c)
            line[x] = (line[x] + (0, a, b, (a + b) // 2, paeth)[f]) & 255
        out, prev = out + bytes(line), line
    return out


(png / "app-icon-128.rgba").write_bytes(rgba(png / "app-icon-128.png"))
icons = root / "txtkit/assets/icon"
for source, target in (("png/app-icon-128.rgba", "txtkit-128.rgba"), ("png/app-icon-256.png", "txtkit-256.png"), ("png/app-icon.ico", "txtkit.ico"), ("svg/app-icon.svg", "txtkit.svg")):
    shutil.copy(brand / source, icons / target)
shutil.copy(png / "app-icon-128.png", root / "manual/images/app-icon-128.png")
subprocess.run([sys.executable, str(root / "tools/make_icns.py"), str(png), str(icons / "txtkit.icns")], check=True)
print("kit rebuilt")
