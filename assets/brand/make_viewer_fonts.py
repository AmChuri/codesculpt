#!/usr/bin/env python3
"""Embed small font subsets in the HTML viewer template (crates/codesculpt-core/src/viewer/template.html).

The viewer is one offline file, so its fonts travel inside it as base64 WOFF2: Inter 400/600 (UI),
Space Grotesk 700 (model name) and JetBrains Mono 500 (sizes, badges), cut down to printable
ASCII plus a few symbols (· × – … ≈ ³) with only kerning kept. About 35 KB of base64 in total;
any other character falls back to the system font. All four are SIL OFL 1.1 (fonts/OFL.txt).

Needs fontTools and brotli:  python3 -m pip install fonttools brotli
Run:  python3 assets/brand/make_viewer_fonts.py   (rewrites the /*fonts:begin*/../*fonts:end*/ block)
"""
from __future__ import annotations

import base64
import io
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

HERE = Path(__file__).resolve().parent
TEMPLATE = HERE.parent.parent / "crates" / "codesculpt-core" / "src" / "viewer" / "template.html"
UNICODES = list(range(0x20, 0x7F)) + [0xB7, 0xD7, 0x2013, 0x2026, 0x2248, 0xB3]
FACES = [  # family, weight, file, layout features
    ("Inter", 400, "inter-latin-400-normal.woff2", ["kern"]),
    ("Inter", 600, "inter-latin-600-normal.woff2", ["kern"]),
    ("Space Grotesk", 700, "space-grotesk-latin-700-normal.woff2", ["kern"]),
    ("JetBrains Mono", 500, "jetbrains-mono-latin-500-normal.woff2", []),
]
LIMIT = 60_000  # bytes of base64; above this the viewer should use system fonts instead


def subset_woff2(path: Path, features: list[str]) -> bytes:
    font = TTFont(str(path))
    opts = subset.Options()
    opts.flavor = "woff2"
    opts.layout_features = features
    opts.name_IDs = [1, 2]
    opts.notdef_outline = True
    sub = subset.Subsetter(opts)
    sub.populate(unicodes=UNICODES)
    sub.subset(font)
    buf = io.BytesIO()
    font.flavor = "woff2"
    font.save(buf)
    return buf.getvalue()


def main() -> None:
    rules, total = [], 0
    for family, weight, file, feats in FACES:
        b64 = base64.b64encode(subset_woff2(HERE / "fonts" / file, feats)).decode()
        total += len(b64)
        rules.append(f'@font-face{{font-family:"{family}";font-weight:{weight};font-style:normal;font-display:swap;'
                     f'src:url(data:font/woff2;base64,{b64}) format("woff2")}}')
        print(f"{family} {weight}: {len(b64)} bytes base64")
    if total > LIMIT:
        raise SystemExit(f"{total} bytes of fonts is over the {LIMIT} byte budget")
    html = TEMPLATE.read_text()
    a, b = html.index("/*fonts:begin*/"), html.index("/*fonts:end*/")
    TEMPLATE.write_text(html[: a + len("/*fonts:begin*/")] + "\n" + "\n".join(rules) + "\n" + html[b:])
    print(f"total {total} bytes -> {TEMPLATE.relative_to(HERE.parent.parent)}")


if __name__ == "__main__":
    main()
