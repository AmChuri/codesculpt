#!/usr/bin/env python3
"""Regenerate the wood texture set used by photo_texture.sculpt (standard library only, CC0).

  wood_color.png   256 x 256 RGB: seamless flat-sawn wood, growth rings and fine grain
  wood_rough.png   256 x 256 grey: rough early wood, smoother late wood
  wood_bump.png    256 x 256 grey: height (bright = high), grain sunk a little

All three tile seamlessly, so `tile=` can repeat them. `mat(maps="wood")` finds the set by its
_color / _rough / _bump suffixes.

Usage: python3 examples/materials/make_textures.py
"""
import math
import random
import struct
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
N = 256


def lattice(period_x: int, period_y: int, seed: int):
    rnd = random.Random(seed)
    return [[rnd.random() for _ in range(period_x)] for _ in range(period_y)], period_x, period_y


def noise(lat, x: float, y: float) -> float:
    """Periodic value noise in 0..1 (x, y in 0..1 cover one period)."""
    g, px, py = lat
    fx, fy = x * px, y * py
    x0, y0 = math.floor(fx), math.floor(fy)
    tx, ty = fx - x0, fy - y0
    tx, ty = tx * tx * (3 - 2 * tx), ty * ty * (3 - 2 * ty)
    a = g[y0 % py][x0 % px]
    b = g[y0 % py][(x0 + 1) % px]
    c = g[(y0 + 1) % py][x0 % px]
    d = g[(y0 + 1) % py][(x0 + 1) % px]
    return (a + (b - a) * tx) * (1 - ty) + (c + (d - c) * tx) * ty


def png(rows, colour: bool) -> bytes:
    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    raw = b"".join(b"\0" + bytes(r) for r in rows)
    ihdr = struct.pack(">IIBBBBB", N, N, 8, 2 if colour else 0, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def main() -> None:
    warp = lattice(3, 4, 1)      # large bends of the rings
    fine = lattice(4, 64, 2)     # grain streaks along x
    pores = lattice(16, 160, 4)  # fine pores
    knot = lattice(6, 6, 3)
    light, dark = (205, 160, 108), (138, 88, 50)
    col, rough, bump = [], [], []
    for j in range(N):
        crow, rrow, brow = bytearray(), bytearray(), bytearray()
        for i in range(N):
            x, y = i / N, j / N
            t = 7 * y + 0.9 * noise(warp, x, y) + 0.25 * noise(knot, x, y)
            ring = t - math.floor(t)
            late = max(0.0, min(1.0, (ring - 0.55) / 0.35)) ** 1.3  # dark late wood near each ring's end
            streak = noise(fine, x, y)
            pore = noise(pores, x, y)
            k = max(0.0, min(1.0, 0.7 * late + 0.3 * streak + 0.35 * (pore - 0.5)))
            crow += bytes(round(l + (d - l) * k) for l, d in zip(light, dark))
            rrow.append(round(255 * (0.62 - 0.22 * late + 0.1 * streak)))
            brow.append(round(255 * max(0.0, min(1.0, 0.75 - 0.4 * late - 0.15 * streak - 0.25 * (pore - 0.5)))))
        col.append(crow)
        rough.append(rrow)
        bump.append(brow)
    (HERE / "wood_color.png").write_bytes(png(col, True))
    (HERE / "wood_rough.png").write_bytes(png(rough, False))
    (HERE / "wood_bump.png").write_bytes(png(bump, False))


if __name__ == "__main__":
    main()
