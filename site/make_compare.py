#!/usr/bin/env python3
"""Build the data behind the Compare page (site/compare.html): site/compare.data.json, plus small
studio renders of the print-check parts in assets/compare/<id>-<light|dark>.webp.

Nothing on the page is typed in by hand: every number comes from a file this script reads or from a
command it runs, and the JSON records which.

Reads (no network):
  bench/maker_tasks.py, bench/tasks.py     task prompts and every arm's reference script (parsed, not run)
  bench/results/three_way_<date>.json      maker benchmark: CodeSculpt vs Sculta 0.4.6 vs Blender
  bench/results/canonical_three_way_<date>.json   the 12 canonical upstream tasks, same three arms
  bench/results/csg_vs_sculta_<date>.json  boolean timings against Sculta 0.4.6
Runs the codesculpt binary on examples/print-check/*.sculpt:
  eval --strict --terse --print [PRINTER[/MATERIAL]]   the PRINT line of every test part
  eval --scene --out x.studio.png --bg light|dark      the renders (cwebp turns them into WebP)
  slice --slicer orca                                  one sliced plate (OrcaSlicer only, never Bambu Studio)
  the script-to-print pipeline on the two-colour name tag, and the runs behind the "Limits" section.

Usage:
  cargo build --release
  python3 site/make_compare.py                 # about a minute: checks, renders, slice
  python3 site/make_compare.py --no-render     # keep assets/compare/*.webp, rerun everything else
  python3 site/build.py                        # then rebuild the site
Env: CODESCULPT_BIN (default target/release/codesculpt), CWEBP (default: cwebp on PATH).
"""
from __future__ import annotations

import argparse
import ast
import datetime as dt
import importlib.util
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
RESULTS = ROOT / "bench" / "results"
PARTS = "examples/print-check"
RENDERS = ROOT / "assets" / "compare"
OUT = HERE / "compare.data.json"
ARMS = ("codesculpt", "sculta", "blender")

# The print-check plates, in page order: (id, title, script, what it shows, expected verdict).
PLATES = [
    ("thin-wall", "0.3 mm thin wall", "thin-wall.sculpt", "A cup shelled to 0.3 mm: under two perimeters of a 0.4 mm nozzle.", "flag"),
    ("floating-island", "Floating island", "floating-island.sculpt", "A block that starts 8 mm above the plate it belongs to.", "flag"),
    ("steep-overhang", "Steep overhang", "steep-overhang.sculpt", "A mushroom cap that flares out at 69° from vertical.", "flag"),
    ("long-bridge", "Long bridge", "long-bridge.sculpt", "A gate whose top spans 40 mm with nothing under it.", "flag"),
    ("oversized", "Too big for the A1 bed", "oversized.sculpt", "A 300 mm shelf on a 256 mm bed.", "flag"),
    ("no-units", "Script without units()", "no-units.sculpt", "No units() line, so 1.0 means 1 metre: the line starts with the fix.", "flag"),
    ("engraved-digits", "Engraved digits \"60 90\"", "engraved-digits.sculpt", "The cusps inside an engraved 6 and 9 are knife edges, not thin walls.", "pass"),
    ("peg-fit", "Peg and hole, fit(\"snug\")", "peg-fit.sculpt", "The hole is sized with the measured snug clearance; an assert checks the gap.", "pass"),
    ("name-tag", "Two-colour name tag", "name-tag-2colour.sculpt", "Black tag, white letters, one group: two filament slots.", "pass"),
]
PROFILE_PLATE = ("flared-dish", "One part, six printers", "flared-dish.sculpt",
                 "A 172 mm dish with walls at 62° from vertical, checked for six printer and material profiles.")
PROFILES = ["a1/pla", "a1_mini/pla", "p1s/petg", "mk4s/pla", "form_4", "fuse_1p"]
SLICE_PART = "name-tag-2colour.sculpt"
LIMIT_ISLANDS = "limit-two-islands.sculpt"
LIMIT_LOFT = "limit-twisted-loft.sculpt"
ISLAND_RUNS = 10


def rel(p: Path) -> str:
    return p.resolve().relative_to(ROOT).as_posix()


def newest(prefix: str, date: str | None) -> Path:
    if date:
        p = RESULTS / f"{prefix}_{date}.json"
        if not p.exists():
            sys.exit(f"missing {rel(p)}")
        return p
    files = sorted(f for f in RESULTS.glob(f"{prefix}_20*.json") if re.fullmatch(rf"{prefix}_\d{{4}}-\d\d-\d\d\.json", f.name))
    if not files:
        sys.exit(f"no bench/results/{prefix}_<date>.json")
    return files[-1]


def nlines(code: str) -> int:
    return len(code.strip().splitlines())


# ============================================================================== reference scripts
def maker_tasks() -> tuple[list[dict], str]:
    """The 7 maker tasks from bench/maker_tasks.py, read with ast (that module needs numpy/trimesh to import)."""
    src = (ROOT / "bench/maker_tasks.py").read_text(encoding="utf-8")
    tree = ast.parse(src)
    consts: dict[str, str] = {"LOGO_SVG": (ROOT / "bench/maker_assets/logo.svg").read_text(encoding="utf-8")}
    for node in tree.body:
        if isinstance(node, ast.Assign) and isinstance(node.targets[0], ast.Name):
            v = node.value
            if isinstance(v, ast.Constant) and isinstance(v.value, str):
                consts[node.targets[0].id] = v.value

    def text(v: ast.AST) -> str:
        if isinstance(v, ast.Constant):
            return v.value
        if isinstance(v, ast.Name):
            return consts[v.id]
        if isinstance(v, ast.BinOp) and isinstance(v.op, ast.Add):
            return text(v.left) + text(v.right)
        raise ValueError(f"bench/maker_tasks.py: cannot read {ast.dump(v)[:80]}")

    # COMMON_RULES is two adjacent literals, which the parser joins into one Constant
    order: list[str] = []
    tasks = {}
    for node in tree.body:
        if not (isinstance(node, ast.Assign) and isinstance(node.targets[0], ast.Name)):
            continue
        name, v = node.targets[0].id, node.value
        if isinstance(v, ast.Call) and getattr(v.func, "id", "") == "MakerTask":
            kw = {k.arg: k.value for k in v.keywords}
            sols = {ast.literal_eval(k): text(s) for k, s in zip(kw["solutions"].keys, kw["solutions"].values)}
            tasks[name] = {"id": ast.literal_eval(kw["id"]), "title": ast.literal_eval(kw["title"]),
                           "prompt": text(kw["prompt"]).replace("{ASSETS}/", ""), "solutions": sols,
                           "assets": ast.literal_eval(kw["assets"]) if "assets" in kw else [],
                           "filaments": ast.literal_eval(kw["filaments"]) if "filaments" in kw else 1}

    for node in tree.body:  # MAKER_TASKS: List[MakerTask] = [...] is an annotated assignment
        if isinstance(node, ast.AnnAssign) and getattr(node.target, "id", "") == "MAKER_TASKS":
            order = [e.id for e in node.value.elts]
    if len(order) != len(tasks):
        sys.exit(f"bench/maker_tasks.py: MAKER_TASKS lists {len(order)} of {len(tasks)} tasks")
    helpers = consts["BPY_HELPERS"]
    out = []
    for name in order:
        t = tasks[name]
        bpy = t["solutions"]["blender"]
        t["blender_helper"] = bpy.startswith(helpers)
        out.append(t)
    return out, helpers


def canonical_tasks() -> tuple[list[dict], str]:
    spec = importlib.util.spec_from_file_location("bench_tasks", ROOT / "bench/tasks.py")  # standard library only
    mod = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = mod  # @dataclass looks its module up there
    spec.loader.exec_module(mod)
    out = []
    for t in mod.TASKS:
        out.append({"id": t.id, "title": t.title, "category": t.category, "prompt": t.prompt,
                    "pipe": mod.PIPE_SOLUTIONS[t.id] + "\n", "bpy_task": t.ref_bpy})
    return out, mod.HEADER_BPY.lstrip("\n")


# ============================================================================== benchmark numbers
def arm_record(r: dict | None) -> dict | None:
    if r is None:
        return None
    rec = {"passed": bool(r.get("passed")), "ms": r.get("wall_ms_median"), "runs_ms": r.get("wall_ms_all", []),
           "rss_mb": r.get("peak_rss_mb"), "tokens": r.get("script_tokens"), "helper_tokens": r.get("helper_tokens", 0)}
    if "checks_total" in r:
        rec["checks"] = f'{r.get("checks_passed")}/{r.get("checks_total")}'
        rec["failed"] = [f'{c["name"]}={c["value"]} (expected {c["expect"]})' for c in r.get("failed_checks") or []]
    if "fail_reasons" in r:
        rec["failed"] = list(r.get("fail_reasons") or [])
        rec["iou"] = r.get("iou")
    if r.get("slice"):
        s = r["slice"]
        rec["slice"] = {"ok": bool(s.get("ok")), "time": s.get("time"), "grams": s.get("grams")}
    c = r.get("colour")
    if c and c.get("filaments_expected", 1) > 1:
        if c.get("project") is None:
            rec["colour"] = {"ok": None, "note": c.get("note", "")}
        else:
            rec["colour"] = {"ok": bool(c.get("ok")), "project": c.get("project"), "changes": c.get("colour_changes"),
                             "part_slot": c.get("part_slot")}
    if r.get("error"):
        rec["error"] = str(r["error"])[:200]
    return rec


def median(xs):
    xs = [x for x in xs if x is not None]
    return round(statistics.median(xs), 1) if xs else None


def headline(maker: dict, canon: dict, csg: dict, src: dict) -> list[dict]:
    """The headline metrics, each with its values per arm and where they come from."""
    res, arms = maker["results"], maker["arms"]
    by = {a: [r for r in res if r["arm"] == a] for a in ARMS}
    rep = maker.get("repeat")
    base = {"sculta": arms["sculta"]["version"] + (f' (commit {arms["sculta"]["commit"]})' if arms["sculta"].get("commit") else ""),
            "blender": arms["blender"]["version"]}
    host = f'{maker["host"]}, {maker.get("power", "")}, load average {maker["load_avg_1_5_15"][0]} at the start'
    m = []

    def vals(f):
        return {a: f(a) for a in ARMS}

    tok = vals(lambda a: sum(r["script_tokens"] for r in by[a]))
    helper = vals(lambda a: sum(r.get("helper_tokens", 0) for r in by[a]))
    m.append({"id": "tokens", "label": "Script tokens, 7 maker tasks", "unit": "tokens", "better": "lower",
              "values": tok, "notes": {"blender": f'{helper["blender"]:,} of them in the pasted bpy helper module'},
              "baseline": base, "spread": "none: an exact count of each reference script as written",
              "runs": f'one count per script ({maker["token_method"]})', "src": src["maker_md"], "json": src["maker"]})

    per = vals(lambda a: [r["wall_ms_median"] for r in by[a]])
    cold = ", ".join(f'{a} {arms[a]["cold_start_ms"]:g} ms' for a in ARMS)
    allruns = vals(lambda a: [w for r in by[a] for w in r.get("wall_ms_all", [])])
    m.append({"id": "time", "label": "Median time per maker task", "unit": "ms", "better": "lower", "log": True,
              "values": vals(lambda a: median(per[a])),
              "notes": vals(lambda a: f'per-task medians {min(per[a]):g}–{max(per[a]):g} ms · cold start {arms[a]["cold_start_ms"]:g} ms'),
              "baseline": base,
              "spread": "; ".join(f'{a}: single runs {min(allruns[a]):g}–{max(allruns[a]):g} ms' for a in ARMS),
              "runs": f'{rep} per task and arm ({rep * len(by["codesculpt"])} per arm), wall clock including process start; '
                      f'cold start {cold}',
              "host": host, "src": src["maker_md"], "json": src["maker"]})

    m.append({"id": "install", "label": "Install size", "unit": "MB", "better": "lower", "log": True,
              "values": vals(lambda a: round(arms[a]["install_bytes"] / 1e6, 1)), "baseline": base,
              "spread": "none: one measurement of the files installed", "runs": "1",
              "notes": {}, "src": src["maker_md"], "json": src["maker"]})

    m.append({"id": "pass", "label": "Maker tasks passed", "unit": "of 7", "better": "higher", "frac": True,
              "values": vals(lambda a: sum(1 for r in by[a] if r.get("passed"))), "total": len(by["codesculpt"]),
              "notes": {"sculta": "; ".join(f'{r["task"]}: ' + ", ".join(f'{c["name"]}={c["value"]}' for c in r.get("failed_checks") or [])
                                          for r in by["sculta"] if not r.get("passed"))},
              "baseline": base, "spread": "pass or fail per task (dimensions within 0.1 mm, watertight, fit, colours, IoU)",
              "runs": "the last of the timing runs is checked", "src": src["maker_md"], "json": src["maker"]})

    m.append({"id": "sliced", "label": "Sliced in OrcaSlicer", "unit": "of 7", "better": "higher", "frac": True,
              "values": vals(lambda a: sum(1 for r in by[a] if (r.get("slice") or {}).get("ok"))), "total": len(by["codesculpt"]),
              "notes": {}, "baseline": base, "spread": "ok or not per task (Bambu Lab A1, 0.20 mm, PLA)",
              "runs": "1 slice per task and arm", "src": src["maker_md"], "json": src["maker"]})

    col = vals(lambda a: [r for r in by[a] if (r.get("colour") or {}).get("filaments_expected", 1) > 1])
    m.append({"id": "colour", "label": "Multi-colour tasks with every part on its own filament slot", "unit": "of 3",
              "better": "higher", "frac": True,
              "values": {a: (None if all((r.get("colour") or {}).get("project") is None for r in col[a])
                             else sum(1 for r in col[a] if r["colour"].get("ok"))) for a in ARMS},
              "total": len(col["codesculpt"]),
              "notes": {"sculta": "its .3mf puts every part on slot 1 (no colour changes)",
                        "blender": "n/a: stock Blender has no 3MF exporter"},
              "baseline": base, "spread": "pass or fail per task: the arm's own project file is sliced and its slots checked",
              "runs": "1 slice per task and arm", "src": src["maker_md"], "json": src["maker"]})

    cres, carms = canon["results"], canon["arms"]
    cby = {a: [r for r in cres if r["arm"] == a] for a in ARMS}
    m.append({"id": "canonical", "label": "Canonical 12 tasks: median time per task", "unit": "ms", "better": "lower", "log": True,
              "values": {a: median([r["wall_ms_median"] for r in cby[a]]) for a in ARMS},
              "notes": {a: f'{sum(1 for r in cby[a] if r.get("passed"))}/{len(cby[a])} pass, '
                           f'{sum(r["script_tokens"] for r in cby[a]):,} tokens' for a in ARMS},
              "baseline": {"sculta": carms["sculta"]["version"], "blender": carms["blender"]["version"]},
              "spread": "; ".join(f'{a}: per-task medians {min(r["wall_ms_median"] for r in cby[a]):g}–{max(r["wall_ms_median"] for r in cby[a]):g} ms' for a in ARMS),
              "runs": f'{canon.get("repeat")} per task and arm, wall clock including process start; CodeSculpt and Sculta run the same upstream Pipe scripts',
              "host": f'{canon["host"]}, {canon.get("power", "")}, load average {canon["load_avg_1_5_15"][0]} at the start',
              "src": src["canonical_md"], "json": src["canonical"]})

    p = csg["plate100_batch"]
    tot_new = sum(w["new"]["ms"] for w in csg.values())
    tot_base = sum(w["base"]["ms"] for w in csg.values())
    m.append({"id": "booleans", "label": "100-hole plate (booleans), in-process eval", "unit": "ms", "better": "lower",
              "values": {"codesculpt": round(p["new"]["ms"], 1), "sculta": round(p["base"]["ms"], 1)},
              "notes": {"codesculpt": f'{p["base"]["ms"] / p["new"]["ms"]:.1f}× faster, same genus ({p["new"]["genus"]}) and volume'},
              "baseline": {"sculta": "Sculta 0.4.6 at the fork commit ef4024e"},
              "spread": "not recorded: the JSON keeps the median only",
              "runs": f'median of 5 (the .md gives the command, --reps 5); all {len(csg)} workloads: '
                      f'{tot_base:.1f} ms -> {tot_new:.1f} ms',
              "src": src["csg_md"], "json": src["csg"]})
    return m


def bench(date: str | None) -> dict:
    fm, fc, fx = newest("three_way", date), newest("canonical_three_way", date), newest("csg_vs_sculta", date)
    maker, canon, csg = (json.loads(f.read_text()) for f in (fm, fc, fx))
    src = {"maker": rel(fm), "maker_md": rel(fm.with_suffix(".md")), "canonical": rel(fc), "canonical_md": rel(fc.with_suffix(".md")),
           "csg": rel(fx), "csg_md": rel(fx.with_suffix(".md")), "maker_py": "bench/maker_tasks.py", "canonical_py": "bench/tasks.py",
           "maker_runner": "bench/three_way.py", "canonical_runner": "bench/canonical_three_way.py", "csg_runner": "bench/csg_bench.py"}
    for k, v in src.items():
        if not (ROOT / v).exists():
            sys.exit(f"missing source {v}")

    mk, helpers = maker_tasks()
    ck, header = canonical_tasks()
    idx = {(r["task"], r["arm"]): r for r in maker["results"]}
    cidx = {(r["task"], r["arm"]): r for r in canon["results"]}
    tasks = []
    for t in mk:
        arms = {}
        for a in ARMS:
            code = t["solutions"][a]
            rec = arm_record(idx.get((t["id"], a)))
            if a == "blender" and t["blender_helper"]:
                own = code[len(helpers):]
                rec.update(code=own.lstrip("\n"), lines=nlines(own), helper=True, helper_lines=nlines(helpers))
            else:
                rec.update(code=code, lines=nlines(code), helper=False)
            arms[a] = rec
        tasks.append({"id": t["id"], "suite": "maker", "title": t["title"], "prompt": t["prompt"], "assets": t["assets"],
                      "filaments": t["filaments"], "arms": arms})
    for t in ck:
        arms = {}
        for a in ARMS:
            rec = arm_record(cidx.get((t["id"], a)))
            if a == "blender":
                rec.update(code=t["bpy_task"].lstrip("\n"), lines=nlines(t["bpy_task"]), helper=True, helper_lines=nlines(header))
            else:
                rec.update(code=t["pipe"], lines=nlines(t["pipe"]), helper=False)
            arms[a] = rec
        tasks.append({"id": t["id"], "suite": "canonical", "title": t["title"], "category": t["category"],
                      "prompt": t["prompt"], "assets": [], "filaments": 1, "arms": arms})
    a = maker["arms"]
    return {
        "sources": src,
        "maker": {"date": maker["date"], "host": maker["host"], "power": maker.get("power"), "load_avg": maker["load_avg_1_5_15"],
                  "repeat": maker.get("repeat"), "token_method": maker["token_method"], "slicer": maker.get("slicer"),
                  "versions": {k: a[k]["version"] for k in ARMS}, "sculta_commit": a["sculta"].get("commit")},
        "canonical": {"date": canon["date"], "host": canon["host"], "power": canon.get("power"), "load_avg": canon["load_avg_1_5_15"],
                      "repeat": canon.get("repeat"), "suite": canon.get("suite")},
        "helpers": {"maker": {"code": helpers, "lines": nlines(helpers)}, "canonical": {"code": header, "lines": nlines(header)}},
        "tasks": tasks,
        "headline": headline(maker, canon, csg, src),
    }


# ============================================================================== running the binary
class Runner:
    def __init__(self, exe: Path):
        self.exe = exe

    def run(self, args: list[str], cwd: Path, env: dict | None = None, timeout: int = 300) -> tuple[int, str, str, float]:
        t0 = time.perf_counter()
        r = subprocess.run([str(self.exe), *args], cwd=cwd, capture_output=True, text=True, timeout=timeout,
                           env=dict(os.environ, **(env or {})))
        return r.returncode, r.stdout, r.stderr, time.perf_counter() - t0


def print_line(out: str) -> str:
    for l in out.splitlines():
        if l.startswith("PRINT "):
            return l
    return ""


def verdict(line: str) -> str:
    body = line.split(": ", 1)[1] if ": " in line else ""
    return "pass" if body == "ok" or body.startswith("ok;") else "flag"


def measured(pid: str, out: str, line: str) -> str:
    """The measured value a plate is about, read from the real output."""
    pats = {
        "thin-wall": (r"wall ([\d.]+) < ([\d.]+) mm", "wall {0} mm, needs {1} mm"),
        "floating-island": (r"(\d+) floating islands? from z=([\d.]+)", "{0} islands reported from z = {1} mm"),
        "steep-overhang": (r"overhang (\d+)° (\d+) mm²", "overhang {0}° over {1} mm²"),
        "long-bridge": (r"bridge ([\d.]+) mm > ([\d.]+)", "bridge {0} mm, limit {1} mm"),
        "oversized": (r"(\d+x\d+x\d+) mm does not fit (\d+x\d+x\d+)", "{0} mm on a {1} mm bed"),
        "no-units": (r"(\d+x\d+x\d+) mm does not fit", "read as {0} mm: the fix comes first"),
        "peg-fit": (r"min_dist=([\d.]+)", "clearance {0} mm per side"),
        "engraved-digits": (r"PRINT \S+: (ok)", "no thin-wall issue"),
        "name-tag": (r"bambu slots: (.+)$", "slots {0}"),
    }
    rx, fmt = pats[pid]
    m = re.search(rx, out, re.M)
    return fmt.format(*m.groups()) if m else ""


def render(run: Runner, script: Path, pid: str, cwebp: str, tmp: Path, spp: int, size: str, quality: int) -> dict:
    out = {}
    RENDERS.mkdir(parents=True, exist_ok=True)
    for bg in ("light", "dark"):
        png = tmp / f"{pid}-{bg}.studio.png"
        code, so, se, _ = run.run(["eval", "--strict", "--terse", "--scene", "--spp", str(spp), "--bg", bg, "--out", str(png),
                                   str(script)], ROOT, env={"CODESCULPT_STUDIO_SIZE": size})
        if code != 0 or not png.exists():
            sys.exit(f"render failed for {rel(script)} ({bg}):\n{so}{se}")
        webp = RENDERS / f"{pid}-{bg}.webp"
        r = subprocess.run([cwebp, "-quiet", "-q", str(quality), "-m", "6", "-metadata", "none", str(png), "-o", str(webp)],
                           capture_output=True, text=True)
        png.unlink(missing_ok=True)
        if r.returncode != 0:
            sys.exit(f"cwebp failed for {png.name}:\n{r.stderr}")
        out[bg] = rel(webp)
        print(f"[render] {rel(webp)} ({webp.stat().st_size // 1024} KB)", flush=True)
    return out


def plates(run: Runner, cwebp: str | None, do_render: bool, a) -> dict:
    res = []
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        for pid, title, fname, what, expect in PLATES:
            script = ROOT / PARTS / fname
            args = ["eval", "--strict", "--terse", "--print", fname]
            if pid == "name-tag":
                args = ["eval", "--strict", "--terse", "--scene", "--print", "--out", "tag.bambu.3mf", fname]
                shutil.copy2(script, tmp / fname)
                code, so, se, _ = run.run(args, tmp)
                (tmp / "tag.bambu.3mf").unlink(missing_ok=True)
            else:
                code, so, se, _ = run.run(args, ROOT / PARTS)
            out = (se.strip() + "\n" + so.strip()).strip() if pid == "name-tag" else so.strip()
            line = print_line(so)
            if not line:
                sys.exit(f"{fname}: no PRINT line (exit {code}):\n{so}{se}")
            v = verdict(line)
            if v != expect:
                print(f"WARN: {fname}: expected {expect}, got {v}: {line}", file=sys.stderr)
            rec = {"id": pid, "title": title, "what": what, "script": f"{PARTS}/{fname}",
                   "code": script.read_text(encoding="utf-8"), "cmd": "codesculpt " + " ".join(args),
                   "exit": code, "output": out, "print": line, "verdict": v, "measured": measured(pid, out, line)}
            rec["renders"] = render(run, script, pid, cwebp, tmp, a.spp, a.size, a.quality) if do_render else \
                {bg: f"assets/compare/{pid}-{bg}.webp" for bg in ("light", "dark")}
            res.append(rec)
            print(f"[plate] {pid}: {line}", flush=True)

        pid, title, fname, what = PROFILE_PLATE
        script = ROOT / PARTS / fname
        lines = []
        for prof in PROFILES:
            code, so, se, _ = run.run(["eval", "--strict", "--terse", "--print", prof, fname], ROOT / PARTS)
            line = print_line(so)
            if not line:
                sys.exit(f"{fname} --print {prof}: no PRINT line:\n{so}{se}")
            lines.append({"profile": prof, "cmd": f"codesculpt eval --strict --terse --print {prof} {fname}",
                          "print": line, "verdict": verdict(line)})
        prof = {"id": pid, "title": title, "what": what, "script": f"{PARTS}/{fname}", "code": script.read_text(encoding="utf-8"),
                "checks": lines,
                "renders": render(run, script, pid, cwebp, tmp, a.spp, a.size, a.quality) if do_render else
                {bg: f"assets/compare/{pid}-{bg}.webp" for bg in ("light", "dark")}}
        print(f"[plate] {pid}: {len(lines)} profiles", flush=True)
    return {"plates": res, "profiles": prof}


def scrub(text: str, folder: Path) -> str:
    for p in sorted({str(folder), str(folder.resolve())}, key=len, reverse=True):  # /private/var/... before /var/...
        text = text.replace(p + os.sep, "").replace(p, ".")
    return text


def slice_and_pipeline(run: Runner) -> dict:
    """The script-to-print walk-through on the two-colour name tag, and the sliced plate."""
    src = ROOT / PARTS / SLICE_PART
    stages = {}
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        shutil.copy2(src, tmp / "tag.sculpt")
        code = src.read_text(encoding="utf-8")
        stages["script"] = {"cmd": "", "lines": [l for l in code.splitlines()], "n_lines": nlines(code), "bytes": len(code.encode())}

        c, so, se, _ = run.run(["eval", "--strict", "tag.sculpt"], tmp)
        out = [l for l in so.splitlines() if not l.startswith("  tags:")]
        stages["eval"] = {"cmd": "codesculpt eval --strict tag.sculpt", "exit": c, "out": out}

        c, so, se, _ = run.run(["eval", "--strict", "--terse", "--print", "tag.sculpt"], tmp)
        stages["check"] = {"cmd": "codesculpt eval --strict --terse --print tag.sculpt", "exit": c, "out": [print_line(so)]}

        outs = ["tag.bambu.3mf", "tag.3mf", "tag.glb", "tag.step", "tag.html", "tag.studio.png"]
        args = ["eval", "--strict", "--terse", "--scene"] + [x for o in outs for x in ("--out", o)] + ["tag.sculpt"]
        c, so, se, _ = run.run(args, tmp)
        files = []
        for o in outs:
            p = tmp / o
            if not p.exists():
                sys.exit(f"export did not write {o}:\n{so}{se}")
            files.append({"name": o, "bytes": p.stat().st_size})
            p.unlink()
        stages["export"] = {"cmd": "codesculpt " + " ".join(args), "exit": c,
                            "out": [l for l in se.splitlines() if l.startswith("NOTE")] + so.splitlines()[:1], "files": files}

        c, so, se, wall = run.run(["slice", "tag.sculpt", "--slicer", "orca", "--json"], tmp, timeout=600)
        if c != 0:
            sys.exit(f"slice failed (exit {c}); it needs OrcaSlicer:\n{so}{se}")
        js = json.loads(so)
        keep = ("ok", "slicer", "printer", "process", "filaments", "time", "time_s", "grams", "layers", "colour_changes",
                "flush_g", "plates", "summary", "warnings")
        sl = {k: js.get(k) for k in keep}
        sl["slots"] = js.get("slots", [])
        sl["wall_s"] = round(wall, 1)
        sl["cmd"] = "codesculpt slice tag.sculpt --slicer orca --json"

        c, so, se, wall2 = run.run(["slice", "tag.sculpt", "--slicer", "orca", "--out", "tag.gcode.3mf"], tmp, timeout=600)
        g = tmp / "tag.gcode.3mf"
        gsize = g.stat().st_size if g.exists() else 0
        g.unlink(missing_ok=True)
        stages["slice"] = {"cmd": "codesculpt slice tag.sculpt --slicer orca --out tag.gcode.3mf", "exit": c,
                           "out": [scrub(l, tmp) for l in (so + se).splitlines() if l.strip()], "gcode_bytes": gsize,
                           "wall_s": round(wall2, 1)}
    return {"pipeline": stages, "slice": sl, "script": f"{PARTS}/{SLICE_PART}"}


# The "Limits" section: what does not work yet, each with where it is written down or a run that shows it.
LIMITS = [
    {"id": "kernel", "title": "A mesh kernel, not constraint-based CAD",
     "text": "Parts are watertight triangle meshes in double precision. There are no sketch constraints and no feature "
             "history to edit, and curved surfaces are facets (segs= sets how many).",
     "evidence": ["docs/explanation/why-codesculpt.md:24"]},
    {"id": "step", "title": "STEP is exact only where the shape is",
     "text": "Planes, cylinders, cones, spheres and tori from tagged primitives and booleans become analytic STEP "
             "surfaces. Imported, deformed and other untagged meshes fall back to planar facets.",
     "evidence": ["docs/reference/language-and-formats.md:175"]},
    {"id": "platforms", "title": "Native builds for macOS and Linux only",
     "text": "On Windows, use the npm (WebAssembly) build or the Linux build in WSL. The WebAssembly build, which also "
             "runs this site's playground, has no slice, --print, view, from-blender or load(\"x.blend\").",
     "evidence": ["README.md:157-159"]},
    {"id": "blender", "title": "Reading .blend files needs Blender",
     "text": "load(\"x.blend\") and codesculpt from-blender run a local Blender (4.x or 5.x) headless; without one they stop "
             "with an error that says what was tried.",
     "evidence": ["docs/reference/cli.md:108", "docs/reference/cli.md:167"]},
    {"id": "islands", "title": "The floating-island height can change between runs",
     "text": "With two floating blocks, the PRINT line names one of their heights, and which one changes from run to "
             "run (the islands are collected in a hash map). It also counts each island twice: one floating block "
             "is reported as 2 islands. A fix is in progress.",
     "evidence": ["crates/codesculpt-print/src/dfm.rs:1327"], "run": "islands"},
    {"id": "loft", "title": "A coarse twisted loft can shell thinner than asked",
     "text": "shell(1.2) on a loft of three sections, each turned about 95° from the last, measures thinner than "
             "1.2 mm in the print check. More sections keep the wall.",
     "evidence": [], "run": "loft"},
]


def limits(run: Runner) -> dict:
    lines = []
    for _ in range(ISLAND_RUNS):
        _c, so, _se, _ = run.run(["eval", "--strict", "--terse", "--print", LIMIT_ISLANDS], ROOT / PARTS)
        lines.append(print_line(so))
    zs = [m.group(1) for l in lines for m in [re.search(r"floating islands? from z=([\d.]+)", l)] if m]
    counts = {z: zs.count(z) for z in sorted(set(zs), key=float)}
    _c, so, _se, _ = run.run(["eval", "--strict", "--terse", "--print", LIMIT_LOFT], ROOT / PARTS)
    for lim in LIMITS:
        for e in lim["evidence"]:
            f = e.split(":")[0]
            if not (ROOT / f).exists():
                sys.exit(f"limit {lim['id']}: missing evidence file {f}")
    return {
        "items": LIMITS,
        "islands": {"script": f"{PARTS}/{LIMIT_ISLANDS}", "cmd": f"codesculpt eval --strict --terse --print {LIMIT_ISLANDS}",
                    "runs": ISLAND_RUNS, "z_counts": counts, "distinct_lines": sorted(set(lines))},
        "loft": {"script": f"{PARTS}/{LIMIT_LOFT}", "cmd": f"codesculpt eval --strict --terse --print {LIMIT_LOFT}",
                 "print": print_line(so)},
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--date", help="benchmark date (default: the newest results)")
    ap.add_argument("--no-render", action="store_true", help="keep the existing assets/compare/*.webp")
    ap.add_argument("--size", default="480x360", help="render size WxH")
    ap.add_argument("--spp", type=int, default=48)
    ap.add_argument("--quality", type=int, default=78, help="cwebp -q")
    a = ap.parse_args()
    exe = Path(os.environ.get("CODESCULPT_BIN", ROOT / "target" / "release" / "codesculpt")).expanduser()
    if not exe.exists():
        sys.exit(f"codesculpt binary not found at {exe}: run `cargo build --release` or set CODESCULPT_BIN")
    cwebp = os.environ.get("CWEBP") or shutil.which("cwebp")
    if not a.no_render and not cwebp:
        sys.exit("cwebp not found (brew install webp, or apt install webp)")
    run = Runner(exe)
    version = subprocess.run([str(exe), "--version"], capture_output=True, text=True).stdout.strip()
    data = {"generated": dt.date.today().isoformat(), "binary": version,
            "made_by": "python3 site/make_compare.py", "parts_dir": PARTS}
    data.update(bench(a.date))
    data.update(plates(run, cwebp, not a.no_render, a))
    data.update(slice_and_pipeline(run))
    data["limits"] = limits(run)
    if a.no_render:
        missing = [p for pl in data["plates"] + [data["profiles"]] for p in pl["renders"].values() if not (ROOT / p).exists()]
        if missing:
            sys.exit(f"missing renders (run without --no-render): {', '.join(missing)}")
    OUT.write_text(json.dumps(data, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    size = sum(f.stat().st_size for f in RENDERS.glob("*.webp"))
    print(f"OK {rel(OUT)} ({OUT.stat().st_size // 1024} KB), {len(data['tasks'])} tasks, {len(data['plates'])} plates; "
          f"renders {size / 1e6:.2f} MB in {rel(RENDERS)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
