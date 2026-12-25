# CodeSculpt Benchmarks & Verification Suite

Independent geometric verification, LLM benchmark harnesses, and archived evaluation logs for CodeSculpt.

## Requirements

- Python 3.10+ with `trimesh`, `scipy`, `numpy`, `tiktoken` (and `matplotlib` for chart generation); the three-way suites also need `shapely` and `manifold3d` (see [Setup](#setup)).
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
| `three_way.py` | Offline CodeSculpt vs Sculta 0.4.6 vs Blender run of the maker reference solutions: success, wall time, cold start, peak RSS, output size, script tokens, OrcaSlicer printability and the colour-to-extruder check of each arm's multi-colour project file. |
| `canonical_three_way.py` | Offline CodeSculpt vs Sculta 0.4.6 vs Blender run of the 12 canonical upstream tasks (`tasks.py`), every output verified with `verify.py` against `ref_meshes/` (pass, IoU, Chamfer, watertight, Blender import), plus wall time, peak RSS and script tokens. |
| `llm_three_way.py` | LLM loop for the same three arms (OpenRouter): Pass@1 / Pass@3, prompt / completion / tool-result tokens, turns, cost. Defaults to an offline fake model. |
| `expect_turns.py` | Offline (no LLM, no network) replay of 4 tasks with seeded mistakes: tool calls, tool-result tokens and values the agent must judge itself, checking requirements without `expect()` (one call per kind of check, or every query batched into one `eval`) and with `expect()`. `--llm-prompts FILE` writes the LLM task variants. |
| `csg_bench.py` | CSG wall-time benchmark over `bench/csg/*.sculpt` (multi-hole plates, sequential milling cuts, boss unions, an agent-style bracket); median of `--reps` runs, every part checked for `WT=ok NM=0 B=0`, optional `--baseline <codesculpt binary>` comparison of time and per-part genus/volume. |
| `csg_parity.py` | Result parity of two `codesculpt` binaries over every script corpus in the repository (`bench/csg`, `tests/e2e/fixtures`, `examples`, the stress matrices): status, WT/NM/B, genus, volume and bbox per part, plus `.glb` determinism. |
| `render_bench.py` | Offline render benchmark, CodeSculpt vs Blender (Cycles CPU, EEVEE, Workbench) on the tasks in `render_tasks/` (studio still, quick preview, lit scene, HDRI still, textured still, turntable GIF): wall time incl. process start (median after a warm-up, runs interleaved, waits for a quiet machine), CPU time, peak RSS, output size, o200k script tokens (bpy helper blocks reported separately) and a labelled contact sheet of every output. Standard library + optional `tiktoken` only (`render_images.py` reads / writes PNG, GIF, Y4M and HDR). Results in `results/render_<date>.{json,md}` and `results/render_<date>_contact.png`. |

Run scripts directly from the repository root (e.g. `python3 bench/gate_verify.py`).

## Three-way benchmarks (CodeSculpt vs Sculta vs Blender)

Two offline suites run one hand-written reference solution per arm and task (no LLM, no network), and
`llm_three_way.py` runs the same maker tasks through an LLM loop:

| Suite | Script | Tasks | Results |
|---|---|---|---|
| Canonical | `canonical_three_way.py` | the 12 upstream tasks in `tasks.py` (booleans, assemblies, subdiv / revolve), metres | `results/canonical_three_way_<date>.{json,md}` |
| Maker | `three_way.py` | the 7 print tasks in `maker_tasks.py`, millimetres | `results/three_way_<date>.{json,md}` |
| LLM loop | `llm_three_way.py` | the 7 maker tasks, 3 trials x up to 3 turns per model | `results/llm_three_way_<date>[_dryrun].{json,jsonl,md}` |

### Setup

Python 3.10+ with `numpy`, `scipy`, `trimesh`, `shapely`, `manifold3d` and `tiktoken`. Token counts are
exact `o200k_base` counts only when `tiktoken` imports; without it the harnesses fall back to a bytes/4
estimate and every report says so in its header (`token_method`). Keep the packages in a scratch venv
rather than the system Python:

```bash
python3 -m venv "$TMPDIR/codesculpt-bench/venv"
"$TMPDIR/codesculpt-bench/venv/bin/pip" install numpy scipy trimesh shapely manifold3d tiktoken
PY="$TMPDIR/codesculpt-bench/venv/bin/python"
```

The scripts add `bench/` to `sys.path` themselves, so `-I` (isolated mode) works.

Arms and binaries:

- **codesculpt**: `target/release/codesculpt` (`CODESCULPT_BIN` overrides; built only if missing).
- **sculta**: upstream Sculta 0.4.6 at fork commit `ef4024e`. `SCULTA_BIN` points at a built binary;
  otherwise the harness exports that commit with `git archive` from `SCULTA_REPO`
  (default `~/work/projects/sculta`) into `$CODESCULPT_BENCH_CACHE` (default `$TMPDIR/codesculpt-bench`)
  and builds it there with its own `CARGO_TARGET_DIR`. The Sculta working tree is never touched.
- **blender**: `BLENDER_BIN`, `blender` on `PATH` or `/Applications/Blender.app`; the arm is skipped
  with a message when none is found.

Slicing uses OrcaSlicer only, through `codesculpt slice --slicer orca --json` (Bambu Lab A1 0.4 mm,
0.20 mm Standard, Bambu PLA Basic); the harnesses never start Bambu Studio. Scripts, meshes and G-code go
to `--work-dir` (default under `$CODESCULPT_BENCH_CACHE`), never into the repository, and local folders
are scrubbed from the saved results (`python3 scripts/check_local_paths.py` must stay clean).
Wall times include process start and depend on other work on the host, so the reports record the load
average at the start of a run and, on macOS, the power source and Low Power Mode (which slows every arm
about 2x). Start timing runs on an idle host (1-minute load average below 1.5), ideally on AC power.

### How to run

```bash
# canonical 12 tasks, 3 arms: verify.py vs ref_meshes/ + Blender import, 3 timing runs
$PY -I bench/canonical_three_way.py              # -> bench/results/canonical_three_way_<date>.json + .md
$PY -I bench/canonical_three_way.py --arms codesculpt,sculta --tasks hex_nut --repeat 1 --no-blender-import

# maker 7 tasks, 3 arms: task checks, IoU, OrcaSlicer printability and colour slots
$PY -I bench/maker_tasks.py assets               # one-off: test assets (already committed)
$PY -I bench/maker_tasks.py refs                 # one-off: arm-neutral reference meshes (already committed)
$PY -I bench/three_way.py                        # -> bench/results/three_way_<date>.json + .md
$PY -I bench/three_way.py --arms codesculpt,sculta --tasks peg_joint --repeat 1 --no-slice

# re-render a saved run's markdown (no runs)
$PY -I bench/three_way.py --report bench/results/three_way_<date>.json

# LLM loop: dry run with the offline fake model (no network, no cost)
$PY -I bench/llm_three_way.py                    # -> bench/results/llm_three_way_<date>_dryrun.*
# live (paid) run: 4 model families, 3 trials, up to 3 turns per trial
OPENROUTER_API_KEY=... $PY -I bench/llm_three_way.py --live \
  --models anthropic/claude-opus-5.5,google/gemini-4-neon,openai/gpt-6.2-astra,tencent/hy4-flash
```

### Canonical suite: reference solutions and columns

CodeSculpt and Sculta run the same Pipe scripts (`tasks.PIPE_SOLUTIONS`, upstream's canonical scripts,
unchanged) with `eval --scene --out scene.glb`; Blender runs `tasks.bpy_solution()`, the `ref_bpy`
script with its helper header and the reference generator's Z-up export. That Blender script is what
generated `ref_meshes/`, so the Blender arm is a round-trip check on the local Blender, not an
independent solution; its time, memory and token numbers are the comparable ones.

| Column | Meaning |
|---|---|
| Pass | `verify_mesh().passed`: loads, watertight with 0 non-manifold edges, outward volume, same component count as the reference, bbox error <= max(0.08, 3 % of the diagonal), Chamfer <= 2.5 % of the diagonal, IoU >= 0.80, normal consistency >= 0.85, and (default) a warning-free stock Blender import of the GLB |
| IoU | `verify.py` 24^3 generalized-winding-number IoU, the metric of the upstream report |
| exact IoU | manifold3d boolean IoU (`-` when a mesh is not a valid manifold) |
| Upstream IoU | the Vol IoU in `docs/VERIFICATION_REPORT.md` (Sculta before the fork) for comparison |
| Chamfer / H99 / bbox err | symmetric mean / 99th-percentile surface distance and worst bbox corner error, in metres |
| WT / NM / Faces | watertight, non-manifold edge count, triangle count of the output |
| Wall ms / Peak RSS MB / GLB KB | median wall time of `--repeat` runs incl. process start, the child's peak RSS, output size |
| Script tok / of which helper | `o200k_base` tokens of the script as written; the bpy helper header share |

### Maker suite: checks and columns

Every arm writes one scene GLB; parts are matched by name and converted to Z-up millimetres (the
Blender harness footer exports every visible mesh object, 1 Blender unit = 1 mm). Checks per task:
part names / count, watertight, dimensions within 0.1 mm, measured fit clearance (lid plug vs box
cavity, pin vs hole, magnet pocket), floor / open top / wall / texture relief for the pot, logo area
and orientation for the SVG coaster, part colours for the name tag, coaster and plaque, volume and
hole for the repair. IoU is
exact (manifold3d booleans) against the neutral reference in `ref_maker/`; the `verify.py` 24^3
winding-number IoU and Chamfer are recorded too (`iou_grid_verify_py`, `chamfer_mm`).
"Cold start" is the first launch in the harness process (an empty OS file cache needs root).

| Column | Meaning |
|---|---|
| Passed / Checks | script ran, wrote a GLB and every task check plus the IoU gate passed |
| Cold / Warm start ms | first and median-of-3 launch of a one-box script |
| Wall ms / Peak RSS MB / GLB KB | median of `--repeat` runs incl. process start, the child's peak RSS, output size |
| Script tok / of which helper | `o200k_base` tokens of the reference script as written; the pasted bpy helper block's share (the 78-line `BPY_HELPERS`) |
| Install size | CodeSculpt / Sculta binary size, Blender `.app` folder size |
| Slice / Print time / Grams | all parts as one mm STL sliced in OrcaSlicer: success, estimated time, grams |
| Colour slots OK | multi-colour tasks (below) whose own project file passes the colour-to-extruder check |

**Colour-to-extruder check.** Tasks whose prompt asks for more than one filament (`filaments` in
`maker_tasks.py`: name tag, SVG coaster, two-colour plaque) are exported by the arm itself as a
multi-colour project and that file (never an STL) is sliced with `codesculpt slice --slicer orca --json`:
CodeSculpt `eval --scene --out project.bambu.3mf` (one filament slot per distinct part colour), Sculta
`eval --scene --out project.3mf` (its only 3MF writer, core 3MF without slot metadata); stock Blender has
no 3MF exporter, so that arm is `n/a` and its colours are checked in the GLB only. The check reads each
part's slot from the project (`Metadata/model_settings.config`; slot 1 when absent) and passes when
every part sits on its own slot (as many slots as the prompt's filaments), every used slot gets grams,
the G-code has colour changes, each slot's grams are 0.9x to 1.15x of its parts sliced alone (plus the
flush / prime-tower grams), and the colours the prompt names land on a slot of that colour (name tag:
black tag, white text; coaster: white disc, blue logo; plaque: white plate, red deco). The same colours
are task checks on the GLB for every arm (`*.colour`).

`llm_three_way.py` gives every arm the same user prompt, temperature, completion cap, turn cap and
feedback format; the system prompt is the tool's own `spec` text (CodeSculpt: base + `maker`, `remesh`;
Sculta: base + `curves`, `remesh`; Blender: a bpy contract) and its size is printed and capped by
`--system-budget`. Paid calls need `--live`; trials are checkpointed to a `.jsonl` and resumed.

## Requirements in the script: `expect()`

`expect_turns.py` measures what [`expect()`](../docs/reference/language-and-formats.md#requirements-expect)
saves an agent. Each task in it has a draft with seeded mistakes (a bore with no clearance, a press-fit
lid where a slip fit was asked, thin walls, a missing or small hole, letters floating above a plate), the
requirements from the prompt and the edit that fixes each mistake. Every policy runs the real
`codesculpt` binary for two rounds (find the mistakes, then fix them and confirm):

| Policy | Tool calls per round |
|---|---|
| sequential | `eval`, then one query run per kind of check: `clearance()` / `section()` for fits, `features()` for holes, `lint --min-wall` for walls, `eval --print` for printability |
| batched | one `eval --print` with every query line (the best case without `expect()`) |
| expect | one `eval` with the requirements as `expect()` lines |

The policies without `expect()` are assumed to spot every mistake from the numbers, so their counts
are a lower bound. The run fails unless round 1 of the expect policy fails exactly the seeded checks
and round 2 passes them all.

```bash
python3 -I bench/expect_turns.py                     # -> bench/results/expect_turns_<date>.{json,md}
CODESCULPT_BIN=/path/to/codesculpt python3 -I bench/expect_turns.py --no-save
```

**LLM variants.** No model is called here. `python3 -I bench/expect_turns.py --llm-prompts tasks.jsonl`
writes each task twice: the user prompt with a system contract without and with the `expect()` hint,
and the `expect()` lines that grade the final script. To run them live, give each line to a loop such
as `llm_three_way.py`'s (system prompt = `codesculpt spec` + the contract; each reply runs as
`codesculpt eval --strict --terse --scene --print`; stop on `DONE`), grade the last script by
appending `grade_with` and reading `expect.ok` from `--json`, and compare turns, tool-result tokens and
pass rate between the two arms.

## Render benchmark (CodeSculpt vs Blender)

`render_bench.py` renders the same scenes with CodeSculpt and Blender 5.2 (`bpy`, Cycles on the CPU, EEVEE,
Workbench) and measures wall time (process start included), CPU time, peak RSS, output size and script tokens
(`o200k_base`; bytes/4 when `tiktoken` does not import, and the report says so). Each task is a folder in
`render_tasks/` with `task.json` (size, samples, variants), `codesculpt.sculpt` and `blender.py`:

| Task | Scene | CodeSculpt | Blender |
|---|---|---|---|
| a `studio_still` | gallery mug, 900 x 700, 64 spp | `--render x.studio.png` | Cycles CPU + OIDN, and without OIDN |
| b `quick_preview` | gallery mug, 512 x 512, iso | `--render x.png --view iso` | Workbench (and EEVEE for reference), GPU |
| c `lit_scene` | 5 parts, camera, key / fill / rim area lights, 900 x 700, 64 spp | `camera()`, `light()`, `world()` | Cycles CPU + OIDN |
| d `hdri_still` | gallery mug lit by an equirect `.hdr`, 900 x 700, 64 spp | `world(hdri=)` | Cycles CPU + OIDN |
| e `textured_still` | box-projected colour / roughness / bump pictures, 900 x 700, 64 spp | `mat(map=, rough_map=, bump_map=, tile=)` | Cycles CPU + OIDN |
| f `turntable` | gallery mug, 48 frames, 480 x 373, 24 fps GIF | `animate(turntable=true)`, `--render x.gif` / `x.studio.gif` (16 spp) | Workbench / Cycles 16 spp PNG frames + ffmpeg GIF |

Blender imports the GLB that CodeSculpt exports from the mug script, so both render the same triangles. The `.hdr`
and the brick pictures are generated by the harness (no downloads). Every task's variants run interleaved, one warm-up
each, then `--repeat` timed runs; the 1-minute load average and the other processes' CPU are recorded for every run,
and the report gives the run-to-run spread next to each median. Standard library + optional `tiktoken` only.

```bash
cargo build --release -p codesculpt-cli                 # the default release profile is what users get
python3 -I bench/render_bench.py                        # all tasks, both arms: median of 5 after a warm-up
python3 -I bench/render_bench.py --max-load 8 --load-timeout 120 --max-other-cpu 200 --idle-timeout 30   # as run for the results below
python3 -I bench/render_bench.py --tasks lit_scene --repeat 1 --warmup 0 --max-load 0 --max-other-cpu 0  # one task, no waiting
python3 -I bench/render_bench.py --set SPP=4 --set W=300 --set H=233 --set SIZE=256 --tag smoke --repeat 1 --warmup 0  # harness check
python3 -I bench/render_bench.py --report bench/results/render_<date>.json   # re-render the markdown from a saved run
```

Results of 2026-12-25 ([`results/render_2026-12-25.md`](results/render_2026-12-25.md), contact sheet
[`results/render_2026-12-25_contact.png`](results/render_2026-12-25_contact.png)): Apple M1 MacBook Air, AC power, a
shared machine (1-minute load 9 .. 164 during the runs, so run-to-run spread is up to ±60%; the report lists it per row).
Median wall time of 5, process start included:

| Task | CodeSculpt | Blender 5.2 | Blender / CodeSculpt | Peak RSS (MB) | Tokens (script + command) |
|---|---|---|---|---|---|
| a studio still, 64 spp | 18.4 s | 41.5 s Cycles + OIDN (27.0 s without) | 2.3x (1.5x) | 150 vs 1212 | 308 vs 684 |
| b quick preview | 25 ms | 1.12 s Workbench (GPU) | 45x | 12 vs 363 | 304 vs 471 |
| c lit scene, 3 area lights | 12.0 s | 10.7 s Cycles + OIDN | 0.9x (Cycles faster) | 150 vs 1294 | 515 vs 1087 |
| d HDRI still | 12.9 s | 23.7 s Cycles + OIDN | 1.8x | 163 vs 1443 | 336 vs 617 |
| e textured still | 7.1 s | 15.7 s Cycles + OIDN | 2.2x | 147 vs 1285 | 301 vs 960 |
| f turntable GIF, raster | 0.12 s | 6.2 s Workbench (GPU) + ffmpeg | 50x | 165 vs 370 | 358 vs 1002 |
| f turntable GIF, 16 spp | 59.5 s | 109.1 s Cycles + OIDN + ffmpeg | 1.8x | 460 vs 670 | 365 vs 1002 |

Cycles is the stronger renderer (see the contact sheet); same samples per pixel is not the same noise.

Binaries: `CODESCULPT_BIN` (default `target/release/codesculpt`), `BLENDER_BIN` (default `blender` on `PATH` or
`/Applications/Blender.app`), `FFMPEG_BIN` (default `ffmpeg` on `PATH`, else the binary bundled with `imageio-ffmpeg`
in the shared tools pylib). Outputs: `results/render_<date>.{json,md}` and `results/render_<date>_contact.png` (every
output image side by side; judge the quality there, the renderers are not equal). Rendered files stay in `--work-dir`.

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
