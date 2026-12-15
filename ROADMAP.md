# CodeSculpt Roadmap

A quick look at what works today, what's up next, and where to jump in. See [`CONTRIBUTING.md`](CONTRIBUTING.md) to get started.

## Works Today (`v0.6.0`)

- **Watertight pure-Rust mesh kernel:** booleans (with multi-hole batching), bevels, shell, crease-aware Catmull-Clark `subsurf`, voxel `remesh`, QEM `decimate`, `pipe`, `loft`, `sweep`, `thread`, `text3d`, and linear/radial patterns.
- **`CodeSculpt-Pipe` & strict safety:** semantic selectors, relational placement (`on`, `align`), `clearance()` / `section()` queries, transactional rollback, strict-by-default manifold checks, and GBNF grammar.
- **Zero-GPU visuals & I/O:** ~4 ms 4-view studio PNG renderer, vector SVG blueprints, `.glb`/`.obj`/`.stl` import, and `.glb`/`.step`/`.3mf`/`.stl`/`.obj`/`.svg`/`.blend` export.
- **3D Printing Addon (`codesculpt-print` Tier 1):** Opt-in workspace crate (`crates/codesculpt-print`, excluded from `default-members` — `0 bytes` core impact) with 20 printer profiles, 9 materials, 6 heat-set insert specs, 9 pure-Rust DFM checks, 4-view DFM heatmap PNGs, auto-orientation, Deflate AMS/MMU `.3mf` + mm `.step` export, opt-in `--mcp` server, offline research RAG KB (`research/`), and a 222-test E2E suite (`tests/e2e/`).
- **Distribution:** ~1.7–1.8 MB native CLI/MCP, ~0.8 MB WASM npm package (`codesculpt`), and opt-in `codesculpt-server`.

## Up Next

| Track | Focus | Notes / Blueprint | Milestone |
|---|---|---|---|
| **Core & Craftsmanship** | Curved-tool fuzzing, bevel clamping, `--critique` lint, `assert` spatial contracts, `def` macros, cutaway/wire previews | [`contribute/craftsmanship.md`](contribute/craftsmanship.md) | [Milestone #1](https://github.com/AmChuri/codesculpt/milestone/1) |
| **3D Printing (`codesculpt-print` Tier 2/3)** | Tier 1 shipped (`crates/codesculpt-print`); next: SLA suction-cup/hollowing, 2D plate nesting, auto-split dovetails, PIP hinges/joints, `@codesculpt/print` WASM, optional slicer CLI & LAN dispatch | [`contribute/codesculpt-print.md`](contribute/codesculpt-print.md) | [Milestone #2](https://github.com/AmChuri/codesculpt/milestone/2) |
| **Unreal Engine (`codesculpt-ue`)** | Opt-in crate: `UCX_`/`UBX_` collision hulls, lightmap UV2, auto-LODs, pure-Rust `.usda` (OpenUSD) | [`contribute/codesculpt-ue.md`](contribute/codesculpt-ue.md) | [Milestone #3](https://github.com/AmChuri/codesculpt/milestone/3) |

*Later / Deferred:* Curvature-aligned quad retopology (`codesculpt-retopo`) — feasibility note in [`contribute/retopo.md`](contribute/retopo.md).

## TODO: Benchmark CodeSculpt vs Sculta vs Blender

The benchmark numbers in [`docs/EXTENDED_BENCHMARK_REPORT.md`](docs/EXTENDED_BENCHMARK_REPORT.md)
were measured upstream on Sculta before the fork. CodeSculpt needs its own head-to-head run
with three arms on the same tasks and the same LLMs:

- **Blender** (headless `bpy`, `BLENDER_BIN`), the baseline most agents use today.
- **Sculta 0.4.6** (upstream at fork commit `ef4024e`, its own CLI/MCP and spec).
- **CodeSculpt** (this repo, `--terse`, maker recipes, several `--out` per eval).

Tasks:

- [x] Keep the 12 canonical upstream tasks (`bench/tasks.py`) so results compare with the old report:
      all three arms run them with reference solutions, verified by `bench/verify.py`
      (`bench/canonical_three_way.py`).
- [x] Add a maker/printing suite (`bench/maker_tasks.py`): name tag with magnet pocket, lidded box
      with a slip fit, textured pot (weave/ribs), coaster from an SVG logo, peg-and-hole joint,
      two-colour plaque for an AMS/MMU, and repairing a broken STL.
- [x] Reference geometry and checks per task (dimensions, fit clearance, watertight, IoU vs reference).

Metrics, per arm and model:

- [x] Geometric accuracy of the reference solutions (IoU, Chamfer, exact dimensions within 0.1 mm):
      [`canonical_three_way_2026-12-15.md`](bench/results/canonical_three_way_2026-12-15.md),
      [`three_way_2026-12-15.md`](bench/results/three_way_2026-12-15.md).
- [ ] Pass@1 / Pass@3 per model (`bench/llm_three_way.py --live`).
- [x] Exact `o200k_base` script tokens per task and arm (tiktoken, no bytes/4 estimate).
- [ ] Prompt, completion and tool-result tokens; number of turns and tool calls per model (the
      harness records them; needs the live run).
- [x] Wall time per task and per tool call; cold start; peak memory; install size.
- [x] Printability in OrcaSlicer (`codesculpt slice --slicer orca`): print time and filament grams,
      and colours on the right extruders (each arm's own multi-colour project file sliced, grams per
      filament slot checked).
- [ ] Printability in Bambu Studio and PrusaSlicer.
- [ ] Cost per solved task at current API prices.

Method:

- [ ] Same system prompt budget for each arm (each tool's own spec/skill file), same temperature,
      3 trials per task and model, at least 4 model families (`llm_three_way.py` enforces the budget
      and settings; the live run is pending).
- [ ] Publish raw logs under `bench/results/` (done for the offline runs) and a report in `docs/`;
      replace the README "Benchmarks" pointer with the new numbers only after they are reproduced.

## Separate Companion Apps (Out of Core Scope)

To keep CodeSculpt's modeling kernel fast and tiny, these are planned as separate companion apps/addons that consume CodeSculpt's `.glb` output rather than living in core:

- **Headless PBR / EEVEE-style renderer** (a dedicated headless rendering app inspired by Blender's renderer and EEVEE).
- **Character rigging, skinning, shape keys, animation retargeting, and map baking.**
