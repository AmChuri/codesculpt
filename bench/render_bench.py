"""Offline render benchmark: CodeSculpt vs Blender (bpy: Cycles CPU, EEVEE, Workbench).

Every task is a folder in bench/render_tasks/ with `task.json`, `codesculpt.sculpt` and `blender.py`.
Both sides render comparable output (same resolution, same samples per pixel where it applies,
CPU only for the path tracers, camera framing as close as practical) and the harness measures,
per task, arm and variant:

  wall time      median of --repeat runs after --warmup untimed runs (subprocess wall clock,
                 includes process start; a Blender turntable also includes the ffmpeg GIF step)
  CPU time       user + system seconds of the child (os.wait4), and CPU / wall = cores in use
  peak RSS       ru_maxrss of the child (the larger of the steps for multi-step runs)
  output         bytes, size and frame count of the image / GIF the arm wrote
  script tokens  o200k_base via tiktoken (bytes/4 estimate otherwise, reported as `token_method`);
                 blender.py `# helper:` .. `# end helper` blocks (camera framing, studio set: what
                 CodeSculpt does by itself) are counted and also reported separately; the command
                 line each side needs is counted on its own
  phases         Blender: render time from render_init / render_complete handlers and glTF import
                 time from its log; CodeSculpt: eval time from its `OK [.. ms]` line and the time of
                 the same script evaluated without any render (`model_eval`)

Blender imports the GLB that CodeSculpt exports from the task's model script (staged once per task,
untimed), so both renderers see the same triangles. Tasks whose CodeSculpt side needs a feature that
has not landed yet are listed as "pending feature" and only the Blender side runs.

Timing waits for a quiet machine (polled, never kills anything): before each task the 1-minute load
average must be below --max-load, and before every timed run the other processes together must use
less than --max-other-cpu percent (ps). Timed runs of a task's variants are interleaved round-robin.
The load and the other processes' CPU at the start of every run are saved.

Usage (standard library + optional tiktoken; no PIL, no numpy):
  python3 -I bench/render_bench.py                                  # every task, both arms
  python3 -I bench/render_bench.py --tasks studio_still --repeat 1 --warmup 0 --max-load 0
  python3 -I bench/render_bench.py --set SPP=4 --set FRAMES=4 --tag smoke   # quick harness check
  python3 -I bench/render_bench.py --report bench/results/render_<date>.json  # redo md + sheet
Writes bench/results/render_<date>[_<tag>].json, .md and _contact.png (outputs go to --work-dir).
"""
from __future__ import annotations

import argparse
import datetime as _dt
import json
import math
import os
import platform
import random
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple

BENCH_DIR = Path(__file__).resolve().parent
ROOT_DIR = BENCH_DIR.parent
TASK_DIR = BENCH_DIR / "render_tasks"
RESULTS_DIR = BENCH_DIR / "results"
CACHE_DIR = Path(os.environ.get("CODESCULPT_BENCH_CACHE", Path(tempfile.gettempdir()) / "codesculpt-bench"))
PYLIB = Path(os.environ.get("CODESCULPT_PYLIB", Path.home() / "Library" / "Caches" / "codesculpt-tools" / "pylib"))
if str(BENCH_DIR) not in sys.path:
    sys.path.insert(0, str(BENCH_DIR))

import render_images as ri  # noqa: E402

TASK_ORDER = ["studio_still", "quick_preview", "lit_scene", "hdri_still", "textured_still", "turntable"]
GIF_FILTER = "split[a][b];[a]palettegen[p];[b][p]paletteuse"

# ----------------------------------------------------------------------------------------------
# Tokens (same method as three_way.py)
# ----------------------------------------------------------------------------------------------


def _load_tokenizer():
    for attempt in range(2):
        try:
            import tiktoken

            return tiktoken.get_encoding("o200k_base"), "tiktoken o200k_base"
        except Exception:  # noqa: BLE001
            if attempt == 0 and PYLIB.is_dir() and str(PYLIB) not in sys.path:
                sys.path.append(str(PYLIB))
                continue
            break
    return None, "estimate bytes/4 (tiktoken not installed)"


_ENC, TOKEN_METHOD = _load_tokenizer()


def count_tokens(text: str) -> int:
    if _ENC is not None:
        return len(_ENC.encode(text or ""))
    return (len((text or "").encode("utf-8")) + 3) // 4


def helper_text(script: str) -> str:
    """The `# helper:` .. `# end helper` blocks of a bpy script (boilerplate CodeSculpt does by itself)."""
    out, on = [], False
    for line in script.splitlines(keepends=True):
        if line.lstrip().startswith("# helper:"):
            on = True
        if on:
            out.append(line)
        if line.strip() == "# end helper":
            on = False
    return "".join(out)


# ----------------------------------------------------------------------------------------------
# Process measuring (three_way.py's run_measured plus CPU time)
# ----------------------------------------------------------------------------------------------


@dataclass
class RunStats:
    exit_code: int
    wall_ms: float
    cpu_s: float
    peak_rss_bytes: int
    stdout: str
    stderr: str
    timed_out: bool = False


def run_measured(cmd: List[str], cwd: Path, timeout: float = 900.0) -> RunStats:
    """Run a child, returning exit code, wall time, CPU time and its own peak RSS (os.wait4)."""
    with tempfile.TemporaryFile() as fo, tempfile.TemporaryFile() as fe:
        t0 = time.perf_counter()
        proc = subprocess.Popen(cmd, cwd=str(cwd), stdout=fo, stderr=fe, stdin=subprocess.DEVNULL)
        timed_out = False
        while True:
            pid, status, ru = os.wait4(proc.pid, os.WNOHANG)
            if pid != 0:
                break
            if time.perf_counter() - t0 > timeout:
                proc.kill()  # only ever the child this harness started
                pid, status, ru = os.wait4(proc.pid, 0)
                timed_out = True
                break
            time.sleep(0.002)
        wall = (time.perf_counter() - t0) * 1000.0
        proc.returncode = os.waitstatus_to_exitcode(status)
        rss = int(ru.ru_maxrss) * (1 if sys.platform == "darwin" else 1024)
        fo.seek(0)
        fe.seek(0)
        out = fo.read().decode("utf-8", "replace")
        err = fe.read().decode("utf-8", "replace")
    return RunStats(proc.returncode, wall, ru.ru_utime + ru.ru_stime, rss, out, err, timed_out)


def run_steps(steps: List[List[str]], cwd: Path, timeout: float) -> Tuple[RunStats, List[RunStats]]:
    """Run steps one after the other; the combined record sums wall / CPU and keeps the peak RSS."""
    done: List[RunStats] = []
    for cmd in steps:
        st = run_measured(cmd, cwd, timeout)
        done.append(st)
        if st.exit_code != 0:
            break
    total = RunStats(
        exit_code=next((s.exit_code for s in done if s.exit_code != 0), 0),
        wall_ms=sum(s.wall_ms for s in done),
        cpu_s=sum(s.cpu_s for s in done),
        peak_rss_bytes=max(s.peak_rss_bytes for s in done),
        stdout="\n".join(s.stdout for s in done),
        stderr="\n".join(s.stderr for s in done),
        timed_out=any(s.timed_out for s in done),
    )
    return total, done


# ----------------------------------------------------------------------------------------------
# Host, tools and versions
# ----------------------------------------------------------------------------------------------


def _out(cmd: List[str], cwd: Optional[Path] = None) -> str:
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=60, cwd=cwd)
        return (r.stdout or r.stderr).strip()
    except Exception:  # noqa: BLE001
        return ""


def host_info() -> Dict[str, Any]:
    info: Dict[str, Any] = {
        "os": f"{platform.system()} {platform.release()} {platform.machine()}",
        "logical_cpus": os.cpu_count(),
        "python": sys.version.split()[0],
    }
    if sys.platform == "darwin":
        sc = lambda k: _out(["sysctl", "-n", k])  # noqa: E731
        info.update({
            "macos": platform.mac_ver()[0],
            "model": sc("hw.model"),
            "cpu": sc("machdep.cpu.brand_string"),
            "performance_cores": sc("hw.perflevel0.physicalcpu") or None,
            "efficiency_cores": sc("hw.perflevel1.physicalcpu") or None,
            "memory_gb": round(int(sc("hw.memsize") or 0) / 2**30, 1),
        })
        batt = _out(["pmset", "-g", "batt"])
        cfg = _out(["pmset", "-g"])
        src = "AC power" if "AC Power" in batt else ("battery" if "Battery Power" in batt else "unknown power source")
        info["power"] = src + (", Low Power Mode" if re.search(r"lowpowermode\s+1", cfg) else "")
    else:
        info["cpu"] = platform.processor()
    return info


def scrub(text: Any, *dirs: Path) -> Any:
    """Strip local folders (run dirs, the cache, the repo, the home folder) from saved text."""
    if not isinstance(text, str):
        return text
    for base, label in [*((d, "<work>") for d in dirs), (CACHE_DIR, "<cache>"), (ROOT_DIR, "."), (Path.home(), "~")]:
        for form in {str(base), os.path.realpath(base)}:
            text = text.replace(form, label)
    tmp = tempfile.gettempdir()
    for form in {tmp, os.path.realpath(tmp)}:
        text = text.replace(form.rstrip("/"), "<tmp>")
    return text


def portable(p: Optional[Path]) -> Optional[str]:
    return None if p is None else scrub(str(p))


def find_codesculpt() -> Optional[Path]:
    exe = Path(os.environ.get("CODESCULPT_BIN", ROOT_DIR / "target" / "release" / "codesculpt"))
    return exe if exe.exists() else None


def find_blender() -> Optional[Path]:
    for c in (os.environ.get("BLENDER_BIN"), shutil.which("blender"), "/Applications/Blender.app/Contents/MacOS/Blender"):
        if c and Path(c).exists():
            return Path(c)
    return None


def find_ffmpeg() -> Optional[Path]:
    """FFMPEG_BIN, `ffmpeg` on PATH, or the binary bundled with imageio-ffmpeg in the shared pylib."""
    for c in (os.environ.get("FFMPEG_BIN"), shutil.which("ffmpeg")):
        if c and Path(c).exists():
            return Path(c)
    found = sorted((PYLIB / "imageio_ffmpeg" / "binaries").glob("ffmpeg-*"))
    return found[-1] if found else None


def git_sha() -> Dict[str, Any]:
    sha = _out(["git", "rev-parse", "HEAD"], ROOT_DIR)
    changed = [ln[3:] for ln in _out(["git", "status", "--porcelain", "--untracked-files=no"], ROOT_DIR).splitlines() if ln.strip()]
    return {"sha": sha[:12], "dirty": bool(changed), "dirty_files": changed,
            "branch": _out(["git", "rev-parse", "--abbrev-ref", "HEAD"], ROOT_DIR)}


def wait_quiet(max_load: float, timeout_s: float, what: str) -> Dict[str, Any]:
    """Block until the 1-minute load average is below max_load (poll; never kills anything)."""
    t0 = time.time()
    first = os.getloadavg()[0]
    if max_load <= 0:
        return {"gate": "off", "load_1m": round(first, 2)}
    last_note = 0.0
    while True:
        la = os.getloadavg()[0]
        if la < max_load:
            return {"gate": "ok", "load_1m": round(la, 2), "waited_s": round(time.time() - t0)}
        if time.time() - t0 > timeout_s:
            print(f"[load] {what}: still {la:.1f} after {timeout_s:.0f} s, measuring anyway", flush=True)
            return {"gate": "timed out", "load_1m": round(la, 2), "waited_s": round(time.time() - t0)}
        if time.time() - last_note > 300:
            print(f"[load] {what}: 1-min load {la:.1f} >= {max_load}, waiting", flush=True)
            last_note = time.time()
        time.sleep(15)


# ----------------------------------------------------------------------------------------------
# Assets (generated, deterministic, no downloads)
# ----------------------------------------------------------------------------------------------


def make_hdri(path: Path, w: int = 1024, h: int = 512) -> None:
    """Synthetic equirect studio-sky HDR: blue zenith to bright horizon, dim ground, a small hot
    sun (35 deg up) and two softbox panels, so the lighting has real dynamic range."""
    sun_el, sun_az = math.radians(35), math.radians(-40)
    sun = (math.cos(sun_el) * math.cos(sun_az), math.cos(sun_el) * math.sin(sun_az), math.sin(sun_el))
    cos_sun = math.cos(math.radians(2.5))

    def pixel(x: int, y: int) -> Tuple[float, float, float]:
        az = (x + 0.5) / w * 2 * math.pi - math.pi
        el = math.pi / 2 - (y + 0.5) / h * math.pi
        d = (math.cos(el) * math.cos(az), math.cos(el) * math.sin(az), math.sin(el))
        if el < 0:
            g = 0.25 + 0.1 * math.exp(el * 6)
            return g * 0.9, g * 0.8, g * 0.7
        t = math.sqrt(el / (math.pi / 2))
        c = [(1 - t) * hz + t * zn for hz, zn in zip((1.6, 1.5, 1.4), (0.25, 0.45, 1.0))]
        if d[0] * sun[0] + d[1] * sun[1] + d[2] * sun[2] > cos_sun:
            c = [1500.0, 1400.0, 1250.0]
        for a0 in (math.radians(120), math.radians(200)):  # softbox panels 10..30 deg up
            da = (az - a0 + math.pi) % (2 * math.pi) - math.pi
            if abs(da) < math.radians(12) and math.radians(10) < el < math.radians(30):
                c = [v + 6.0 for v in c]
        return c[0], c[1], c[2]

    ri.write_hdr(path, w, h, pixel)


def make_textures(folder: Path, size: int = 512) -> None:
    """Procedural brick 'photo' set: colour (sRGB), roughness and bump (height) maps, tileable."""
    rnd = random.Random(7)
    bw, bh, mortar = size // 4, size // 8, max(3, size // 85)
    rows = size // bh
    cols = size // bw
    tint = {(r, c): (rnd.randint(-28, 28), rnd.randint(-14, 14)) for r in range(rows) for c in range(cols)}
    col, rough, bump = bytearray(size * size * 3), bytearray(size * size), bytearray(size * size)
    for y in range(size):
        r = y // bh
        off = (bw // 2) if r % 2 else 0
        for x in range(size):
            xx = (x + off) % size
            c = xx // bw
            ex, ey = min(xx % bw, bw - 1 - xx % bw), min(y % bh, bh - 1 - y % bh)
            edge = min(ex, ey)
            n = rnd.randint(-14, 14)
            i = y * size + x
            if edge < mortar // 2 + 1:
                col[i * 3:i * 3 + 3] = bytes((max(0, min(255, 185 + n)), max(0, min(255, 180 + n)), max(0, min(255, 170 + n))))
                rough[i] = 240
                bump[i] = 30 + rnd.randint(0, 10)
            else:
                t, s = tint[(r, c)]
                col[i * 3:i * 3 + 3] = bytes((max(0, min(255, 150 + t + n)), max(0, min(255, 72 + s + n // 2)), max(0, min(255, 52 + s + n // 2))))
                rough[i] = max(0, min(255, 190 + n * 2))
                bump[i] = max(0, min(255, 200 + min(edge - mortar // 2, 8) * 6 + n))
    ri.write_png(folder / "brick.png", size, size, bytes(col), 3)
    ri.write_png(folder / "brick_rough.png", size, size, bytes(rough), 1)
    ri.write_png(folder / "brick_bump.png", size, size, bytes(bump), 1)


def ensure_assets(names: List[str], adir: Path) -> Dict[str, str]:
    adir.mkdir(parents=True, exist_ok=True)
    paths: Dict[str, str] = {}
    if "hdri" in names:
        p = adir / "studio.hdr"
        if not p.exists():
            print("[assets] writing synthetic HDRI", flush=True)
            make_hdri(p)
        paths["HDRI_PATH"] = str(p)
    if "textures" in names:
        if not (adir / "brick_bump.png").exists():
            print("[assets] writing procedural brick textures", flush=True)
            make_textures(adir)
        paths["TEX_DIR"] = str(adir)
    return paths


# ----------------------------------------------------------------------------------------------
# Tasks
# ----------------------------------------------------------------------------------------------


def load_tasks(ids: List[str]) -> List[Dict[str, Any]]:
    tasks = []
    for tid in ids:
        d = TASK_DIR / tid
        t = json.loads((d / "task.json").read_text())
        t["id"] = tid
        t["dir"] = d
        tasks.append(t)
    return tasks


def fill(arg: str, values: Dict[str, Any]) -> str:
    return re.sub(r"\{(\w+)\}", lambda m: str(values.get(m.group(1), m.group(0))), arg)


BLENDER_HEADER = """# ---- harness header (not counted in script tokens) ----
import time as _bench_time, json as _bench_json, bpy as _bench_bpy
_BENCH = {{"t0": _bench_time.perf_counter()}}
@_bench_bpy.app.handlers.persistent
def _bench_init(*_a):
    _BENCH.setdefault("r0", _bench_time.perf_counter())
@_bench_bpy.app.handlers.persistent
def _bench_done(*_a):
    _BENCH["r1"] = _bench_time.perf_counter()
_bench_bpy.app.handlers.render_init.append(_bench_init)
_bench_bpy.app.handlers.render_complete.append(_bench_done)
{consts}
# ---- task script ----
"""

BLENDER_FOOTER = """
# ---- harness footer ----
_s = _bench_bpy.context.scene
print("BENCH_JSON " + _bench_json.dumps({
    "script_ms": (_bench_time.perf_counter() - _BENCH["t0"]) * 1000,
    "render_ms": (_BENCH["r1"] - _BENCH["r0"]) * 1000 if "r1" in _BENCH and "r0" in _BENCH else None,
    "engine": _s.render.engine, "threads": _s.render.threads, "threads_mode": _s.render.threads_mode,
    "device": getattr(getattr(_s, "cycles", None), "device", None),
    "view_transform": _s.view_settings.view_transform,
}))
"""


def blender_script(task: Dict[str, Any], values: Dict[str, Any], run_dir: Path) -> Path:
    consts = "\n".join(f"{k} = {v!r}" for k, v in sorted(values.items()) if k.isupper())
    p = run_dir / "run_blender.py"
    p.write_text(BLENDER_HEADER.format(consts=consts) + (task["dir"] / "blender.py").read_text() + BLENDER_FOOTER)
    return p


def output_info(path: Path, frames_dir: Optional[Path] = None) -> Dict[str, Any]:
    if not path.exists() or path.stat().st_size == 0:
        return {"bytes": 0}
    info: Dict[str, Any] = {"bytes": path.stat().st_size}
    try:
        w, h, n = ri.image_info(path)
        info["size"] = f"{w}x{h}"
        if n != 1:
            info["frames"] = n
    except Exception as e:  # noqa: BLE001
        info["read_error"] = str(e)[:120]
    if frames_dir is not None and frames_dir.is_dir():
        pngs = sorted(frames_dir.glob("*.png"))
        info["png_frames"] = len(pngs)
        info["png_frames_bytes"] = sum(p.stat().st_size for p in pngs)
    return info


def _num(rx: str, text: str) -> Optional[float]:
    m = re.findall(rx, text)
    return float(m[-1]) if m else None


def external_cpu() -> float:
    """CPU percent of every other process right now (ps; 100 = one busy core). Unlike the load
    average it does not remember this harness's own finished renders."""
    try:
        r = subprocess.run(["ps", "-A", "-o", "pid=,%cpu="], capture_output=True, text=True, timeout=30)
    except Exception:  # noqa: BLE001
        return 0.0
    me = os.getpid()
    total = 0.0
    for line in r.stdout.splitlines():
        parts = line.split()
        if len(parts) == 2 and parts[0] != str(me):
            try:
                total += float(parts[1].replace(",", "."))
            except ValueError:
                pass
    return total


def wait_idle(max_cpu: float, timeout_s: float) -> Tuple[float, float]:
    """Before each timed run: wait until other processes use less than max_cpu percent (0 = off)."""
    t0 = time.time()
    cpu = external_cpu()
    while max_cpu > 0 and cpu >= max_cpu and time.time() - t0 < timeout_s:
        time.sleep(10)
        cpu = external_cpu()
    return round(cpu, 1), round(time.time() - t0, 1)


class Variant:
    """One arm + variant of a task: tokens, staged run folder, steps, runs."""

    def __init__(self, arm: str, var: Dict[str, Any], task: Dict[str, Any], tools: Dict[str, Optional[Path]],
                 work: Path, sets: Dict[str, Any]) -> None:
        self.arm, self.var, self.task = arm, var, task
        self.runs: List[Dict[str, Any]] = []
        self.warm: List[float] = []
        self.last: Optional[RunStats] = None
        self.steps: List[List[str]] = []
        self.frames_dir: Optional[Path] = None
        tdir: Path = task["dir"]
        self.rec: Dict[str, Any] = {"task": task["id"], "letter": task.get("letter"), "arm": arm, "variant": var["name"],
                                    "label": var.get("label", var["name"]), "vs": var.get("vs")}
        rec = self.rec
        script_file = tdir / ("codesculpt.sculpt" if arm == "codesculpt" else "blender.py")
        script = script_file.read_text()
        out_name = var["out"]
        task_vals = {**task.get("params", {}), **var.get("params", {})}
        # tokens: script as written, its helper blocks, and the command line with the task's own values
        if arm == "codesculpt":
            cmd_text = "codesculpt " + " ".join(fill(a, {**task_vals, "script": "codesculpt.sculpt", "out": out_name}) for a in var["cmd"])
            helper = ""
        else:
            cmd_text = "blender -b --factory-startup -P blender.py"
            if var.get("frames"):
                cmd_text += f"\nffmpeg -framerate {task_vals.get('FPS', 24)} -i f_%04d.png -vf \"{GIF_FILTER}\" {out_name}"
            helper = helper_text(script)
        rec.update({"script_tokens": count_tokens(script), "helper_tokens": count_tokens(helper) if helper else 0,
                    "command": cmd_text, "command_tokens": count_tokens(cmd_text)})
        rec["total_tokens"] = rec["script_tokens"] + rec["command_tokens"]
        rec["status"] = "ready"
        if arm == "codesculpt" and var.get("status") == "pending":
            rec.update({"status": "pending", "needs": var.get("needs")})
            rec["script_tokens"] = rec["total_tokens"] = None  # the draft script is not the final one
            return
        exe = tools.get(arm)
        if exe is None:
            rec.update({"status": "skipped", "error": f"{arm} not found"})
            return
        self.run_dir = work / task["id"] / f"{arm}_{var['name']}"
        shutil.rmtree(self.run_dir, ignore_errors=True)
        self.run_dir.mkdir(parents=True)
        vals = {**task_vals, **sets}
        vals.update(task.get("_asset_paths", {}))
        self.out_path = self.run_dir / out_name
        if arm == "codesculpt":
            shutil.copy2(script_file, self.run_dir / "codesculpt.sculpt")
            for k in ("HDRI_PATH", "TEX_DIR"):
                if k in vals:  # phase 2: assets next to the script
                    src = Path(vals[k])
                    for f in ([src] if src.is_file() else sorted(src.glob("*"))):
                        shutil.copy2(f, self.run_dir / f.name)
            self.steps = [[str(exe)] + [fill(a, {**vals, "script": "codesculpt.sculpt", "out": out_name}) for a in var["cmd"]]]
            return
        vals["OUT_PATH"] = str(self.out_path)
        if task.get("_model_glb"):
            vals["MODEL_GLB"] = task["_model_glb"]
        if var.get("frames"):
            self.frames_dir = self.run_dir / "frames"
            vals["FRAMES_DIR"] = str(self.frames_dir)
        bscript = blender_script(task, vals, self.run_dir)
        self.steps = [[str(exe), "-b", "--factory-startup", "--python-exit-code", "1", "-P", str(bscript)]]
        if var.get("frames"):
            ff = tools.get("ffmpeg")
            if ff is None:
                rec.update({"status": "skipped", "error": "ffmpeg not found (FFMPEG_BIN) for the GIF step"})
                return
            self.steps.append([str(ff), "-y", "-v", "error", "-framerate", str(vals.get("FPS", 24)), "-start_number", "1",
                               "-i", str(self.frames_dir / "f_%04d.png"), "-vf", GIF_FILTER, "-loop", "0", str(self.out_path)])

    @property
    def runnable(self) -> bool:
        return self.rec["status"] == "ready" and (self.last is None or self.last.exit_code == 0)

    def _once(self, timeout: float) -> Tuple[RunStats, List[RunStats]]:
        if self.out_path.exists():
            self.out_path.unlink()
        if self.frames_dir is not None:
            shutil.rmtree(self.frames_dir, ignore_errors=True)
            self.frames_dir.mkdir()
        st, parts = run_steps(self.steps, self.run_dir, timeout)
        self.last = st
        return st, parts

    def warmup(self, timeout: float) -> None:
        st, _ = self._once(timeout)
        self.warm.append(round(st.wall_ms, 1))

    def timed(self, timeout: float, ext_cpu: float, waited_s: float) -> None:
        load = round(os.getloadavg()[0], 2)
        st, parts = self._once(timeout)
        text = st.stdout + "\n" + st.stderr
        r: Dict[str, Any] = {"wall_ms": round(st.wall_ms, 1), "cpu_s": round(st.cpu_s, 2), "rss_mb": round(st.peak_rss_bytes / 1e6, 1),
                             "load_1m": load, "other_cpu_pct": ext_cpu, "idle_wait_s": waited_s, "exit": st.exit_code}
        if self.arm == "codesculpt":
            r["eval_ms"] = _num(r"OK \[([\d.]+)ms\]", text)
        else:
            m = re.search(r"BENCH_JSON (\{.*\})", text)
            if m:
                bj = json.loads(m.group(1))
                r["render_ms"] = None if bj.get("render_ms") is None else round(bj["render_ms"], 1)
                r["script_ms"] = round(bj["script_ms"], 1)
                self.rec["blender_settings"] = {k: bj.get(k) for k in ("engine", "threads", "threads_mode", "device", "view_transform")}
            imp = _num(r"glTF import finished in ([\d.]+)s", text)
            r["import_ms"] = None if imp is None else round(imp * 1000, 1)
            if len(parts) > 1:
                r["blender_ms"] = round(parts[0].wall_ms, 1)
                r["ffmpeg_ms"] = round(parts[1].wall_ms, 1)
        self.runs.append(r)

    def finish(self, outputs: Path, gate: Dict[str, Any]) -> Dict[str, Any]:
        rec = self.rec
        if rec["status"] != "ready":
            return rec
        last, runs = self.last, self.runs
        ok = last is not None and last.exit_code == 0 and self.out_path.exists() and self.out_path.stat().st_size > 0 and bool(runs)
        rec["status"] = "ok" if ok else "failed"
        rec["warmup_ms"] = self.warm
        rec["load_gate"] = gate
        rec["runs"] = runs
        rec["output"] = output_info(self.out_path, self.frames_dir)
        if runs:
            walls = [r["wall_ms"] for r in runs]
            med = lambda k: round(statistics.median([r[k] for r in runs if r.get(k) is not None]), 2) if any(r.get(k) is not None for r in runs) else None  # noqa: E731
            rec.update({
                "wall_ms_median": round(statistics.median(walls), 1),
                "wall_ms_min": min(walls), "wall_ms_max": max(walls),
                # run-to-run noise: standard deviation over mean of the timed runs
                "wall_cv": round(statistics.stdev(walls) / statistics.mean(walls), 3) if len(walls) > 1 else None,
                "cpu_s_median": med("cpu_s"),
                "peak_rss_mb": max(r["rss_mb"] for r in runs),
                "load_1m_max": max(r["load_1m"] for r in runs),
                "other_cpu_pct_max": max(r["other_cpu_pct"] for r in runs),
            })
            rec["cores_used"] = round(rec["cpu_s_median"] / (rec["wall_ms_median"] / 1000), 2) if rec["wall_ms_median"] else None
            for k in ("eval_ms", "render_ms", "script_ms", "import_ms", "blender_ms", "ffmpeg_ms"):
                v = med(k)
                if v is not None:
                    rec[k + "_median"] = round(v, 1)
        if not ok:
            rec["diag"] = scrub(((last.stderr + "\n" + last.stdout).strip() if last else "no run")[-900:], self.run_dir)
        else:
            keep = outputs / f"{self.task['id']}__{self.arm}__{self.var['name']}{''.join(self.out_path.suffixes)}"
            shutil.copy2(self.out_path, keep)
            rec["output_file"] = keep.name
        return rec


def bench_task(task: Dict[str, Any], arms: List[str], tools: Dict[str, Optional[Path]], work: Path,
               args: argparse.Namespace, sets: Dict[str, Any], outputs: Path) -> List[Dict[str, Any]]:
    """Warm up every variant, then interleave the timed runs round-robin (order reversed every other
    round) so load or thermal drift (a fanless laptop throttles under long all-core runs) hits every
    variant alike."""
    vs = [Variant(arm, var, task, tools, work, sets) for arm in ("codesculpt", "blender") if arm in arms for var in task.get(arm, [])]
    live = [v for v in vs if v.runnable]
    gate = wait_quiet(args.max_load, args.load_timeout, task["id"]) if live else {}
    for _ in range(args.warmup):
        for v in live:
            if v.runnable:
                v.warmup(args.timeout)
    for i in range(max(1, args.repeat)):
        for v in (live if i % 2 == 0 else live[::-1]):
            if v.runnable:
                cpu, waited = wait_idle(args.max_other_cpu, args.idle_timeout)
                v.timed(args.timeout, cpu, waited)
    return [v.finish(outputs, gate) for v in vs]


def model_eval(exe: Path, script: Path, work: Path, repeat: int) -> Dict[str, Any]:
    """The same CodeSculpt script evaluated with no outputs: process start + modelling only."""
    d = work / "_model_eval"
    d.mkdir(parents=True, exist_ok=True)
    shutil.copy2(script, d / "model.sculpt")
    walls, evals = [], []
    for _ in range(max(3, repeat)):
        st = run_measured([str(exe), "eval", "--scene", "model.sculpt"], d)
        walls.append(st.wall_ms)
        e = _num(r"OK \[([\d.]+)ms\]", st.stdout + st.stderr)
        if e is not None:
            evals.append(e)
    return {"wall_ms_median": round(statistics.median(walls), 1), "eval_ms_median": round(statistics.median(evals), 1) if evals else None}


def startup(exe: Path, arm: str, work: Path, runs: int = 4) -> Dict[str, Any]:
    d = work / f"_startup_{arm}"
    d.mkdir(parents=True, exist_ok=True)
    if arm == "codesculpt":
        (d / "t.sculpt").write_text('units("mm")\ncube = box(10, 10, 10)\n')
        cmd = [str(exe), "eval", "t.sculpt"]
    else:
        cmd = [str(exe), "-b", "--factory-startup", "--python-expr", "import bpy"]
    walls = [run_measured(cmd, d).wall_ms for _ in range(runs)]
    return {"first_ms": round(walls[0], 1), "warm_ms_median": round(statistics.median(walls[1:]), 1)}


# ----------------------------------------------------------------------------------------------
# Report
# ----------------------------------------------------------------------------------------------


def _f(v: Any, nd: int = 0) -> str:
    if v is None:
        return "-"
    if isinstance(v, (int, float)):
        return f"{v:,.{nd}f}"
    return str(v)


def _secs(ms: Optional[float]) -> str:
    if ms is None:
        return "-"
    return f"{ms:.0f} ms" if ms < 1000 else f"{ms / 1000:.2f} s"


def _wall(r: Dict[str, Any]) -> str:
    """Median wall time plus the run-to-run noise (coefficient of variation) when there are several runs."""
    s = _secs(r.get("wall_ms_median"))
    return s + (f" (±{100 * r['wall_cv']:.0f}%)" if r.get("wall_cv") is not None else "")


def three_way_reference() -> Optional[Dict[str, Any]]:
    """Task g: the modelling + export numbers from the newest three_way_<date>.json (not re-run)."""
    files = sorted(RESULTS_DIR.glob("three_way_*.json"))
    if not files:
        return None
    doc = json.loads(files[-1].read_text())
    out: Dict[str, Any] = {"file": f"bench/results/{files[-1].name}", "date": doc.get("date"), "host": doc.get("host"),
                           "power": doc.get("power"), "repeat": doc.get("repeat"), "arms": {}}
    for arm in ("codesculpt", "blender"):
        rows = [r for r in doc.get("results", []) if r["arm"] == arm]
        if not rows:
            continue
        a = doc["arms"].get(arm, {})
        out["arms"][arm] = {
            "version": a.get("version"), "passed": f"{sum(1 for r in rows if r['passed'])}/{len(rows)}",
            "median_task_wall_ms": statistics.median(r["wall_ms_median"] for r in rows),
            "max_rss_mb": max(r["peak_rss_mb"] for r in rows),
            "script_tokens": sum(r["script_tokens"] for r in rows),
            "helper_tokens": sum(r.get("helper_tokens", 0) for r in rows),
            "warm_start_ms": a.get("warm_start_ms"),
        }
    return out


def markdown_report(doc: Dict[str, Any]) -> str:
    h = doc["host"]
    L: List[str] = [f"# Render benchmark: CodeSculpt vs Blender {doc['blender'].get('version_short', '')} - {doc['date']}", ""]
    L.append(f"Machine: {h.get('model', '')} {h.get('cpu', '')}, {h.get('logical_cpus')} cores"
             + (f" ({h.get('performance_cores')} performance + {h.get('efficiency_cores')} efficiency)" if h.get("performance_cores") else "")
             + f", {h.get('memory_gb', '?')} GB, macOS {h.get('macos', '')} ({h.get('os')})" + (f", {h['power']}" if h.get("power") else "") + ".")
    cs = doc["codesculpt"]
    gi = cs.get("git", {})
    dirty = ""
    if gi.get("dirty"):
        dirty = f" (uncommitted: {', '.join(gi['dirty_files'])})" if gi.get("dirty_files") else " (dirty)"
    L.append(f"CodeSculpt: {cs.get('version')} at {gi.get('sha')}{dirty}"
             f" on {cs.get('git', {}).get('branch')}, build: {cs.get('build_note')}. Blender: {doc['blender'].get('version')}"
             f" ({doc['blender'].get('hash', '')}). GIF step: {doc.get('ffmpeg', {}).get('version', '-')}.")
    runs = [r for rec in doc["results"] for r in rec.get("runs", [])]
    loads = sorted(r["load_1m"] for r in runs)
    other = sorted(r.get("other_cpu_pct", 0) for r in runs)
    gates = [rec.get("load_gate", {}) for rec in doc["results"] if rec.get("load_gate")]
    gated_tasks = {rec["task"]: rec.get("load_gate", {}).get("gate") for rec in doc["results"] if rec.get("load_gate")}
    late = sum(1 for g in gated_tasks.values() if g == "timed out")
    idle_late = sum(1 for r in runs if r.get("idle_wait_s", 0) >= doc.get("idle_timeout_s", 1e9) - 1)
    load_txt = ""
    if loads:
        load_txt = (f" Machine load during the {len(runs)} timed runs: 1-minute load average {loads[0]:.0f} .. {loads[-1]:.0f} "
                    f"(median {statistics.median(loads):.0f}), other processes {other[0]:.0f} .. {other[-1]:.0f}% CPU (median "
                    f"{statistics.median(other):.0f}%; 100% = one core). The harness waited up to {doc.get('load_timeout_s', '?'):.0f} s "
                    f"per task for a load below {doc['max_load']} ({late} of {len(gated_tasks)} tasks went ahead without it) and up to "
                    f"{doc.get('idle_timeout_s', '?'):.0f} s per run for other processes below {doc.get('max_other_cpu', '-')}% "
                    f"({idle_late} of {len(runs)} runs went ahead without it): the machine was shared, see the noise column."
                    if gates else "")
    L.append(f"Wall time = median of {doc['repeat']} runs after {doc['warmup']} warm-up run(s), process start included; the "
             f"variants of a task run interleaved round-robin." + load_txt + f" Script tokens: {doc['token_method']}."
             + (f" Parameter overrides: {doc['sets']} (not a like-for-like run)." if doc.get("sets") else ""))
    L.append("")
    L.append(f"Contact sheet (all outputs side by side, judge the quality there): `{doc.get('contact_sheet', '-')}`")
    L.append("")
    recs = doc["results"]
    by = {(r["task"], r["arm"], r["variant"]): r for r in recs}
    L.append("## Summary")
    L.append("")
    L.append("| Task | CodeSculpt | wall (noise) | RSS MB | tokens (script + cmd) | Blender | wall (noise) | RSS MB | tokens (script + cmd), of which helper | Blender / CodeSculpt: wall | CPU s | tokens |")
    L.append("|---|---|---|---|---|---|---|---|---|---|---|---|")
    for t in doc["tasks"]:
        csv = [r for r in recs if r["task"] == t["id"] and r["arm"] == "codesculpt"]
        pairs = [(c, by.get((t["id"], "blender", v))) for c in csv for v in ([c["vs"]] if isinstance(c.get("vs"), str) else c.get("vs") or [])]
        for c, b in pairs:
            if b is None:
                continue
            ratio = cpu_ratio = tok_ratio = "-"
            if c.get("status") == "ok" and b.get("status") == "ok":
                ratio = f"**{b['wall_ms_median'] / c['wall_ms_median']:.1f}x**"
                if c.get("cpu_s_median") and b.get("cpu_s_median"):
                    cpu_ratio = f"{b['cpu_s_median'] / c['cpu_s_median']:.1f}x"
                tok_ratio = f"{b['total_tokens'] / c['total_tokens']:.1f}x"
            cwall = "pending feature" if c.get("status") == "pending" else _wall(c)
            ctok = "-" if c.get("status") == "pending" else f"{c['script_tokens']} + {c['command_tokens']}"
            L.append(f"| {t.get('letter')}. {t['id']} | {c['label']} | {cwall} | {_f(c.get('peak_rss_mb'), 1)} | {ctok} | "
                     f"{b['label']} | {_wall(b) if b.get('status') == 'ok' else b.get('status')} | {_f(b.get('peak_rss_mb'), 1)} | "
                     f"{b['script_tokens']} + {b['command_tokens']}, {b['helper_tokens']} | {ratio} | {cpu_ratio} | {tok_ratio} |")
    g = doc.get("three_way")
    if g and g["arms"].get("codesculpt") and g["arms"].get("blender"):
        c, b = g["arms"]["codesculpt"], g["arms"]["blender"]
        L.append(f"| g. modelling + export (reference, not re-run) | 7 maker tasks, {c['passed']} passed | {_secs(c['median_task_wall_ms'])} median task | "
                 f"{_f(c['max_rss_mb'], 1)} | {c['script_tokens']} (sum) | bpy, {b['passed']} passed | {_secs(b['median_task_wall_ms'])} | "
                 f"{_f(b['max_rss_mb'], 1)} | {b['script_tokens']} (sum), {b['helper_tokens']} | "
                 f"**{b['median_task_wall_ms'] / c['median_task_wall_ms']:.0f}x** | - | {b['script_tokens'] / c['script_tokens']:.1f}x |")
    L.append("")
    L.append("## All runs")
    L.append("")
    L.append("| Task | Arm | Variant | Status | Wall median (noise) | min .. max | CPU s | Cores used | Render step | Peak RSS MB | Output | Script tok | helper | cmd tok | Max load / other CPU % |")
    L.append("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|")
    for r in recs:
        if r.get("status") in ("pending", "skipped"):
            L.append(f"| {r['task']} | {r['arm']} | {r['variant']} | {r['status']}: {r.get('needs') or r.get('error', '')} | - | - | - | - | - | - | - | - | - | {r['command_tokens']} | - |")
            continue
        o = r.get("output", {})
        out = f"{o.get('bytes', 0) / 1024:.0f} KB {o.get('size', '')}" + (f", {o['frames']} frames" if o.get("frames") else "")
        step = "-"
        if r["arm"] == "blender":
            step = _secs(r.get("render_ms_median")) + (f" + ffmpeg {_secs(r.get('ffmpeg_ms_median'))}" if r.get("ffmpeg_ms_median") else "")
            if r.get("import_ms_median") is not None:
                step += f" (glTF import {_secs(r['import_ms_median'])})"
        elif r.get("eval_ms_median") is not None:
            step = f"eval {_secs(r['eval_ms_median'])}"
        L.append(f"| {r['task']} | {r['arm']} | {r['label']} | {r['status']} | {_wall(r)} | "
                 f"{_secs(r.get('wall_ms_min'))} .. {_secs(r.get('wall_ms_max'))} | {_f(r.get('cpu_s_median'), 2 if (r.get('cpu_s_median') or 0) < 1 else 1)} | {_f(r.get('cores_used'), 1)} | {step} | "
                 f"{_f(r.get('peak_rss_mb'), 1)} | {out} | {r['script_tokens']} | {r['helper_tokens']} | {r['command_tokens']} | {_f(r.get('load_1m_max'), 1)} / {_f(r.get('other_cpu_pct_max'), 0)} |")
    L.append("")
    L.append("Context: process start alone (trivial script, median of 3 after a first run): "
             + ", ".join(f"{a} {_secs(v['warm_ms_median'])} (first {_secs(v['first_ms'])})" for a, v in doc.get("startup", {}).items()) + ". "
             + ("CodeSculpt evaluating the mug with no render (start + modelling, included in its a/b times): "
                f"{_secs(doc['model_eval']['wall_ms_median'])} wall, {_secs(doc['model_eval']['eval_ms_median'])} eval." if doc.get("model_eval") else ""))
    L.append("")
    L.append("## Honesty notes")
    L.append("")
    notes = list(doc.get("notes", []))
    power = doc["host"].get("power") or ""
    if "battery" in power or "Low Power" in power:
        notes.insert(0, f"Power: measured on {power}. Absolute times are slower than on AC power (Low Power Mode costs "
                        "roughly 2x on this laptop); both arms ran under the same conditions, interleaved, so the ratios are "
                        "the comparable number, not the absolute seconds.")
    for n in notes:
        L.append(f"- {n}")
    L.append("")
    pend = [r for r in recs if r.get("status") == "pending"]
    if pend:
        L.append("## Pending (phase 2)")
        L.append("")
        for r in pend:
            L.append(f"- {r['task']} / {r['variant']}: {r['needs']}")
        L.append("")
    return "\n".join(L) + "\n"


NOTES = [
    "Render quality differs: look at the contact sheet before reading the times. Cycles is a far more capable "
    "renderer (light tree, full Principled BSDF, OpenImageDenoise, AgX colour management, many more features); the "
    "CodeSculpt studio renderer is a small CPU path tracer (Lambert + GGX, next-event estimation with multiple importance "
    "sampling for script lights and HDRI maps, an edge-aware a-trous denoiser below 256 spp, ACES-fitted tone map). At 16 "
    "spp the CodeSculpt studio GIF is visibly grainier than Cycles 16 spp + OIDN.",
    "Same samples per pixel is not the same noise: the two path tracers sample lights and BSDFs differently and denoise "
    "differently, so 64 spp on each side does not give equal noise or an equal image. Cycles runs with adaptive sampling "
    "off (fixed spp like CodeSculpt) and max bounces 4 (CodeSculpt's depth); Cycles' own defaults (adaptive sampling, "
    "12 bounces) would change its time.",
    "Denoiser: both sides have one, so the matched rows have it on (CodeSculpt's built-in filter, Cycles OIDN on the CPU). "
    "The extra `Cycles CPU, no denoiser` row shows Cycles without OIDN.",
    "Threads: the CodeSculpt studio path tracer uses every logical core (min(available_parallelism, 32)); its raster "
    "preview is single-threaded. Cycles uses `render.threads` AUTO (see blender_settings in the JSON). Workbench and "
    "EEVEE render on the GPU through Metal: Blender has no CPU raster path, so the preview and raster-turntable rows are "
    "CPU (CodeSculpt) against GPU (Blender). The CPU s / cores-used columns show what each process really used.",
    "Wall time includes process start on both sides (Blender 1-1.5 s, see Context) and, for Blender, the glTF import of "
    "the mesh. CodeSculpt's a/b times include evaluating the model script (boolean, fillet, revolve, sweep); Blender "
    "imports the GLB that CodeSculpt exported from the same script, so both render the same triangles and Blender does "
    "no modelling here (modelling in bpy is task g, the three_way suite).",
    "Tokens: CodeSculpt's a/b script is the whole model (the render is two CLI flags); Blender's script imports the "
    "mesh and sets up the render. `helper` = the blender.py blocks between `# helper:` and `# end helper` (auto-framing "
    "camera, studio floor and lights) that CodeSculpt does by itself; they are counted in the script tokens too. The "
    "harness header (paths, size, spp, engine constants and timing hooks) is not counted, like three_way's OUT_PATH.",
    "Studio still, HDRI still and turntable: CodeSculpt frames the shot itself; Blender's helper uses the same camera "
    "direction and 28 degree vertical field of view with an 8% margin (camera_fit_coords), or ortho along the raster "
    "preview's iso direction. Blender's studio is a floor plane, a light grey world and a soft sun, matched by eye to "
    "CodeSculpt's built-in studio, not identical.",
    "Lit scene and textured still: both sides set the same camera (position, aim point, 30 degree vertical field of view) "
    "and the same area lights (position, aim, size, watts; CodeSculpt's light units are Blender's: an area light of P W "
    "gives P / (pi d^2) W/m^2 facing it). Colours are the same values (CodeSculpt takes sRGB, bpy takes linear; the bpy "
    "scripts hold the converted numbers). The world colour is the same; CodeSculpt's `backdrop=false` drops its floor so "
    "the stage / floor parts are the only ground on both sides.",
    "Photo texture: the same three generated pictures (colour, roughness, height) box-projected with one repeat per 40 mm. "
    "Relief strength is not comparable one to one (CodeSculpt `bump=1` default vs a Blender Bump node at 2 mm), and the "
    "box-projection blend differs (Blender `projection_blend` 0.2).",
    "HDRI still: both sides light the mug with the same generated .hdr in the same orientation (checked by the sun's "
    "shadow direction). CodeSculpt's default `backdrop=true` shows a plain backdrop behind the floor; Blender shows the "
    "map itself behind its floor plane.",
    "Tone mapping differs: CodeSculpt uses an ACES-fitted curve, Blender 5.2 AgX (its default view transform), so the "
    "same scene reads with different contrast and saturation.",
    "Quick preview: Workbench is the Blender path compared, because it is what CodeSculpt's `--render x.png` is: a "
    "z-buffer raster with fixed studio lighting, flat material colours and an outline, no shadows or bounce light, "
    "and Blender's fastest engine. EEVEE (16 samples) is shown for reference; it adds shadows and reflections.",
    "Turntable: CodeSculpt writes the GIF itself (`--render x.gif` raster, `x.studio.gif` path traced at 16 spp), its "
    "frames evaluated and drawn on every core. Because the script sets a camera, CodeSculpt circles the camera round the "
    "mug while Blender turns the mug in front of a fixed camera: the same 48 views of the model, but the light moves "
    "relative to the model differently. The Blender turntable renders PNG frames (persistent data on for Cycles) and "
    "ffmpeg turns them into the GIF; the ffmpeg step is included in the wall time and shown in the Render step column. "
    "GIF palettes differ (CodeSculpt's own quantiser vs ffmpeg palettegen), so file sizes are not a quality measure.",
    "Noise: the numbers in brackets are the run-to-run spread (standard deviation / mean of the timed runs). The machine "
    "was shared with other jobs (load and other processes' CPU per run are in the JSON and the full table), so wall "
    "times can move by tens of percent between runs; CPU seconds are steadier under load than wall time for CPU-bound "
    "rows, which is why the summary also gives the CPU-time ratio (it means little for the GPU rows, Workbench / EEVEE).",
    "Script tokens are o200k_base counts from tiktoken when it imports, otherwise bytes/4 (the header says which). "
    "Task g (modelling + export) is the three_way suite's numbers from its own run, on its own date and power state; it "
    "was not re-run here.",
]


def build_sheet(doc: Dict[str, Any], outputs: Path, path: Path) -> None:
    rows = []
    for t in doc["tasks"]:
        cells = []
        for r in [x for x in doc["results"] if x["task"] == t["id"]]:
            if r["status"] == "pending":
                cells.append((f"codesculpt {r['variant']}", "pending feature", None))
                continue
            f = outputs / r["output_file"] if r.get("output_file") else outputs / "missing"
            cap2 = r["label"] + (f", {_secs(r.get('wall_ms_median'))}" if r.get("wall_ms_median") else "")
            cells.append((f"{r['arm']} {r['variant']}", cap2, f))
        rows.append((f"{t.get('letter')}. {t['id'].replace('_', ' ')}", cells))
    ri.contact_sheet(path, f"CodeSculpt vs Blender render benchmark {doc['date']}", rows)


# ----------------------------------------------------------------------------------------------
# Main
# ----------------------------------------------------------------------------------------------


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--tasks", default=",".join(TASK_ORDER))
    ap.add_argument("--arms", default="codesculpt,blender")
    ap.add_argument("--repeat", type=int, default=5, help="timed runs per variant (median reported)")
    ap.add_argument("--warmup", type=int, default=1, help="untimed runs before the timed ones")
    ap.add_argument("--max-load", type=float, default=3.0, help="wait until the 1-min load average is below this (0 = off)")
    ap.add_argument("--load-timeout", type=float, default=4 * 3600, help="seconds to wait for a quiet machine per block")
    ap.add_argument("--max-other-cpu", type=float, default=150.0,
                    help="before every timed run wait until other processes use less than this CPU percent (0 = off)")
    ap.add_argument("--idle-timeout", type=float, default=120, help="seconds to wait for --max-other-cpu before each run")
    ap.add_argument("--timeout", type=float, default=3600, help="seconds per run before the child is stopped")
    ap.add_argument("--set", action="append", default=[], metavar="KEY=VALUE", help="override a task parameter on both sides (smoke tests)")
    ap.add_argument("--build-note", default=os.environ.get("CODESCULPT_BUILD_NOTE", "unknown (pass --build-note)"))
    ap.add_argument("--tag", default="", help="suffix for the result files (e.g. smoke)")
    ap.add_argument("--work-dir", default=str(CACHE_DIR / "render_runs"))
    ap.add_argument("--out", default=None, help="JSON output path (default bench/results/render_<date>[_<tag>].json)")
    ap.add_argument("--report", default=None, metavar="JSON", help="only redo the markdown (and the sheet if outputs exist)")
    args = ap.parse_args()

    if args.report:
        src = Path(args.report)
        doc = json.loads(src.read_text())
        doc["notes"] = NOTES
        outputs = Path(args.work_dir) / doc["run_id"] / "outputs"
        if outputs.is_dir():
            build_sheet(doc, outputs, src.with_name(src.stem + "_contact.png"))
        src.write_text(json.dumps(doc, indent=2))
        src.with_suffix(".md").write_text(markdown_report(doc))
        print(markdown_report(doc))
        return 0

    sets: Dict[str, Any] = {}
    for s in args.set:
        k, _, v = s.partition("=")
        sets[k.strip()] = json.loads(v) if re.fullmatch(r"-?\d+(\.\d+)?|true|false", v.strip()) else v
    arms = [a.strip() for a in args.arms.split(",") if a.strip()]
    tasks = load_tasks([t.strip() for t in args.tasks.split(",") if t.strip()])
    date = _dt.date.today().isoformat()
    run_id = date + (f"_{args.tag}" if args.tag else "")
    work = Path(args.work_dir) / run_id
    outputs = work / "outputs"
    shutil.rmtree(outputs, ignore_errors=True)
    outputs.mkdir(parents=True)

    cs_exe, bl_exe, ff_exe = find_codesculpt(), find_blender(), find_ffmpeg()
    if cs_exe is None:
        print("[codesculpt] target/release/codesculpt missing: cargo build --release -p codesculpt-cli", flush=True)
    tools: Dict[str, Optional[Path]] = {"codesculpt": cs_exe if "codesculpt" in arms else None,
                                        "blender": bl_exe if "blender" in arms else None, "ffmpeg": ff_exe}
    bver = _out([str(bl_exe), "--version"]) if bl_exe else ""
    doc: Dict[str, Any] = {
        "date": date, "run_id": run_id, "host": host_info(), "token_method": TOKEN_METHOD,
        "repeat": args.repeat, "warmup": args.warmup, "max_load": args.max_load, "max_other_cpu": args.max_other_cpu, "idle_timeout_s": args.idle_timeout, "load_timeout_s": args.load_timeout, "sets": sets,
        "load_avg_start": [round(x, 2) for x in os.getloadavg()],
        "codesculpt": {"exe": portable(cs_exe), "version": _out([str(cs_exe), "version"]) if cs_exe else None,
                       "git": git_sha(), "build_note": args.build_note,
                       "binary_bytes": cs_exe.stat().st_size if cs_exe else None},
        "blender": {"exe": portable(bl_exe), "version": bver.splitlines()[0] if bver else None,
                    "version_short": " ".join((bver.splitlines()[0] if bver else "").split()[1:2]),
                    "hash": next((ln.split(":", 1)[1].strip() for ln in bver.splitlines() if "build hash" in ln), "")},
        "ffmpeg": {"exe": portable(ff_exe), "version": " ".join(_out([str(ff_exe), "-version"]).split()[:3]) if ff_exe else None},
        "tasks": [{"id": t["id"], "letter": t.get("letter"), "title": t["title"]} for t in tasks],
        "notes": NOTES, "results": [],
    }
    # drift check: task copies of a gallery model must still match it
    for t in tasks:
        if t.get("source") and t["id"] in ("studio_still", "quick_preview"):
            if (ROOT_DIR / t["source"]).read_text() != (t["dir"] / "codesculpt.sculpt").read_text():
                print(f"[warn] {t['id']}/codesculpt.sculpt differs from {t['source']}", flush=True)
    gate = wait_quiet(args.max_load, args.load_timeout, "startup")
    doc["startup"] = {}
    if cs_exe:
        doc["startup"]["codesculpt"] = startup(cs_exe, "codesculpt", work)
    if bl_exe:
        doc["startup"]["blender"] = startup(bl_exe, "blender", work)
    doc["startup_gate"] = gate
    if cs_exe and any(t.get("model") for t in tasks):
        doc["model_eval"] = model_eval(cs_exe, TASK_DIR / "studio_still" / "codesculpt.sculpt", work, args.repeat)

    for t in tasks:
        tw = work / t["id"]
        tw.mkdir(parents=True, exist_ok=True)
        t["_asset_paths"] = ensure_assets(t.get("assets", []), work / "assets")
        if t.get("model") and cs_exe:
            glb = tw / "model.glb"
            st = run_measured([str(cs_exe), "eval", "--scene", "--out", str(glb), str(TASK_DIR / t["model"])], tw)
            if st.exit_code != 0:
                print(f"[{t['id']}] model export failed: {st.stderr[-300:]}", flush=True)
            t["_model_glb"] = str(glb)
        for rec in bench_task(t, arms, tools, work, args, sets, outputs):
            doc["results"].append(rec)
            print(f"{t['id']:15s} {rec['arm']:10s} {rec['variant']:11s} {rec['status']:8s} "
                  f"wall {_secs(rec.get('wall_ms_median')):>9s} cpu {_f(rec.get('cpu_s_median'), 1):>6s}s "
                  f"rss {_f(rec.get('peak_rss_mb'), 0):>5s} MB tok {rec.get('script_tokens')}+{rec['command_tokens']}"
                  f" (helper {rec['helper_tokens']}) load {_f(rec.get('load_1m_max'), 1)} other-cpu {_f(rec.get('other_cpu_pct_max'), 0)}%", flush=True)
            if rec.get("diag"):
                print("      " + rec["diag"].replace("\n", "\n      ")[-600:], flush=True)
    doc["three_way"] = three_way_reference()
    doc["load_avg_end"] = [round(x, 2) for x in os.getloadavg()]

    RESULTS_DIR.mkdir(parents=True, exist_ok=True)
    out_json = Path(args.out) if args.out else RESULTS_DIR / f"render_{run_id}.json"
    sheet = out_json.with_name(out_json.stem + "_contact.png")
    try:
        doc["contact_sheet"] = str(sheet.resolve().relative_to(ROOT_DIR))
    except ValueError:
        doc["contact_sheet"] = scrub(str(sheet))
    print("[sheet] building the contact sheet", flush=True)
    build_sheet(doc, outputs, sheet)
    out_json.write_text(json.dumps(doc, indent=2))
    md = markdown_report(doc)
    out_json.with_suffix(".md").write_text(md)
    print("\n" + md)
    print(f"Saved {out_json}, {out_json.with_suffix('.md')} and {sheet}; outputs in {outputs}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
