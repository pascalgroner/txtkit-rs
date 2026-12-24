#!/usr/bin/env python3
"""Build the macOS icon (.icns) from the PNG sizes of the logo kit (PNG-compressed icon types).

    python tools/make_icns.py branding/png txtkit/assets/icon/txtkit.icns
"""
import pathlib
import struct
import sys

src, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
# (icns type, pixel size, file)
types = [(b"icp4", 16), (b"icp5", 32), (b"icp6", 64), (b"ic07", 128), (b"ic08", 256), (b"ic09", 512)]
body = b""
for t, size in types:
    data = (src / f"app-icon-{size}.png").read_bytes()
    body += t + struct.pack(">I", len(data) + 8) + data
out.write_bytes(b"icns" + struct.pack(">I", len(body) + 8) + body)
print(out, len(body) + 8, "bytes")
