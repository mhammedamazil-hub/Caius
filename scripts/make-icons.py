#!/usr/bin/env python3
"""Make the app icons (icon.png, icon.ico, icon.icns) from public/caius/icon.svg.

No image library needed: the SVG is one filled path, so it is flattened and rasterised here.
Run: python3 scripts/make-icons.py  (writes rust/apps/caius-app/icons/)
"""
import pathlib, re, struct, zlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
SVG = (ROOT / "public/caius/icon.svg").read_text()
D = re.search(r' d="([^"]+)"', SVG).group(1)
COLOUR = (0x4D, 0x67, 0xFB)
VX, VY, VW, VH = -10.0, 0.0, 123.0, 122.0


def flatten(d, steps=24):
    """Turn the absolute M/C/Z path into straight edges."""
    toks = re.findall(r"[MCZ]|-?\d*\.?\d+", d)
    edges, cur, start, i = [], None, None, 0
    cmd = None
    nums = lambda n: [float(toks[i + k]) for k in range(n)]
    while i < len(toks):
        t = toks[i]
        if t in "MCZ":
            cmd = t
            i += 1
            if t == "Z":
                if cur and start and cur != start:
                    edges.append((cur, start))
                cur = start
                continue
        if cmd == "M":
            x, y = nums(2); i += 2
            cur = start = (x, y)
            cmd = "L"
        elif cmd == "C":
            x1, y1, x2, y2, x3, y3 = nums(6); i += 6
            p0 = cur
            prev = p0
            for s in range(1, steps + 1):
                u = s / steps
                a, b, c, e = (1 - u) ** 3, 3 * (1 - u) ** 2 * u, 3 * (1 - u) * u * u, u ** 3
                p = (a * p0[0] + b * x1 + c * x2 + e * x3, a * p0[1] + b * y1 + c * y2 + e * y3)
                edges.append((prev, p))
                prev = p
            cur = (x3, y3)
        else:
            i += 1
    return edges


def raster(size, ss):
    """Return rows of RGBA bytes, supersampled ss x ss."""
    edges = flatten(D)
    scale = size / VW
    off_y = (size - VH * scale) / 2
    E = []
    for (ax, ay), (bx, by) in edges:
        ax, bx = (ax - VX) * scale, (bx - VX) * scale
        ay, by = ay * scale + off_y, by * scale + off_y
        E.append((ax, ay, bx, by))
    rows = []
    for py in range(size):
        cov = [0] * size
        for sy in range(ss):
            y = py + (sy + 0.5) / ss
            xs = []
            for ax, ay, bx, by in E:
                if (ay <= y < by) or (by <= y < ay):
                    t = (y - ay) / (by - ay)
                    xs.append((ax + t * (bx - ax), 1 if by > ay else -1))
            xs.sort()
            wind = 0
            for k in range(len(xs) - 1):
                wind += xs[k][1]
                if wind != 0:
                    x0, x1 = xs[k][0], xs[k + 1][0]
                    for px in range(max(0, int(x0)), min(size, int(x1) + 1)):
                        for sx in range(ss):
                            x = px + (sx + 0.5) / ss
                            if x0 <= x < x1:
                                cov[px] += 1
        row = bytearray()
        for px in range(size):
            a = round(255 * cov[px] / (ss * ss))
            row += bytes((*COLOUR, min(255, a)))
        rows.append(bytes(row))
    return rows


def png(size, rows):
    raw = b"".join(b"\x00" + r for r in rows)
    def chunk(t, data):
        return struct.pack(">I", len(data)) + t + data + struct.pack(">I", zlib.crc32(t + data) & 0xFFFFFFFF)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def main():
    out = ROOT / "rust/apps/caius-app/icons"
    out.mkdir(parents=True, exist_ok=True)
    sizes = {16: 4, 32: 3, 48: 3, 128: 2, 256: 2, 512: 2}
    pngs = {s: png(s, raster(s, ss)) for s, ss in sizes.items()}
    (out / "icon.png").write_bytes(pngs[512])
    # ICO with PNG-compressed entries (Windows Vista and later).
    entries = [16, 32, 48, 256]
    header = struct.pack("<HHH", 0, 1, len(entries))
    offset = 6 + 16 * len(entries)
    directory, blobs = b"", b""
    for s in entries:
        data = pngs[s]
        w = 0 if s >= 256 else s
        directory += struct.pack("<BBBBHHII", w, w, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
        blobs += data
    (out / "icon.ico").write_bytes(header + directory + blobs)
    # ICNS with PNG chunks: ic08 = 256px, ic09 = 512px, ic07 = 128px.
    chunks = b""
    for code, s in ((b"ic07", 128), (b"ic08", 256), (b"ic09", 512)):
        chunks += code + struct.pack(">I", 8 + len(pngs[s])) + pngs[s]
    (out / "icon.icns").write_bytes(b"icns" + struct.pack(">I", 8 + len(chunks)) + chunks)
    print("wrote", sorted(p.name for p in out.iterdir()))


if __name__ == "__main__":
    main()
