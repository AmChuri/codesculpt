#!/usr/bin/env python3
"""Build the README banners and the social card from real CodeSculpt output.

Every number and badge on the banner comes from a run of the current binary or from a saved
benchmark file, and this script is the only place that puts them there:

  1. checks   `codesculpt eval --strict --terse --scene --print` on each render script (watertight
              parts, `PRINT a1/pla: ok`) and `codesculpt slice --slicer orca --json` (print time,
              grams). Saved to renders/checks.json with the raw output lines.
  2. renders  `--out renders/<id>-light.studio.png` and `--bg dark` for `-dark` (path traced).
  3. data     banner.data.js: stats from the newest bench/results/three_way_*.json,
              canonical_three_way_*.json and csg_vs_sculta_*.json, the banner script (with its exact
              o200k_base token count) and its real eval output, the checks.
  4. shots    headless Chrome rasterises banner.html: ../banner-dark.png and ../banner-light.png
              (2400 x 1350) and ../social-card.png (1280 x 640).

Usage (stdlib plus tiktoken for step 3; OrcaSlicer for step 1, Google Chrome for step 4):
  cargo build --release
  python3 assets/brand/build.py                 # everything (about 4 minutes)
  python3 assets/brand/build.py --skip-renders  # reuse the renders, redo checks, data and shots
  python3 assets/brand/build.py --only shots    # just re-rasterise after editing banner.html
Env: CODESCULPT_BIN (default target/release/codesculpt), CHROME (path to Chrome/Chromium),
TIKTOKEN_PYTHON (a Python with tiktoken, when this one has none). Benchmark token counts are read
from the results files; the banner script is counted with tiktoken o200k_base. Without tiktoken the
build stops unless --allow-token-estimate is given (then the banner shows "≈" bytes/4 counts).
Bambu Studio is never run: slicing uses OrcaSlicer.
"""
from __future__ import annotations

import argparse
import statistics
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
RENDERS = HERE / "renders"
RESULTS = ROOT / "bench" / "results"

# id, script (relative to the repo), label, what it shows
CARDS = [
    ("pot", "assets/brand/renders/pot.sculpt", "Textured pot", 'pot() | displace("weave")'),
    ("lidbox", "assets/brand/renders/lidbox.sculpt", "Lidded box", 'lidbox(fit="slip", rim=1)'),
    ("nametag", "assets/brand/renders/nametag.sculpt", "Name tag", "text3d() + magnet()"),
    ("coaster", "assets/brand/renders/coaster.sculpt", "SVG coaster", 'outline("logo.svg")'),
    ("joint", "assets/brand/renders/joint.sculpt", "Peg & hole joint", 'peg(fit="hole")'),
    ("plaque", "assets/brand/renders/plaque.sculpt", "3-colour plaque", 'group("sign")'),
]
BANNER_SCRIPT = "assets/brand/renders/nametag.sculpt"
BANNER_CMD = ["eval", "--terse", "--print", "nametag.sculpt", "--out", "tag.bambu.3mf", "--out", "tag.html"]
RENDER_SIZE = "838x490"   # 2x the 419 x 245 image slot of a banner card


def run(cmd, **kw) -> subprocess.CompletedProcess:
    return subprocess.run(cmd, capture_output=True, text=True, **kw)


def codesculpt_bin() -> Path:
    exe = Path(os.environ.get("CODESCULPT_BIN", ROOT / "target" / "release" / "codesculpt"))
    if not exe.exists():
        sys.exit(f"codesculpt binary not found at {exe}: run `cargo build --release` first")
    return exe


def chrome_bin() -> str:
    for c in (os.environ.get("CHROME"), "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
              shutil.which("google-chrome"), shutil.which("chromium"), shutil.which("chrome")):
        if c and Path(c).exists():
            return c
    sys.exit("Chrome not found: set CHROME=/path/to/chrome")


def count_tokens(text: str, allow_estimate: bool = False) -> tuple[int, bool]:
    """(o200k_base token count, exact?) via tiktoken here or in TIKTOKEN_PYTHON; bytes/4 only if allowed."""
    try:
        import tiktoken

        return len(tiktoken.get_encoding("o200k_base").encode(text)), True
    except ImportError:
        pass
    py = os.environ.get("TIKTOKEN_PYTHON")
    if py:
        r = run([py, "-I", "-c", "import sys, tiktoken; print(len(tiktoken.get_encoding('o200k_base').encode(sys.stdin.read())))"],
                input=text)
        if r.returncode == 0 and r.stdout.strip().isdigit():
            return int(r.stdout.strip()), True
        sys.exit(f"TIKTOKEN_PYTHON={py} could not count tokens:\n{r.stderr[-400:]}")
    if not allow_estimate:
        sys.exit("tiktoken not available: pip install tiktoken (or set TIKTOKEN_PYTHON), or pass --allow-token-estimate")
    return round(len(text.encode()) / 4), False


def newest(pattern: str) -> Path:
    files = sorted(RESULTS.glob(pattern))
    if not files:
        sys.exit(f"no {pattern} in bench/results")
    return files[-1]


# ---------------------------------------------------------------------------------------- checks
def check_card(exe: Path, script: str, slice_: bool) -> dict:
    ev = run([str(exe), "eval", "--strict", "--terse", "--scene", "--print", script], cwd=ROOT)
    lines = (ev.stdout + ev.stderr).strip().splitlines()
    parts = [l for l in lines if l.startswith("- ")]
    print_line = next((l for l in lines if l.startswith("PRINT ")), "")
    rec = {
        "script": script,
        "eval_exit": ev.returncode,
        "eval_lines": lines,
        "parts": len(parts),
        "watertight": ev.returncode == 0 and bool(parts) and all(" ok " in l for l in parts),
        "print": print_line,
        "print_ok": print_line.endswith(": ok"),
    }
    if slice_:
        with tempfile.TemporaryDirectory() as tmp:
            sl = run([str(exe), "slice", script, "--slicer", "orca", "--json", "--out", str(Path(tmp) / "x.gcode")],
                     cwd=ROOT, timeout=900)
        try:
            js = json.loads(sl.stdout)
        except json.JSONDecodeError:
            js = {"ok": False, "error": (sl.stdout + sl.stderr).strip()[-400:]}
        rec["slice"] = {k: js.get(k) for k in ("ok", "slicer", "printer", "process", "time", "time_s", "grams",
                                               "colour_changes", "summary", "error")}
        rec["slice"]["filaments"] = len(js.get("slots") or [])
    return rec


def do_checks(exe: Path, slice_: bool) -> dict:
    out = {}
    for cid, script, *_ in CARDS:
        rec = check_card(exe, script, slice_)
        s = rec.get("slice") or {}
        print(f"[check] {cid:8s} WT {'ok' if rec['watertight'] else 'NO'}  {rec['print'] or 'no PRINT line'}  "
              f"slice {s.get('summary') or s.get('error') or '-'}", flush=True)
        out[cid] = rec
    (RENDERS / "checks.json").write_text(json.dumps(out, indent=2) + "\n")
    return out


# ---------------------------------------------------------------------------------------- renders
def do_renders(exe: Path, spp: int) -> None:
    for cid, script, *_ in CARDS:
        for bg in ("light", "dark"):
            png = RENDERS / f"{cid}-{bg}.studio.png"
            env = dict(os.environ, CODESCULPT_STUDIO_SIZE=RENDER_SIZE)
            r = run([str(exe), "eval", "--strict", "--terse", "--scene", "--spp", str(spp), "--bg", bg,
                     "--out", str(png), script], cwd=ROOT, env=env)
            if r.returncode != 0:
                sys.exit(f"render failed for {script} ({bg}):\n{r.stdout}{r.stderr}")
            print(f"[render] {png.relative_to(ROOT)}", flush=True)


# ---------------------------------------------------------------------------------------- data
def fmt_int(n: float) -> str:
    return f"{n:,.0f}"


def bench_stats() -> dict:
    tw_path, csg_path = newest("three_way_*.json"), newest("csg_vs_sculta_*.json")
    can_path = newest("canonical_three_way_*.json")
    tw, csg, can = json.loads(tw_path.read_text()), json.loads(csg_path.read_text()), json.loads(can_path.read_text())
    arms, res = tw["arms"], tw["results"]

    def per_arm(arm: str) -> dict:
        rows = [r for r in res if r["arm"] == arm]
        return {
            "version": arms[arm]["version"],
            "passed": sum(1 for r in rows if r["passed"]),
            "tasks": len(rows),
            "tokens": sum(r["script_tokens"] for r in rows),
            "sliced": sum(1 for r in rows if (r.get("slice") or {}).get("ok")),
            "cold_ms": arms[arm]["cold_start_ms"],
            # median over tasks of each task's median wall time (3 runs, process start included):
            # steadier than one first launch, which swings with disk cache and host load
            "task_ms": statistics.median(r["wall_ms_median"] for r in rows) if rows else None,
            "install_mb": arms[arm]["install_bytes"] / 1e6,
            "colour_ok": sum(1 for r in rows if (r.get("colour") or {}).get("ok")),
            "colour_tasks": sum(1 for r in rows if r.get("colour")),
        }

    def canon(arm: str) -> dict:
        rows = [r for r in can["results"] if r["arm"] == arm]
        walls = sorted(r["wall_ms_median"] for r in rows)
        mid = len(walls) // 2
        return {
            "passed": sum(1 for r in rows if r["passed"]),
            "tasks": len(rows),
            "median_ms": (walls[mid] if len(walls) % 2 else (walls[mid - 1] + walls[mid]) / 2) if walls else None,
            "tokens": sum(r["script_tokens"] for r in rows),
        }

    cs, sc, bl = per_arm("codesculpt"), per_arm("sculta"), per_arm("blender")
    tok = {(r["task"], r["arm"]): r["script_tokens"] for r in res}
    p100 = csg["plate100_batch"]
    speed = p100["base"]["ms"] / p100["new"]["ms"]
    tw_src = "bench/results/" + tw_path.with_suffix(".md").name
    csg_src = "bench/results/" + csg_path.with_suffix(".md").name
    can_src = "bench/results/" + can_path.with_suffix(".md").name
    approx = "≈" if "estimate" in tw["token_method"] else ""
    return {
        "date": tw["date"],
        "token_method": tw["token_method"],
        "approx": approx,
        "load_avg": (tw.get("load_avg_1_5_15") or [None])[0],
        "arms": {"codesculpt": cs, "sculta": sc, "blender": bl},
        "canonical": {"date": can["date"], "token_method": can["token_method"],
                      "arms": {a: canon(a) for a in ("codesculpt", "sculta", "blender")}},
        "nametag_tokens": {a: tok[("name_tag", a)] for a in ("codesculpt", "sculta", "blender")},
        "plate100": {"new_ms": p100["new"]["ms"], "base_ms": p100["base"]["ms"], "speedup": speed},
        "sources": {"three_way": tw_src, "csg": csg_src, "canonical": can_src},
        "tiles": [
            {"value": ratio(bl["tokens"] / cs["tokens"]), "label": "fewer tokens",
             "sub": f"{approx}{cs['tokens']} vs Blender bpy {approx}{fmt_int(bl['tokens'])}", "color": "gold", "src": tw_src},
            {"value": ratio(bl["task_ms"] / cs["task_ms"]), "label": "faster",
             "sub": f"{cs['task_ms']:.0f} ms vs {fmt_int(bl['task_ms'])} ms per task", "color": "teal", "src": tw_src},
            {"value": ratio(bl["install_mb"] / cs["install_mb"]), "label": "smaller",
             "sub": f"{cs['install_mb']:.1f} MB vs Blender {fmt_int(bl['install_mb'])} MB", "color": "magenta", "src": tw_src},
            {"value": f"{cs['passed']}/{cs['tasks']}", "label": "maker tasks pass",
             "sub": f"all {cs['sliced']} slice in OrcaSlicer", "color": "orange", "src": tw_src},
            {"value": f"{speed:.0f}×", "label": "faster booleans",
             "sub": f"100 holes, vs Sculta {sc['version'].split()[1]}", "color": "sky", "src": csg_src},
        ],
    }


def ratio(r: float) -> str:
    """The rounded factor the README and the website quote: 14.2 -> 14×, 101.7 -> 100×, 208 -> 200×."""
    return f"{r:.0f}×" if r < 20 else f"{round(r, -1) if r < 150 else round(r, -2):.0f}×"


def bench_scripts(task_var: str = "NAME_TAG") -> dict:
    """Line counts of one task's reference solutions in bench/maker_tasks.py (read with ast, no imports)."""
    import ast

    tree = ast.parse((ROOT / "bench" / "maker_tasks.py").read_text())
    consts = {}
    sols = None
    for node in tree.body:
        if isinstance(node, ast.Assign) and isinstance(node.targets[0], ast.Name):
            name = node.targets[0].id
            if isinstance(node.value, ast.Constant) and isinstance(node.value.value, str):
                consts[name] = node.value.value
            if name == task_var and isinstance(node.value, ast.Call):
                sols = next(k.value for k in node.value.keywords if k.arg == "solutions")

    def text(v: ast.AST) -> str:
        if isinstance(v, ast.Constant):
            return v.value
        if isinstance(v, ast.Name):
            return consts[v.id]
        if isinstance(v, ast.BinOp):
            return text(v.left) + text(v.right)
        raise ValueError(ast.dump(v))

    helpers = consts["BPY_HELPERS"].strip()
    out = {}
    for k, v in zip(sols.keys, sols.values):
        src = text(v)
        own = src.replace(consts["BPY_HELPERS"], "") if k.value == "blender" else src
        out[k.value] = {"lines": len(src.strip().splitlines()), "task_lines": len(own.strip().splitlines()),
                        "helper_lines": len(helpers.splitlines()) if own != src else 0}
    return out


def banner_run(exe: Path) -> dict:
    """Run the banner command for real in a scratch folder and keep its output."""
    with tempfile.TemporaryDirectory() as tmp:
        shutil.copy(ROOT / BANNER_SCRIPT, Path(tmp) / "nametag.sculpt")
        r = run([str(exe), *BANNER_CMD], cwd=tmp)
    if r.returncode != 0:
        sys.exit(f"banner command failed:\n{r.stdout}{r.stderr}")
    return {"cmd": "codesculpt " + " ".join(BANNER_CMD), "out": r.stdout.strip().splitlines()}


def do_data(exe: Path, checks: dict, allow_estimate: bool = False) -> None:
    src = (ROOT / BANNER_SCRIPT).read_text()
    tokens, exact = count_tokens(src, allow_estimate)
    code_lines = [l for l in src.rstrip("\n").split("\n")]
    stats = bench_stats()
    cards = []
    for cid, script, label, what in CARDS:
        c = checks[cid]
        s = c.get("slice") or {}
        badges = []
        if c["watertight"]:
            badges.append({"text": "WT ok", "kind": "ok"})
        if c["print_ok"]:
            badges.append({"text": c["print"].replace(": ok", " ok"), "kind": "ok"})
        slice_text = None
        if s.get("ok"):  # whole minutes: 25m19s -> 25m, 1h33m stays
            t = re.sub(r"m\d+s$", "m", s["time"])
            slice_text = f"{t} · {s['grams']:.1f} g"
        cards.append({"id": cid, "label": label, "what": what, "script": script, "badges": badges, "slice": slice_text,
                      "filaments": s.get("filaments"), "print": c["print"]})
    data = {
        "version": run([str(exe), "version"]).stdout.strip(),
        "stats": stats,
        "script": {"file": BANNER_SCRIPT, "name": Path(BANNER_SCRIPT).name, "lines": code_lines,
                   "tokens": tokens, "tokens_exact": exact},
        "run": banner_run(exe),
        "cards": cards,
        "nametag_scripts": bench_scripts("NAME_TAG"),
    }
    js = "// Generated by assets/brand/build.py from real runs; do not edit by hand.\nwindow.BANNER = " + \
        json.dumps(data, indent=1, ensure_ascii=False) + ";\n"
    (HERE / "banner.data.js").write_text(js)
    print("[data] assets/brand/banner.data.js", flush=True)


# ---------------------------------------------------------------------------------------- shots
def shoot(chrome: str, query: str, out: Path, size: tuple[int, int]) -> None:
    url = (HERE / "banner.html").as_uri() + query
    r = run([chrome, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=1",
             "--allow-file-access-from-files", "--virtual-time-budget=4000",
             f"--window-size={size[0]},{size[1]}", f"--screenshot={out}", url], timeout=120)
    if not out.exists():
        sys.exit(f"chrome screenshot failed for {query}:\n{r.stderr[-800:]}")
    print(f"[shot] {out.relative_to(ROOT)} ({out.stat().st_size // 1024} KB)", flush=True)


def do_shots() -> None:
    chrome = chrome_bin()
    assets = ROOT / "assets"
    shoot(chrome, "?theme=dark", assets / "banner-dark.png", (2400, 1350))
    shoot(chrome, "?theme=light", assets / "banner-light.png", (2400, 1350))
    shoot(chrome, "?theme=dark&layout=card", assets / "social-card.png", (1280, 640))


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--only", choices=["checks", "renders", "data", "shots"])
    ap.add_argument("--skip-renders", action="store_true")
    ap.add_argument("--no-slice", action="store_true", help="skip OrcaSlicer (no time/grams badges)")
    ap.add_argument("--spp", type=int, default=128)
    ap.add_argument("--allow-token-estimate", action="store_true", help="bytes/4 for the banner script without tiktoken")
    a = ap.parse_args()
    steps = [a.only] if a.only else ["checks", "renders", "data", "shots"]
    if a.skip_renders and "renders" in steps:
        steps.remove("renders")
    exe = codesculpt_bin() if set(steps) - {"shots"} else None
    checks = None
    if "checks" in steps:
        checks = do_checks(exe, not a.no_slice)
    if "renders" in steps:
        do_renders(exe, a.spp)
    if "data" in steps:
        do_data(exe, checks or json.loads((RENDERS / "checks.json").read_text()), a.allow_token_estimate)
    if "shots" in steps:
        do_shots()
    return 0


if __name__ == "__main__":
    sys.exit(main())
