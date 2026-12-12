# Upstream Sculta triage

What has happened in upstream [wrong-nebula/sculta](https://github.com/wrong-nebula/sculta) since
CodeSculpt forked, and what is worth bringing over.

## Last checked

| | |
|---|---|
| Date | 2026-12-10 |
| Fork point | `ef4024e` (Sculta 0.4.6) |
| upstream/main head | `00e82449f6bc806a746f0d839e329c84250fed1c` (merge of PR #397) |
| Open PRs | 113, highest PR number seen **#412** |
| Open issues | 48, highest issue number seen **#398** |
| CodeSculpt binary tested | `target/release/codesculpt` 0.5.0 (HEAD `592f0aa`, built 2026-12-10) |

Next check: `git fetch upstream && git log --oneline 00e8244..upstream/main`, then look at PRs and
issues numbered above #412, and at the "head" column in section 2.4 to see whether a ported PR
changed again.

Scripts used for the checks below are in the session scratch folder (`upstream-agent/`); the short
ones are quoted inline so they can be rerun.

---

## 1. Upstream commits on main since the fork

`git log ef4024e..upstream/main`: 3 merges (#385, #392, #397) carrying 10 commits, all from
2026-12-09/10. They are one piece of work: a rewrite of the boolean engine for speed (localized
booleans, exact CDT splitting, certificates, SIMD, a shared 4-wide BVH). No new language features.

**Status (2026-12-11): ported on branch `upstream-boolean`**, one commit per upstream commit
(upstream author kept, renamed, AI trailer lines removed), then CodeSculpt fixes. #377, #320 and
#21 stay on top of the new engine (#320's reflected retry now sits in `boolean_op_unchecked_core`
so owned pipe stages keep it; `fillet=` drops the boolean's certificates). Measured on the branch
(release, thin LTO): 400-hole panel 4.40 s -> 0.35 s (upstream 0.34 s); `csg_bench` 2-16x faster
than main and within ~5% of upstream; box fuzz 2884/2884 exact on 8 seeds (upstream drifts on
30-47 per 600); `csg_parity` matches main on 60/61 scripts (the other is `mill_slots_bores`, which
main fails). `bracket_agent` keeps main's genus 15 (upstream 19): its rows of tangent 2.5 mm
holes touch, and #377 counts touching holes as one. `bench/csg_fuzz.py --n 2000` against main:
no new failures, 35 models main fails now build, analytic volume oracle 881 exact / 3 off (main
863 / 4, 17 not built), 7.9x faster in total; the 24 `adv-coincident_side` genus changes (1 -> 0)
are holes whose edge touches the outer wall, now split into a proper slot like #377 intends.

| Commit | What it does | Do we have it? | Recommendation | Conflict risk |
|---|---|---|---|---|
| `9c9b985` perf(core): localized booleans and incremental self-intersection certificate | Small cuts on a big part only rebuild the faces near the tool; a fingerprint certificate skips the full self-intersection check. Adds `bench/csg/*` scripts, `csg_bench.py`, `csg_parity.py`, `tests/csg_localized.rs`. | No | Port (as part of the series) | boolean.rs high (our #377/#320/#21 hooks sit in `boolean_op`); scene.rs (7 lines) and pipeline.rs (1 line) low |
| `ef7e529` perf(core): compact rebuilt faces, wide-ring local retry, cheaper cleanup | Delaunay flips on rebuilt planar regions, wider retry ring before whole-mesh fallback, faster T-junction cleanup. | No | Port (series) | boolean.rs only, medium |
| `48ef8d8` perf(core): manifold certificate, shared script meshes, cheaper face clones | Skips edge/fan checks for certified results; script values hold meshes behind `Arc` so `p = p \| cut()` stops copying. | No | Port (series) | pipeline.rs (182 lines changed) and scene.rs (27): **medium-high** (both are heavily changed by us and are being edited now) |
| `4bff852` perf(core): exact CDT split step for booleans | Splits cut triangles with a constrained Delaunay triangulation (new `cdt.rs`) instead of plane splitting; fewer T-junctions. | No | Port (series) | New file + boolean.rs, medium |
| `720fc70` bench: differential CSG fuzz harness | `bench/csg_fuzz.py`: compares a candidate and a baseline build on thousands of generated models. | No | Port (tool only; very useful to check our own boolean changes) | None (new file; rename `sculta` binary name inside) |
| `a706a88` fix(core): no sub-weld slivers from the exact split | Fixes found by the fuzz harness. | No | Port (series) | boolean.rs, medium |
| `e70e693` fix(core): refine exact split fallbacks, coplanar overlaps, guard nudged unions | More fuzz fixes; union retries prefer results that keep touching parts merged. | Partly: our #377 port handles edge/vertex contact exactly (see box fuzz below) | Port (series), keep #377 on top | boolean.rs, medium |
| `be9172a` perf(core): localized CSG scratch/welding, 4-wide SIMD raster/SSAO, dense CSR/GLB packing | New `simd.rs`; SIMD rasterizer in render.rs; faster GLB writer and subsurf; **release profile: thin LTO, codegen-units=1, strip**; WASM `+simd128`, `panic=abort`. | No | Port. The `[profile.release]` block alone is a free win (their binary is 2.9 MB, ours 4.9 MB) | render.rs medium (our #356 critique modes are in the same file); Cargo.toml/package.json low |
| `a9837df` fix(core): stray statement before x86_64 SSE2 block | One-line build fix for x86_64. | No | Port with `be9172a` | None |
| `bfa7568` perf(core,lang,print): 4-wide SIMD Bvh4, hot/cold Tri split, owned splicing | One `bvh4.rs` replaces three BVHs (core boolean, spatial, print); moves faces instead of copying. | No | Port (series) | pipeline.rs (126 lines changed) and scene.rs (64): **medium-high**; print/bvh.rs low |

**Measured value** (same machine, release builds; upstream main built from `00e8244`):

| Script | CodeSculpt | upstream main |
|---|---|---|
| 400-hole panel, 20 chained row cuts (issue #193 script) | 5.45 s | 0.34 s |
| 100-hole panel | 0.43 s | 0.08 s |
| bench `plate100_batch` | 4.58 s | 0.23 s |
| bench `chain40_holes` | 1.25 s | 0.11 s |
| bench `flange72_batch` | 1.99 s | 0.28 s |
| bench `seq30_holes` | 1.14 s | 0.09 s |
| bench `mill_slots_bores` | **fails** (see below) | 0.04 s |
| sphere x3 subsurf + cylinder union (PR #240 script) | 0.64 s, 56k faces | 0.06 s, 30k faces |

Hole patterns are common in our maker work (stencils, perforated trays, vents), so this is the
single most valuable upstream change.

**Trial apply:** the whole `ef4024e..upstream/main` diff, renamed with the same rules as
`scripts/port_upstream.py`, applied to committed CodeSculpt HEAD with only 19 of 197 hunks
rejected: boolean.rs 6 (all in `boolean_op` / `boolean_op_unchecked`, where #377 and #320 hook in),
pipeline.rs 5, scene.rs 2, render.rs 2, lib.rs 2, primitives.rs 1, `tests/bevel_open_surface.rs` 1.
mesh.rs, invariants.rs, ops.rs, spatial.rs, export.rs, uv.rs and print/bvh.rs applied cleanly.
The uncommitted edits other work has in scene.rs and pipeline.rs right now will add to this.

**How to port:** one branch, after the current scene.rs/pipeline.rs work lands. Take upstream's
boolean.rs/cdt.rs/bvh4.rs/simd.rs, then re-apply our #377, #320 and #21 changes on top. Skip
`wasm/sculta.wasm` (rebuild ours). Rename `bench/csg/*.sculta` to `.sculpt` and the `sculta` binary
name in the Python bench scripts. Check with: our test suite, `bench/csg_parity.py` against the
current binary, the box fuzz below, and `mill_min.sculpt` below. Six of the ten commits carry
tool-attribution trailer lines in their messages; `port_upstream.py` copies bodies verbatim, so
strip those trailers when replaying (house rule: no AI attribution in commits).

### Box-boolean fuzz (exactness)

600 random scripts of 2-6 grid-aligned boxes with add/cut/intersect, 0.5 and 0.37 grids, volume
compared to an exact cell decomposition to 1e-9 (`--json` full-precision volume):

| Build | Exact | Rejected | Volume drift |
|---|---|---|---|
| CodeSculpt (has #377) | 377 | 0 | 0 |
| upstream main | 339 | 0 | 38 |

So upstream main does **not** replace #377: keep it when porting.

### Regression in CodeSculpt from our #377 port (fix before anything else)

**Fixed on `upstream-boolean`:** the conformed seam is now finished alongside the unconformed one
when conforming leaves it open, and the better one is kept
(`crates/codesculpt-lang/tests/boolean_touching_regressions.rs`). The new engine's split already
closes this script; the fix keeps the old failure mode from coming back.

Found while running upstream's bench. This 5-line script fails in CodeSculpt but passes at the fork
point and on upstream main. Bisected to the merge of #377 (`d51bcba`); the commit before it
(`7ed0084`) passes.

```
p = box(10, 6, 2, z0=0)
p = p | cut(box(0.25, 4, 1, at=(3.60, 0, 1.8)))
p = p | cut(cyl(0.2, 3, at=(4.5, -0.85, 1)))
p = p | cut(cyl(0.2, 3, at=(4.5, -0.30, 1)))
p = p | cut(cyl(0.2, 3, at=(4.5, 0.25, 1)))
```

`ERR: line 5: invariant violation on 'p': non-manifold result (... NM=1, B=3 ...) at (4.366, 0.059, 2.000)`.
A slot pocket plus a row of drilled holes is everyday maker geometry. The bug is in upstream PR
#377 itself (still open upstream), so it is also worth telling upstream about.

---

## 2. Open pull requests (113)

### 2.1 (a) Bug fixes worth porting now

Small, self-contained, with tests. "Repro" = checked against our binary.

| PR | Title | Size | Repro in CodeSculpt | Notes |
|---|---|---|---|---|
| #402 | Reject a zero extrude distance | +22 | Yes: `box(1,1,1) \| extrude(top, 0)` passes `--strict` with 4 zero-area walls and a micro-sliver warning | ops.rs + test. Trivial. **Ported** `9823e91`. |
| #401 | Reject torus with minor radius not below major | +35 -5 | Yes: `torus(1, 1)` is accepted (pinched horn torus, g=1); `torus(1, 2)` fails late as self-intersection | scene.rs, pipeline.rs, compact.rs. Also changes the exit-code test that uses `torus(0.5, 1)`; take that test change too. **Ported** `bd58ced` (with the test change). |
| #284 | shell reports an inner wall turned inside out | +56 | Yes: `cone(0.16, 0.72, 1.90) \| shell(0.28)` passes `--strict`, and a later `cut()` on it silently removes nothing (same volume) | deform.rs only. Matters for pots, vases and lids that use `shell()`. Old `forma` paths; adapt. **Ported** `7e0e5c1`: the repro now fails with "turns the inner wall inside out". |
| #47 | Evict checkpoints in save order | +23 | **No** (corrected): `Scene::checkpoint` already evicts by `saved_seq` (save order), from upstream before the fork | **Ported test only** `b398245`; the PR's test passes unchanged on our code. |
| #399 | Preserve input polygon corners in loft() (fixes #398) | +146 -32 | Yes: the issue #398 script gives `vol=4335.866` vs `4455.800` for the same polygon extruded; the 47.6 mm wall comes out 46.92 mm | primitives.rs + test. Silent dimension error on printed parts. **Ported** `89e62aa`: issue #398 script now gives vol 4455.800 and height 47.60 (same as `extrude2d`), section area 445.5800. |
| #388 | Reject discarded standalone mesh expressions | +209 -34 | Yes: `plate = box(1,1,1)` then `plate \| cut(cyl(0.1,2))` exits 0 and the cut is silently lost | New `bare_expr.rs` + pipeline.rs hooks. Upstream's cold-start benchmark (#367) found this trap caused 5 of 8 failed first builds. **Ported** `d894519`, plus a `fix: plate = plate \| cut(...)` repair line. All 69 scripts in examples, test fixtures, docs and SKILL.md give the same result as before. |
| #400 | Multi-out eval flags, single-part .blend naming, clearer diagnostics (#393 #394 #395) | +154 -22 | Partly. #393 already fixed by us. #394 yes (by code: the `.blend` arm of `export_mesh_with_name` drops the name, object is `codesculpt_mesh`). #395 yes: bevel fallback warning has no line/part; `gear(0.3, ...)` error names `(segs, levels, n, degree)`; unknown `_g1` has no "local to one eval" hint | Port the #394 and #395 parts; skip the comma-split `--out a,b` part (we chose repeated `--out`). **Ported** `b9537d0` (#394 and #395 parts only; fillet warnings get the location too). |
| #375 | Box Scene variants and pin the Rust toolchain (#357) | +20 -12 | Likely: we are on rustc 1.100.1 and `LoadedCadInput` / `LoadedGeometry` still hold `Scene` unboxed | Take the `Box<Scene>` part; adapt the CI pin to our workflows. |
| #359 | npm MCP: exit 2 on a blank, bare or missing `--root` | +57 -15 | Yes (by code): `bin/codesculpt-mcp.mjs` filters empty roots, so `--root ""` runs unrestricted | Security. The native server already fails closed (upstream #365, before the fork). |
| #403 #404 #405 #406 #407 #408 #410 #411 #412 | npm/WASM wrapper fixes (partial batch export receipts, Blender Python errors, missing option values, `--size/--view` on direct PNG, conflicting export targets, WASM entry-point check, preview option validation, journal errors, preview size overflow) | 9-43 lines each | Not run (npm package); code paths are the same in our `bin/*.mjs` and `lib/edge.mjs` | Port as one batch if we keep publishing the npm package. Each has an `npm_smoke.mjs` test. |
| #369 | STEP: prevent invalid OCCT faces on thread-cut and shallow-bend exports (#358) | +271 -32 | Not checked (needs OpenCascade) | step_brep.rs only. Port if STEP export matters to us. |
| #323 | Deterministic sin/cos/atan2 (libm) | +38 -3 | Yes (by code): native uses platform `f64::sin` | Low priority: only native vs WASM last-bit parity. Reviewer asked to route all trig through libm; do that if porting. |
| #317 | Report native diagnostic time separately (`diagnostics_ms`) | +25 | Not present | Optional; helps profiling slow observe() on big meshes. |

### 2.2 (b) Features worth porting

| PR | Title | Size | Value for CodeSculpt | Risk |
|---|---|---|---|---|
| upstream main series | Boolean speed rewrite (section 1) | ~+7k | 5-16x faster hole patterns and chained cuts | Medium-high, one dedicated branch |
| #390 | spline/bspline/nurbs/bezier profiles in `revolve()` | +287 -50 | Smooth pot and vase profiles (`revolve(bezier([(r,z),...]))`); today `bezier()` demands 3D points | **Ported** 2026-12-12 (`curve_profile.rs`, test `revolve_spline.rs`). |
| #391 | `//` floor division, list concat, list iteration in comprehensions | +415 -92 | `[f(x) for x in pts]` over any list; for-loop hint. We already have list `+`; take iteration and `//` | **Ported** 2026-12-12: `//`, iterating any list, `for x in xs:` hint, `[..] \| union()`. Our list `+` kept, capped at 65536 items (not 512). |
| #194 (parts) | Nested comprehensions, `**`, `%` euclidean, line-start `//` comments, remesh pinch fix, `load(union=true)`, clearance CONTACT vs INTERSECTING, PART_INTERSECTION lint to Info | +701 -134 (grab-bag) | Nested comprehensions give one-line hole grids. Lint change answers issue #396 | **Partly ported** 2026-12-12: nested `for` clauses (also over lists) and line-start `//` comments. Still open: `**`, `load(union=true)`, clearance CONTACT, PART_INTERSECTION to Info (#396), remesh pinch, units warning. `%` was already floored. |
| #133 | `assert` statements (draft) | +195 | `assert clearance(lid, base) >= 0.25` makes print fits self-checking for an agent | **Ported** 2026-12-12 on our comparison operators: `assert cond[, "msg"]`, any condition (and/or/not), left/right values shown for a single comparison. |
| #389 | Hidden-line removal for the isometric SVG blueprint | +702 -200 | Cleaner `draw` output (issue #146 item 3) | Medium (moves blueprint code into `render/blueprint.rs`; our render.rs differs) |
| #383 | `render --camera-path` frame sequence export | +585 -47 | Turntables (issue #140); our HTML viewer covers interactive viewing already | Low-medium (cli main.rs) |
| #387 | Security hardening: HTTP framing, bounded reads, `--root` existence oracle, blend tempfiles | +374 -101 | Server/MCP safety | Medium, many crates |
| #374 | Checked analytic STEP export with per-face demotion | +8259 | Only if STEP to CAD tools matters | High, defer |

### 2.3 (c) Already covered by CodeSculpt

| PR | Our equivalent |
|---|---|
| #21 #51 #136 #164 #208 #237 #263 #303 #313 #314 #315 #320 #321 #322 #336 #348 #353 #356 #366 #371 #377 | Ported (CHANGELOG 0.5.0). See 2.4 for head check. |
| #402 #401 #284 #47 (test only) #399 #388 #400 (#394/#395 parts) | Ported 2026-12-10, one `port:` commit each (`9823e91`..`b9537d0`). See 2.4. |
| #390 #391 #194 (nested comprehensions, `//` comments) #133 | Ported 2026-12-12, one `port:` commit each. Issue #460 (tuple unpacking in comprehensions) done on top. |
| #202 #203 #283 #316 #147 | Already in upstream at the fork point. |
| #46 restore checkpoints/undo after failed scripts | `Scene::with_transaction` already restores parts and the whole `history` on error. |
| #200 exact results for touching solids | Superseded by #377 (same issue #190, 800/800 fuzz). |
| #240 weld tiny seam cracks | Its repro script already passes in CodeSculpt (and upstream main). |
| #382 subcommand help | Our `8ebc5cc` per-command `--help`; `codesculpt help eval` works. Only the `docs` hint is missing. |
| #277 exit-code test BrokenPipe race | Our test already ignores BrokenPipe. |
| #286 clippy unwrap in compact `ax` parse | Already `unwrap_or` in ours. |
| #209 TTF fonts (listed as stale) | Our `text3d(font=)` TrueType reader and built-in outline font. |
| #400 part #393 | Our repeated `--out`. |
| #22 forma-studio live editor | Partly: `codesculpt view` / `--out x.html` viewer (no live editing). Not porting. |

### 2.4 Ported PRs: did they change since we took them?

Head commit we merged vs current head (from the `integrate` branch in the upstream clone):

| PR | Head we took | Head now | Changed? |
|---|---|---|---|
| #336 | `1736bcc` | `d87a713` | Rebased onto `00e8244` only. `git range-diff` shows the commit is identical. Nothing to do. |
| #21 #51 #136 #164 #208 #237 #263 #303 #313 #314 #315 #320 #321 #322 #348 #353 #356 #366 #371 #377 | | same | No. #313-#323 show a 2026-12-10 update date but their heads did not move (review comments and labels only). |
| #402 / #401 / #284 / #47 / #399 / #388 / #400 | `27890d9` / `c14fd57` / `0a86c11` / `a5f4ec0` / `a42ddcf` / `ee43af0` / `1f0f5ed` | (check next time) | Taken 2026-12-10. |
| #390 / #391 / #194 / #133 | `8a5135b` / `545a356` / `7d517fc` / `fe1f33a` | (check next time) | Taken 2026-12-12. |

Notes from reviews: on #321 the maintainer is happy to merge after a rebase (it changes every
unbored gear: our `gear(20) | subsurf(1)` keeps vol 42.3 vs 30.2 upstream). On #323 the maintainer
asked for all math functions through libm. The port script wrote "Upstream PR AmChuri/codesculpt#N"
in merge messages (its rename rules rewrite `wrong-nebula/sculta#N`); the CHANGELOG has the right
numbers, the commit messages do not.

### 2.5 (d) Skip

| PR | Reason |
|---|---|
| #16 #18 #19 #41 #160 #162 #209 #216 #218 | Too stale (decided earlier); rebuild ideas where useful. #18 section views and #19 blueprint dimensions are the ones worth rebuilding. |
| #49 | Deferred earlier (ASCII STL facet boundaries). Small; revisit with the import fixes. |
| #159 #199 | Batched-boolean speedups written against the old engine; superseded by the upstream main rewrite. #199 applied alone to the fork point did not fix the 400-hole failures below. |
| #52 #53 #55 | Old `forma` era JS fixes (MCP envelope validation, preview size, TS types). Our native MCP already returns -32600; recheck after the npm batch. |
| #33 | Art pipeline (textured/rigged GLB, paint): +5234, game/VFX focus. |
| #20 | FreeCAD macro export: large, external tool. |
| #22 | egui/wgpu editor: large dependency tree. |
| #59 | ChatGPT/Codex plugin package with upstream names. Idea could be redone for us later. |
| #112 #220 #221 #250 #265 #335 #368 #384 | Opt-in crates (FEM, build/QA, reference images, rig, gamedev, two texture bakers, assembly-manual renderer): large, outside maker focus. |
| #267 #268 #269 #270 | Large multi-topic PRs, conflicting; pieces overlap #387, #391, #194. |
| #275 #276 | Third-party branding/docs and model-default changes, unrelated. |
| #131 #134 | `box_uv` world-scale UVs for tiling game textures; not needed for printing. |
| #318 #319 #409 #376 | Upstream CI/release/npm workflow for `sculta-3d`. #409 (smoke-test the packed tarball) and #318 (npm provenance) are good ideas for our own release workflow. |
| #364 | Upstream contribution licensing terms and DCO check (their policy; see licensing below). |
| #367 #378 | Benchmarks for upstream's README claims. Useful reading for our CodeSculpt vs Sculta vs Blender benchmark TODO. |
| #380 | Blender review example. |
| #120 #122 #251 #252 #266 #309 #363 #373 #381 | Upstream README/docs. #381 reminds us we have no SECURITY.md either. |

### 2.6 Recommended port order

1. Fix our #377 regression (`mill_min.sculpt` above). Not a port, but it breaks common geometry.
2. Tiny fixes: ~~#402, #401 (with its test change), #284, #47~~ (done), #375, the `[profile.release]` block
   from `be9172a`, and ~~`cargo update -p serde_json` (issue #355)~~ (done).
3. ~~#399 loft corners, #388 discarded statements, #400 (#394/#395 parts only)~~ (done 2026-12-10).
4. #359 and the npm batch #403-#412 (only if the npm package stays).
5. Upstream main boolean series on its own branch, keeping #377 (fixed), #320 and #21 on top.
6. ~~Language: #390 spline revolve, then #391 and the nested-comprehension part of #194, then #133 assert~~ (done 2026-12-12).
7. Output extras: #389 hidden lines, #383 camera path, #369 STEP, #387 security.

---

## 3. Open issues (48)

### 3.1 Bugs checked against CodeSculpt

| Issue | Problem | Reproduces in CodeSculpt | Upstream fix |
|---|---|---|---|
| #398 | `loft()` cuts profile corners (up to 2.5 mm) and passes `--strict` | Fixed by our #399 port (was vol 4335.866 vs 4455.800, height 46.92 vs 47.60; now identical to `extrude2d`) | PR #399 |
| #193 | Many-hole booleans scale badly | **Yes**: 400-hole panel 5.45 s (upstream main 0.34 s). Also: a single `cut(cyl(3, 20, at=[400 points]))` on a 400 mm plate **fails `--strict`** (non-manifold, 111 s with 32 segments, 37 s with 16). 100 holes pass. Fails the same way on upstream main and with #199; not yet reported upstream. **Fixed on `upstream-boolean`**: a tool of 8+ pieces with pairwise-disjoint boxes is cut as a batch of its pieces (400 holes in 1.3 s; failure started at 68 holes on the 400 mm plate) | Upstream main for speed; the single-cut fix is ours (could go upstream) |
| #396 | FLOATING_SHELL for `at=[...]` instancing, PART_INTERSECTION for intended overlaps | **Yes** (`cyl(3, 3.2, at=[3 points])` gives FLOATING_SHELL; seated button gives PART_INTERSECTION) | Part of #194 (severity to Info) |
| #395 | Bevel fallback warning has no location; `gear()` error names wrong params; no `_` hint | Fixed by our #400 port (all three) | PR #400 |
| #394 | Single-part `.blend` object named `codesculpt_mesh` | Fixed by our #400 port (checked on the glTF the Blender bridge imports; Blender not on PATH) | PR #400 |
| #210 | sin/cos/atan2 differ in last bit native vs WASM | Yes (by code) | PR #323 |
| #355 | serde_json 1.0.154 has RUSTSEC-2026-0649/0650/0659; `--root` not in recommended setup | serde_json part fixed (`61b15bd`, now 1.0.157). `--root` in the documented MCP configs not checked | `cargo update -p serde_json` (>= 1.0.157) |
| #357 | Clippy 1.100 `large_enum_variant` | Likely (same toolchain, same enums) | PR #375 |
| #146 | (1) `vol=0.000` for mm parts re-imported from GLB; (2) `bevel(all, segs>1)` degrades; (3) no hidden lines in iso blueprint | (1) No, prints `vol=2.98e-6`. (2) Fixed for boxes by our #322 port; other shapes still fall back to a chamfer with a warning. (3) Yes | #322 (ours), #389 |
| #196 | Hard-coded import limits; observe() time; bisect on open meshes | Partly: `--max-faces` (#303) lifts the per-part budget, but import is still fixed at 32 MB / 200k faces; bisect fixed by our #313 port | #317 for timing |
| #161 | `cut()` of a loft is non-manifold for one mirror orientation | Fixed by our #320 port (all three parts watertight). The mirrored result's volume still differs by 65 mm³ (1609852.063 vs 1609917.433); upstream main gets all three within 0.05 mm³ | #320; upstream main |
| #190 | 64 of 800 box booleans fail or drift | Fixed by our #377 port (377/377 exact in our fuzz; upstream main 339/377) | #377 (but see the regression in section 1) |
| #280 | `gear(20+) \| subsurf \| cut` through the hub gives an open surface | Fixed by our #321 port (20 and 24 teeth watertight) | #321 |
| #223 | Watertightness lost after `decimate()` | Fixed by our #314 port (`box \| shell(open_top=false) \| decimate(0.5)` passes; upstream main still fails) | #314 |
| #224 | Stadium bowl `revolve()` unexpectedly capped | Fixed by our #237 port | #237 |
| #393 | Multiple `--out` keep only the last | Fixed in CodeSculpt (several `--out` per run) | #400 |
| #386 | TTF/OTF fonts for `text3d` | Fixed in CodeSculpt (`text3d(font=)`, built-in outline font) | none upstream |
| #66 | 3D text primitive | Fixed in CodeSculpt (`text3d` with outline font) | |
| #225 #226 | Stadium union NM edges; bevel polygon growth | Cannot test: no script or data in the issue | |
| #372 | npm `sculta-3d@0.4.6` rejects list-of-mesh syntax | Not applicable (upstream npm version mix-up) | #376 |

### 3.2 Feature requests, and where CodeSculpt stands

| Issue | Request | CodeSculpt |
|---|---|---|
| #340 | spline/bspline profiles in `revolve()` | Done (#390 port) |
| #247 | list expressions, curve helpers | Done: list `+`, indexing, multi-assign, conditionals, iterating a list, nested comprehensions, tuple unpacking (#391/#194 ports, issue #460) |
| #132 | `assert` statements | Done (#133 port) |
| #460 | unpack tuples in a comprehension (`for (x, z) in pairs`) | Done: `for (x, z) in pairs` and `for x, z in pairs`, with an error naming both lengths |
| #140 | turntable / camera-path frames | Missing; #383 (we have the HTML viewer) |
| #354 | convex hull and 2D polygon offset | Missing (our hint even says "no hull op") |
| #135 #337 | organic blending / sculpting | Partly: `fillet=` on booleans (#21), `displace()`, `heightmap()` |
| #329 #331 | critique modes; wall thickness | Done (#356, #348 ported) |
| #264 | path tracer | Done differently: our studio path-traced `*.studio.png` |
| #68 | multi-material merge without booleans | Partly: `group()` makes multi-part objects in `.bambu.3mf` |
| #43 | prebuilt binaries | We ship a Homebrew formula |
| #274 | npm provenance | Not in our `npm-publish.yml`; worth adding |
| #379 | private security reporting | We have no SECURITY.md |
| #191 | size budgets | Our release binary is 4.9 MB unstripped; take the release profile from `be9172a` |
| #67 #167 #234 #249 #258 #271 #334 #338 #360 #370 #256 #362 | UVs for tiling, game-asset field report, skinned poses, rig crate, fuzzing, USDA, textures, DXF/PDF, articulation clearance, sheet metal, community recipes, licensing | Not needed for maker work now; DXF (#338) could matter for laser-cut stencils later |

---

## 4. Licensing (issue #362, PR #364)

- Upstream is still `GPL-3.0-or-later` on main (LICENSE and Cargo.toml checked at `00e8244`).
- The maintainer wants to move to **`MIT OR Apache-2.0`** and is collecting consent from every
  contributor with merged code since the GPL switch (`2d6fa78`). As of today 22 of 31 listed
  contributors agreed. Still missing: arcman7, dgertenbach, ege-arhan, farisbasha, finalpantasy,
  HankGrimm, ShuaixinHuang, zhangkom, zy19940510. Code from people who do not agree will be
  rewritten or removed before the switch.
- PR #364 (not merged yet) adds a DCO sign-off check and says new contributions are licensed under
  **both** GPL-3.0-or-later and MIT OR Apache-2.0. Recent PRs (#382-#391) already state this.

What it means for CodeSculpt:

1. **Nothing changes for our existing code.** We received Sculta under GPL-3.0-or-later and may keep
   distributing CodeSculpt under GPL-3.0-or-later. A later relicense upstream cannot take that back.
2. **We can keep porting after a switch.** MIT and Apache-2.0 code can go into a GPL-3.0 project.
   Keep upstream copyright notices, and if a file arrives under Apache-2.0 keep its NOTICE text.
   NOTICE.md should then say upstream parts are available under MIT OR Apache-2.0 as well.
3. **We cannot go permissive ourselves without consent.** Our own additions (outline, heightmap,
   viewer, maker recipes, Bambu export, studio renderer, ...) are ours to license. But CodeSculpt
   also carries code from open upstream PRs whose authors have not agreed to MIT, notably
   ShuaixinHuang (#51, #313, #314, #315, #320, #321, #322) and farisbasha (#136). Those stay
   GPL-only unless their authors agree.
4. **Sending fixes upstream** (for example the #377 regression) now needs a `Signed-off-by` line and
   agreement to the dual license. Only send code we wrote ourselves.
