#!/usr/bin/env python3
"""Draw the CodeSculpt mark and wordmark as plain SVG paths (no font needed to display them).

The mark is a "C" built from five printed layers: rounded extrusion lines stacked like an FDM
print, the left ends following a circle, in a PLA orange -> silk gold gradient. The wordmark sets
"CodeSculpt" in Space Grotesk Bold (OFL, assets/brand/fonts) and converts the glyphs to paths.

Needs fontTools and brotli (to read WOFF2):  python3 -m pip install fonttools brotli
Run from anywhere:  python3 assets/brand/make_logo.py   (rewrites assets/brand/logo/*.svg)
"""
from __future__ import annotations

import math
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont

HERE = Path(__file__).resolve().parent
OUT = HERE / "logo"
FONT = HERE / "fonts" / "space-grotesk-latin-700-normal.woff2"

# brand colours (keep in sync with tokens.css)
ORANGE, GOLD = "#FF6A13", "#F2B630"
INK_DARK_BG, INK_LIGHT_BG = "#F5EFE6", "#1A1814"
NEAR_BLACK = "#0E0F12"


def mark_layers(size: float = 64.0) -> list[tuple[float, float, float, float]]:
    """(x, y, w, h) of the five layer lines in a size x size box."""
    s = size / 64.0
    n, h, gap = 5, 10.0, 2.0
    top = (64 - (n * h + (n - 1) * gap)) / 2
    cx, cy, ro, ri = 32.0, 32.0, 29.0, 15.0
    out = []
    for k in range(n):
        y0 = top + k * (h + gap)
        dy = abs(y0 + h / 2 - cy)
        left = cx - math.sqrt(max(ro * ro - dy * dy, 0.0))
        if k in (0, n - 1):  # top and bottom layers: the arms of the C
            right = 58.5
        else:  # middle layers stop at the inner circle
            right = cx - math.sqrt(ri * ri - dy * dy)
        out.append((left * s, y0 * s, (right - left) * s, h * s))
    return out


def mark_svg_body(size: float = 64.0, x: float = 0.0, y: float = 0.0, gid: str = "csg") -> str:
    rects = "".join(
        f'<rect x="{x + lx:.2f}" y="{y + ly:.2f}" width="{w:.2f}" height="{h:.2f}" rx="{h / 2:.2f}"/>'
        for lx, ly, w, h in mark_layers(size)
    )
    grad = (
        f'<linearGradient id="{gid}" x1="0" y1="{y:.2f}" x2="0" y2="{y + size:.2f}" gradientUnits="userSpaceOnUse">'
        f'<stop offset="0" stop-color="{ORANGE}"/><stop offset="1" stop-color="{GOLD}"/></linearGradient>'
    )
    return f'<defs>{grad}</defs><g fill="url(#{gid})">{rects}</g>'


def text_path(text: str, cap: float, x0: float, baseline: float, tracking: float = -12.0) -> tuple[str, float]:
    """SVG path data for `text` with capital height `cap`, starting at x0 on `baseline`; returns (d, width)."""
    font = TTFont(str(FONT))
    gs, cmap = font.getGlyphSet(), font.getBestCmap()
    k = cap / font["OS/2"].sCapHeight
    pen = SVGPathPen(gs)
    x = 0.0
    for ch in text:
        g = cmap[ord(ch)]
        gs[g].draw(TransformPen(pen, (k, 0, 0, -k, x0 + x * k, baseline)))
        x += font["hmtx"][g][0] + tracking
    return pen.getCommands(), (x - tracking) * k


def wordmark(ink: str) -> str:
    mark = 64.0
    cap = 30.0
    d, w = text_path("CodeSculpt", cap, mark + 14, 32 + cap / 2)
    width = math.ceil(mark + 14 + w + 2)
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} 64" width="{width * 2}" height="128" '
        f'role="img" aria-label="CodeSculpt">{mark_svg_body()}<path fill="{ink}" d="{d}"/></svg>\n'
    )


def main() -> None:
    OUT.mkdir(exist_ok=True)
    (OUT / "mark.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="128" height="128" role="img" '
        f'aria-label="CodeSculpt">{mark_svg_body()}</svg>\n'
    )
    # app icon / favicon: the mark on a near-black rounded tile
    (OUT / "icon.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="128" height="128" role="img" '
        f'aria-label="CodeSculpt"><rect width="64" height="64" rx="14" fill="{NEAR_BLACK}"/>'
        f'{mark_svg_body(44, 10, 10)}</svg>\n'
    )
    (OUT / "wordmark-dark.svg").write_text(wordmark(INK_DARK_BG))
    (OUT / "wordmark-light.svg").write_text(wordmark(INK_LIGHT_BG))
    for p in sorted(OUT.glob("*.svg")):
        print(p.relative_to(HERE), p.stat().st_size, "bytes")


if __name__ == "__main__":
    main()
