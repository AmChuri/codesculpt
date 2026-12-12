# CodeSculpt Benchmarks & Verification Suite

Independent geometric verification, LLM benchmark harnesses, and archived evaluation logs for CodeSculpt.

## Requirements

- Python 3.10+ with `trimesh`, `scipy`, `numpy`, `tiktoken` (and `matplotlib` for chart generation).
- Compiled CodeSculpt binaries (`cargo build --release`).
- Optional: local Blender executable for `bpy` comparison / `.blend` import checks. Set `BLENDER_BIN=/path/to/blender` if `blender` is not on `PATH`.
- Optional: `OPENROUTER_API_KEY` for running LLM evaluation matrices (`eval_baseline.py`, `eval_ablation.py`, `eval_matrix.py`).

## Key Scripts

| Script | Purpose |
|---|---|
| `verify.py` | Independent mesh verifier (`trimesh` + `scipy` Chamfer, Hausdorff-99, Generalized Winding Number IoU, watertight/non-manifold checks, 16-layer slicing, Blender import check). |
| `tasks.py` | Canonical 12-task exact-dimension benchmark definitions and Blender reference generators (`ref_meshes/*.glb`). |
| `gate_verify.py` | End-to-end automated verification gate across all 12 canonical geometries, MCP token budget, binary footprint, and fuzz suite. |
| `verify_tier1_parity.py` | Parity checks for deformers, curves, LSCM UV packing, QEM decimation, and Surface Nets remeshing against Blender. |
| `eval_baseline.py` / `eval_ablation.py` / `eval_matrix.py` | Multi-model LLM evaluation harnesses (`bpy` vs `CodeSculpt-Pipe` / `CodeSculpt-DSL`). |
| `maker_tasks.py` | Maker / 3D-printing suite (7 tasks: name tag with magnet pocket, slip-fit lidded box, textured pot, SVG-logo coaster, peg-and-hole joint, two-colour plaque, broken-STL repair): prompts, one reference solution per arm, automatic checks, neutral manifold3d reference meshes (`ref_maker/`) and assets (`maker_assets/`). |
| `three_way.py` | Offline CodeSculpt vs Sculta 0.4.6 vs Blender run of the reference solutions: success, wall time, cold start, peak RSS, output size, script tokens, OrcaSlicer printability. |
| `llm_three_way.py` | LLM loop for the same three arms (OpenRouter): Pass@1 / Pass@3, prompt / completion / tool-result tokens, turns, cost. Defaults to an offline fake model. |
| `csg_bench.py` | CSG wall-time benchmark over `bench/csg/*.sculpt` (multi-hole plates, sequential milling cuts, boss unions, an agent-style bracket); median of `--reps` runs, every part checked for `WT=ok NM=0 B=0`, optional `--baseline <codesculpt binary>` comparison of time and per-part genus/volume. |
| `csg_parity.py` | Result parity of two `codesculpt` binaries over every script corpus in the repository (`bench/csg`, `tests/e2e/fixtures`, `examples`, the stress matrices): status, WT/NM/B, genus, volume and bbox per part, plus `.glb` determinism. |

Run scripts directly from the repository root (e.g. `python3 bench/gate_verify.py`).

## Three-way maker benchmark (CodeSculpt vs Sculta vs Blender)

Python needs `numpy`, `scipy`, `trimesh`, `shapely` and `manifold3d` (`tiktoken` optional: without it
script / prompt tokens are a bytes/4 estimate and the reports say so). The scripts add `bench/` to
`sys.path` themselves, so `python3 -I` works.

```bash
# one-off: test assets and the arm-neutral reference meshes (already committed)
python3 -I bench/maker_tasks.py assets
python3 -I bench/maker_tasks.py refs

# offline: run every arm's reference solution, grade it and slice it with OrcaSlicer
python3 -I bench/three_way.py                    # -> bench/results/three_way_<date>.json + .md
python3 -I bench/three_way.py --arms codesculpt,sculta --tasks peg_joint --repeat 1 --no-slice

# LLM loop: dry run with the offline fake model (no network, no cost)
python3 -I bench/llm_three_way.py               # -> bench/results/llm_three_way_<date>_dryrun.*
# live (paid) run: 4 model families, 3 trials, up to 3 turns per trial
OPENROUTER_API_KEY=... python3 -I bench/llm_three_way.py --live \
  --models anthropic/claude-opus-5.5,google/gemini-4-neon,openai/gpt-6.2-astra,tencent/hy4-flash
```

Arms and binaries:

- **codesculpt**: `target/release/codesculpt` (`CODESCULPT_BIN` overrides; built only if missing).
- **sculta**: upstream Sculta 0.4.6 at fork commit `ef4024e`. `SCULTA_BIN` points at a built binary;
  otherwise the harness exports that commit with `git archive` from `SCULTA_REPO`
  (default `~/work/projects/sculta`) into `$CODESCULPT_BENCH_CACHE` (default `$TMPDIR/codesculpt-bench`)
  and builds it there. The Sculta working tree is never touched.
- **blender**: `BLENDER_BIN`, `blender` on `PATH` or `/Applications/Blender.app`; the arm is skipped
  with a message when none is found. The harness appends a footer that exports every visible mesh
  object (1 Blender unit = 1 mm).

Every arm writes one scene GLB; parts are matched by name and converted to Z-up millimetres. Checks
per task: part names / count, watertight, dimensions within 0.1 mm, measured fit clearance (lid plug
vs box cavity, pin vs hole, magnet pocket), floor / open top / wall / texture relief for the pot,
logo area and orientation for the SVG coaster, colours for the plaque, volume and hole for the repair.
IoU is exact (manifold3d booleans) against the neutral reference in `ref_maker/`; the `verify.py`
24^3 winding-number IoU and Chamfer are recorded too (`iou_grid_verify_py`, `chamfer_mm`).
Printability slices the produced parts as one STL with `codesculpt slice --slicer orca`
(OrcaSlicer only; Bambu A1 0.4 mm, 0.20 mm Standard, PLA) and records print time and grams.
"Cold start" is the first launch in the harness process (an empty OS file cache needs root).
Meshes, scripts and G-code go to `--work-dir` (default under `$CODESCULPT_BENCH_CACHE`), not the repo.

`llm_three_way.py` gives every arm the same user prompt, temperature, completion cap, turn cap and
feedback format; the system prompt is the tool's own `spec` text (CodeSculpt: base + `maker`, `remesh`;
Sculta: base + `curves`, `remesh`; Blender: a bpy contract) and its size is printed and capped by
`--system-budget`. Paid calls need `--live`; trials are checkpointed to a `.jsonl` and resumed.

## CSG Booleans: Before / After

Localized booleans, the exact (constrained-triangulation) split step, the incremental self-intersection and manifold certificates, and Delaunay re-triangulation of rebuilt planar regions (see [`docs/explanation/architecture.md`](../docs/explanation/architecture.md#localized-booleans-on-a-growing-part)), measured with `python3 bench/csg_bench.py --baseline <main build> --reps 7` on an 8-core Apple Silicon host; median wall time of `codesculpt eval --strict`. Raw numbers: [`results/csg_bench_localized.json`](results/csg_bench_localized.json).

| workload | faces | volume | this branch (ms) | main (ms) | speed-up |
|---|---|---|---|---|---|
| bracket_agent | 3258 | 71038.1 | 134.6 | 200.3 | 1.5x |
| chain40_holes | 5578 | 91.006 | 90.1 | 328.7 | 3.6x |
| flange72_batch | 10152 | 60.783 | 139.9 | 417.6 | 3.0x |
| mill_slots_bores | 1688 | 103.503 | 16.6 | 88.5 | 5.3x |
| plate100_batch | 13386 | 46.488 | 184.8 | 1499.5 | 8.1x |
| plate20_batch | 2710 | 29.298 | 27.3 | 50.1 | 1.8x |
| seq24_bosses_union | 3140 | 35.057 | 27.7 | 190.0 | 6.9x |
| seq30_holes | 4192 | 29.326 | 47.8 | 548.1 | 11.5x |

**Total:** 3322.8 ms -> 668.9 ms (5.0x)

Every workload gives the same genus and volume as `main`, and `bench/csg_parity.py` matches `main` on all 172 scripts in the repository. The batch workloads (`plate20`, `flange72`, `bracket`) start from a few-face primitive, so most of their time is the subdivision and cleanup pipeline itself rather than re-processing an already large part.

## Archived Optimization Scripts & Results

- `results/` stores the raw JSON/JSONL trial logs referenced by [`docs/EXTENDED_BENCHMARK_REPORT.md`](../docs/EXTENDED_BENCHMARK_REPORT.md) and the archived reports in `docs/`.
- `colab_autoresearch.py`, `colab_autoresearch_w2.py`, `colab_autoresearch_w3.py`, and [`notebooks/codesculpt_autoresearch_colab.ipynb`](../notebooks/codesculpt_autoresearch_colab.ipynb) are **historical optimization scripts** written against earlier intermediate commits (their embedded source patches have already been integrated into `crates/codesculpt-core` and are not intended to be re-applied on `main`).
