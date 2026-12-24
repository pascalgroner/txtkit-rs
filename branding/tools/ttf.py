"""Minimal TrueType outline reader: text -> one SVG path (quadratic curves), no dependencies."""
import struct


class Font:
    def __init__(self, path):
        d = self.d = open(path, "rb").read()
        n = struct.unpack(">H", d[4:6])[0]
        self.t = {}
        for i in range(n):
            tag, _, off, ln = struct.unpack(">4sIII", d[12 + 16 * i:28 + 16 * i])
            self.t[tag.decode()] = (off, ln)
        o = self.t["head"][0]
        self.upm = struct.unpack(">H", d[o + 18:o + 20])[0]
        self.loc_fmt = struct.unpack(">h", d[o + 50:o + 52])[0]
        self.nglyphs = struct.unpack(">H", d[self.t["maxp"][0] + 4:self.t["maxp"][0] + 6])[0]
        self.nhm = struct.unpack(">H", d[self.t["hhea"][0] + 34:self.t["hhea"][0] + 36])[0]
        self.asc = struct.unpack(">h", d[self.t["hhea"][0] + 4:self.t["hhea"][0] + 6])[0]
        self.cmap = self._cmap()

    def _cmap(self):
        d = self.d
        o = self.t["cmap"][0]
        n = struct.unpack(">H", d[o + 2:o + 4])[0]
        for i in range(n):
            pid, eid, off = struct.unpack(">HHI", d[o + 4 + 8 * i:o + 12 + 8 * i])
            if (pid, eid) in ((3, 1), (0, 3), (0, 4), (3, 10)):
                s = o + off
                if struct.unpack(">H", d[s:s + 2])[0] != 4:
                    continue
                segx2 = struct.unpack(">H", d[s + 6:s + 8])[0]
                seg = segx2 // 2
                ends = struct.unpack(f">{seg}H", d[s + 14:s + 14 + segx2])
                starts = struct.unpack(f">{seg}H", d[s + 16 + segx2:s + 16 + 2 * segx2])
                deltas = struct.unpack(f">{seg}h", d[s + 16 + 2 * segx2:s + 16 + 3 * segx2])
                ro_pos = s + 16 + 3 * segx2
                offs = struct.unpack(f">{seg}H", d[ro_pos:ro_pos + segx2])
                m = {}
                for k in range(seg):
                    for c in range(starts[k], ends[k] + 1):
                        if c == 0xFFFF:
                            continue
                        if offs[k] == 0:
                            g = (c + deltas[k]) & 0xFFFF
                        else:
                            p = ro_pos + 2 * k + offs[k] + 2 * (c - starts[k])
                            g = struct.unpack(">H", d[p:p + 2])[0]
                            if g:
                                g = (g + deltas[k]) & 0xFFFF
                        m[c] = g
                return m
        raise ValueError("no usable cmap")

    def advance(self, g):
        o = self.t["hmtx"][0]
        k = min(g, self.nhm - 1)
        return struct.unpack(">H", self.d[o + 4 * k:o + 4 * k + 2])[0]

    def _glyph_range(self, g):
        d = self.d
        o = self.t["loca"][0]
        if self.loc_fmt == 0:
            a, b = struct.unpack(">HH", d[o + 2 * g:o + 2 * g + 4])
            return a * 2, b * 2
        return struct.unpack(">II", d[o + 4 * g:o + 4 * g + 8])

    def contours(self, g):
        """List of contours; each a list of (x, y, on_curve)."""
        d = self.d
        a, b = self._glyph_range(g)
        if a == b:
            return []
        p = self.t["glyf"][0] + a
        nc = struct.unpack(">h", d[p:p + 2])[0]
        if nc < 0:
            raise ValueError("composite glyph not supported")
        ends = struct.unpack(f">{nc}H", d[p + 10:p + 10 + 2 * nc])
        npts = ends[-1] + 1
        il = struct.unpack(">H", d[p + 10 + 2 * nc:p + 12 + 2 * nc])[0]
        q = p + 12 + 2 * nc + il
        flags = []
        while len(flags) < npts:
            f = d[q]
            q += 1
            flags.append(f)
            if f & 8:
                r = d[q]
                q += 1
                flags.extend([f] * r)
        xs, ys, v = [], [], 0
        for f in flags:
            if f & 2:
                dx = d[q]
                q += 1
                v += dx if f & 16 else -dx
            elif not f & 16:
                v += struct.unpack(">h", d[q:q + 2])[0]
                q += 2
            xs.append(v)
        v = 0
        for f in flags:
            if f & 4:
                dy = d[q]
                q += 1
                v += dy if f & 32 else -dy
            elif not f & 32:
                v += struct.unpack(">h", d[q:q + 2])[0]
                q += 2
            ys.append(v)
        out, s = [], 0
        for e in ends:
            out.append([(xs[i], ys[i], bool(flags[i] & 1)) for i in range(s, e + 1)])
            s = e + 1
        return out

    def text_path(self, text, size, x0=0.0, baseline=0.0, tracking=0.0, nd=2):
        """SVG path data for `text`; y grows downward, `size` = em height in output units."""
        k = size / self.upm
        x = x0
        parts = []
        f = lambda v: f"{v:.{nd}f}".rstrip("0").rstrip(".") if "." in f"{v:.{nd}f}" else f"{v:.{nd}f}"
        for ch in text:
            g = self.cmap.get(ord(ch), 0)
            for c in self.contours(g):
                pts = [(x + px * k, baseline - py * k, on) for px, py, on in c]
                # start on an on-curve point
                if not pts[0][2]:
                    if pts[-1][2]:
                        pts = [pts[-1]] + pts[:-1]
                    else:
                        mid = ((pts[0][0] + pts[-1][0]) / 2, (pts[0][1] + pts[-1][1]) / 2, True)
                        pts = [mid] + pts
                seg = [f"M{f(pts[0][0])} {f(pts[0][1])}"]
                i, n = 1, len(pts)
                cur = pts[0]
                while i <= n:
                    p = pts[i % n]
                    if p[2]:
                        if i < n:
                            seg.append(f"L{f(p[0])} {f(p[1])}")
                        i += 1
                    else:
                        nx = pts[(i + 1) % n]
                        if nx[2]:
                            end = nx
                            i += 2
                        else:
                            end = ((p[0] + nx[0]) / 2, (p[1] + nx[1]) / 2, True)
                            i += 1
                        seg.append(f"Q{f(p[0])} {f(p[1])} {f(end[0])} {f(end[1])}")
                        cur = end
                seg.append("Z")
                parts.append("".join(seg))
            x += self.advance(g) * k + tracking
        return "".join(parts), x - x0
