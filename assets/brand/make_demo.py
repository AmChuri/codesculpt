#!/usr/bin/env python3
"""Build the README demo GIF, the launch MP4 and the Product Hunt stills from real CodeSculpt runs.

Three scenes (demo/knob.sculpt, demo/tag.sculpt, demo/box.sculpt): a request line, the script typed
out, the studio render turning, then the real `--terse` check output. An end card shows the logo,
the pitch, the install lines and the links. Everything on screen comes from a run of the binary:

  1. renders  path-traced studio frames (`--bg dark`) of each script, turned with `| rot(0, 0, a)`
              lines appended after the script (the turntable; nothing else is added). The studio
              camera frames every render on its own, so the frame list also carries the scale and
              shift that hold the camera still (computed from the part's vertices with the same rule
              as studio.rs).
  2. checks   wait for a quiet machine (1-minute load average under --max-load), then run the command
              shown in each scene on the script shown, in a scratch folder, five times, and keep the
              output of the median run; count the script's tokens (tiktoken o200k_base); slice the tag
              in OrcaSlicer (for the print still); write demo/checks.json with the load averages.
  3. data     demo.data.js in the work folder: scripts, output lines, tokens, frame paths, timings.
  4. frames   headless Chrome (over CDP, driven by node) shoots demo.html frame by frame.
  5. encode   ffmpeg: ../demo.gif (palettegen/paletteuse) and codesculpt-demo.mp4 (H.264).
  6. ph       Product Hunt stills (1270 x 760) and the 240 x 240 thumbnail.

Usage:
  python3 assets/brand/make_demo.py                 # everything (renders take 10 to 20 minutes)
  python3 assets/brand/make_demo.py --only frames   # one step: renders|checks|data|frames|encode|ph
  python3 assets/brand/make_demo.py --keep-frames   # keep the frame PNGs after encoding
  python3 assets/brand/make_demo.py --max-load 4 --max-wait 120   # timings wait for load < 4, 2 h at most
  CODESCULPT_GALLERY_ROOT=/path/to/checkout ...      # gallery still from another tree's gallery.json + renders
Needs: codesculpt (CODESCULPT_BIN, else PATH, else ~/.local/bin), OrcaSlicer, Google Chrome (CHROME),
node 22+, ffmpeg (FFMPEG, PATH, or the imageio-ffmpeg package), tiktoken (here or TIKTOKEN_PYTHON).
The MP4 and the stills go to launch/ in the repository (git-ignored; CODESCULPT_DEMO_DIR moves it),
the work files (renders, frames, data) to launch/work/.
Bambu Studio is never run: slicing uses OrcaSlicer.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import re
import shutil
import statistics
import struct
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
DEMO = HERE / "demo"
# Finished launch media (the MP4, the Product Hunt stills) in OUT, everything else in OUT/work.
# Both are git-ignored (`/launch/`); only ../demo.gif and demo/checks.json are committed.
OUT = Path(os.environ.get("CODESCULPT_DEMO_DIR") or ROOT / "launch")
WORK = OUT / "work"

SITE = "https://amchuri.github.io/codesculpt"
REPO = "https://github.com/AmChuri/codesculpt"
INSTALL = "curl -fsSL https://raw.githubusercontent.com/AmChuri/codesculpt/main/install.sh | sh"
INSTALL_ALT = ["npx -y codesculpt", "brew install AmChuri/codesculpt/codesculpt"]

# id, request line, command shown (and run) for the script, turntable start angle (picked so the
# studio's own framing changes least over the turn: 1.5% for the tag, 6% for the box)
SCENES = [
    ("knob", "make a knurled knob for a 6 mm D-shaft", ["eval", "--terse", "--print", "knob.sculpt"], 0),
    ("tag", "a two-colour key tag that says ADA",
     ["eval", "--scene", "--terse", "--print", "--out", "tag.bambu.3mf", "tag.sculpt"], 0),
    ("box", "a box with a slip-fit lid, teal and gold", ["eval", "--terse", "--print", "box.sculpt"], 6),
]
PRINT_SCENE = "tag"            # the multi-colour still
RUNS = 5                       # each command runs this often; the screen shows the median run
TURN_FPS = 15                  # studio frames per second of turntable
TURN_STEP = 2.0                # degrees per frame (30 degrees a second)
TURN_FRAMES = 37               # enough for the longest cut (2.4 s of model in the MP4)
RENDER_SIZE = (480, 520)       # the render card is 368 x 412 CSS px; 4/3 of that in the MP4
RENDER_SPP = 32
STILL_SIZE = (500, 610)        # hook still card (368 x 447 CSS px at 1270 x 760)
STILL_SPP = 96
STUDIO_BG = "dark"             # `--bg dark`: the model sits on the dark page, no light card
LOAD_POLL_S = 120              # checks: poll the load average this often while waiting for a quiet machine
GALLERY_ROOT = Path(os.environ.get("CODESCULPT_GALLERY_ROOT") or ROOT)   # gallery.json + assets/gallery/

# seconds from the start of each scene; the end card follows the last scene
CUTS = {
    # the GIF loop starts 2.6 s in (scene 1 finished), so its first frame shows script, model and check
    "gif": {"fps": 15, "scene": 3.8, "end": 2.4, "req": [0.10, 0.50], "code": [0.60, 1.55], "cmd": [1.60, 1.78],
            "model": 1.85, "line0": 1.95, "line_dt": 0.09, "fade_in": 0.18, "fade_out": 0.22, "start": 2.6},
    # the video opens on the logo card (its poster frame) and ends holding it
    "mp4": {"fps": 30, "scene": 5.2, "end": 3.6, "req": [0.15, 0.85], "code": [0.95, 2.35], "cmd": [2.45, 2.70],
            "model": 2.80, "line0": 2.92, "line_dt": 0.13, "fade_in": 0.25, "fade_out": 0.30, "intro": 1.5,
            "end_hold": True},
}
GIF_SIZE = (960, 540)
MP4_SIZE = (1280, 720)
PH_SIZE = (1270, 760)


def run(cmd, **kw) -> subprocess.CompletedProcess:
    return subprocess.run([str(c) for c in cmd], capture_output=True, text=True, **kw)


def codesculpt_bin() -> Path:
    for c in (os.environ.get("CODESCULPT_BIN"), shutil.which("codesculpt"), Path.home() / ".local/bin/codesculpt"):
        if c and Path(c).exists():
            return Path(c)
    sys.exit("codesculpt not found: set CODESCULPT_BIN or install it (see README)")


def chrome_bin() -> str:
    for c in (os.environ.get("CHROME"), "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
              shutil.which("google-chrome"), shutil.which("chromium"), shutil.which("chrome")):
        if c and Path(c).exists():
            return c
    sys.exit("Chrome not found: set CHROME=/path/to/chrome")


def ffmpeg_bin() -> str:
    for c in (os.environ.get("FFMPEG"), shutil.which("ffmpeg")):
        if c and Path(c).exists():
            return c
    try:
        import imageio_ffmpeg

        return imageio_ffmpeg.get_ffmpeg_exe()
    except ImportError:
        sys.exit("ffmpeg not found: set FFMPEG, put ffmpeg on PATH, or pip install imageio-ffmpeg")


def count_tokens(text: str) -> int:
    """Exact o200k_base count, via tiktoken here or in TIKTOKEN_PYTHON (no estimates on screen)."""
    try:
        import tiktoken

        return len(tiktoken.get_encoding("o200k_base").encode(text))
    except ImportError:
        pass
    py = os.environ.get("TIKTOKEN_PYTHON")
    if not py:
        sys.exit("tiktoken not available: pip install tiktoken or set TIKTOKEN_PYTHON")
    r = run([py, "-I", "-c", "import sys, tiktoken; print(len(tiktoken.get_encoding('o200k_base').encode(sys.stdin.read())))"],
            input=text)
    if r.returncode or not r.stdout.strip().isdigit():
        sys.exit(f"TIKTOKEN_PYTHON={py} could not count tokens:\n{r.stderr[-400:]}")
    return int(r.stdout.strip())


# ---------------------------------------------------------------------------------------- checks
def bbox_of(lines: list[str]) -> list[float]:
    """XY bounds of every part from the terse lines (`size=[..] at=[..]`)."""
    lo, hi = [math.inf, math.inf], [-math.inf, -math.inf]
    for l in lines:
        m = re.search(r"size=\[([^\]]+)\] at=\[([^\]]+)\]", l)
        if m:
            size, at = [list(map(float, g.split(","))) for g in m.groups()]
            for i in range(2):
                lo[i], hi[i] = min(lo[i], at[i]), max(hi[i], at[i] + size[i])
    return [round(v, 3) for v in (lo[0], lo[1], hi[0], hi[1])]


def gcode_paths(gcode: str, keep_every: float = 0.25) -> dict:
    """Extrusion moves of a sliced plate, per layer and filament, for the toolpath picture."""
    paths, cur, tool, z, absolute = [], None, 0, 0.0, True
    x = y = 0.0
    feature = ""
    for raw in gcode.splitlines():
        line = raw.strip()
        if line.startswith("; Z_HEIGHT:"):
            z = float(line.split(":")[1])
            continue
        if line.startswith("; FEATURE:"):
            feature = line.split(":", 1)[1].strip()
            cur = None
            continue
        if not line or line.startswith(";"):
            continue
        code = line.split(";")[0].split()
        if not code:
            continue
        op = code[0]
        if re.fullmatch(r"T\d+", op):
            n = int(op[1:])
            if n < 16:
                tool, cur = n, None
            continue
        if op == "G90":
            absolute = True
        elif op == "G91":
            absolute = False
        if op not in ("G0", "G1", "G2", "G3"):
            continue
        args = {a[0]: float(a[1:]) for a in code[1:] if len(a) > 1 and a[0] in "XYZEF" and re.fullmatch(r"-?[\d.]+", a[1:])}
        nx, ny = x, y
        if absolute:
            nx, ny = args.get("X", x), args.get("Y", y)
        extrude = op in ("G1", "G2", "G3") and args.get("E", 0) > 0 and ("X" in args or "Y" in args)
        if extrude and absolute and feature and feature != "Custom":
            if cur is None or cur["t"] != tool or cur["z"] != z:
                cur = {"t": tool, "z": z, "f": feature, "xy": [round(x, 2), round(y, 2)]}
                paths.append(cur)
            if math.dist((nx, ny), (cur["xy"][-2], cur["xy"][-1])) >= keep_every:
                cur["xy"] += [round(nx, 2), round(ny, 2)]
        else:
            cur = None
        x, y = nx, ny
    paths = [p for p in paths if len(p["xy"]) >= 4]
    part = [p for p in paths if p["f"] != "Prime tower"]   # frame the part; the tower stands apart
    xs = [v for p in part for v in p["xy"][0::2]]
    ys = [v for p in part for v in p["xy"][1::2]]
    paths.sort(key=lambda p: p["z"])
    return {"paths": paths, "bounds": [min(xs), min(ys), max(xs), max(ys)], "zmax": max(p["z"] for p in paths),
            "features": sorted({p["f"] for p in paths})}


def load_avg() -> list[float]:
    return [round(x, 2) for x in os.getloadavg()]


def wait_quiet(max_load: float, max_wait_min: float) -> dict:
    """Wait until the 1-minute load average is under max_load (poll every LOAD_POLL_S, max_wait_min at most).
    The `OK [.. ms]` times on screen depend on what else the machine is doing."""
    t0, polls = time.time(), []
    while True:
        la = load_avg()
        polls.append({"min": round((time.time() - t0) / 60, 1), "load_1_5_15": la})
        if la[0] < max_load:
            quiet = True
            break
        if time.time() - t0 + LOAD_POLL_S > max_wait_min * 60:
            quiet = False
            print(f"[check] load {la[0]} still >= {max_load} after {max_wait_min:g} min: measuring anyway", flush=True)
            break
        print(f"[check] load {la[0]} >= {max_load}, waiting {LOAD_POLL_S} s", flush=True)
        time.sleep(LOAD_POLL_S)
    return {"max_load": max_load, "quiet": quiet, "waited_min": round((time.time() - t0) / 60, 1),
            "poll_s": LOAD_POLL_S, "polls": polls}


def do_checks(exe: Path, max_load: float = 4.0, max_wait_min: float = 120) -> dict:
    wait = wait_quiet(max_load, max_wait_min)
    out = {"version": run([exe, "version"]).stdout.strip(), "date": time.strftime("%Y-%m-%d"),
           "load_avg_1_5_15": load_avg(), "load_wait": wait, "runs": RUNS, "scenes": {}}
    (WORK / "stl").mkdir(parents=True, exist_ok=True)
    for sid, ask, cmd, _a0 in SCENES:
        src = DEMO / f"{sid}.sculpt"
        text = src.read_text()
        runs = []
        load_before = load_avg()
        for _ in range(RUNS):
            with tempfile.TemporaryDirectory() as tmp:
                shutil.copy(src, Path(tmp) / src.name)
                # stdout and stderr in one stream, in the order a terminal shows them
                r = subprocess.run([str(exe), *cmd], cwd=tmp, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            lines = r.stdout.strip().splitlines()
            if r.returncode:
                sys.exit(f"{sid}: `codesculpt {' '.join(cmd)}` failed:\n" + "\n".join(lines))
            ms = next((float(m.group(1)) for l in lines if (m := re.match(r"OK \[([\d.]+)ms\]", l))), 0.0)
            runs.append((ms, lines))
        # show one whole run: the one with the median time (the machine may be busy with other work)
        runs.sort(key=lambda x: x[0])
        lines = runs[len(runs) // 2][1]
        stl = WORK / "stl" / f"{sid}.stl"
        r2 = run([exe, "eval", "--scene", "--out", stl, src])
        if r2.returncode:
            sys.exit(f"{sid}: stl export failed:\n{r2.stdout}{r2.stderr}")
        parts = [l for l in lines if l.startswith("- ")]
        rec = {
            "script": f"assets/brand/demo/{src.name}",
            "ask": ask,
            "cmd": "codesculpt " + " ".join(cmd),
            "output": lines,
            "lines": len(text.rstrip("\n").split("\n")),
            "tokens": count_tokens(text),
            "run_ms": [x[0] for x in runs],
            "load_avg_1_5_15": {"before": load_before, "after": load_avg()},
            "token_method": "tiktoken o200k_base",
            "watertight": bool(parts) and all(" ok " in l for l in parts),
            "print": next((l for l in lines if l.startswith("PRINT ")), ""),
            "bbox_xy": bbox_of(parts),
        }
        out["scenes"][sid] = rec
        print(f"[check] {sid:5s} {rec['tokens']} tokens  {lines[0] if lines else ''}  {rec['print']}", flush=True)
    out["load_avg_after"] = load_avg()
    # slice the multi-colour scene for the print still (OrcaSlicer; Bambu Studio is never run)
    src = DEMO / f"{PRINT_SCENE}.sculpt"
    slice_cmd = ["slice", src.name, "--slicer", "orca", "--out", f"{PRINT_SCENE}.gcode.3mf"]
    with tempfile.TemporaryDirectory() as tmp:
        shutil.copy(src, Path(tmp) / src.name)
        r = run([exe, *slice_cmd], cwd=tmp, timeout=900)
        lines = (r.stdout + r.stderr).strip().splitlines()
        g3 = Path(tmp) / f"{PRINT_SCENE}.gcode.3mf"
        if r.returncode or not g3.exists():
            sys.exit("slice failed:\n" + "\n".join(lines))
        with zipfile.ZipFile(g3) as z:
            gcode = z.read("Metadata/plate_1.gcode").decode()
        # the last line ends with the absolute output path: keep everything before " -> "
        lines = [l.split(" -> ")[0] + " -> …" if " -> " in l else l for l in lines]
    (WORK / "toolpaths.json").write_text(json.dumps(gcode_paths(gcode)))
    out["slice"] = {"scene": PRINT_SCENE, "cmd": "codesculpt " + " ".join(slice_cmd), "output": lines}
    print(f"[check] slice {lines[0] if lines else ''}", flush=True)
    (DEMO / "checks.json").write_text(json.dumps(out, indent=2, ensure_ascii=False) + "\n")
    return out


# ---------------------------------------------------------------------------------------- camera
# studio.rs frames each render itself: iso direction, 28 degree fov, every vertex inside 92% of the
# frame. Rotating a part changes that framing, so each frame gets the scale and shift that map it onto
# one fixed camera for the whole turn (exact at the aim point, close enough elsewhere for a 76 degree turn).
def _norm(v):
    n = math.sqrt(sum(c * c for c in v))
    return tuple(c / n for c in v)


def _dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


_DIR = _norm((0.95, -1.25, 0.95))
_FWD = tuple(-c for c in _DIR)
_RIGHT = _norm((_FWD[1] * 1 - 0, 0 - _FWD[0] * 1, 0.0))  # fwd x (0, 0, 1)
_UP = (_RIGHT[1] * _FWD[2] - _RIGHT[2] * _FWD[1], _RIGHT[2] * _FWD[0] - _RIGHT[0] * _FWD[2], _RIGHT[0] * _FWD[1] - _RIGHT[1] * _FWD[0])
_TH = math.tan(math.radians(28) / 2)


def stl_vertices(path: Path) -> list[tuple]:
    b = path.read_bytes()
    n = struct.unpack_from("<I", b, 80)[0]
    vs = set()
    for i in range(n):
        o = 84 + i * 50 + 12
        vs.update(struct.unpack_from("<9f", b, o)[k:k + 3] for k in (0, 3, 6))
    return list(vs)


def studio_camera(vs: list[tuple], aspect: float) -> tuple[tuple, float]:
    lo = [min(v[i] for v in vs) for i in range(3)]
    hi = [max(v[i] for v in vs) for i in range(3)]
    c = [(a + b) / 2 for a, b in zip(lo, hi)]
    radius = math.dist(lo, hi) / 2
    xs = [_dot((p[0] - c[0], p[1] - c[1], p[2] - c[2]), _RIGHT) for p in vs]
    ys = [_dot((p[0] - c[0], p[1] - c[1], p[2] - c[2]), _UP) for p in vs]
    mx, my = (min(xs) + max(xs)) / 2, (min(ys) + max(ys)) / 2
    c = tuple(c[i] + _RIGHT[i] * mx + _UP[i] * my for i in range(3))
    d = radius * 0.5
    for p in vs:
        q = (p[0] - c[0], p[1] - c[1], p[2] - c[2])
        x, y, z = abs(_dot(q, _RIGHT)), abs(_dot(q, _UP)), _dot(q, _FWD)
        d = max(d, x / (_TH * aspect * 0.92) - z, y / (_TH * 0.92) - z)
    return c, d


def turned(vs, angle, cx, cy):
    ca, sa = math.cos(math.radians(angle)), math.sin(math.radians(angle))
    return [((x - cx) * ca - (y - cy) * sa, (x - cx) * sa + (y - cy) * ca, z) for x, y, z in vs]


def hold_camera(stl: Path, angles: list[float], cx: float, cy: float, aspect: float) -> list[dict]:
    vs = stl_vertices(stl)
    cams = [studio_camera(turned(vs, a, cx, cy), aspect) for a in angles]
    # one fixed camera at the median distance: frames scale by a few percent either way; demo.html
    # draws the photo a little smaller than its card, edges faded into the backdrop's own grey
    d_ref = statistics.median(d for _, d in cams)
    c_ref = tuple(statistics.fmean(c[i] for c, _ in cams) for i in range(3))
    out = []
    for c, d in cams:
        dc = (c[0] - c_ref[0], c[1] - c_ref[1], c[2] - c_ref[2])
        out.append({"s": d / d_ref, "du": _dot(dc, _RIGHT) / (d_ref * _TH * aspect), "dv": _dot(dc, _UP) / (d_ref * _TH)})
    return out


# ---------------------------------------------------------------------------------------- renders
def turntable_script(sid: str, text: str, angle: float, cx: float, cy: float) -> str:
    """The scene script plus one turntable line per part (render only)."""
    names = [m.group(1) for m in re.finditer(r"^([A-Za-z]\w*(?:\s*,\s*[A-Za-z]\w*)*)\s*=", text, re.M)]
    parts = []
    for n in names:
        for p in (x.strip() for x in n.split(",")):
            if p not in parts and not p.isupper():
                parts.append(p)
    num = lambda v: f"{round(v, 3) + 0.0:g}"  # noqa: E731  (+ 0.0 turns -0 into 0)
    lines = [f"{p} = {p} | move({num(-cx)}, {num(-cy)}, 0) | rot(0, 0, {num(angle)})" for p in parts]
    return text.rstrip("\n") + "\n# turntable (render only)\n" + "\n".join(lines) + "\n"


def render(exe: Path, script: str, out: Path, size: tuple[int, int], spp: int) -> float:
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        f = Path(tmp) / "frame.sculpt"
        f.write_text(script)
        t0 = time.time()
        r = run([exe, "eval", "--strict", "--terse", "--scene", "--spp", spp, "--bg", STUDIO_BG, "--out", out, f],
                env=dict(os.environ, CODESCULPT_STUDIO_SIZE=f"{size[0]}x{size[1]}"))
        dt = time.time() - t0
    if r.returncode or not out.exists():
        sys.exit(f"render failed ({out.name}):\n{r.stdout}{r.stderr}")
    return dt


def scene_bbox(exe: Path, sid: str, cmd: list[str]) -> list[float]:
    """One untimed run of the scene command: the XY bounds of its parts (the turntable centre), plus the
    scene STL that holds the camera still. Same output as the timed runs in `checks`."""
    src = DEMO / f"{sid}.sculpt"
    with tempfile.TemporaryDirectory() as tmp:
        shutil.copy(src, Path(tmp) / src.name)
        r = subprocess.run([str(exe), *cmd], cwd=tmp, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if r.returncode:
        sys.exit(f"{sid}: `codesculpt {' '.join(cmd)}` failed:\n{r.stdout}")
    (WORK / "stl").mkdir(parents=True, exist_ok=True)
    r2 = run([exe, "eval", "--scene", "--out", WORK / "stl" / f"{sid}.stl", src])
    if r2.returncode:
        sys.exit(f"{sid}: stl export failed:\n{r2.stdout}{r2.stderr}")
    return bbox_of([l for l in r.stdout.splitlines() if l.startswith("- ")])


def do_renders(exe: Path) -> dict:
    log_path = WORK / "renders" / "log.json"
    log = json.loads(log_path.read_text()) if log_path.exists() else {}
    version = run([exe, "version"]).stdout.strip()
    for sid, _ask, cmd, a0 in SCENES:
        text = (DEMO / f"{sid}.sculpt").read_text()
        b = scene_bbox(exe, sid, cmd)
        cx, cy = (b[0] + b[2]) / 2, (b[1] + b[3]) / 2
        jobs = [(f"{i:03d}", a0 + TURN_STEP * i, RENDER_SIZE, RENDER_SPP) for i in range(TURN_FRAMES)]
        if sid == SCENES[0][0]:
            jobs.append(("still", a0 + TURN_STEP * 18, STILL_SIZE, STILL_SPP))   # hook still
        if sid == PRINT_SCENE:
            jobs.append(("print", a0 + 40, (760, 400), STILL_SPP))                # print still
        for name, angle, size, spp in jobs:
            script = turntable_script(sid, text, angle, cx, cy)
            key = hashlib.sha256(f"{script}|{size}|{spp}|{STUDIO_BG}|{version}".encode()).hexdigest()[:16]
            out = WORK / "renders" / sid / f"{name}.studio.png"
            if out.exists() and log.get(f"{sid}/{name}", {}).get("key") == key:
                continue
            dt = render(exe, script, out, size, spp)
            log[f"{sid}/{name}"] = {"key": key, "seconds": round(dt, 2), "angle": angle, "size": list(size), "spp": spp,
                                    "bg": STUDIO_BG, "version": version}
            log_path.write_text(json.dumps(log, indent=1))
            print(f"[render] {sid}/{name}.studio.png  {angle:g} deg  {dt:.1f} s", flush=True)
    total = sum(v["seconds"] for v in log.values())
    print(f"[render] {len(log)} frames, {total / 60:.1f} min of rendering in total", flush=True)
    return log


# ---------------------------------------------------------------------------------------- data
def do_data(checks: dict) -> None:
    scenes = []
    for sid, ask, cmd, a0 in SCENES:
        c = checks["scenes"][sid]
        text = (DEMO / f"{sid}.sculpt").read_text().rstrip("\n")
        b = c["bbox_xy"]
        hold = hold_camera(WORK / "stl" / f"{sid}.stl", [a0 + TURN_STEP * i for i in range(TURN_FRAMES)],
                           (b[0] + b[2]) / 2, (b[1] + b[3]) / 2, RENDER_SIZE[0] / RENDER_SIZE[1])
        frames = [{"src": (WORK / "renders" / sid / f"{i:03d}.studio.png").as_uri(), **{k: round(v, 5) for k, v in h.items()}}
                  for i, h in enumerate(hold)]
        out = [l for l in c["output"] if l.startswith(("NOTE: bambu slots:", "OK ", "- ", "PRINT "))]
        # the long command wraps after --print, like a shell line with a backslash
        words = c["cmd"].split(" ")
        cmd_lines = [c["cmd"]] if len(c["cmd"]) <= 46 else [" ".join(words[:5]) + " \\", "    " + " ".join(words[5:])]
        badges = []
        if c["watertight"]:
            badges.append({"text": "watertight", "kind": "ok"})
        if c["print"].endswith(": ok"):
            badges.append({"text": c["print"].replace(": ok", " ok"), "kind": "ok"})
        note = next((l for l in c["output"] if l.startswith("NOTE: bambu slots:")), None)
        if note:
            hexes = re.findall(r"#[0-9A-Fa-f]{6}", note)
            badges.append({"text": f"{len(hexes)} filaments · .bambu.3mf", "kind": "", "sw": hexes})
        scenes.append({"id": sid, "ask": ask, "file": f"{sid}.sculpt", "lines": text.split("\n"), "tokens": c["tokens"],
                       "cmd": c["cmd"], "cmd_lines": cmd_lines, "out": out, "badges": badges, "frames": frames,
                       "thumb": frames[len(frames) // 2]["src"]})
    gallery = json.loads((GALLERY_ROOT / "examples/gallery/gallery.json").read_text())
    models = gallery["models"]
    pick = ["pen-cup", "fidget-spinner", "desk-tidy", "plant-pot", "dice-tower", "wall-hook",
            "battery-organiser", "earbud-case", "spinning-top", "screw-tray", "trefoil-knot", "lowpoly-tree",
            "cottage", "mug", "desk-lamp", "chair", "lattice-sphere", "gearbox"]
    byid = {m["id"]: m for m in models}
    tiles = [{"title": byid[i]["title"], "lines": byid[i]["lines"], "src": (GALLERY_ROOT / byid[i]["renders"]["dark"]).as_uri()}
             for i in pick if i in byid]
    tp = json.loads((WORK / "toolpaths.json").read_text())
    note = next(l for l in checks["scenes"][PRINT_SCENE]["output"] if l.startswith("NOTE: bambu slots:"))
    slot_parts = re.findall(r"(\d+)=(#[0-9A-Fa-f]{6}) \(([^)]+)\)", note)
    grams = dict(re.findall(r"slot(\d+) ([\d.]+) g", checks["slice"]["output"][0]))
    tp["colors"] = {str(int(n) - 1): h for n, h, _ in slot_parts}
    data = {
        "version": checks["version"],
        "site": SITE, "repo": REPO, "install": INSTALL, "install_alt": INSTALL_ALT,
        "turn_fps": TURN_FPS,
        "cuts": CUTS,
        "scenes": scenes,
        "still": (WORK / "renders" / SCENES[0][0] / "still.studio.png").as_uri(),
        "gallery": {"count": len(models), "print": sum(m["kind"] == "print" and bool(m.get("slice")) for m in models),
                    "model": sum(m["kind"] == "model" for m in models),
                    "median_lines": statistics.median(m["lines"] for m in models), "tiles": tiles,
                    "url": SITE + "/gallery.html"},
        "print": {"scene": PRINT_SCENE, "still": (WORK / "renders" / PRINT_SCENE / "print.studio.png").as_uri(),
                  "slice_cmd": checks["slice"]["cmd"], "slice_out": checks["slice"]["output"],
                  "slots": [{"slot": int(n), "hex": h, "part": p, "grams": grams.get(n, "?")} for n, h, p in slot_parts],
                  "toolpaths": tp,
                  "gcode_label": "OrcaSlicer G-code, top view, by filament"},
    }
    (WORK / "demo.data.js").write_text("// Written by assets/brand/make_demo.py from real runs.\nwindow.DEMO = " +
                                       json.dumps(data, ensure_ascii=False) + ";\n")
    print(f"[data] {WORK / 'demo.data.js'}  (gallery: {GALLERY_ROOT / 'examples/gallery/gallery.json'}, "
          f"{len(tiles)}/{len(pick)} tiles)", flush=True)


# ---------------------------------------------------------------------------------------- frames
CDP_JS = r"""
// node cdp_shoot.mjs jobs.json: load each page once in headless Chrome, then shoot frame after frame
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
const jobs = JSON.parse(readFileSync(process.argv[2], "utf8"));
const port = 9200 + Math.floor(Math.random() * 600);
const prof = mkdtempSync(join(tmpdir(), "cs-demo-"));
const proc = spawn(process.env.CHROME, ["--headless=new", "--hide-scrollbars", "--force-color-profile=srgb",
  "--allow-file-access-from-files", "--disable-gpu", `--remote-debugging-port=${port}`, "--remote-allow-origins=*",
  `--user-data-dir=${prof}`, "--no-first-run", "--no-default-browser-check", "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ws, id = 0;
const pending = new Map(), errors = [];
const send = (method, params = {}) => { const i = ++id; ws.send(JSON.stringify({ id: i, method, params })); return new Promise((res, rej) => pending.set(i, { res, rej })); };
const evaluate = async (expression) => {
  const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text);
  return r.result.value;
};
let code = 0;
try {
  let target;
  for (let k = 0; k < 150 && !target; k++) {
    try { target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === "page"); } catch { await sleep(100); }
  }
  ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
  ws.onmessage = (ev) => {
    const m = JSON.parse(ev.data);
    if (m.id && pending.has(m.id)) { const p = pending.get(m.id); pending.delete(m.id); m.error ? p.rej(new Error(JSON.stringify(m.error))) : p.res(m.result); }
    else if (m.method === "Runtime.exceptionThrown") errors.push(m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text);
    else if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") errors.push(m.params.args.map((a) => a.value ?? a.description).join(" "));
  };
  await send("Runtime.enable"); await send("Page.enable");
  for (const job of jobs) {
    await send("Emulation.setDeviceMetricsOverride", { width: job.w, height: job.h, deviceScaleFactor: 1, mobile: false });
    await send("Page.navigate", { url: job.url });
    for (let k = 0; k < 200; k++) { await sleep(50); try { if ((await evaluate("document.readyState")) === "complete") break; } catch {} }
    await Promise.race([evaluate("window.demoReady"), sleep(90000).then(() => { throw new Error("page not ready after 90 s: " + job.url); })]);
    const err = await evaluate("document.body.dataset.error || ''");
    if (err) throw new Error(err);
    const overflow = await evaluate("document.documentElement.dataset.overflow || '[]'");
    if (overflow !== "[]") console.log(`overflow in ${job.url.split("?")[1]}: ${overflow}`);
    for (const s of job.shots) {
      if (s.expr) await evaluate(s.expr);
      const shot = await send("Page.captureScreenshot", { format: "png" });
      writeFileSync(s.out, Buffer.from(shot.data, "base64"));
    }
    console.log(`${job.shots.length} shot(s) of ${job.url.split("?")[1]}`);
  }
  if (errors.length) { console.log("page errors:\n" + errors.join("\n")); code = 1; }
} catch (e) { console.error("ERR", e); code = 1; }
finally { proc.kill(); try { rmSync(prof, { recursive: true, force: true }); } catch {} }
process.exit(code);
"""


def shoot(jobs: list[dict]) -> None:
    node = os.environ.get("NODE") or shutil.which("node")
    if not node:
        sys.exit("node (22 or newer) not found: set NODE")
    js, jf = WORK / "cdp_shoot.mjs", WORK / "cdp_jobs.json"
    js.write_text(CDP_JS)
    jf.write_text(json.dumps(jobs))
    r = subprocess.run([node, js, jf], env=dict(os.environ, CHROME=chrome_bin()), timeout=3600)
    if r.returncode:
        sys.exit("frame capture failed")


def page_url(**q) -> str:
    q.setdefault("data", (WORK / "demo.data.js").as_uri())
    return (HERE / "demo.html").as_uri() + "?" + "&".join(f"{k}={v}" for k, v in q.items())


def cut_frames(cut: str) -> int:
    c = CUTS[cut]
    return round((c.get("intro", 0) + len(SCENES) * c["scene"] + c["end"]) * c["fps"])


def do_frames() -> None:
    jobs = []
    for cut, size in (("gif", GIF_SIZE), ("mp4", MP4_SIZE)):
        d = WORK / "frames" / cut
        if d.exists():
            shutil.rmtree(d)
        d.mkdir(parents=True)
        fps = CUTS[cut]["fps"]
        jobs.append({"url": page_url(cut=cut), "w": size[0], "h": size[1],
                     "shots": [{"expr": f"window.demoSet({i / fps + 1e-6})", "out": str(d / f"{i:04d}.png")}
                               for i in range(cut_frames(cut))]})
    shoot(jobs)


# ---------------------------------------------------------------------------------------- encode
def do_encode(keep_frames: bool) -> None:
    ff = ffmpeg_bin()
    gif = ROOT / "assets" / "demo.gif"
    g = CUTS["gif"]
    r = run([ff, "-y", "-v", "error", "-framerate", g["fps"], "-i", WORK / "frames/gif/%04d.png", "-vf",
             "split[a][b];[a]palettegen=max_colors=256:stats_mode=full[p];"
             # bayer_scale=4: a finer pattern on the dark backdrop's gradients, 15% smaller than 3
             "[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle",
             "-loop", "0", gif])
    if r.returncode:
        sys.exit(f"gif encode failed:\n{r.stderr}")
    mp4 = OUT / "codesculpt-demo.mp4"
    m = CUTS["mp4"]
    r = run([ff, "-y", "-v", "error", "-framerate", m["fps"], "-i", WORK / "frames/mp4/%04d.png", "-c:v", "libx264",
             "-preset", "slow", "-crf", "18", "-tune", "animation", "-pix_fmt", "yuv420p", "-movflags", "+faststart", "-an", mp4])
    if r.returncode:
        sys.exit(f"mp4 encode failed:\n{r.stderr}")
    for f, n, fps in ((gif, cut_frames("gif"), g["fps"]), (mp4, cut_frames("mp4"), m["fps"])):
        print(f"[encode] {f}  {f.stat().st_size / 1e6:.2f} MB  {n} frames  {n / fps:.1f} s", flush=True)
    if not keep_frames:
        shutil.rmtree(WORK / "frames", ignore_errors=True)


# ---------------------------------------------------------------------------------------- ph
def do_ph() -> None:
    ph = OUT / "ph"
    ph.mkdir(parents=True, exist_ok=True)
    c = CUTS["mp4"]
    hook_t = c.get("intro", 0) + c["scene"] - c["fade_out"] - 0.05   # end of scene 1: script, output and model
    jobs = [
        {"url": page_url(cut="mp4", still="1"), "w": PH_SIZE[0], "h": PH_SIZE[1],
         "shots": [{"expr": f"window.demoSet({hook_t})", "out": str(ph / "1-hook.png")}]},
        {"url": page_url(layout="gallery"), "w": PH_SIZE[0], "h": PH_SIZE[1], "shots": [{"out": str(ph / "2-gallery.png")}]},
        {"url": page_url(layout="print"), "w": PH_SIZE[0], "h": PH_SIZE[1], "shots": [{"out": str(ph / "3-multicolour.png")}]},
        {"url": page_url(layout="thumb"), "w": 240, "h": 240, "shots": [{"out": str(ph / "thumbnail.png")}]},
    ]
    shoot(jobs)
    for f in sorted(ph.glob("*.png")):
        print(f"[ph] {f}  {f.stat().st_size // 1024} KB", flush=True)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--only", choices=["renders", "checks", "data", "frames", "encode", "ph"])
    ap.add_argument("--keep-frames", action="store_true")
    ap.add_argument("--max-load", type=float, default=4.0, help="checks wait until the 1-minute load average is under this")
    ap.add_argument("--max-wait", type=float, default=120, help="minutes to wait for that, then measure anyway")
    a = ap.parse_args()
    WORK.mkdir(parents=True, exist_ok=True)
    steps = [a.only] if a.only else ["renders", "checks", "data", "frames", "encode", "ph"]
    exe = codesculpt_bin() if {"checks", "renders"} & set(steps) else None
    # renders first: they are heavy, and the timings in `checks` want a quiet machine afterwards
    if "renders" in steps:
        do_renders(exe)
    checks = do_checks(exe, a.max_load, a.max_wait) if "checks" in steps else json.loads((DEMO / "checks.json").read_text())
    if "data" in steps:
        do_data(checks)
    if "frames" in steps:
        do_frames()
    if "encode" in steps:
        do_encode(a.keep_frames)
    if "ph" in steps:
        do_ph()
    return 0


if __name__ == "__main__":
    sys.exit(main())
