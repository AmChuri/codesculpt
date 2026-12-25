#!/usr/bin/env python3
"""Regenerate moon.png for lithophane.sculpt (standard library only).

  moon.png   200 x 150 grey picture: a bright moon with soft craters over hills, a dark sky
             fading to light at the horizon, so a lithophane shows every shade from thin to thick

Usage: python3 examples/maker/make_lithophane_png.py
"""
import math
import struct
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent


def moon_png(w: int = 200, h: int = 150) -> bytes:
    rows = []
    for j in range(h):
        row = bytearray([0])  # PNG filter: none
        for i in range(w):
            x, y = (i + 0.5) / w, (j + 0.5) / h
            v = 0.12 + 0.45 * y ** 2  # night sky, lighter towards the horizon
            # the moon with a soft glow and three craters
            d = math.hypot(x - 0.68, (y - 0.32) * h / w)
            if d < 0.16:
                v = 0.95
                for cx, cy, cr in ((0.63, 0.27, 0.035), (0.73, 0.38, 0.025), (0.70, 0.24, 0.018)):
                    if math.hypot(x - cx, (y - cy) * h / w) < cr:
                        v = 0.78
            else:
                v += 0.35 * math.exp(-((d - 0.16) / 0.05) ** 2)
            # two rows of hills, the nearer one darker
            far = 0.70 + 0.06 * math.sin(9 * x + 1.0) + 0.03 * math.sin(23 * x)
            near = 0.82 + 0.05 * math.sin(6 * x + 2.5) + 0.02 * math.sin(31 * x)
            if y > near:
                v = 0.05
            elif y > far:
                v = 0.25
            row.append(max(0, min(255, round(255 * v))))
        rows.append(bytes(row))

    def chunk(t: bytes, body: bytes) -> bytes:
        return struct.pack(">I", len(body)) + t + body + struct.pack(">I", zlib.crc32(t + body))

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 0, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(b"".join(rows), 9)) + chunk(b"IEND", b"")


if __name__ == "__main__":
    (HERE / "moon.png").write_bytes(moon_png())
    print("wrote", HERE / "moon.png")
