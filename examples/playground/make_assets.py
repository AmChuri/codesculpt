#!/usr/bin/env python3
"""Regenerate the two picture files used by the playground examples (standard library only).

  flower.png   160 x 160 grey picture for relief.sculpt: eight domed petals, a raised centre
               and a rim (bright = high, as heightmap() reads it)
  mandala.svg  one <path> with fill-rule="evenodd" for mandala.sculpt: nested circles and
               stars, so the rings alternate solid, hole, solid ...

Usage: python3 examples/playground/make_assets.py
"""
import math
import struct
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent


def flower_png(n: int = 160) -> bytes:
    rows = []
    for j in range(n):
        row = bytearray([0])  # PNG filter: none
        for i in range(n):
            x, y = (i + 0.5) / n * 2 - 1, (j + 0.5) / n * 2 - 1
            r, a = math.hypot(x, y), math.atan2(y, x)
            petal = 0.34 + 0.5 * abs(math.cos(4 * a)) ** 0.7       # petal tip radius at this angle
            v = 0.0
            if r < petal:
                v = 0.25 + 0.6 * math.sqrt(1 - (r / petal) ** 2)  # domed petal
            if r < 0.2:
                v = 1.0                                           # raised centre
            if 0.88 < r < 0.97:
                v = 0.55                                          # rim
            row.append(round(255 * v))
        rows.append(bytes(row))

    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    ihdr = struct.pack(">IIBBBBB", n, n, 8, 0, 0, 0, 0)  # 8-bit greyscale
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(b"".join(rows), 9)) + chunk(b"IEND", b"")


def circle(r: float) -> str:
    # four arcs, so the end points sit on the extremes (outline() sizes the drawing from end points)
    return (f"M {r} 0 A {r} {r} 0 0 1 0 {r} A {r} {r} 0 0 1 {-r} 0 "
            f"A {r} {r} 0 0 1 0 {-r} A {r} {r} 0 0 1 {r} 0 Z")


def star(points: int, r_out: float, r_in: float, turn: float = 0.0) -> str:
    pts = []
    for k in range(2 * points):
        r = r_out if k % 2 == 0 else r_in
        a = math.pi * k / points + turn
        pts.append(f"{r * math.cos(a):.3f} {r * math.sin(a):.3f}")
    return "M " + " L ".join(pts) + " Z"


def mandala_svg() -> str:
    d = " ".join([circle(46), star(8, 42, 34), circle(30), star(8, 26, 14, math.pi / 8), circle(8), circle(4)])
    return ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="-50 -50 100 100">\n'
            f'  <path fill-rule="evenodd" d="{d}"/>\n</svg>\n')


if __name__ == "__main__":
    (HERE / "flower.png").write_bytes(flower_png())
    (HERE / "mandala.svg").write_text(mandala_svg())
    print("wrote flower.png and mandala.svg")
