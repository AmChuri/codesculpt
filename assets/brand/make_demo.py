#!/usr/bin/env python3
"""Build the README demo GIF, the launch MP4 and the Product Hunt stills from real CodeSculpt runs.

The story: your AI agent designs the part over MCP, checks it, and hands you a sliced, multi-colour
print file. Three scenes, then an end card:

  design  (demo/tag.sculpt)  A chat request, the MCP tool call the agent makes (codesculpt-mcp's
          `eval` tool: the script, `scene`, `print: "a1"` and `out: ["tag.bambu.3mf"]`), the real
          tool result, and the studio render of the key tag turning.
  check   (demo/knob.sculpt) A request, the script typed out, `codesculpt eval --terse --print`
          and its real output with the `PRINT a1/pla` printability line, the knob turning.
  slice   `codesculpt slice tag.bambu.3mf --slicer orca --out tag.gcode.3mf` on the very file the
          MCP call wrote: its real output (time, grams per filament, colour changes), the G-code
          toolpaths drawn layer by layer from the sliced file, and the numbers as tiles.
  end     The logo, the pitch, the benchmark numbers (from bench/results via build.py), the install
          and MCP setup lines, and the links.

Everything on screen comes from a run of the binaries:

  1. renders  path-traced studio frames (`--bg dark`) of each script, turned with `| rot(0, 0, a)`
              lines appended after the script (the turntable; nothing else is added). The studio
              camera frames every render on its own, so the frame list also carries the scale and
              shift that hold the camera still (computed from the part's vertices with the same rule
              as studio.rs).
  2. checks   wait for a quiet machine (1-minute load average under --max-load), then, in scratch
              folders, five times each: start codesculpt-mcp and talk to it over stdio JSON-RPC
              2.0 as an MCP client does (initialize, notifications/initialized, tools/list,
              tools/call), and run the CLI command of the check scene. The screen shows the median
              run. Count each script's tokens (tiktoken o200k_base). Slice the .bambu.3mf that the
              median MCP run wrote, in OrcaSlicer. Write demo/checks.json with the load averages.
  3. data     demo.data.js in the work folder: scripts, tool call, output lines, tokens, frame
              paths, toolpaths, timings, benchmark numbers.
  4. frames   headless Chrome (over CDP, driven by node) shoots demo.html frame by frame.
  5. encode   ffmpeg: ../demo.gif (palettegen/paletteuse, also copied to codesculpt-demo.gif), the short
              GIF codesculpt-demo-short.gif (shots 1 and 3), codesculpt-demo.mp4 (720p) and
              codesculpt-demo-1080p.mp4 (H.264), and codesculpt-demo-x.mp4 (1080p in the X upload spec).
  6. ph       Product Hunt stills (1270 x 760) and the 240 x 240 thumbnail.
  7. shotlist SHOTLIST.md: every shot, the exact command or JSON-RPC message behind it, its real output.

Usage:
  python3 assets/brand/make_demo.py                 # everything (renders take 10 to 20 minutes)
  python3 assets/brand/make_demo.py --only frames   # one step: renders|checks|data|frames|encode|ph|shotlist
  python3 assets/brand/make_demo.py --keep-frames   # keep the frame PNGs after encoding
  python3 assets/brand/make_demo.py --max-load 4 --max-wait 120   # timings wait for load < 4, 2 h at most
  CODESCULPT_GALLERY_ROOT=/path/to/checkout ...      # gallery still from another tree's gallery.json + renders
Needs: codesculpt (CODESCULPT_BIN, else PATH, else ~/.local/bin) and codesculpt-mcp (CODESCULPT_MCP_BIN,
else next to codesculpt, else PATH), OrcaSlicer, Google Chrome (CHROME), node 22+, ffmpeg (FFMPEG,
PATH, or the imageio-ffmpeg package), tiktoken (here or TIKTOKEN_PYTHON).
The videos, the stills and SHOTLIST.md go to launch/ in the repository (git-ignored; CODESCULPT_DEMO_DIR moves it),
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
from xml.etree import ElementTree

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
# Both install the native CLI and codesculpt-mcp. (npx -y codesculpt is the WASM build: in 0.7.0 its
# MCP server has no `print` argument and its CLI has no `--print` or `slice`, so it is not offered here.)
INSTALL_ALT = ["brew install AmChuri/codesculpt/codesculpt"]
# The server the design scene talks to, started as the setup line on the end card starts it
# (install.sh prints the same line with the full path of codesculpt-mcp).
MCP_ARGS = ["--terse"]
MCP_SETUP = "claude mcp add codesculpt -- codesculpt-mcp --terse"
PITCH = ["Your AI agent designs the part over <b>MCP</b>, checks it,",
         "and hands you a <b>sliced, multi-colour print file</b>."]

# kind: mcp (chat request, tool call, tool result), cli (script, command, output), slice (command,
# output, toolpaths). turn: (start angle, degrees per frame) of the studio turntable, picked so the
# studio's own framing changes little over the turn.
SCENES = [
    {"id": "tag", "kind": "mcp", "step": "design · MCP", "script": "tag.sculpt",
     "ask": "a two-colour key tag that says ADA, ready to print on my A1",
     "tool": "eval", "args": {"scene": True, "print": "a1", "out": ["tag.bambu.3mf"]}, "turn": (0, 1.0)},
    {"id": "knob", "kind": "cli", "step": "check", "script": "knob.sculpt",
     "ask": "a knurled knob for a 6 mm D-shaft. Will it print?",
     "cmd": ["eval", "--terse", "--print", "knob.sculpt"], "turn": (0, 2.0)},
    {"id": "slice", "kind": "slice", "step": "slice", "of": "tag",
     "ask": "slice the tag: how long, and how much filament?",
     "cmd": ["slice", "tag.bambu.3mf", "--slicer", "orca", "--out", "tag.gcode.3mf"]},
]
BYID = {s["id"]: s for s in SCENES}
RUNS = 5                       # each check runs this often; the screen shows the median run
TURN_FPS = 15                  # studio frames per second of turntable
RENDER_SIZE = (680, 825)       # the render card is 340 x 412 CSS px: 1:1 in the 1080p MP4 (2x)
RENDER_SPP = 32
STILL_SIZE = (460, 604)        # hook still card (340 x 446 CSS px at 1270 x 760)
STILL_ANGLE = 30               # turntable angle of the hook still
PRINT_SIZE = (760, 400)        # multi-colour still card
PRINT_ANGLE = 40
STILL_SPP = 96
STUDIO_BG = "dark"             # `--bg dark`: the model sits on the dark page, no light card
LOAD_POLL_S = 120              # checks: poll the load average this often while waiting for a quiet machine
GALLERY_ROOT = Path(os.environ.get("CODESCULPT_GALLERY_ROOT") or ROOT)   # gallery.json + assets/gallery/

# Seconds from the start of each scene (dur = its length); the end card follows the last scene.
#   req: the request typed; code: the script typed; call/args: the tool call header and its other
#   arguments; cmd: the command typed; line0/line_dt: output lines appear; model: the render fades
#   in; build: the toolpaths drawn layer by layer; stats: the slice tiles appear.
CUTS = {
    # the GIF loop starts at the end of the design scene, so its first frame shows the whole MCP turn
    "gif": {"fps": 15, "end": 2.8, "fade_in": 0.18, "fade_out": 0.22, "scenes": {
        "tag": {"dur": 6.6, "req": [0.10, 0.60], "call": 0.70, "code": [0.80, 2.00], "args": [2.05, 2.30],
                "line0": 2.50, "line_dt": 0.09, "model": 2.45},
        "knob": {"dur": 4.0, "req": [0.10, 0.55], "code": [0.65, 1.60], "cmd": [1.65, 1.85],
                 "line0": 2.05, "line_dt": 0.09, "model": 1.95},
        "slice": {"dur": 5.0, "req": [0.10, 0.55], "cmd": [0.65, 0.95], "build": [1.00, 2.60],
                  "line0": 2.65, "line_dt": 0.12, "stats": 2.80, "stat_dt": 0.08}}},
    # the video opens on the logo card (its poster frame) and ends holding it
    "mp4": {"fps": 30, "end": 4.8, "fade_in": 0.25, "fade_out": 0.30, "intro": 1.6, "end_hold": True, "scenes": {
        "tag": {"dur": 9.0, "req": [0.15, 1.10], "call": 1.25, "code": [1.40, 3.20], "args": [3.25, 3.60],
                "line0": 3.85, "line_dt": 0.14, "model": 3.80},
        "knob": {"dur": 5.8, "req": [0.15, 0.95], "code": [1.05, 2.40], "cmd": [2.50, 2.75],
                 "line0": 2.95, "line_dt": 0.14, "model": 2.85},
        "slice": {"dur": 7.4, "req": [0.15, 0.95], "cmd": [1.05, 1.45], "build": [1.55, 3.85],
                  "line0": 3.95, "line_dt": 0.16, "stats": 4.20, "stat_dt": 0.12}}},
}
# the short GIF (npm page, posts): the MCP turn and the slice only, then a brief end card
CUTS["short"] = {"fps": 15, "end": 2.0, "fade_in": 0.18, "fade_out": 0.22,
                 "scenes": {k: CUTS["gif"]["scenes"][k] for k in ("tag", "slice")}}
for _c in ("gif", "short"):
    CUTS[_c]["start"] = round(CUTS[_c]["scenes"]["tag"]["dur"] - CUTS[_c]["fade_out"] - 0.05, 3)
GIF_SIZE = (960, 540)
SHORT_SIZE = (800, 450)
MP4_SIZE = (1280, 720)
HD_SIZE = (1920, 1080)
PH_SIZE = (1270, 760)
# frame sets: folder, cut, size. A cut shows the scenes it has timings for, in SCENES order.
FRAMESETS = [("gif", "gif", GIF_SIZE), ("short", "short", SHORT_SIZE), ("mp4", "mp4", MP4_SIZE), ("mp4-1080", "mp4", HD_SIZE)]
X_MAX_S = 140                  # X (Twitter) plays up to 2:20 without a subscription


def turn_frames(sid: str) -> int:
    """Studio frames a scene needs: from the model's fade-in to the end of the scene, in the longest cut."""
    return max(math.ceil((c["scenes"][sid]["dur"] - c["scenes"][sid]["model"]) * TURN_FPS)
               for c in CUTS.values() if sid in c["scenes"]) + 1


def run(cmd, **kw) -> subprocess.CompletedProcess:
    return subprocess.run([str(c) for c in cmd], capture_output=True, text=True, **kw)


def codesculpt_bin() -> Path:
    for c in (os.environ.get("CODESCULPT_BIN"), shutil.which("codesculpt"), Path.home() / ".local/bin/codesculpt"):
        if c and Path(c).exists():
            return Path(c)
    sys.exit("codesculpt not found: set CODESCULPT_BIN or install it (see README)")


def mcp_bin(exe: Path) -> Path:
    for c in (os.environ.get("CODESCULPT_MCP_BIN"), exe.parent / "codesculpt-mcp", shutil.which("codesculpt-mcp")):
        if c and Path(c).exists():
            return Path(c)
    sys.exit("codesculpt-mcp not found: set CODESCULPT_MCP_BIN or put it next to codesculpt")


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
            "layers": sorted({p["z"] for p in part}), "features": sorted({p["f"] for p in paths})}


def bambu_slots(path: Path) -> list[dict]:
    """Filament slots of a .bambu.3mf as written: slot colours (basematerials, in slot order) and the
    parts on each slot (Metadata/model_settings.config)."""
    with zipfile.ZipFile(path) as z:
        model = ElementTree.fromstring(z.read("3D/3dmodel.model"))
        settings = ElementTree.fromstring(z.read("Metadata/model_settings.config"))
    ns = {"m": "http://schemas.microsoft.com/3dmanufacturing/core/2015/02"}
    colours = [b.get("displaycolor")[:7] for b in model.iterfind("m:resources/m:basematerials/m:base", ns)]
    slots = [{"slot": i + 1, "hex": h, "parts": []} for i, h in enumerate(colours)]
    for part in settings.iter("part"):
        meta = {m.get("key"): m.get("value") for m in part.iter("metadata")}
        slots[int(meta["extruder"]) - 1]["parts"].append(meta["name"])
    return slots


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


def ok_ms(lines: list[str]) -> float:
    return next((float(m.group(1)) for l in lines if (m := re.match(r"OK \[([\d.]+)ms\]", l))), 0.0)


def mcp_session(mcp: Path, cwd: Path, tool: str, args: dict) -> dict:
    """One MCP client session over stdio (JSON-RPC 2.0, one message per line), request by request:
    initialize, notifications/initialized, tools/list, tools/call. Returns the replies."""
    p = subprocess.Popen([str(mcp), *MCP_ARGS], cwd=cwd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.PIPE, text=True)

    def send(msg: dict) -> dict | None:
        p.stdin.write(json.dumps(msg) + "\n")
        p.stdin.flush()
        if "id" not in msg:
            return None
        line = p.stdout.readline()
        if not line:
            sys.exit(f"codesculpt-mcp closed the pipe:\n{p.stderr.read()[-800:]}")
        reply = json.loads(line)
        if reply.get("id") != msg["id"] or "error" in reply:
            sys.exit(f"codesculpt-mcp: unexpected reply to {msg['method']}: {line[:800]}")
        return reply["result"]

    try:
        init = send({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                     "params": {"protocolVersion": "2024-11-05", "capabilities": {},
                                "clientInfo": {"name": "make_demo", "version": "1"}}})
        send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        tools = send({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}})["tools"]
        call = {"name": tool, "arguments": args}
        result = send({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": call})
    finally:
        p.stdin.close()
        try:
            p.wait(timeout=30)
        except subprocess.TimeoutExpired:
            p.kill()
    return {"init": init, "tools": tools, "call": call, "result": result}


def check_mcp(mcp: Path, sc: dict, keep: Path) -> dict:
    src = DEMO / sc["script"]
    text = src.read_text()
    args = {"code": text, **sc["args"]}
    runs = []
    for i in range(RUNS):
        with tempfile.TemporaryDirectory() as tmp:
            s = mcp_session(mcp, Path(tmp), sc["tool"], args)
            res = s["result"]
            if res.get("isError"):
                sys.exit(f"{sc['id']}: MCP {sc['tool']} returned an error:\n{json.dumps(res)[:800]}")
            lines = "\n".join(c["text"] for c in res["content"] if c.get("type") == "text").strip().splitlines()
            # keep every run's exported files; the median run's go on to the slice scene
            for f in sc["args"].get("out", []):
                (keep / f"run{i}").mkdir(parents=True, exist_ok=True)
                shutil.copy(Path(tmp) / f, keep / f"run{i}" / f)
        runs.append((ok_ms(lines), i, lines, s))  # (an isError result stops the build above)
    runs.sort(key=lambda x: x[0])
    ms, i, lines, s = runs[len(runs) // 2]
    for f in sc["args"].get("out", []):
        shutil.copy(keep / f"run{i}" / f, keep / f)
    eval_tool = next(t for t in s["tools"] if t["name"] == sc["tool"])
    missing = [k for k in sc["args"] if k not in eval_tool["inputSchema"]["properties"]]
    if missing:
        sys.exit(f"codesculpt-mcp's {sc['tool']} tool has no {missing} argument")
    parts = [l for l in lines if l.startswith("- ")]
    bambu = next((f for f in sc["args"].get("out", []) if f.endswith(".bambu.3mf")), None)
    return {
        "kind": "mcp",
        "script": f"assets/brand/demo/{src.name}",
        "ask": sc["ask"],
        "server": " ".join(["codesculpt-mcp", *MCP_ARGS]),
        "server_info": s["init"]["serverInfo"],
        "protocol": s["init"]["protocolVersion"],
        "tools": [t["name"] for t in s["tools"]],
        "request": {"method": "tools/call", "params": {**s["call"], "arguments": {**s["call"]["arguments"],
                                                                                    "code": f"<{src.name}>"}}},
        "output": lines,
        "is_error": bool(s["result"].get("isError")),
        "lines": len(text.rstrip("\n").split("\n")),
        "tokens": count_tokens(text),
        "run_ms": [x[0] for x in runs],
        "token_method": "tiktoken o200k_base",
        "watertight": bool(parts) and all(" ok " in l for l in parts),
        "print": next((l for l in lines if l.startswith("PRINT ")), ""),
        "bbox_xy": bbox_of(parts),
        "slots": bambu_slots(keep / bambu) if bambu else [],
    }


def check_cli(exe: Path, sc: dict) -> dict:
    src = DEMO / sc["script"]
    text = src.read_text()
    runs = []
    for _ in range(RUNS):
        with tempfile.TemporaryDirectory() as tmp:
            shutil.copy(src, Path(tmp) / src.name)
            # stdout and stderr in one stream, in the order a terminal shows them
            r = subprocess.run([str(exe), *sc["cmd"]], cwd=tmp, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        lines = r.stdout.strip().splitlines()
        if r.returncode:
            sys.exit(f"{sc['id']}: `codesculpt {' '.join(sc['cmd'])}` failed:\n" + "\n".join(lines))
        runs.append((ok_ms(lines), lines))
    # show one whole run: the one with the median time (the machine may be busy with other work)
    runs.sort(key=lambda x: x[0])
    lines = runs[len(runs) // 2][1]
    parts = [l for l in lines if l.startswith("- ")]
    return {
        "kind": "cli",
        "script": f"assets/brand/demo/{src.name}",
        "ask": sc["ask"],
        "cmd": "codesculpt " + " ".join(sc["cmd"]),
        "output": lines,
        "lines": len(text.rstrip("\n").split("\n")),
        "tokens": count_tokens(text),
        "run_ms": [x[0] for x in runs],
        "token_method": "tiktoken o200k_base",
        "watertight": bool(parts) and all(" ok " in l for l in parts),
        "print": next((l for l in lines if l.startswith("PRINT ")), ""),
        "bbox_xy": bbox_of(parts),
    }


def check_slice(exe: Path, sc: dict, keep: Path) -> dict:
    """Slice the file the MCP call wrote (OrcaSlicer; Bambu Studio is never run)."""
    src = keep / sc["cmd"][1]
    out_name = sc["cmd"][sc["cmd"].index("--out") + 1]
    with tempfile.TemporaryDirectory() as tmp:
        shutil.copy(src, Path(tmp) / src.name)
        r = run([exe, *sc["cmd"]], cwd=tmp, timeout=900)
        lines = (r.stdout + r.stderr).strip().splitlines()
        g3 = Path(tmp) / out_name
        if r.returncode or not g3.exists():
            sys.exit("slice failed:\n" + "\n".join(lines))
        shutil.copy(g3, keep / out_name)
        with zipfile.ZipFile(g3) as z:
            gcode = z.read("Metadata/plate_1.gcode").decode()
        # the last line ends with the absolute path of the output: the scratch folder becomes "…"
        lines = [l.replace(str(Path(tmp).resolve()) + os.sep, "…/").replace(tmp + os.sep, "…/") for l in lines]
    (WORK / "toolpaths.json").write_text(json.dumps(gcode_paths(gcode)))
    return {"kind": "slice", "of": sc["of"], "file": src.name, "ask": sc["ask"],
            "cmd": "codesculpt " + " ".join(sc["cmd"]), "output": lines,
            "sha256_input": hashlib.sha256(src.read_bytes()).hexdigest()}


def do_checks(exe: Path, max_load: float = 4.0, max_wait_min: float = 120) -> dict:
    mcp = mcp_bin(exe)
    wait = wait_quiet(max_load, max_wait_min)
    out = {"version": run([exe, "version"]).stdout.strip(), "date": time.strftime("%Y-%m-%d"),
           "load_avg_1_5_15": load_avg(), "load_wait": wait, "runs": RUNS, "scenes": {}}
    keep = WORK / "files"
    shutil.rmtree(keep, ignore_errors=True)
    keep.mkdir(parents=True)
    for sc in SCENES:
        before = load_avg()
        if sc["kind"] == "mcp":
            rec = check_mcp(mcp, sc, keep)
            out["mcp_version"] = f"{rec['server_info']['name']} {rec['server_info']['version']}"
        elif sc["kind"] == "cli":
            rec = check_cli(exe, sc)
        else:
            rec = check_slice(exe, sc, keep)
        rec["load_avg_1_5_15"] = {"before": before, "after": load_avg()}
        out["scenes"][sc["id"]] = rec
        print(f"[check] {sc['id']:5s} {rec.get('tokens', '-')} tokens  " + " | ".join(rec["output"][:1] + [rec.get("print", "")]),
              flush=True)
    out["load_avg_after"] = load_avg()
    (DEMO / "checks.json").write_text(json.dumps(out, indent=2, ensure_ascii=False) + "\n")
    return out


# ---------------------------------------------------------------------------------------- camera
# studio.rs frames each render itself: iso direction, 28 degree fov, every vertex inside 92% of the
# frame. Rotating a part changes that framing, so each frame gets the scale and shift that map it onto
# one fixed camera for the whole turn (exact at the aim point, close enough elsewhere for a 90 degree turn).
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
def turntable_script(text: str, angle: float, cx: float, cy: float) -> str:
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


def scene_bbox(exe: Path, sc: dict) -> list[float]:
    """The XY bounds of a scene script's parts (the turntable centre) from one untimed
    `eval --scene --terse`, plus the scene STL that holds the camera still."""
    src = DEMO / sc["script"]
    r = run([exe, "eval", "--scene", "--terse", src])
    if r.returncode:
        sys.exit(f"{sc['id']}: eval failed:\n{r.stdout}{r.stderr}")
    (WORK / "stl").mkdir(parents=True, exist_ok=True)
    r2 = run([exe, "eval", "--scene", "--out", WORK / "stl" / f"{sc['id']}.stl", src])
    if r2.returncode:
        sys.exit(f"{sc['id']}: stl export failed:\n{r2.stdout}{r2.stderr}")
    return bbox_of([l for l in (r.stdout + r.stderr).splitlines() if l.startswith("- ")])


def do_renders(exe: Path) -> dict:
    log_path = WORK / "renders" / "log.json"
    log = json.loads(log_path.read_text()) if log_path.exists() else {}
    version = run([exe, "version"]).stdout.strip()
    for sc in SCENES:
        if "script" not in sc:
            continue
        sid, (a0, step) = sc["id"], sc["turn"]
        text = (DEMO / sc["script"]).read_text()
        b = scene_bbox(exe, sc)
        cx, cy = (b[0] + b[2]) / 2, (b[1] + b[3]) / 2
        jobs = [(f"{i:03d}", a0 + step * i, RENDER_SIZE, RENDER_SPP) for i in range(turn_frames(sid))]
        if sid == SCENES[0]["id"]:
            jobs.append(("still", a0 + STILL_ANGLE, STILL_SIZE, STILL_SPP))   # hook still
            jobs.append(("print", a0 + PRINT_ANGLE, PRINT_SIZE, STILL_SPP))   # multi-colour still
        for name, angle, size, spp in jobs:
            script = turntable_script(text, angle, cx, cy)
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
def bench_numbers() -> dict:
    """The end card's supporting numbers, from the same benchmark files and rounding as the banner."""
    sys.path.insert(0, str(HERE))
    from build import bench_stats  # noqa: E402  (build.py sits next to this file)

    st = bench_stats()
    cs, bl = st["arms"]["codesculpt"], st["arms"]["blender"]
    tiles = {t["label"]: t["value"] for t in st["tiles"]}
    blender = re.match(r"Blender (\d+\.\d+)", bl["version"]).group(1)
    return {"binary_mb": f"{cs['install_mb']:.1f}", "tokens": tiles["fewer tokens"], "faster": tiles["faster"],
            "smaller": tiles["smaller"], "tasks": cs["tasks"], "blender": blender,
            "tokens_cs": f"{cs['tokens']:,}", "tokens_bl": f"{bl['tokens']:,}",
            "ms_cs": f"{cs['task_ms']:.1f}", "ms_bl": f"{bl['task_ms']:.1f}", "mb_bl": f"{bl['install_mb']:,.0f}",
            "date": st["date"], "measured_with": cs["version"].split()[-1], "source": st["sources"]["three_way"]}


def scene_frames(sc: dict, c: dict) -> list[dict]:
    a0, step = sc["turn"]
    b = c["bbox_xy"]
    n = turn_frames(sc["id"])
    hold = hold_camera(WORK / "stl" / f"{sc['id']}.stl", [a0 + step * i for i in range(n)],
                       (b[0] + b[2]) / 2, (b[1] + b[3]) / 2, RENDER_SIZE[0] / RENDER_SIZE[1])
    return [{"src": (WORK / "renders" / sc["id"] / f"{i:03d}.studio.png").as_uri(), **{k: round(v, 5) for k, v in h.items()}}
            for i, h in enumerate(hold)]


def cmd_lines(cmd: str) -> list[str]:
    """A long command wraps after its fifth word, like a shell line with a backslash."""
    words = cmd.split(" ")
    return [cmd] if len(cmd) <= 46 else [" ".join(words[:5]) + " \\", "    " + " ".join(words[5:])]


def parse_slice(lines: list[str]) -> dict:
    s = lines[0]
    m = re.match(r"print (\S+), ([\d.]+) g: ", s)
    return {"time": m.group(1), "grams": m.group(2),
            "slots": [{"slot": int(n), "grams": g, "type": t, "hex": h}
                      for n, g, t, h in re.findall(r"slot(\d+) ([\d.]+) g (\S+) (#[0-9A-Fa-f]{6})", s)],
            "colour_changes": re.search(r"(\d+) colour changes", s).group(1),
            "flush": (re.search(r"flush ([\d.]+) g", s) or [None, None])[1],
            "layers": re.search(r"(\d+) layers", s).group(1)}


def do_data(checks: dict) -> None:
    scenes = []
    for sc in SCENES:
        c = checks["scenes"][sc["id"]]
        rec = {"id": sc["id"], "kind": sc["kind"], "step": sc["step"], "ask": sc["ask"], "out": c["output"]}
        if "script" in sc:
            text = (DEMO / sc["script"]).read_text().rstrip("\n")
            frames = scene_frames(sc, c)
            badges = []
            if c["watertight"]:
                badges.append({"text": "watertight", "kind": "ok"})
            if c["print"].endswith(": ok"):
                badges.append({"text": c["print"].replace(": ok", " ok"), "kind": "ok"})
            if c.get("slots"):
                out = next(f for f in sc["args"]["out"] if f.endswith(".bambu.3mf"))
                badges.append({"text": f"{len(c['slots'])} filaments · {out}", "kind": "", "sw": [s["hex"] for s in c["slots"]]})
            rec.update({"file": sc["script"], "lines": text.split("\n"), "tokens": c["tokens"], "badges": badges,
                        "frames": frames, "thumb": frames[len(frames) // 2]["src"]})
        if sc["kind"] == "mcp":
            rec.update({"server": "codesculpt", "tool": sc["tool"], "args": sc["args"], "is_error": c.get("is_error", False),
                        "mcp_version": checks["mcp_version"]})
        elif sc["kind"] == "cli":
            rec.update({"cmd": c["cmd"], "cmd_lines": cmd_lines(c["cmd"])})
        else:
            tp = json.loads((WORK / "toolpaths.json").read_text())
            st = parse_slice(c["output"])
            src_slots = checks["scenes"][sc["of"]]["slots"]
            for s in st["slots"]:
                s["parts"] = next((x["parts"] for x in src_slots if x["slot"] == s["slot"]), [])
            tp["colors"] = {str(s["slot"] - 1): s["hex"] for s in st["slots"]}
            rec.update({"cmd": c["cmd"], "cmd_lines": cmd_lines(c["cmd"]), "stats": st, "toolpaths": tp,
                        "gcode_label": "OrcaSlicer G-code, top view, by filament"})
        scenes.append(rec)
    gallery = json.loads((GALLERY_ROOT / "examples/gallery/gallery.json").read_text())
    models = gallery["models"]
    pick = ["pen-cup", "fidget-spinner", "desk-tidy", "plant-pot", "dice-tower", "wall-hook",
            "battery-organiser", "earbud-case", "spinning-top", "screw-tray", "trefoil-knot", "lowpoly-tree",
            "cottage", "mug", "desk-lamp", "chair", "lattice-sphere", "gearbox"]
    byid = {m["id"]: m for m in models}
    tiles = [{"title": byid[i]["title"], "lines": byid[i]["lines"], "src": (GALLERY_ROOT / byid[i]["renders"]["dark"]).as_uri()}
             for i in pick if i in byid]
    first = SCENES[0]["id"]
    data = {
        "version": checks["version"],
        "site": SITE, "repo": REPO, "install": INSTALL, "install_alt": INSTALL_ALT, "mcp_setup": MCP_SETUP,
        "pitch": PITCH, "bench": bench_numbers(),
        "turn_fps": TURN_FPS,
        "cuts": CUTS,
        "scenes": scenes,
        "still": (WORK / "renders" / first / "still.studio.png").as_uri(),
        "print_still": (WORK / "renders" / first / "print.studio.png").as_uri(),
        "gallery": {"count": len(models), "print": sum(m["kind"] == "print" and bool(m.get("slice")) for m in models),
                    "model": sum(m["kind"] == "model" for m in models),
                    "median_lines": statistics.median(m["lines"] for m in models), "tiles": tiles,
                    "url": SITE + "/gallery.html"},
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
  for (let k = 0; k < 600 && !target; k++) {   // up to a minute on a busy machine
    try { target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === "page"); } catch {}
    if (!target) await sleep(100);
  }
  if (!target) throw new Error("Chrome did not start (no page target)");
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
    const seen = new Set();
    for (const s of job.shots) {
      if (s.expr) await evaluate(s.expr);
      if (job.check) {
        const o = await evaluate("window.demoOverflow()");
        if (o !== "[]" && !seen.has(o)) { seen.add(o); console.log(`overflow at ${s.expr}: ${o}`); }
      }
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


def scene_start(cut: str, sid: str) -> float:
    """Seconds into the cut at which a scene starts (after the intro card)."""
    c = CUTS[cut]
    t = c.get("intro", 0)
    for sc in SCENES:
        if sc["id"] not in c["scenes"]:
            continue
        if sc["id"] == sid:
            return t
        t += c["scenes"][sc["id"]]["dur"]
    raise KeyError(sid)


def cut_seconds(cut: str) -> float:
    c = CUTS[cut]
    return c.get("intro", 0) + sum(s["dur"] for s in c["scenes"].values()) + c["end"]


def cut_frames(cut: str) -> int:
    return round(cut_seconds(cut) * CUTS[cut]["fps"])


def do_frames() -> None:
    jobs = []
    for name, cut, size in FRAMESETS:
        d = WORK / "frames" / name
        if d.exists():
            shutil.rmtree(d)
        d.mkdir(parents=True)
        fps = CUTS[cut]["fps"]
        jobs.append({"url": page_url(cut=cut), "w": size[0], "h": size[1], "check": True,
                     "shots": [{"expr": f"window.demoSet({i / fps + 1e-6})", "out": str(d / f"{i:04d}.png")}
                               for i in range(cut_frames(cut))]})
    shoot(jobs)


# ---------------------------------------------------------------------------------------- encode
def gif_encode(ff: str, frames: Path, fps: int, out: Path) -> None:
    r = run([ff, "-y", "-v", "error", "-framerate", fps, "-i", frames / "%04d.png", "-vf",
             "split[a][b];[a]palettegen=max_colors=256:stats_mode=full[p];"
             # bayer_scale=4: a finer pattern on the dark backdrop's gradients, 15% smaller than 3
             "[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle",
             "-loop", "0", out])
    if r.returncode:
        sys.exit(f"gif encode failed ({out.name}):\n{r.stderr}")


def mp4_encode(ff: str, frames: Path, fps: int, out: Path, x: bool = False) -> None:
    """H.264 for the web; x=True: the X (Twitter) upload spec, High profile level 4.2, at most 12 Mbit/s,
    a key frame every 2 s and a silent AAC track (some apps refuse a video with no audio track)."""
    cmd = [ff, "-y", "-v", "error", "-framerate", fps, "-i", frames / "%04d.png"]
    if x:
        cmd += ["-f", "lavfi", "-i", "anullsrc=channel_layout=stereo:sample_rate=48000"]
    cmd += ["-c:v", "libx264", "-preset", "slow", "-crf", "18" if not x else "19", "-tune", "animation", "-pix_fmt", "yuv420p"]
    if x:
        cmd += ["-profile:v", "high", "-level", "4.2", "-maxrate", "12M", "-bufsize", "24M", "-g", str(2 * fps),
                "-c:a", "aac", "-b:a", "128k", "-shortest"]
    else:
        cmd += ["-an"]
    r = run(cmd + ["-movflags", "+faststart", out])
    if r.returncode:
        sys.exit(f"mp4 encode failed ({out.name}):\n{r.stderr}")


def do_encode(keep_frames: bool) -> None:
    ff = ffmpeg_bin()
    F = WORK / "frames"
    outs = []
    readme_gif = ROOT / "assets" / "demo.gif"
    gif_encode(ff, F / "gif", CUTS["gif"]["fps"], readme_gif)
    shutil.copy(readme_gif, OUT / "codesculpt-demo.gif")
    outs += [(readme_gif, "gif"), (OUT / "codesculpt-demo.gif", "gif")]
    gif_encode(ff, F / "short", CUTS["short"]["fps"], OUT / "codesculpt-demo-short.gif")
    outs.append((OUT / "codesculpt-demo-short.gif", "short"))
    mp4_encode(ff, F / "mp4", CUTS["mp4"]["fps"], OUT / "codesculpt-demo.mp4")
    mp4_encode(ff, F / "mp4-1080", CUTS["mp4"]["fps"], OUT / "codesculpt-demo-1080p.mp4")
    if cut_seconds("mp4") > X_MAX_S:
        sys.exit(f"the mp4 cut is {cut_seconds('mp4'):.1f} s, over X's {X_MAX_S} s")
    mp4_encode(ff, F / "mp4-1080", CUTS["mp4"]["fps"], OUT / "codesculpt-demo-x.mp4", x=True)
    outs += [(OUT / f"codesculpt-demo{n}.mp4", "mp4") for n in ("", "-1080p", "-x")]
    for f, cut in outs:
        print(f"[encode] {f}  {f.stat().st_size / 1e6:.2f} MB  {cut_frames(cut)} frames  {cut_seconds(cut):.1f} s", flush=True)
    if not keep_frames:
        shutil.rmtree(F, ignore_errors=True)


# ---------------------------------------------------------------------------------------- ph
def do_ph() -> None:
    ph = OUT / "ph"
    ph.mkdir(parents=True, exist_ok=True)
    c = CUTS["mp4"]
    end_of = lambda sid: scene_start("mp4", sid) + c["scenes"][sid]["dur"] - c["fade_out"] - 0.05  # noqa: E731
    jobs = [
        # the design scene, finished: request, MCP tool call, tool result, the tag's high-sample still
        {"url": page_url(cut="mp4", still="1"), "w": PH_SIZE[0], "h": PH_SIZE[1],
         "shots": [{"expr": f"window.demoSet({end_of(SCENES[0]['id'])})", "out": str(ph / "1-hook.png")}]},
        {"url": page_url(layout="gallery"), "w": PH_SIZE[0], "h": PH_SIZE[1], "shots": [{"out": str(ph / "2-gallery.png")}]},
        {"url": page_url(layout="print"), "w": PH_SIZE[0], "h": PH_SIZE[1], "shots": [{"out": str(ph / "3-multicolour.png")}]},
        # the slice scene, finished: command, output, every layer drawn, the numbers
        {"url": page_url(cut="mp4"), "w": PH_SIZE[0], "h": PH_SIZE[1],
         "shots": [{"expr": f"window.demoSet({end_of('slice')})", "out": str(ph / "4-slice.png")}]},
        {"url": page_url(layout="thumb"), "w": 240, "h": 240, "shots": [{"out": str(ph / "thumbnail.png")}]},
    ]
    shoot(jobs)
    for f in sorted(ph.glob("*.png")):
        print(f"[ph] {f}  {f.stat().st_size // 1024} KB", flush=True)


# ---------------------------------------------------------------------------------------- shot list
def do_shotlist(checks: dict) -> None:
    """OUT/SHOTLIST.md: every shot of every cut, the exact command or JSON-RPC message behind it, and its
    real output, written from demo/checks.json (so it always matches what the frames show)."""
    sc = checks["scenes"]
    B = bench_numbers()
    mcp = sc[BYID["tag"]["id"]]
    tag, knob, sl = BYID["tag"], BYID["knob"], BYID["slice"]
    code = (DEMO / tag["script"]).read_text()
    req = [{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {},
            "clientInfo": {"name": "make_demo", "version": "1"}}},
           {"jsonrpc": "2.0", "method": "notifications/initialized"},
           {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
           {"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": tag["tool"], "arguments": {"code": code, **tag["args"]}}}]
    w = checks["load_wait"]

    def times(cut):
        c, rows = CUTS[cut], []
        t = 0.0
        if c.get("intro"):
            rows.append((0.0, c["intro"], "intro", "logo card (the end card, fading into shot 1)"))
            t = c["intro"]
        for s_ in SCENES:
            if s_["id"] in c["scenes"]:
                d = c["scenes"][s_["id"]]["dur"]
                rows.append((t, t + d, s_["step"], f"shot {SCENES.index(s_) + 1}: {s_['ask']}"))
                t += d
        rows.append((t, t + c["end"], "end", "end card" + (" (held)" if c.get("end_hold") else "")))
        return rows

    def block(lines):
        return "```\n" + "\n".join(lines) + "\n```"

    b = mcp["bbox_xy"]
    tt = turntable_script(code, tag["turn"][0], (b[0] + b[2]) / 2, (b[1] + b[3]) / 2).split("# turntable (render only)\n")[1].strip()
    md = [f"# CodeSculpt launch video: shot list",
          "",
          f"Written by `assets/brand/make_demo.py` from `assets/brand/demo/checks.json`. Every line of output on screen is"
          f" the real output of the command or MCP call below, run with the released binaries: `{checks['version']}` and"
          f" `{checks['mcp_version']}` (MCP protocol {mcp['protocol']}). Checks run {checks['date']}.",
          "",
          "Story: your AI agent designs the part over MCP, checks it, and hands you a sliced, multi-colour print file.",
          "",
          "## Files", "",
          "| File | What | Size | Length | Pixels |", "|---|---|---|---|---|"]
    files = [("codesculpt-demo-1080p.mp4", "launch video, 1080p, H.264, no audio", "mp4", HD_SIZE),
             ("codesculpt-demo-x.mp4", f"X cut: 1080p, H.264 High 4.2, max 12 Mbit/s, silent AAC track, under {X_MAX_S // 60}:{X_MAX_S % 60:02d}", "mp4", HD_SIZE),
             ("codesculpt-demo.mp4", "launch video, 720p, H.264, no audio", "mp4", MP4_SIZE),
             ("codesculpt-demo.gif", "README GIF (same file as assets/demo.gif), loops", "gif", GIF_SIZE),
             ("codesculpt-demo-short.gif", "short GIF for the npm page and posts: shots 1 and 3, loops", "short", SHORT_SIZE)]
    for f, what, cut, size in files:
        fp = OUT / f
        sz = f"{fp.stat().st_size / 1e6:.2f} MB" if fp.exists() else "(not built)"
        md.append(f"| `{f}` | {what} | {sz} | {cut_seconds(cut):.1f} s | {size[0]} x {size[1]} |")
    for f, what in (("1-hook.png", "shot 1 finished, with a 96-sample still of the tag"), ("2-gallery.png", "18 gallery renders and their line counts"),
                    ("3-multicolour.png", "the MCP call and result, the tag, its two filament slots with sliced grams"),
                    ("4-slice.png", "shot 3 finished: slice output, all 21 layers, the numbers"), ("thumbnail.png", "the mark, 240 x 240")):
        fp = OUT / "ph" / f
        sz = f"{fp.stat().st_size // 1024} KB" if fp.exists() else "(not built)"
        md.append(f"| `ph/{f}` | still: {what} | {sz} | | {'240 x 240' if f.startswith('thumb') else f'{PH_SIZE[0]} x {PH_SIZE[1]}'} |")
    md += ["", "## Timing", ""]
    for cut, label in (("mp4", "MP4 (all three MP4 files)"),
                       ("gif", f"README GIF (times from the start of shot 1; the file starts at {CUTS['gif']['start']:g} s, shot 1 finished)"),
                       ("short", f"Short GIF (times from the start of shot 1; the file starts at {CUTS['short']['start']:g} s)")):
        md += [f"**{label}**, {cut_seconds(cut):.1f} s:", "", "| From | To | Shot | On screen |", "|---|---|---|---|"]
        md += [f"| {a:.1f} s | {z:.1f} s | {st} | {what} |" for a, z, st, what in times(cut)]
        md.append("")
    md += [f"## Shot 1: design over MCP", "",
           f"On screen: the request \"{tag['ask']}\"; the tool call the agent makes (server `codesculpt`, tool `{tag['tool']}`,"
           f" arguments `code`, " + ", ".join(f"`{k}`" for k in tag["args"]) + "); the tool result; the studio render turning,"
           " with badges for watertight, the PRINT line and the filament slots.", "",
           f"Command: start the server in an empty scratch folder (it writes `{tag['args']['out'][0]}` there), as the end card's setup"
           f" line starts it:", "", block([f"{mcp['server']}"]), "",
           "Send these lines on its stdin, one JSON-RPC message per line, waiting for each reply"
           " (`code` is the file `assets/brand/demo/tag.sculpt`, verbatim):", "",
           block([json.dumps(m, ensure_ascii=False) for m in req]), "",
           f"Reply to `tools/list`: tools {', '.join('`' + t + '`' for t in mcp['tools'])}. Reply to `tools/call`"
           f" (`isError: {str(mcp['is_error']).lower()}`), the text shown, median of {checks['runs']} sessions"
           f" (eval times {', '.join(f'{x:g}' for x in mcp['run_ms'])} ms):", "", block(mcp["output"]), "",
           "Shown as is, except that part lines stop at ` at=` (marked `…`). The badges: `watertight` (every part line says `ok`),"
           f" `{mcp['print'].replace(': ok', ' ok')}` (the PRINT line), and the slots read from the written file"
           f" (`3D/3dmodel.model` colours, `Metadata/model_settings.config` parts): "
           + ", ".join(f"slot {x['slot']} {x['hex']} ({', '.join(x['parts'])})" for x in mcp["slots"]) + ".", "",
           f"Script: {mcp['lines']} lines, {mcp['tokens']} tokens ({mcp['token_method']}).", "",
           f"## Shot 2: check", "",
           f"On screen: the request \"{knob['ask']}\", `knob.sculpt` typed out, the command, its output, the knob turning.", "",
           "Command, in a scratch folder holding a copy of `assets/brand/demo/knob.sculpt`:", "",
           block([sc['knob']['cmd']]), "",
           f"Output (stdout and stderr in terminal order), median of {checks['runs']} runs"
           f" ({', '.join(f'{x:g}' for x in sc['knob']['run_ms'])} ms):", "", block(sc["knob"]["output"]), "",
           f"Script: {sc['knob']['lines']} lines, {sc['knob']['tokens']} tokens.", "",
           f"## Shot 3: slice", "",
           f"On screen: the request \"{sl['ask']}\", the command, its output, the G-code toolpaths drawn layer by layer"
           " (top view, coloured by filament), the numbers as tiles and the two slots.", "",
           f"Command, in a scratch folder holding the `{sc['slice']['file']}` that the median MCP session of shot 1 wrote"
           f" (sha256 `{sc['slice']['sha256_input'][:16]}…`). OrcaSlicer only; Bambu Studio is never run:", "",
           block([sc["slice"]["cmd"]]), "", "Output:", "", block(sc["slice"]["output"]), "",
           "The scratch folder in the output path is shown as `…/`. The toolpaths are the extrusion moves of"
           " `Metadata/plate_1.gcode` inside the written `tag.gcode.3mf` (prime tower left out of the picture). The tiles"
           " (time, grams, colour changes, layers) and the slot grams are the numbers of the first output line.", "",
           "## Shot 4: end card", "",
           "- Pitch: " + " ".join(re.sub("<[^>]+>", "", l) for l in PITCH),
           f"- Numbers, from `{B['source']}` (read by `assets/brand/build.py`, as on the README banner): {B['tokens']} fewer script"
           f" tokens ({B['tokens_cs']} vs {B['tokens_bl']}), about {B['faster']} faster ({B['ms_cs']} vs {B['ms_bl']} ms, median task"
           f" incl. process start), {B['smaller']} smaller ({B['binary_mb']} MB vs {B['mb_bl']} MB) than Blender {B['blender']} bpy on"
           f" {B['tasks']} print tasks, measured {B['date']} with codesculpt {B['measured_with']}.",
           f"- Install: `{INSTALL}`, or `{'`, or `'.join(INSTALL_ALT)}` (both install `codesculpt` and `codesculpt-mcp`).",
           f"- MCP setup: `{MCP_SETUP}` (install.sh prints the same line with the full path).",
           f"- Links: {SITE} and {REPO}.", "",
           "## Renders", "",
           f"Each turntable frame is a path-traced studio render of the scene script with one line per part appended,"
           f" for example frame 0 of shot 1 (the turn centre is the middle of the parts' XY bounds):", "",
           block([tt]), "",
           "Rendered with (frame.sculpt = the script plus those lines):", "",
           block([f"CODESCULPT_STUDIO_SIZE={RENDER_SIZE[0]}x{RENDER_SIZE[1]} codesculpt eval --strict --terse --scene"
                  f" --spp {RENDER_SPP} --bg {STUDIO_BG} --out NNN.studio.png frame.sculpt"]), "",
           f"Shot 1: {turn_frames('tag')} frames, {tag['turn'][1]:g} degree(s) apart; shot 2: {turn_frames('knob')} frames,"
           f" {knob['turn'][1]:g} degree(s) apart; played at {TURN_FPS} frames a second. The hook still: {STILL_SIZE[0]}x{STILL_SIZE[1]},"
           f" {STILL_SPP} samples, at {STILL_ANGLE} degrees; the multi-colour still: {PRINT_SIZE[0]}x{PRINT_SIZE[1]} at {PRINT_ANGLE}"
           " degrees.", "",
           "## Not shown, and caveats", "",
           f"- The `OK [.. ms]` times depend on the machine's load. These checks waited {w['waited_min']:g} minutes for a 1-minute"
           f" load average under {w['max_load']:g} and " + ("got it" if w["quiet"] else
           f"did not get it (other builds were running), so they measured anyway at a load of {checks['load_avg_1_5_15'][0]:g}"
           " (8 cores): the times on screen are slower than on a quiet machine") + ". Every run's time is above.",
           "- The typing of the request, the script and the command is animated; what is typed is the real text sent.",
           "- The npm build (`npx -y codesculpt`) is not offered on the end card: in 0.7.0 its MCP `eval` tool has no `print`"
           " argument and its CLI has no `--print` or `slice`.",
           "- No physical print is shown: the sliced file was not printed for this video.",
           "- Bambu Studio is never run; slicing is OrcaSlicer through `codesculpt slice --slicer orca`.", "",
           "## Rebuild", "",
           block(["CODESCULPT_BIN=launch/bin070/codesculpt CODESCULPT_DEMO_DIR=launch/v2 \\",
                  "  python3 assets/brand/make_demo.py            # renders, checks, data, frames, encode, ph, shotlist",
                  "python3 assets/brand/make_demo.py --only frames  # one step"])]
    (OUT / "SHOTLIST.md").write_text("\n".join(md) + "\n")
    print(f"[shotlist] {OUT / 'SHOTLIST.md'}", flush=True)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--only", choices=["renders", "checks", "data", "frames", "encode", "ph", "shotlist"])
    ap.add_argument("--keep-frames", action="store_true")
    ap.add_argument("--max-load", type=float, default=4.0, help="checks wait until the 1-minute load average is under this")
    ap.add_argument("--max-wait", type=float, default=120, help="minutes to wait for that, then measure anyway")
    a = ap.parse_args()
    WORK.mkdir(parents=True, exist_ok=True)
    steps = [a.only] if a.only else ["renders", "checks", "data", "frames", "encode", "ph", "shotlist"]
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
    if "shotlist" in steps:
        do_shotlist(checks)
    return 0


if __name__ == "__main__":
    sys.exit(main())
