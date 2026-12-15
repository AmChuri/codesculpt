#!/usr/bin/env python3
"""Render the six landing-page parts at web size, on the light and the dark studio backdrop.

The parts are the README banner's: the scripts and labels come from CARDS in
assets/brand/build.py, so the site and the banner always show the same models. Each script is
path-traced by the current codesculpt binary (`--out x.studio.png`, `--bg light|dark`) and encoded
to WebP with cwebp. Output: site/static/renders/<id>-<light|dark>.webp, committed, so the Pages
build needs neither Rust nor a renderer.

Usage:
  cargo build --release
  python3 site/make_renders.py                    # 12 renders, about 3 minutes
  python3 site/make_renders.py --only pot,joint   # some of them
Env: CODESCULPT_BIN (default target/release/codesculpt), CWEBP (default: cwebp on PATH).
"""
from __future__ import annotations

import argparse
import importlib.util
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
OUT = HERE / "static" / "renders"


def brand_cards() -> list[tuple]:
    spec = importlib.util.spec_from_file_location("brand_build", ROOT / "assets" / "brand" / "build.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod.CARDS


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--size", default="720x480", help="WxH in pixels (cards show 3:2)")
    ap.add_argument("--spp", type=int, default=128)
    ap.add_argument("--quality", type=int, default=82, help="cwebp -q")
    ap.add_argument("--only", help="comma list of card ids")
    a = ap.parse_args()
    exe = Path(os.environ.get("CODESCULPT_BIN", ROOT / "target" / "release" / "codesculpt"))
    if not exe.exists():
        sys.exit(f"codesculpt binary not found at {exe}: run `cargo build --release` first")
    cwebp = os.environ.get("CWEBP") or shutil.which("cwebp")
    if not cwebp:
        sys.exit("cwebp not found (brew install webp, or apt install webp)")
    only = set(a.only.split(",")) if a.only else None
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        for cid, script, *_ in brand_cards():
            if only and cid not in only:
                continue
            for bg in ("light", "dark"):
                png = Path(tmp) / f"{cid}-{bg}.studio.png"
                env = dict(os.environ, CODESCULPT_STUDIO_SIZE=a.size)
                r = subprocess.run([str(exe), "eval", "--strict", "--terse", "--scene", "--spp", str(a.spp), "--bg", bg,
                                    "--out", str(png), script], cwd=ROOT, env=env, capture_output=True, text=True)
                if r.returncode != 0:
                    sys.exit(f"render failed for {script} ({bg}):\n{r.stdout}{r.stderr}")
                webp = OUT / f"{cid}-{bg}.webp"
                r = subprocess.run([cwebp, "-quiet", "-q", str(a.quality), "-m", "6", "-metadata", "none", str(png), "-o", str(webp)],
                                   capture_output=True, text=True)
                if r.returncode != 0:
                    sys.exit(f"cwebp failed for {png.name}:\n{r.stderr}")
                print(f"[render] {webp.relative_to(ROOT)} ({webp.stat().st_size // 1024} KB)", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
