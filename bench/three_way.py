"""Offline three-way benchmark: CodeSculpt vs Sculta 0.4.6 vs Blender on the maker suite.

Runs the hand-written reference solution of every arm for every task in `bench/maker_tasks.py`
(no LLM, no network) and measures, per task and arm:

  success        script ran, produced a scene GLB and every task check passed (+ IoU gate)
  wall time      median of --repeat runs (subprocess wall clock, includes process start)
  cold start     first run of a one-box script in this harness process, and the median of 3
                 more runs (warm). A true cold start (empty OS file cache) needs root, so the
                 "cold" number is "first launch this session".
  peak RSS       ru_maxrss of the child (os.wait4)
  output size    bytes of the scene GLB the arm wrote
  script tokens  o200k_base via tiktoken when installed, otherwise bytes/4 (reported as
                 `token_method`)
  printability   `codesculpt slice parts.stl --slicer orca` on the produced parts (one STL in mm);
                 print time and grams come from OrcaSlicer. Bambu Studio is never used here.
  colour slots   multi-colour tasks only (`filaments` > 1): the arm's own multi-colour project file
                 (CodeSculpt `.bambu.3mf`, Sculta `.3mf`; stock Blender has no 3MF exporter) is
                 sliced with `codesculpt slice --slicer orca --json`; every part must sit on its own
                 filament slot, each slot must get the grams of its parts (each part sliced alone as
                 the expectation), colour changes must be present and named colours must match

Arms:
  codesculpt  target/release/codesculpt (CODESCULPT_BIN to override; built only if missing)
  sculta      upstream Sculta at fork commit ef4024e (SCULTA_BIN, or built once from SCULTA_REPO
              via `git archive` into a scratch cache: the Sculta working tree is never touched)
  blender     BLENDER_BIN, `blender` on PATH or /Applications/Blender.app (skipped if missing)

Usage (Python with numpy/scipy/trimesh/shapely/manifold3d, e.g. python3.13):
  python3.13 -I bench/three_way.py                       # all arms, all tasks, slice on
  python3.13 -I bench/three_way.py --arms codesculpt,sculta --tasks peg_joint --repeat 1 --no-slice
Writes bench/results/three_way_<date>.json and .md (meshes go to --work-dir, default a temp cache).
The 12 canonical upstream tasks (bench/tasks.py) run through the sibling bench/canonical_three_way.py.
"""
from __future__ import annotations

import argparse
import datetime as _dt
import json
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import zipfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple

BENCH_DIR = Path(__file__).resolve().parent
if str(BENCH_DIR) not in sys.path:
    sys.path.insert(0, str(BENCH_DIR))

import maker_tasks as mt  # noqa: E402  (bootstraps the optional pylib path)
import trimesh  # noqa: E402

ROOT_DIR = BENCH_DIR.parent
RESULTS_DIR = BENCH_DIR / "results"
SCULTA_COMMIT = "ef4024e"
CACHE_DIR = Path(os.environ.get("CODESCULPT_BENCH_CACHE", Path(tempfile.gettempdir()) / "codesculpt-bench"))

TRIVIAL_PIPE = 'units("mm")\ncube = box(10, 10, 10)\n'
TRIVIAL_BPY = "import bpy\nbpy.ops.wm.read_factory_settings(use_empty=True)\nbpy.ops.mesh.primitive_cube_add(size=10)\n"

BLENDER_FOOTER = """
# ---- harness footer: export every visible mesh object (Y-up glTF, 1 unit = 1 mm) ----
import bpy as _bpy
if _bpy.context.object is not None and _bpy.context.object.mode != 'OBJECT':
    _bpy.ops.object.mode_set(mode='OBJECT')
_bpy.ops.export_scene.gltf(filepath=OUT_PATH, export_format='GLB', export_yup=True, export_apply=True, use_visible=True)
"""


# ----------------------------------------------------------------------------------------------
# Token counting
# ----------------------------------------------------------------------------------------------


def _load_tokenizer():
    try:
        import tiktoken

        enc = tiktoken.get_encoding("o200k_base")
        return enc, "tiktoken o200k_base"
    except Exception:
        return None, "estimate bytes/4 (tiktoken not installed)"


_ENC, TOKEN_METHOD = _load_tokenizer()


def count_tokens(text: str) -> int:
    if _ENC is not None:
        return len(_ENC.encode(text or ""))
    return (len((text or "").encode("utf-8")) + 3) // 4


# ----------------------------------------------------------------------------------------------
# Process measuring
# ----------------------------------------------------------------------------------------------


@dataclass
class RunStats:
    exit_code: int
    wall_ms: float
    peak_rss_bytes: int
    stdout: str
    stderr: str
    timed_out: bool = False


def run_measured(cmd: List[str], cwd: Path, timeout: float = 120.0, stdin_text: Optional[str] = None) -> RunStats:
    """Run a child process, returning exit code, wall time and its own peak RSS (os.wait4)."""
    with tempfile.TemporaryFile() as fo, tempfile.TemporaryFile() as fe, tempfile.TemporaryFile() as fi:
        if stdin_text is not None:
            fi.write(stdin_text.encode())
            fi.seek(0)
        t0 = time.perf_counter()
        proc = subprocess.Popen(cmd, cwd=str(cwd), stdout=fo, stderr=fe, stdin=fi)
        timed_out = False
        while True:
            pid, status, ru = os.wait4(proc.pid, os.WNOHANG)
            if pid != 0:
                break
            if time.perf_counter() - t0 > timeout:
                proc.kill()
                pid, status, ru = os.wait4(proc.pid, 0)
                timed_out = True
                break
            time.sleep(0.002)
        wall = (time.perf_counter() - t0) * 1000.0
        proc.returncode = os.waitstatus_to_exitcode(status)  # keep Popen from waiting again
        rss = int(ru.ru_maxrss) * (1 if sys.platform == "darwin" else 1024)
        fo.seek(0)
        fe.seek(0)
        out = fo.read().decode("utf-8", "replace")
        err = fe.read().decode("utf-8", "replace")
    return RunStats(proc.returncode, wall, rss, out, err, timed_out)


# ----------------------------------------------------------------------------------------------
# Arms
# ----------------------------------------------------------------------------------------------


@dataclass
class Arm:
    name: str
    exe: Optional[Path]
    kind: str  # "pipe" or "bpy"
    skip_reason: str = ""
    version: str = ""
    install_bytes: Optional[int] = None
    extra: Dict[str, Any] = field(default_factory=dict)

    @property
    def available(self) -> bool:
        return self.exe is not None and not self.skip_reason

    def script_name(self) -> str:
        return "model.py" if self.kind == "bpy" else "model.sculpt"

    def write_script(self, code: str, run_dir: Path, out_glb: Path) -> Path:
        p = run_dir / self.script_name()
        if self.kind == "bpy":
            p.write_text(f"OUT_PATH = {str(out_glb)!r}\n" + code + "\n" + BLENDER_FOOTER)
        else:
            p.write_text(code)
        return p

    def command(self, script: Path, out_glb: Path) -> List[str]:
        if self.kind == "bpy":
            return [str(self.exe), "--background", "--factory-startup", "--python-exit-code", "1", "--python", str(script)]
        return [str(self.exe), "eval", "--scene", "--out", str(out_glb), str(script)]


def _du_bytes(path: Path) -> Optional[int]:
    try:
        r = subprocess.run(["du", "-sk", str(path)], capture_output=True, text=True, timeout=120)
        return int(r.stdout.split()[0]) * 1024
    except Exception:
        return None


def _portable(exe: Optional[Path]) -> Optional[str]:
    """Binary path for the saved results without local home or scratch folders (they are committed)."""
    if exe is None:
        return None
    exe = Path(exe)
    for base, label in ((ROOT_DIR, "."), (CACHE_DIR, "<cache>"), (Path.home(), "~")):
        try:
            return f"{label}/{exe.relative_to(base)}"
        except ValueError:
            continue
    return str(exe)


def scrub(text: Any, *dirs: Path) -> Any:
    """Strip local folders (run dirs, the cache, the repo, the home folder) from text saved in results."""
    if not isinstance(text, str):
        return text
    for base, label in [*((d, "<work>") for d in dirs), (CACHE_DIR, "<cache>"), (ROOT_DIR, "."), (Path.home(), "~")]:
        for form in {str(base), os.path.realpath(base)}:
            text = text.replace(form, label)
    tmp = tempfile.gettempdir()
    for form in {tmp, os.path.realpath(tmp)}:
        text = text.replace(form.rstrip("/"), "<tmp>")
    return text


def host_power() -> Optional[str]:
    """macOS power source and Low Power Mode (timings drop about 2x on battery in Low Power Mode)."""
    if sys.platform != "darwin":
        return None
    try:
        batt = subprocess.run(["pmset", "-g", "batt"], capture_output=True, text=True, timeout=10).stdout
        cfg = subprocess.run(["pmset", "-g"], capture_output=True, text=True, timeout=10).stdout
    except Exception:  # noqa: BLE001
        return None
    src = "AC power" if "AC Power" in batt else ("battery" if "Battery Power" in batt else "unknown power source")
    low = re.search(r"lowpowermode\s+1", cfg) is not None
    return src + (", Low Power Mode" if low else "")


def _version(cmd: List[str]) -> str:
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=60)
        return (r.stdout or r.stderr).strip().splitlines()[0]
    except Exception as e:  # noqa: BLE001
        return f"? ({e})"


def find_codesculpt(build: bool = True) -> Arm:
    exe = Path(os.environ.get("CODESCULPT_BIN", ROOT_DIR / "target" / "release" / "codesculpt"))
    if not exe.exists() and build:
        print("[codesculpt] target/release/codesculpt missing: cargo build --release -p codesculpt-cli", flush=True)
        subprocess.run(["cargo", "build", "--release", "-p", "codesculpt-cli"], cwd=str(ROOT_DIR))
    if not exe.exists():
        return Arm("codesculpt", None, "pipe", skip_reason=f"binary not found at {exe}")
    return Arm("codesculpt", exe, "pipe", version=_version([str(exe), "version"]), install_bytes=exe.stat().st_size)


def find_sculta(build: bool = True) -> Arm:
    env = os.environ.get("SCULTA_BIN")
    if env:
        exe = Path(env)
    else:
        base = CACHE_DIR / f"sculta-{SCULTA_COMMIT}"
        exe = base / "target" / "release" / "sculta"
        repo = Path(os.environ.get("SCULTA_REPO", Path.home() / "work" / "projects" / "sculta"))
        if not exe.exists() and build:
            if not (repo / ".git").exists():
                return Arm("sculta", None, "pipe", skip_reason=f"no SCULTA_BIN and no Sculta git repo at {repo}")
            src = base / "src"
            shutil.rmtree(src, ignore_errors=True)
            src.mkdir(parents=True)
            print(f"[sculta] git archive {SCULTA_COMMIT} from {repo} -> {src} (working tree untouched)", flush=True)
            arch = subprocess.run(["git", "-C", str(repo), "archive", SCULTA_COMMIT], capture_output=True, check=True)
            subprocess.run(["tar", "-x", "-C", str(src)], input=arch.stdout, check=True)
            env_b = dict(os.environ, CARGO_TARGET_DIR=str(base / "target"))
            print("[sculta] cargo build --release -p sculta-cli (one-off, a few minutes)", flush=True)
            subprocess.run(["cargo", "build", "--release", "-p", "sculta-cli"], cwd=str(src), env=env_b)
    if not exe.exists():
        return Arm("sculta", None, "pipe", skip_reason=f"Sculta {SCULTA_COMMIT} binary not found/built at {exe}")
    return Arm("sculta", exe, "pipe", version=_version([str(exe), "version"]), install_bytes=exe.stat().st_size,
               extra={"commit": SCULTA_COMMIT})


def find_blender() -> Arm:
    cands = [os.environ.get("BLENDER_BIN"), shutil.which("blender"), "/Applications/Blender.app/Contents/MacOS/Blender"]
    for c in cands:
        if c and Path(c).exists():
            exe = Path(c)
            app = next((p for p in exe.parents if p.suffix == ".app"), exe.parent)
            return Arm("blender", exe, "bpy", version=_version([str(exe), "--version"]), install_bytes=_du_bytes(app))
    return Arm("blender", None, "bpy", skip_reason="Blender not found (set BLENDER_BIN); arm skipped")


def get_arms(names: List[str], build: bool = True) -> Dict[str, Arm]:
    found = {}
    for n in names:
        if n == "codesculpt":
            found[n] = find_codesculpt(build)
        elif n == "sculta":
            found[n] = find_sculta(build)
        elif n == "blender":
            found[n] = find_blender()
        else:
            raise SystemExit(f"unknown arm {n!r} (codesculpt, sculta, blender)")
    return found


def run_script(arm: Arm, code: str, run_dir: Path, timeout: float = 120.0) -> Tuple[RunStats, Path, Path]:
    run_dir.mkdir(parents=True, exist_ok=True)
    out_glb = run_dir / "scene.glb"
    if out_glb.exists():
        out_glb.unlink()
    script = arm.write_script(code, run_dir, out_glb)
    st = run_measured(arm.command(script, out_glb), cwd=run_dir, timeout=timeout)
    return st, out_glb, script


def stage_assets(task: mt.MakerTask, run_dir: Path) -> None:
    mt.ensure_assets()
    run_dir.mkdir(parents=True, exist_ok=True)
    for a in task.assets:
        shutil.copy2(mt.ASSET_DIR / a, run_dir / a)


def diag_tail(st: RunStats, n: int = 900) -> str:
    text = (st.stderr + "\n" + st.stdout).strip()
    lines = [ln for ln in text.splitlines() if ln.strip() and not ln.startswith(("Blender ", "INFO ", "Read prefs"))]
    return "\n".join(lines)[-n:]


def evaluate_output(task: mt.MakerTask, glb: Path, run_dir: Path) -> Tuple[Dict[str, Any], Optional[mt.Parts]]:
    if not glb.exists() or glb.stat().st_size == 0:
        return {"passed": False, "error": "no scene.glb written"}, None
    try:
        parts, cols = mt.load_parts(glb, task.parts)
    except Exception as e:  # noqa: BLE001
        return {"passed": False, "error": f"GLB load failed: {e}"}, None
    res = mt.grade(task, parts, cols, work_dir=run_dir)
    res["colours"] = {k: (None if v is None else [round(x, 3) for x in v]) for k, v in cols.items()}
    return res, parts


def run_slice(cs_exe: Path, src: Path, out: Path, timeout: int = 300) -> Tuple[Dict[str, Any], subprocess.CompletedProcess, float]:
    """`codesculpt slice SRC --slicer orca --json` (OrcaSlicer only, never Bambu Studio)."""
    cmd = [str(cs_exe), "slice", str(src), "--slicer", "orca", "--json", "--out", str(out), "--timeout", str(timeout)]
    t0 = time.perf_counter()
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout + 30)
    ms = (time.perf_counter() - t0) * 1000.0
    text = r.stdout.strip()
    data: Dict[str, Any] = {}
    i = text.find("{")
    if i >= 0:
        try:
            data = json.loads(text[i:])
        except json.JSONDecodeError:
            data = {}
    return data, r, ms


def slice_parts(cs_exe: Path, parts: mt.Parts, run_dir: Path, timeout: int = 300) -> Dict[str, Any]:
    """Slice all parts as one mm STL with OrcaSlicer through `codesculpt slice` (never Bambu Studio)."""
    if not parts:
        return {"ok": False, "error": "no parts"}
    stl = run_dir / "parts.stl"
    meshes = list(parts.values())
    (meshes[0] if len(meshes) == 1 else trimesh.util.concatenate(meshes)).export(str(stl))
    data, r, ms = run_slice(cs_exe, stl, run_dir / "parts.gcode", timeout)
    out = r.stdout.strip()
    return {
        "ok": bool(data.get("ok")) and r.returncode == 0,
        "exit_code": r.returncode,
        "slicer": data.get("slicer"),
        "time_s": data.get("time_s"),
        "time": data.get("time"),
        "grams": data.get("grams"),
        "layers": data.get("layers"),
        "warnings": data.get("warnings"),
        "wall_ms": round(ms, 1),
        "error": None if data.get("ok") else scrub(r.stderr.strip()[-400:] or out[-400:], run_dir),
    }


# ----------------------------------------------------------------------------------------------
# Colour-to-extruder check (multi-colour tasks)
# ----------------------------------------------------------------------------------------------

# the arm's own multi-colour project writer (`eval --scene --out <file>`)
PROJECT_FILE = {"codesculpt": "project.bambu.3mf", "sculta": "project.3mf"}
NO_PROJECT = {"blender": "stock Blender has no 3MF exporter (colours are checked in the GLB only)"}
SLOT_GRAMS_LOW, SLOT_GRAMS_HIGH = 0.9, 1.15  # slot grams vs its parts sliced alone (+ flush / tower)


def _meta(block: str, key: str) -> Optional[str]:
    m = re.search(r'<metadata\s+key="' + re.escape(key) + r'"\s+value="([^"]*)"', block)
    return m.group(1) if m else None


def project_extruders(path: Path) -> Dict[str, int]:
    """Part name -> filament slot written in a slicer project 3MF.

    Bambu / Orca `Metadata/model_settings.config` gives a per-object and per-part `extruder`; a core
    3MF without it (Sculta's `.3mf`) puts every object on slot 1."""
    with zipfile.ZipFile(path) as z:
        names = set(z.namelist())
        if "Metadata/model_settings.config" in names:
            cfg = z.read("Metadata/model_settings.config").decode("utf-8", "replace")
            out: Dict[str, int] = {}
            for obj in re.findall(r"<object\b.*?</object>", cfg, re.S):
                parts = re.findall(r"<part\b.*?</part>", obj, re.S)
                head = re.sub(r"<part\b.*?</part>", "", obj, flags=re.S)
                oext = int(_meta(head, "extruder") or 1)
                if parts:
                    for prt in parts:
                        out[_meta(prt, "name") or _meta(head, "name") or "?"] = int(_meta(prt, "extruder") or oext)
                else:
                    out[_meta(head, "name") or "?"] = oext
            return out
        model = z.read("3D/3dmodel.model").decode("utf-8", "replace")
        return {n: 1 for n in re.findall(r'<object\b[^>]*\bname="([^"]+)"', model)}


def _hex_rgb(h: str) -> Optional[Tuple[float, float, float]]:
    h = (h or "").lstrip("#")
    if len(h) < 6:
        return None
    try:
        return tuple(int(h[i:i + 2], 16) / 255.0 for i in (0, 2, 4))  # type: ignore[return-value]
    except ValueError:
        return None


def colour_check(arm: Arm, task: mt.MakerTask, run_dir: Path, parts: mt.Parts, cs_exe: Path, timeout: int = 300) -> Dict[str, Any]:
    """Slice the arm's own multi-colour project with OrcaSlicer and check part -> slot -> grams."""
    res: Dict[str, Any] = {"filaments_expected": task.filaments, "ok": False}
    if arm.name in NO_PROJECT:
        res.update({"project": None, "note": NO_PROJECT[arm.name]})
        return res
    proj = run_dir / PROJECT_FILE[arm.name]
    res["project"] = PROJECT_FILE[arm.name]
    st = run_measured([str(arm.exe), "eval", "--scene", "--out", str(proj), str(run_dir / arm.script_name())], cwd=run_dir)
    if st.exit_code != 0 or not proj.exists():
        res["error"] = scrub(diag_tail(st, 400), run_dir) or "project export failed"
        return res
    ext = project_extruders(proj)
    part_slot = {n: ext.get(n) for n in task.parts}
    res["part_slot"] = part_slot
    data, r, ms = run_slice(cs_exe, proj, run_dir / "project.gcode.3mf", timeout)
    res["slice_ok"] = bool(data.get("ok")) and r.returncode == 0
    if not res["slice_ok"]:
        res["error"] = scrub((r.stderr.strip() or r.stdout.strip())[-400:], run_dir)
        return res
    slots = {int(sl["slot"]): sl for sl in data.get("slots") or []}
    res.update({
        "slots": [{"slot": k, "grams": v.get("grams"), "colour": v.get("colour")} for k, v in sorted(slots.items())],
        "colour_changes": data.get("colour_changes"), "flush_g": data.get("flush_g"), "grams": data.get("grams"),
        "time": data.get("time"), "slice_wall_ms": round(ms, 1),
    })
    # expectation: every part sliced alone (same printer / process / filament)
    solo: Dict[str, Optional[float]] = {}
    for n in task.parts:
        if n not in parts:
            solo[n] = None
            continue
        stl = run_dir / f"solo_{n}.stl"
        parts[n].export(str(stl))
        d, rr, _ = run_slice(cs_exe, stl, run_dir / f"solo_{n}.gcode", timeout)
        solo[n] = d.get("grams") if d.get("ok") and rr.returncode == 0 else None
    res["solo_grams"] = solo
    checks: List[Dict[str, Any]] = []
    used = sorted({v for v in part_slot.values() if v})
    checks.append({"name": "distinct_slots", "ok": len(used) == task.filaments and None not in part_slot.values(),
                   "value": len(used), "expect": task.filaments})
    checks.append({"name": "used_slots_have_grams", "ok": bool(used) and all((slots.get(u) or {}).get("grams", 0) > 0 for u in used),
                   "value": {u: (slots.get(u) or {}).get("grams", 0) for u in used}, "expect": "> 0"})
    checks.append({"name": "colour_changes", "ok": (data.get("colour_changes") or 0) > 0, "value": data.get("colour_changes"), "expect": "> 0"})
    known = [g for g in solo.values() if g is not None]
    extra = max(0.0, float(data.get("grams") or 0.0) - sum(known))  # flush, prime tower, interface changes
    per_slot = {}
    slot_ok = bool(used) and len(known) == len(solo)
    for u in used:
        exp = sum(solo[n] or 0.0 for n, s in part_slot.items() if s == u)
        got = float((slots.get(u) or {}).get("grams", 0.0))
        ok = SLOT_GRAMS_LOW * exp <= got <= SLOT_GRAMS_HIGH * exp + extra
        per_slot[u] = {"grams": got, "expected": round(exp, 2), "ok": ok}
        slot_ok = slot_ok and ok
    checks.append({"name": "slot_grams_match_parts", "ok": slot_ok, "value": per_slot,
                   "expect": f"{SLOT_GRAMS_LOW} x parts-alone .. {SLOT_GRAMS_HIGH} x + {extra:.2f} g flush/tower"})
    for n, cls in task.part_colours.items():
        sl = slots.get(part_slot.get(n) or -1) or {}
        got = mt.classify_colour(_hex_rgb(sl.get("colour", "")))
        checks.append({"name": f"{n}.slot_colour", "ok": got == cls, "value": f"{sl.get('colour')} ({got})", "expect": cls})
    res["checks"] = checks
    res["ok"] = all(c["ok"] for c in checks)
    return res


# ----------------------------------------------------------------------------------------------
# Main benchmark
# ----------------------------------------------------------------------------------------------


def startup_times(arm: Arm, work: Path, warm_runs: int = 3) -> Dict[str, Any]:
    d = work / arm.name / "_startup"
    d.mkdir(parents=True, exist_ok=True)
    code = TRIVIAL_BPY if arm.kind == "bpy" else TRIVIAL_PIPE
    runs = []
    for _ in range(1 + warm_runs):
        st, glb, _ = run_script(arm, code, d)
        runs.append((st, glb.exists()))
    cold = runs[0][0]
    warm = [r[0].wall_ms for r in runs[1:]]
    return {
        "cold_start_ms": round(cold.wall_ms, 1),
        "warm_start_ms": round(statistics.median(warm), 1) if warm else None,
        "startup_rss_mb": round(max(r[0].peak_rss_bytes for r in runs) / 1e6, 1),
        "startup_ok": all(r[0].exit_code == 0 and r[1] for r in runs),
    }


def bench_one(arm: Arm, task: mt.MakerTask, work: Path, repeat: int, do_slice: bool, cs_exe: Optional[Path]) -> Dict[str, Any]:
    run_dir = work / arm.name / task.id
    shutil.rmtree(run_dir, ignore_errors=True)
    stage_assets(task, run_dir)
    code = task.render_solution(arm.name, run_dir)
    canonical = task.solutions[arm.name]  # token count on the script as written (placeholder path)
    walls, rss = [], []
    st = None
    glb = run_dir / "scene.glb"
    for _ in range(max(1, repeat)):
        st, glb, _ = run_script(arm, code, run_dir)
        walls.append(st.wall_ms)
        rss.append(st.peak_rss_bytes)
    assert st is not None
    ran = st.exit_code == 0 and glb.exists()
    rec: Dict[str, Any] = {
        "task": task.id,
        "arm": arm.name,
        "ran": ran,
        "exit_code": st.exit_code,
        "timed_out": st.timed_out,
        "wall_ms_median": round(statistics.median(walls), 1),
        "wall_ms_all": [round(w, 1) for w in walls],
        "peak_rss_mb": round(max(rss) / 1e6, 1),
        "output_bytes": glb.stat().st_size if glb.exists() else 0,
        "script_bytes": len(canonical.encode()),
        "script_tokens": count_tokens(canonical),
        # the bpy references paste a shared helper block (rounded prisms, booleans, text, colours)
        "helper_tokens": count_tokens(mt.BPY_HELPERS) if canonical.startswith(mt.BPY_HELPERS) else 0,
    }
    if not ran:
        rec["diag"] = scrub(diag_tail(st), run_dir)
    grade, parts = evaluate_output(task, glb, run_dir) if glb.exists() else ({"passed": False, "error": "no output"}, None)
    rec.update({k: grade.get(k) for k in ("passed", "checks_passed", "checks_total", "iou", "iou_grid_verify_py", "chamfer_mm", "iou_ok", "error", "colours")})
    rec["error"] = scrub(rec.get("error"), run_dir)
    rec["passed"] = bool(ran and grade.get("passed"))
    rec["failed_checks"] = [c for c in grade.get("checks", []) if not c["ok"]]
    if do_slice and parts and cs_exe is not None:
        rec["slice"] = slice_parts(cs_exe, parts, run_dir)
        if task.filaments > 1:
            rec["colour"] = colour_check(arm, task, run_dir, parts, cs_exe)
    return rec


def _fmt(v: Any, nd: int = 0) -> str:
    if v is None:
        return "-"
    if isinstance(v, float):
        return f"{v:.{nd}f}"
    return str(v)


def markdown_report(doc: Dict[str, Any]) -> str:
    L: List[str] = []
    L.append(f"# Three-way maker benchmark (reference solutions, offline) - {doc['date']}")
    L.append("")
    L.append(f"Host: {doc['host']}" + (f" ({doc['power']})" if doc.get("power") else "") + f". Script tokens: {doc['token_method']}. Slicer: OrcaSlicer via `codesculpt slice --slicer orca`"
             f" (Bambu A1 0.4, 0.20 mm Standard, PLA). Wall time = median of {doc['repeat']} runs incl. process start"
             + (f" (host load average {doc['load_avg_1_5_15'][0]} at the start)." if doc.get("load_avg_1_5_15") else "."))
    L.append("")
    L.append("Columns: *Passed* = script ran and every task check + IoU gate passed; *Script tokens* = the reference script as "
             "written (o200k_base when tiktoken is installed), *helper* = the part of it that is the pasted bpy helper block; "
             "*Sliced OK* = all parts as one STL slice in OrcaSlicer; *Colour slots OK* = multi-colour tasks whose own "
             "project file puts each part on its own filament slot with the right grams (table at the end).")
    L.append("")
    L.append("| Arm | Version | Passed | Cold start ms | Warm start ms | Median task wall ms | Max peak RSS MB | Script tokens (sum) | of which helper | Install size | Sliced OK | Colour slots OK |")
    L.append("|---|---|---|---|---|---|---|---|---|---|---|---|")
    for name, a in doc["arms"].items():
        if a.get("skipped"):
            L.append(f"| {name} | skipped: {a['skipped']} | - | - | - | - | - | - | - | - | - | - |")
            continue
        rows = [r for r in doc["results"] if r["arm"] == name]
        npass = sum(1 for r in rows if r["passed"])
        walls = [r["wall_ms_median"] for r in rows]
        rss = [r["peak_rss_mb"] for r in rows]
        toks = sum(r["script_tokens"] for r in rows)
        helper = sum(r.get("helper_tokens", 0) for r in rows)
        sl = [r for r in rows if r.get("slice")]
        sok = sum(1 for r in sl if r["slice"]["ok"])
        cl = [r for r in rows if r.get("colour")]
        cok = f"{sum(1 for r in cl if r['colour'].get('ok'))}/{len(cl)}" if cl else "-"
        if cl and all(r["colour"].get("project") is None for r in cl):
            cok = "n/a"
        inst = a.get("install_bytes")
        inst_s = "-" if inst is None else (f"{inst / 1e6:.1f} MB" if inst < 1e9 else f"{inst / 1e9:.2f} GB")
        L.append(
            f"| {name} | {a.get('version', '')} | {npass}/{len(rows)} | {_fmt(a.get('cold_start_ms'))} | {_fmt(a.get('warm_start_ms'))} | "
            f"{_fmt(statistics.median(walls) if walls else None)} | {_fmt(max(rss) if rss else None, 1)} | {toks} | {helper} | {inst_s} | "
            f"{sok}/{len(sl) if sl else 0} | {cok} |"
        )
    L.append("")
    L.append("| Task | Arm | Pass | Checks | IoU | Wall ms | Peak RSS MB | GLB KB | Script tok | Slice | Print time | Grams | Failed checks / error |")
    L.append("|---|---|---|---|---|---|---|---|---|---|---|---|---|")
    for r in doc["results"]:
        s = r.get("slice") or {}
        fails = "; ".join(f"{c['name']}={c['value']}" for c in r.get("failed_checks", [])[:3])
        if not r["ran"]:
            fails = (r.get("diag") or r.get("error") or "did not run").replace("\n", " ").replace("|", "/")[-160:]
        elif r.get("error"):
            fails = str(r["error"])[:160]
        if r.get("iou_ok") is False:
            fails = (fails + "; " if fails else "") + "IoU below gate"
        fails = fails.replace("|", "/")
        L.append(
            f"| {r['task']} | {r['arm']} | {'PASS' if r['passed'] else 'FAIL'} | {_fmt(r.get('checks_passed'))}/{_fmt(r.get('checks_total'))} | "
            f"{_fmt(r.get('iou'), 3)} | {_fmt(r['wall_ms_median'])} | {_fmt(r['peak_rss_mb'], 1)} | {r['output_bytes'] / 1024:.0f} | "
            f"{r['script_tokens']} | {'ok' if s.get('ok') else ('-' if not s else 'FAIL')} | {s.get('time') or '-'} | {_fmt(s.get('grams'), 2)} | {fails} |"
        )
    crows = [r for r in doc["results"] if r.get("colour")]
    if crows:
        L.append("")
        L.append("Colour-to-extruder check (multi-colour tasks): the arm's own multi-colour project file is sliced with "
                 "`codesculpt slice --slicer orca --json`. Each part must be on its own filament slot, each slot's grams must "
                 "match its parts sliced alone (0.9x .. 1.15x plus the flush / prime-tower grams), colour changes must be "
                 "present, and colours the prompt names must land on a slot of that colour.")
        L.append("")
        L.append("| Task | Arm | Project file | Part -> slot | Slot grams (parts alone) | Slot colours | Colour changes | Flush g | Result | Failed checks / note |")
        L.append("|---|---|---|---|---|---|---|---|---|---|")
        for r in crows:
            c = r["colour"]
            if c.get("project") is None:
                L.append(f"| {r['task']} | {r['arm']} | - | - | - | - | - | - | n/a | {c.get('note', '')} |")
                continue
            ps = ", ".join(f"{k}->{v}" for k, v in (c.get("part_slot") or {}).items())
            chk = {x["name"]: x for x in c.get("checks", [])}
            per = (chk.get("slot_grams_match_parts") or {}).get("value") or {}
            grams = ", ".join(f"{k}: {v['grams']:.2f} ({v['expected']:.2f})" for k, v in per.items())
            cols = ", ".join(f"{x['slot']}: {x['colour']}" for x in c.get("slots", []))
            bad = "; ".join(f"{x['name']}={x['value']}" for x in c.get("checks", []) if not x["ok"])
            if c.get("error"):
                bad = str(c["error"]).replace("\n", " ")[:160]
            L.append(f"| {r['task']} | {r['arm']} | `{c['project']}` | {ps or '-'} | {grams or '-'} | {cols or '-'} | "
                     f"{_fmt(c.get('colour_changes'))} | {_fmt(c.get('flush_g'), 2)} | {'PASS' if c.get('ok') else 'FAIL'} | {bad.replace('|', '/')} |")
    return "\n".join(L) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--arms", default="codesculpt,sculta,blender")
    ap.add_argument("--tasks", default=",".join(t.id for t in mt.MAKER_TASKS))
    ap.add_argument("--repeat", type=int, default=3, help="timing runs per task and arm (median reported)")
    ap.add_argument("--no-slice", action="store_true", help="skip OrcaSlicer printability check")
    ap.add_argument("--no-build", action="store_true", help="never build missing binaries")
    ap.add_argument("--work-dir", default=str(CACHE_DIR / "three_way_runs"), help="where meshes / scripts / gcode go")
    ap.add_argument("--out", default=None, help="JSON output path (default bench/results/three_way_<date>.json)")
    ap.add_argument("--report", default=None, metavar="JSON", help="only re-render the markdown table of a saved run")
    args = ap.parse_args()
    if args.report:
        src = Path(args.report)
        md = markdown_report(json.loads(src.read_text()))
        src.with_suffix(".md").write_text(md)
        print(md)
        return 0

    load0 = [round(x, 2) for x in os.getloadavg()]  # before any child process of this run
    arm_names = [a.strip() for a in args.arms.split(",") if a.strip()]
    task_ids = [t.strip() for t in args.tasks.split(",") if t.strip()]
    tasks = [mt.TASKS_BY_ID[t] for t in task_ids]
    date = _dt.date.today().isoformat()
    work = Path(args.work_dir) / date
    work.mkdir(parents=True, exist_ok=True)
    mt.ensure_assets()
    mt.ensure_refs()

    arms = get_arms(arm_names, build=not args.no_build)
    cs = arms.get("codesculpt") if "codesculpt" in arms else find_codesculpt(build=not args.no_build)
    cs_exe = cs.exe if cs and cs.available else None
    if not args.no_slice and cs_exe is None:
        print("[slice] codesculpt binary missing: printability check skipped", flush=True)

    doc: Dict[str, Any] = {
        "date": date,
        "host": f"{platform.system()} {platform.release()} {platform.machine()}",
        "python": sys.version.split()[0],
        "token_method": TOKEN_METHOD,
        "load_avg_1_5_15": load0,  # at the start of the run: timings are sensitive to other work on the host
        "power": host_power(),
        "repeat": args.repeat,
        "slicer": None if args.no_slice else "orca (codesculpt slice --slicer orca)",
        "arms": {},
        "results": [],
    }
    for name, arm in arms.items():
        info: Dict[str, Any] = {"exe": _portable(arm.exe), "version": arm.version, "install_bytes": arm.install_bytes, **arm.extra}
        if not arm.available:
            print(f"[{name}] SKIPPED: {arm.skip_reason}", flush=True)
            info["skipped"] = arm.skip_reason
            doc["arms"][name] = info
            continue
        info.update(startup_times(arm, work))
        print(f"[{name}] {arm.version}: cold {info['cold_start_ms']} ms, warm {info['warm_start_ms']} ms", flush=True)
        doc["arms"][name] = info

    for task in tasks:
        for name, arm in arms.items():
            if not arm.available:
                continue
            rec = bench_one(arm, task, work, args.repeat, not args.no_slice, cs_exe)
            doc["results"].append(rec)
            s = rec.get("slice") or {}
            print(
                f"{task.id:18s} {name:10s} {'PASS' if rec['passed'] else 'FAIL':4s} checks {rec.get('checks_passed')}/{rec.get('checks_total')} "
                f"IoU {rec.get('iou')} wall {rec['wall_ms_median']:.0f} ms rss {rec['peak_rss_mb']} MB tok {rec['script_tokens']} "
                f"slice {s.get('ok', '-')} {s.get('time') or ''}",
                flush=True,
            )
            for c in rec.get("failed_checks", [])[:4]:
                print(f"      x {c['name']}: {c['value']} (expect {c['expect']})", flush=True)
            if not rec["ran"]:
                print("      " + (rec.get("diag") or "").replace("\n", "\n      ")[-500:], flush=True)

    RESULTS_DIR.mkdir(parents=True, exist_ok=True)
    out_json = Path(args.out) if args.out else RESULTS_DIR / f"three_way_{date}.json"
    out_json.write_text(json.dumps(doc, indent=2))
    md = markdown_report(doc)
    out_json.with_suffix(".md").write_text(md)
    print("\n" + md)
    print(f"Saved {out_json} and {out_json.with_suffix('.md')}; meshes in {work}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
