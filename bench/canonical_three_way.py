"""Offline three-way run of the 12 canonical upstream tasks (bench/tasks.py): CodeSculpt vs Sculta 0.4.6 vs Blender.

Runs one reference solution per arm and task (no LLM, no network) and verifies every output with
bench/verify.py against bench/ref_meshes/<task>.glb and the task's expected bounding box:

  pass           verify_mesh().passed: loads, watertight with 0 non-manifold edges, outward volume, the
                 reference's component count, bbox error <= max(0.08, 3% of the diagonal), Chamfer <= 2.5%
                 of the diagonal, 24^3 winding-number IoU >= 0.80, normal consistency >= 0.85
                 (+ a stock Blender import of the GLB unless --no-blender-import)
  IoU            verify.py's 24^3 generalized-winding-number IoU (the upstream report's metric) and the
                 exact manifold3d IoU (`iou_exact`, None when a mesh is not a valid manifold)
  Chamfer / H99  verify.py symmetric mean / 99th-percentile surface distance (model units = metres)
  wall time      median of --repeat runs (subprocess wall clock, includes process start)
  peak RSS       ru_maxrss of the child
  script tokens  the solution as written, o200k_base via tiktoken when installed, else bytes/4

Reference solutions:
  codesculpt / sculta  tasks.PIPE_SOLUTIONS: upstream's canonical Pipe scripts, unchanged, run with
                       `<tool> eval --scene --out scene.glb model.sculpt` (unit m, the CLI default)
  blender              tasks.bpy_solution(): the `ref_bpy` script with its helper header. That script
                       generated ref_meshes/ (on upstream's Blender), so this arm checks the reference
                       round trip on the local Blender rather than an independent solution; its time,
                       memory and tokens are the comparable numbers.

Usage (Python with numpy/scipy/trimesh/manifold3d; tiktoken for exact tokens):
  python3.13 -I bench/canonical_three_way.py                    # all arms, 12 tasks, 3 timing runs
  python3.13 -I bench/canonical_three_way.py --arms codesculpt,sculta --tasks hex_nut --repeat 1
Writes bench/results/canonical_three_way_<date>.json and .md (meshes go to --work-dir).
"""
from __future__ import annotations

import argparse
import datetime as _dt
import json
import os
import platform
import shutil
import statistics
import sys
from pathlib import Path
from typing import Any, Dict, List

BENCH_DIR = Path(__file__).resolve().parent
if str(BENCH_DIR) not in sys.path:
    sys.path.insert(0, str(BENCH_DIR))

import maker_tasks as mt  # noqa: E402  (bootstraps the optional pylib path, exact IoU)
import tasks as ct  # noqa: E402
import three_way as tw  # noqa: E402
from verify import load_unified_mesh, verify_mesh  # noqa: E402

RESULTS_DIR = BENCH_DIR / "results"

# Vol IoU per task from the upstream report (docs/VERIFICATION_REPORT.md, Sculta pre-fork, Blender 5.3).
UPSTREAM_REPORT_IOU = {
    "flange_plate": 1.000, "l_bracket": 1.000, "pipe_tee": 1.000, "slotted_block": 1.000,
    "stepped_shaft": 1.000, "table_frame": 1.000, "beveled_enclosure": 0.980, "hex_nut": 1.000,
    "subdiv_mug": 1.000, "pedestal_bowl": 1.000, "arched_bridge": 1.000, "chess_pawn": 0.997,
}


def solution(arm: tw.Arm, task: ct.TaskSpec) -> str:
    return ct.bpy_solution(task) if arm.kind == "bpy" else ct.PIPE_SOLUTIONS[task.id] + "\n"


def helper_tokens(arm: tw.Arm) -> int:
    return tw.count_tokens(ct.HEADER_BPY.lstrip("\n")) if arm.kind == "bpy" else 0


def run_once(arm: tw.Arm, code: str, run_dir: Path) -> tuple:
    run_dir.mkdir(parents=True, exist_ok=True)
    glb = run_dir / "scene.glb"
    if glb.exists():
        glb.unlink()
    if arm.kind == "bpy":
        # same Z-up export as the reference generator (tasks.EXPORT_FOOTER, export_yup=False)
        script = run_dir / "model.py"
        script.write_text(f"OUT_PATH = {str(glb)!r}\n" + code + ct.EXPORT_FOOTER)
    else:
        script = run_dir / "model.sculpt"
        script.write_text(code)
    st = tw.run_measured(arm.command(script, glb), cwd=run_dir)
    return st, glb


def bench_task(arm: tw.Arm, task: ct.TaskSpec, work: Path, repeat: int, blender_import: bool) -> Dict[str, Any]:
    run_dir = work / arm.name / task.id
    shutil.rmtree(run_dir, ignore_errors=True)
    code = solution(arm, task)
    walls, rss = [], []
    st = glb = None
    for _ in range(max(1, repeat)):
        st, glb = run_once(arm, code, run_dir)
        walls.append(st.wall_ms)
        rss.append(st.peak_rss_bytes)
    ran = st.exit_code == 0 and glb.exists() and glb.stat().st_size > 0
    rec: Dict[str, Any] = {
        "task": task.id,
        "category": task.category,
        "arm": arm.name,
        "ran": ran,
        "exit_code": st.exit_code,
        "wall_ms_median": round(statistics.median(walls), 1),
        "wall_ms_all": [round(w, 1) for w in walls],
        "peak_rss_mb": round(max(rss) / 1e6, 1),
        "output_bytes": glb.stat().st_size if glb.exists() else 0,
        "script_bytes": len(code.encode()),
        "script_tokens": tw.count_tokens(code),
        "helper_tokens": helper_tokens(arm),
        "upstream_report_iou": UPSTREAM_REPORT_IOU.get(task.id),
    }
    if not ran:
        rec.update({"passed": False, "diag": tw.scrub(tw.diag_tail(st), run_dir)})
        return rec
    ref = ct.REF_DIR / f"{task.id}.glb"
    vr = verify_mesh(glb, ref, expected_bbox=task.expected_bbox, check_blender=blender_import)
    try:
        iou_exact = mt.exact_iou(load_unified_mesh(glb), load_unified_mesh(ref))
    except Exception:  # noqa: BLE001
        iou_exact = None
    rec.update({
        "passed": bool(vr.passed),
        "fail_reasons": list(vr.fail_reasons),
        "watertight": vr.watertight,
        "non_manifold_edges": vr.non_manifold_edges,
        "components": vr.components,
        "faces": vr.faces,
        "volume": round(vr.volume, 5),
        "bbox_err": round(vr.bbox_err, 5),
        "chamfer": round(vr.chamfer, 5),
        "hausdorff_99": round(vr.hausdorff_99, 5),
        "iou": round(vr.volumetric_iou, 4),
        "iou_exact": None if iou_exact is None else round(iou_exact, 4),
        "normal_consistency": round(vr.normal_consistency, 4),
        "blender_import_ok": vr.blender_import_ok,
    })
    return rec


def _fmt(v: Any, nd: int = 0) -> str:
    if v is None:
        return "-"
    if isinstance(v, bool):
        return "ok" if v else "FAIL"
    if isinstance(v, float):
        return f"{v:.{nd}f}"
    return str(v)


def markdown_report(doc: Dict[str, Any]) -> str:
    L: List[str] = [f"# Canonical 12-task three-way benchmark (reference solutions, offline) - {doc['date']}", ""]
    L.append(f"Host: {doc['host']}" + (f" ({doc['power']})" if doc.get("power") else "") + f". Script tokens: {doc['token_method']}. Wall time = median of {doc['repeat']} runs incl. "
             "process start" + (f" (host load average {doc['load_avg_1_5_15'][0]} at the start)" if doc.get("load_avg_1_5_15") else "")
             + ". Verifier: `bench/verify.py` against `bench/ref_meshes/` (units: metres)"
             + (" plus a stock Blender import of every GLB." if doc.get("blender_import") else "."))
    L.append("")
    L.append("Columns: *Pass* = `verify_mesh().passed` (watertight, 0 non-manifold edges, outward volume, component count, "
             "bbox error, Chamfer <= 2.5% and IoU >= 0.80 of the reference, normal consistency); *IoU* = verify.py's 24^3 "
             "winding-number IoU (upstream's metric), *exact* = manifold3d boolean IoU; *Chamfer* / *H99* in metres; "
             "*Script tok* = the reference script as written, *helper* = the pasted bpy helper header. "
             "The Pipe scripts are upstream's canonical scripts (unchanged) for both CodeSculpt and Sculta; the Blender script "
             "is the generator of `ref_meshes/`, so its IoU is a round-trip check, not an independent solution. "
             "*Upstream IoU* is the Vol IoU in `docs/VERIFICATION_REPORT.md` (Sculta before the fork).")
    L.append("")
    L.append("| Arm | Version | Passed | Mean IoU | Min IoU | Mean exact IoU | Mean Chamfer | Median task wall ms | Max peak RSS MB | Script tokens (sum) | of which helper | Blender import |")
    L.append("|---|---|---|---|---|---|---|---|---|---|---|---|")
    for name, a in doc["arms"].items():
        if a.get("skipped"):
            L.append(f"| {name} | skipped: {a['skipped']} | - | - | - | - | - | - | - | - | - | - |")
            continue
        rows = [r for r in doc["results"] if r["arm"] == name]
        ok = [r for r in rows if r.get("ran")]
        ious = [r["iou"] for r in ok if r.get("iou") is not None]
        ex = [r["iou_exact"] for r in ok if r.get("iou_exact") is not None]
        ch = [r["chamfer"] for r in ok if r.get("chamfer") is not None]
        bl = [r for r in ok if r.get("blender_import_ok") is not None]
        L.append(
            f"| {name} | {a.get('version', '')} | {sum(1 for r in rows if r['passed'])}/{len(rows)} | "
            f"{_fmt(statistics.mean(ious) if ious else None, 3)} | {_fmt(min(ious) if ious else None, 3)} | "
            f"{_fmt(statistics.mean(ex) if ex else None, 3)}{'' if len(ex) == len(ok) else f' ({len(ex)}/{len(ok)})'} | "
            f"{_fmt(statistics.mean(ch) if ch else None, 4)} | {_fmt(statistics.median(r['wall_ms_median'] for r in rows) if rows else None)} | "
            f"{_fmt(max(r['peak_rss_mb'] for r in rows) if rows else None, 1)} | {sum(r['script_tokens'] for r in rows)} | "
            f"{sum(r['helper_tokens'] for r in rows)} | {(str(sum(1 for r in bl if r['blender_import_ok'])) + '/' + str(len(bl))) if bl else '-'} |")
    L.append("")
    L.append("| Task | Arm | Pass | IoU | exact IoU | Upstream IoU | Chamfer | H99 | bbox err | WT | NM | Faces | Wall ms | Peak RSS MB | GLB KB | Script tok | Fail reasons |")
    L.append("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|")
    for r in doc["results"]:
        why = "; ".join(r.get("fail_reasons") or []) if r.get("ran") else (r.get("diag") or "did not run").replace("\n", " ")[-160:]
        L.append(
            f"| {r['task']} | {r['arm']} | {'PASS' if r['passed'] else 'FAIL'} | {_fmt(r.get('iou'), 3)} | {_fmt(r.get('iou_exact'), 3)} | "
            f"{_fmt(r.get('upstream_report_iou'), 3)} | {_fmt(r.get('chamfer'), 4)} | {_fmt(r.get('hausdorff_99'), 4)} | "
            f"{_fmt(r.get('bbox_err'), 4)} | {_fmt(r.get('watertight'))} | {_fmt(r.get('non_manifold_edges'))} | {_fmt(r.get('faces'))} | "
            f"{_fmt(r['wall_ms_median'])} | {_fmt(r['peak_rss_mb'], 1)} | {r['output_bytes'] / 1024:.0f} | {r['script_tokens']} | {why.replace('|', '/')} |")
    return "\n".join(L) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--arms", default="codesculpt,sculta,blender")
    ap.add_argument("--tasks", default=",".join(t.id for t in ct.TASKS))
    ap.add_argument("--repeat", type=int, default=3, help="timing runs per task and arm (median reported)")
    ap.add_argument("--no-blender-import", action="store_true", help="skip verify.py's stock Blender import of each GLB")
    ap.add_argument("--no-build", action="store_true", help="never build missing binaries")
    ap.add_argument("--work-dir", default=str(tw.CACHE_DIR / "canonical_runs"), help="where scripts and meshes go")
    ap.add_argument("--out", default=None, help="JSON output path (default bench/results/canonical_three_way_<date>.json)")
    ap.add_argument("--report", default=None, metavar="JSON", help="only re-render the markdown of a saved run")
    args = ap.parse_args()
    if args.report:
        src = Path(args.report)
        md = markdown_report(json.loads(src.read_text()))
        src.with_suffix(".md").write_text(md)
        print(md)
        return 0

    load0 = [round(x, 2) for x in os.getloadavg()]  # before any child process of this run
    arms = tw.get_arms([a.strip() for a in args.arms.split(",") if a.strip()], build=not args.no_build)
    tasks = [ct.TASK_BY_ID[t.strip()] for t in args.tasks.split(",") if t.strip()]
    date = _dt.date.today().isoformat()
    work = Path(args.work_dir) / date
    work.mkdir(parents=True, exist_ok=True)
    blender_import = not args.no_blender_import and Path(ct.BLENDER_BIN).exists()
    doc: Dict[str, Any] = {
        "date": date,
        "suite": "canonical 12 (bench/tasks.py)",
        "host": f"{platform.system()} {platform.release()} {platform.machine()}",
        "python": sys.version.split()[0],
        "token_method": tw.TOKEN_METHOD,
        "load_avg_1_5_15": load0,  # at the start of the run: timings are sensitive to other work on the host
        "power": tw.host_power(),
        "repeat": args.repeat,
        "blender_import": blender_import,
        "arms": {},
        "results": [],
    }
    for name, arm in arms.items():
        info: Dict[str, Any] = {"exe": tw._portable(arm.exe), "version": arm.version, "install_bytes": arm.install_bytes, **arm.extra}
        if not arm.available:
            print(f"[{name}] SKIPPED: {arm.skip_reason}", flush=True)
            info["skipped"] = arm.skip_reason
        doc["arms"][name] = info

    for task in tasks:
        for name, arm in arms.items():
            if not arm.available:
                continue
            rec = bench_task(arm, task, work, args.repeat, blender_import)
            doc["results"].append(rec)
            print(f"{task.id:18s} {name:10s} {'PASS' if rec['passed'] else 'FAIL':4s} IoU {rec.get('iou')} exact {rec.get('iou_exact')} "
                  f"CD {rec.get('chamfer')} wall {rec['wall_ms_median']:.0f} ms rss {rec['peak_rss_mb']} MB tok {rec['script_tokens']}"
                  + (f"  x {'; '.join(rec.get('fail_reasons') or [])}" if rec.get("fail_reasons") else "")
                  + (f"\n      {rec.get('diag', '')[-400:]}" if not rec["ran"] else ""), flush=True)

    RESULTS_DIR.mkdir(parents=True, exist_ok=True)
    out_json = Path(args.out) if args.out else RESULTS_DIR / f"canonical_three_way_{date}.json"
    out_json.write_text(json.dumps(doc, indent=2))
    md = markdown_report(doc)
    out_json.with_suffix(".md").write_text(md)
    print("\n" + md)
    print(f"Saved {out_json} and {out_json.with_suffix('.md')}; meshes in {work}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
