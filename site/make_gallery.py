#!/usr/bin/env python3
"""Check, slice and render the model gallery, and write examples/gallery/gallery.json.

Every model is a short script in examples/gallery/<category>/<id>.sculpt. Two kinds:

  print   everyday things to 3D print: `eval --strict --print` must say `PRINT a1/pla: ok` (or carry an
          explained note below), and `codesculpt slice --slicer orca` gives print time and grams
          (Bambu Lab A1, 0.20 mm, PLA; OrcaSlicer only, never Bambu Studio)
  model   3D modelling (game assets, product design, architecture, art, mechanical, scenes):
          watertight under --strict, no print check; parts, triangles and size are recorded

Each model is rendered by the codesculpt path tracer on the light and the dark backdrop
(`--out x.studio.png --spp 48 --bg light|dark`, 800 x 600) and encoded to WebP with cwebp into
assets/gallery/<id>-<light|dark>.webp. site/build.py turns gallery.json into site/gallery.html.

Usage:
  cargo build --release -p codesculpt-cli
  python3 site/make_gallery.py                      # everything (about 15 minutes)
  python3 site/make_gallery.py --only pen-cup,mug   # some models
  python3 site/make_gallery.py --no-render --no-slice   # re-check only, keep renders and slice results
Env: CODESCULPT_BIN (default target/release/codesculpt), CWEBP (default: cwebp on PATH).
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
GALLERY = ROOT / "examples" / "gallery"
RENDERS = ROOT / "assets" / "gallery"
OUT_JSON = GALLERY / "gallery.json"

# category folder, label, kind
CATEGORIES = [
    ("desk", "Desk", "print"),
    ("kitchen", "Kitchen", "print"),
    ("home", "Home", "print"),
    ("workshop", "Workshop", "print"),
    ("gadgets", "Gadgets", "print"),
    ("toys", "Toys & fun", "print"),
    ("game-assets", "Low-poly game assets", "model"),
    ("product", "Product design", "model"),
    ("architecture", "Architecture & interior", "model"),
    ("art", "Procedural & art", "model"),
    ("mechanical", "Mechanical & CAD", "model"),
    ("scenes", "Scenes", "model"),
]
# (category, id, title) in page order. The id is the file name, the render name and the #m= link.
MODELS = [
    ("desk", "pen-cup", "Ribbed pen cup"),
    ("desk", "cable-organiser", "Cable organiser"),
    ("desk", "headphone-hook", "Under-desk headphone hook"),
    ("desk", "riser-feet", "Monitor riser feet"),
    ("desk", "card-holder", "Business-card holder"),
    ("desk", "tablet-stand", "Tablet stand"),
    ("kitchen", "spice-rack", "Spice rack"),
    ("kitchen", "bag-clip", "Bag clip"),
    ("kitchen", "egg-holder", "Egg holder"),
    ("kitchen", "drawer-divider", "Drawer divider"),
    ("kitchen", "soap-dish", "Draining soap dish"),
    ("kitchen", "utensil-hook", "S-hook for a rail"),
    ("home", "wall-hook", "Wall hook"),
    ("home", "key-holder", "Key holder"),
    ("home", "plant-pot", "Plant pot and saucer"),
    ("home", "coat-hook", "Double coat hook"),
    ("home", "door-stop", "Door stop"),
    ("home", "toothbrush-holder", "Toothbrush holder"),
    ("workshop", "hex-bit-holder", "Hex bit holder"),
    ("workshop", "screw-tray", "Screw sorting tray"),
    ("workshop", "battery-organiser", "Battery organiser"),
    ("workshop", "angle-gauge", "Angle gauge"),
    ("workshop", "cable-chain", "Cable chain links"),
    ("gadgets", "controller-holder", "Controller wall holder"),
    ("gadgets", "sd-card-holder", "SD card holder"),
    ("gadgets", "earbud-case", "Earbud case"),
    ("toys", "spinning-top", "Spinning top"),
    ("toys", "fidget-spinner", "Fidget spinner"),
    ("toys", "dice-tower", "Dice tower"),
    ("toys", "desk-tidy", "Honeycomb desk tidy"),
    ("game-assets", "lowpoly-tree", "Low-poly pine"),
    ("game-assets", "rocks", "Low-poly rocks"),
    ("game-assets", "crate", "Wooden crate"),
    ("game-assets", "barrel", "Barrel"),
    ("game-assets", "sword", "Sword"),
    ("game-assets", "cottage", "Cottage"),
    ("product", "headphones", "Over-ear headphones"),
    ("product", "speaker", "Bookshelf speaker"),
    ("product", "desk-lamp", "Desk lamp"),
    ("product", "bottle", "Glass bottle"),
    ("product", "mug", "Mug and saucer"),
    ("product", "watch", "Wristwatch"),
    ("architecture", "chair", "Lounge chair"),
    ("architecture", "cafe-table", "Café table"),
    ("architecture", "bookshelf", "Bookshelf"),
    ("architecture", "room-corner", "Room corner"),
    ("architecture", "spiral-staircase", "Spiral staircase"),
    ("architecture", "house-massing", "House massing model"),
    ("art", "terrain", "Procedural terrain"),
    ("art", "lattice-sphere", "Lattice sphere"),
    ("art", "twisted-column", "Twisted column"),
    ("art", "trefoil-knot", "Trefoil knot"),
    ("mechanical", "bracket-assembly", "Bracket assembly"),
    ("mechanical", "gearbox", "Gear train"),
    ("mechanical", "pulley-drive", "Belt drive"),
    ("mechanical", "hinge", "Butt hinge"),
    ("scenes", "desk-setup", "Desk setup"),
    ("scenes", "still-life", "Still life"),
]
# a print model whose PRINT line is not a plain "ok" must say why it is still fine to print
PRINT_NOTES = {
    "cable-chain": "The 4 mm snap pins stick out 2 mm from the walls: their small undersides print as short "
                   "overhangs without supports.",
}


def run(cmd, **kw) -> subprocess.CompletedProcess:
    return subprocess.run(cmd, capture_output=True, text=True, **kw)


def stl_stats(path: Path) -> dict:
    """Triangles, bounding box and enclosed volume of a binary STL."""
    data = path.read_bytes()
    n = struct.unpack_from("<I", data, 80)[0]
    lo, hi, vol = [1e30] * 3, [-1e30] * 3, 0.0
    off = 84
    for _ in range(n):
        v = struct.unpack_from("<9f", data, off + 12)
        a, b, c = v[0:3], v[3:6], v[6:9]
        for p in (a, b, c):
            for k in range(3):
                lo[k] = min(lo[k], p[k])
                hi[k] = max(hi[k], p[k])
        vol += (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6
        off += 50
    return {"tris": n, "size": [round(hi[k] - lo[k], 1) for k in range(3)], "volume": round(abs(vol))}


def describe(code: str) -> str:
    """The one-line comment under units(), after its 'name:': 'pen cup: 72 mm round ...' -> '72 mm round ...'."""
    for line in code.splitlines():
        s = line.strip()
        if s.startswith("#"):
            t = s.lstrip("# ").strip()
            t = t.split(": ", 1)[1] if ": " in t else t
            return t[:1].upper() + t[1:]
    return ""


def check(exe: Path, cat: str, mid: str, kind: str, slice_: bool, old: dict) -> dict:
    script = GALLERY / cat / f"{mid}.sculpt"
    code = script.read_text(encoding="utf-8")
    rel = script.relative_to(ROOT).as_posix()
    rec = {"id": mid, "kind": kind, "category": cat, "script": rel,
           "lines": len([l for l in code.splitlines() if l.strip()]), "description": describe(code)}
    with tempfile.TemporaryDirectory() as tmp:
        stl = Path(tmp) / "scene.stl"
        cmd = [str(exe), "eval", "--strict", "--terse", "--scene", "--out", str(stl), str(script)]
        if kind == "print":
            cmd.insert(5, "--print")
        ev = run(cmd, cwd=ROOT)
        lines = (ev.stdout + ev.stderr).strip().splitlines()
        if ev.returncode != 0 or not stl.exists():
            sys.exit(f"{rel}: eval failed\n" + "\n".join(lines))
        rec.update(stl_stats(stl))
    head = lines[0] if lines else ""
    m = re.search(r"parts=(\d+)", head)
    rec["parts"] = int(m.group(1)) if m else 0
    m = re.search(r"insts=(\d+)", head)
    rec["instances"] = int(m.group(1)) if m else 0
    rec["warnings"] = [l for l in lines if l.startswith("WARN")]
    if kind == "print":
        p = next((l for l in lines if l.startswith("PRINT ")), "")
        rec["print"] = p
        rec["print_ok"] = p.endswith(": ok") or (": ok;" in p and "issue" not in p)
        if not rec["print_ok"]:
            if mid not in PRINT_NOTES:
                sys.exit(f"{rel}: {p}\n(fix it, or explain it in PRINT_NOTES)")
            rec["print_note"] = PRINT_NOTES[mid]
        if slice_:
            with tempfile.TemporaryDirectory() as tmp:
                sl = run([str(exe), "slice", str(script), "--slicer", "orca", "--json", "--out", str(Path(tmp) / "x.gcode")],
                         cwd=ROOT, timeout=900)
            try:
                js = json.loads(sl.stdout)
            except json.JSONDecodeError:
                js = {"ok": False, "error": (sl.stdout + sl.stderr).strip()[-400:]}
            if not js.get("ok"):
                sys.exit(f"{rel}: slice failed: {js.get('error')}")
            rec["slice"] = {k: js.get(k) for k in ("slicer", "printer", "process", "time", "time_s", "grams", "layers",
                                                   "colour_changes", "summary")}
            rec["slice"]["filaments"] = len(js.get("slots") or [])
        elif old.get("slice"):
            rec["slice"] = old["slice"]
    return rec


def render(exe: Path, cwebp: str, rec: dict, spp: int, size: str, quality: int) -> dict:
    RENDERS.mkdir(parents=True, exist_ok=True)
    out = {}
    with tempfile.TemporaryDirectory() as tmp:
        for bg in ("light", "dark"):
            png = Path(tmp) / f"{rec['id']}-{bg}.studio.png"
            env = dict(os.environ, CODESCULPT_STUDIO_SIZE=size)
            r = run([str(exe), "eval", "--strict", "--terse", "--scene", "--spp", str(spp), "--bg", bg, "--out", str(png),
                     rec["script"]], cwd=ROOT, env=env)
            if r.returncode != 0 or not png.exists():
                sys.exit(f"render failed for {rec['script']} ({bg}):\n{r.stdout}{r.stderr}")
            webp = RENDERS / f"{rec['id']}-{bg}.webp"
            r = run([cwebp, "-quiet", "-q", str(quality), "-m", "6", "-metadata", "none", str(png), "-o", str(webp)])
            if r.returncode != 0:
                sys.exit(f"cwebp failed for {png.name}:\n{r.stderr}")
            out[bg] = webp.relative_to(ROOT).as_posix()
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--only", help="comma list of model ids")
    ap.add_argument("--no-render", action="store_true", help="keep the existing renders")
    ap.add_argument("--no-slice", action="store_true", help="keep the existing slice results")
    ap.add_argument("--spp", type=int, default=48)
    ap.add_argument("--size", default="800x600")
    ap.add_argument("--quality", type=int, default=80, help="cwebp -q")
    a = ap.parse_args()
    exe = Path(os.environ.get("CODESCULPT_BIN", ROOT / "target" / "release" / "codesculpt"))
    if not exe.exists():
        sys.exit(f"codesculpt binary not found at {exe}: run `cargo build --release -p codesculpt-cli` first")
    cwebp = os.environ.get("CWEBP") or shutil.which("cwebp")
    if not cwebp and not a.no_render:
        sys.exit("cwebp not found (brew install webp, or apt install webp)")
    kinds = {c: k for c, _, k in CATEGORIES}
    ids = [m[1] for m in MODELS]
    if len(set(ids)) != len(ids) or not all(re.fullmatch(r"[a-z0-9-]+", i) for i in ids):
        sys.exit("model ids must be unique and use a-z, 0-9 and '-'")
    on_disk = {p.relative_to(GALLERY).as_posix() for p in GALLERY.glob("*/*.sculpt")}
    listed = {f"{c}/{i}.sculpt" for c, i, _ in MODELS}
    if on_disk != listed:
        sys.exit(f"scripts not in MODELS: {sorted(on_disk - listed)}; listed but missing: {sorted(listed - on_disk)}")
    only = set(a.only.split(",")) if a.only else None
    old = {}
    if OUT_JSON.exists():
        old = {m["id"]: m for m in json.loads(OUT_JSON.read_text(encoding="utf-8")).get("models", [])}
    version = run([str(exe), "--version"]).stdout.strip().replace("codesculpt ", "")
    models = []
    for cat, mid, title in MODELS:
        if only and mid not in only:
            if mid not in old:
                sys.exit(f"{mid}: no previous result in gallery.json; run it too")
            rec = dict(old[mid], title=title)
            models.append(rec)
            continue
        prev = old.get(mid, {})
        rec = check(exe, cat, mid, kinds[cat], not a.no_slice, prev)
        rec["title"] = title
        if a.no_render:
            rec["renders"] = prev.get("renders") or {}
        else:
            rec["renders"] = render(exe, cwebp, rec, a.spp, a.size, a.quality)
        s = rec.get("slice")
        extra = f"{s['time']} {s['grams']:.1f} g" if s else f"{rec['parts']}p {rec['tris']} tris"
        print(f"[{rec['kind']}] {mid}: {rec['lines']} lines, {extra}, {rec.get('print', '')}", flush=True)
        models.append(rec)
    keys = ["id", "title", "kind", "category", "description", "script", "lines", "parts", "instances", "tris", "size",
            "volume", "print", "print_ok", "print_note", "slice", "renders", "warnings"]
    doc = {
        "generated": dt.date.today().isoformat(),
        "codesculpt": version,
        "render": {"spp": a.spp, "size": a.size, "webp_quality": a.quality},
        "slicer": "OrcaSlicer, Bambu Lab A1 0.4 nozzle, 0.20mm Standard @BBL A1, Bambu PLA Basic",
        "categories": [{"id": c, "label": l, "kind": k} for c, l, k in CATEGORIES],
        "models": [{k: m[k] for k in keys if k in m and m[k] not in (None, [])} for m in models],
    }
    OUT_JSON.write_text(json.dumps(doc, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    n_print = sum(1 for m in models if m["kind"] == "print")
    print(f"OK {len(models)} models ({n_print} print, {len(models) - n_print} model) -> {OUT_JSON.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
