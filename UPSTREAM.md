# Upstream Sculta triage

What has happened in upstream [wrong-nebula/sculta](https://github.com/wrong-nebula/sculta) since
CodeSculpt forked, and what is worth bringing over.

## Last checked

| | |
|---|---|
| Date | 2026-12-25 (Sculta 0.4.8 + 0.5.0: 86 commits to `1c43ab1`, issues #802-#929; hardening, bug fixes and the speed series ported; feature commits being ported); 2026-12-19 (issues #792-#801); 2026-12-18 (issues #790-#791); 2026-12-15 (merge triage) |
| Fork point | `ef4024e` (Sculta 0.4.6) |
| upstream/main head | `bdf8553` (docs only: issues-only contributions, pull request instructions removed); triaged up to `f50ff23` (post-release 0.4.8-dev, #746; release 0.4.7 is `72f85d5`, #376) |
| Highest number seen on GitHub | **#929** (issue; 2026-12-25); 2026-12-19, 2026-12-18 and 2026-12-17: no new commits on upstream/main (guard on `bdf8553..upstream/main`: 0 changes, 0 BLOCK). Earlier: 73 open issues, 164 in all (`gh issue list -R wrong-nebula/sculta`). Pull requests are turned off on the repository (`has_pull_requests: false`; `gh pr list` returns nothing and the pulls API answers 404; head `bdf8553` documents issues-only contributions); former PRs come back as issues ("Former PR #194" is #760, "Former PR #621" is #761) |
| Triaged this pass | every first-parent merge on upstream/main from `739a894` to `f50ff23` (103 merges, section 0a) |
| CodeSculpt tested | HEAD after the section 0a ports, 2026-12-15 |

**Guard allows (reviewed, used by the CI `--tree` scan):**
`secret-env:crates/codesculpt-mcp/src/remote/config.rs`. The hosted MCP server (`codesculpt-mcp --http`) reads its own
optional bearer token from `CODESCULPT_MCP_TOKEN`. Reviewed 2026-12-25 in merge `9205966`. `blob:crates/codesculpt-cli/tests/cli_convert_formats.rs` and
`blob:tests/npm_smoke.mjs`: each builds one `data:application/octet-stream;base64,` URI at run time from a
168-byte test cube (glTF inline buffers); no encoded payload is stored. Reviewed 2026-12-25 in merge
`5a6f9ee`. Any new `--allow` in
`.github/workflows/ci.yml` gets a line here.

**Own-code BLOCK reviews (not upstream):** formats merge `5a6f9ee`, 2026-12-25: npm-bin on
`bin/codesculpt.mjs` (`convert`), `bin/codesculpt-mcp.mjs` and `bin/local-assets.mjs` (glTF buffer
files) read line by line: no network, no spawn, no new dependency; buffer paths refuse schemes,
absolute paths and `..`, and MCP checks each against `--root`. The two `blob` findings are test-only
`data:` URIs built from a 168-byte cube.

Next check: `git fetch upstream && git log --oneline --first-parent 1c43ab1..upstream/main`, then
issues numbered above #929 (`gh issue list -R wrong-nebula/sculta --state all`). Upstream takes
contributions as issues now, so new fixes arrive as maintainer merges on main. Upstream now
integrates contributor PRs through `codex/*` maintainer branches; the merge on main carries a
new number (for example #515 integrates #403 and #410), so look for both numbers in our
`port:` commits (subject has the merge number, body the original PR).

**Scope rule from 2026-12-15 (user):** port only kernel changes that matter for makers
(booleans, mesh ops such as bevel/shell/decimate/remesh/loft/sweep, import/export correctness
for STL/OBJ/GLB/3MF/STEP, printing, and fixes for bugs that reproduce here). Skip MCP/session
details, WASM ABI, npm/CI, docs-only, error-wording-only and render-pipeline changes, and keep
bcdb155 deferred. Rows marked "skip (scope: not kernel)" below were left out under this rule;
ports listed before that row in section 0a were already done when the rule came in.

Scripts for this pass are in the session scratch folder `ports3/`: `port.py SHA` three-way
merges one upstream merge (against its first parent, renamed, Tear harness files and the
bundled wasm skipped), `both.py` resolves conflict blocks, `commit.py` commits exactly the
listed paths with the PR author.

---

## 000000. Upstream 0.4.8 + 0.5.0 and issues #802-#929 (checked 2026-12-25)

Upstream released v0.4.8 and v0.5.0: 86 commits `bdf8553..1c43ab1` (tags `v0.4.8`, `v0.5.0`).
Guard on the range: 22 BLOCK, 14 REVIEW, 50 clean commits (BLOCK rules: npm-bin 12, binary 12,
new-crate 10, ci 9, shell-script 4, tooling 3, blob 3, build-script 1). The BLOCK commits mix kernel
work with CI/npm/packaging/new crates. Hardening and bug fixes ported 2026-12-25 (merge `2fb81b5`, see
"Ported" below); the speed series is ported too (merge `ed4b898`, see "Speed series" below). Issue text #802-#929: no hidden
Unicode or agent instructions found. Repros run on CodeSculpt 0.7.0+ (`target/release/codesculpt`,
main after the #794-#801 ports).

| Issue | CodeSculpt status | Upstream fix |
|---|---|---|
| #802 equal-radius sphere cut on a cylinder axis: self-intersecting | **Ported** `be253fb` (core part of `6b8e12a`; its bin/sculta*.mjs BLOCK not taken). Now OK, V=553, vol 0.345 | `6b8e12a` |
| #803 GLB ignores vcolor alpha | **Ported** `d096ce5`: material `vcolor_blend`, alphaMode BLEND | `43c66b8` (#795/#796/#798/#825 parts not taken) |
| #805 cut(box) on remesh() output | Does not reproduce (all heights OK) | |
| #819 bend inverts shells of multi-part meshes under strict | **Ported** `be253fb`: vol 1.386 and 0.049, no inverted shell | `6b8e12a` |
| #821 sculta.cc distributes a crypto-miner under the Sculta name | **Done here** `31e20b5`: SECURITY.md "Official downloads" + README note (own text) | `9c1fc5c` (REVIEW, not taken) |
| #838 bevel("all") on a plate with a hole bevels triangulation edges | **Ported** `13bc18d`: bevel(24) on V=48 F=64 | `683ac8d` |
| #839 top_rim skips hole rims silently | **Ported** `13bc18d`: WARN names the skipped hole rim and `horizontal` (we have no `between()`) | `683ac8d` |
| #845 OBJ with CR-only line ends: no valid faces | **Ported** `13bc18d`: OK, V=3 F=1 | `683ac8d` |
| #897 OBJ export has no normals (vn) | **Ported** `bdbbf37`, `99f5e78`: `vn` per corner, follows smooth()/flat(), turned under obj_up("y"); no `vt` | `0a6134b`, `d8e0ede` |
| #906 STEP colour walk: exponential CPU on a crafted file | **Ported** `d4d807d` (colour memo only, plus a fix: a shared SURFACE_STYLE_USAGE chain kept its colour; #866/#867/#874/#878 need STEP work we lack) | `d6f60a5` |
| #917 octagon slot adds material | Does not reproduce (no cylinder fast path here) | |
| #928 union phantom volume (upstream regression in 0.4.8) | Does not reproduce (116544.6, watertight; re-checked after the fixes port and after the speed port) | open upstream |

Also ported in the same merge: `d5d2d23` (#682 NURBS degree and STEP knot sums bounded before
allocation) as `965a776`; `b5822a0` (#816 unsigned wasm32 pointers, `>>> 0` in lib/edge.mjs only) as
`851ec8d`; #808/#809 (instance names in the export NOTE, inspect/export of `s_0`) with `be253fb`.


**Speed series** (merge `ed4b898`, 2026-12-25). Ported as 14 commits (author wrong-nebula): `0d5969a`
`24c8235` `2eae93c` `21552d5` `9d72d8c` `4036eb2` `fd28ee5` `8fa66db` `43bf302` `11b1cfb` `6b9e220` `8e7d800`
`b57c31d` `1e73798`. Guard: 0 BLOCK; REVIEW only for the NEON/CRC intrinsics (boolean.rs
`project_vertices`, render/checksum.rs), each behind `cfg(aarch64)` with a scalar path that Linux CI runs, a
`// SAFETY:` comment per block and a test that both paths agree. All 100 examples/ and bench/ scripts give
byte-identical STL/GLB/3MF/OBJ/PNG output; bench scripts run about 20% faster (lattice-sphere 975 to 714 ms,
pen-cup 388 to 306 ms, median of 5). #928 and #805 re-checked: OK.
Skipped: the bench LLM patch harness in `0d5969a` (bench/autoresearch_runner.py); in `1e73798` the
self-intersection rewrite (we have our own leaf-pair walk) and the new unsafe wasm FFI and lib/edge.mjs.
Not ported: `b2b5e41` (33k lines, 377 unsafe findings, 27 conflicts in boolean.rs; deferred), `34f8c00` and
`21d5772` (built on upstream code we do not have), `293f91b` (MCP operation cache: a process-wide cache
needs a design review for the hosted multi-user MCP first).


**MCP, CLI and print features** (merge `ee516d4`, 2026-12-25).
- `c2c8c92` (print placement, checked 3MF pose, bore spec gate, fit calibration) as `e265c59`; guard
  REVIEW x2, read in full. Adapted: clearance takes mm or a `fit()` name (default slip 0.25, not
  upstream's 0.0); spec/calibration paths in MCP go through the roots check. Not taken: the
  serde_json lock bump.
- `3fbe916` (doctor, MCP prompts/resources, security defaults) as `d63ed99`; guard 2 BLOCK, 11 REVIEW.
  Not taken: `.github/workflows/server-release.yml` and `bin/sculta-mcp.mjs` (BLOCK), the agent-facing
  text, and the CLI spawn of `node --version`/`npm --version` (our doctor runs nothing). Our npm side is
  our own code (`04842be`): guard BLOCK npm-bin, reviewed line by line on 2026-12-25: fixed text only,
  no file reads, no spawn, no network; resource URIs map to spec topics only.
- Ours on top: `685f5d9` puts every codesculpt-print `.3mf` write behind `overwrite_guard::check`.


**Language features** (merge `7659bab`, 2026-12-25), author wrong-nebula, committer Amay:
`7b091fa` as `af59408` (guard REVIEW: upstream grammar; our own GBNF lines written, none taken),
`e7f914b` as `63f1d4f`, `7aabf02` as `8d1557d`, `88c2e18` as `84d5f6f`. Skipped: things we already
have (ternary, `and`/`or`/`not`, `lerp`, `rrect`, `smoothstep`, planar revolve), upstream's Catmull-Rom
`spline()` (we keep ours), CLI `--chord-tol` (no npm parity), open sheets (strict model), #822
smooth_spans (no spans here), the op-cache bypass (no op cache), and every upstream test file (ours
are written new).


**Core APIs and CAD** (merge `74b4a69`, 2026-12-25), author wrong-nebula, committer Amay:
`6450cdc` as `346ecc1` (our `repair()` hunk and the taper refactor skipped), `86ea55b` as `c99f5ab`
(#901 `CornerSample` skipped: type absent), `3035ff4` as `a2f5408` (upstream's bounding-box "exact"
volume replaced: it was wrong for L-brackets and crossing bores), `f761697` as `4947b89` with the
sketch solver only: guard BLOCK `.github/workflows/server-release.yml` and REVIEW spawn in `python/`
not taken, nor `flake.nix`, `packaging/` or `python/`.
Not ported (BLOCK, needs a decision): `be371b8` (new crates sculta-sheet and sculta-fem).

**Geometry and IO** (merge of `port-050-geom`, 2026-12-25), author wrong-nebula, committer Amay:
`058d7f4` as `5b72046` (our camera/lights/turntable kept; upstream's not taken), `12e53c6` as `a6d1233`
(guard REVIEW: upstream's serde_json move into the lang crate not taken; JSON parsed in core; our
own PDF writer; gear internal/bevel/worm, `texture=` and the TTF parser not taken), `af60582` as `9c653d8`
(`**` came with the language port; `load(union=true)`, repeatable `--render`/`--draw` and clamp
warnings not taken). Own npm commit `c705a3f` (guard BLOCK npm-bin): reviewed line by line, `.pdf`
for `--draw` and three data readers passed through the existing root checks; no spawn, network or
dependency.

---

## 00000. Upstream issues #792-#801 (filed 2026-12-18)

Checked against CodeSculpt 0.7.0 (`target/release/codesculpt`) on 2026-12-19. No new commits on
upstream/main (guard on `bdf8553..upstream/main`: 0 changes, 0 BLOCK). Issue text and comments are
the reporters' data: no hidden Unicode or agent instructions found; repro scripts were rewritten
here, not copied as files. All fixes were written here from the reports (no upstream code), each through the guard. `gh issue view` hung; `gh api repos/wrong-nebula/sculta/issues/N` works.

| Issue | What | CodeSculpt status |
|---|---|---|
| #792 | Showcase: sculta-pcb, a circuit design project built on Sculta | Skip (no code request) |
| #793 | Feature: zero-depth `imprint` of curves or text on a face | Open feature; not a bug |
| #794 | npm CLI/WASM parity: `inspect` subcommand, asset preloading | **Ported 2026-12-19** (`a178e63`, merge `e6dffe3`): npm `codesculpt inspect` + `session.inspectAsset()`; guard BLOCK npm-bin on `bin/codesculpt.mjs` reviewed (reads only the named file through the capped reader; no network, spawn or writes). Was: **Partly reproduces**: `node bin/codesculpt.mjs inspect` fails with `unknown subcommand 'inspect'`. Preloading (`load_scene`, `load_solid`, `#` comments, size cap) already works here (`bin/local-assets.mjs`) |
| #795 | Selector tolerance is a fixed 1e-3; uppercase `X>`/`Y>` | **Ported 2026-12-19** (`b5407c5`): part-scaled tolerance, never looser than before; upper-case axes. Was: **Reproduces**: in `units("m")`, `faces="max_z"` on `box(0.01, 0.01, 0.001)` colours all 12 triangles (mm scene: 2). `faces="X>0"` silently matches nothing (falls through to a tag); upstream falls through to z. Code: `selector.rs:120-125`, `:176` |
| #796 | Flat shading uses `.abs()` on the key-light dot product | **Ported 2026-12-19** (`f9bcbdb`). Was: **Present**: `render.rs:1554`; smooth and translucent paths use `.max(0.0)`. Not checked visually |
| #797 | sculta-print MCP: compact JSON, `best` duplicated in `top_candidates`, inline heatmap PNG | **Ported 2026-12-19** (`b44eb23`). Was: same code here (`codesculpt-print/src/mcp.rs` uses `to_string_pretty` at 279, 331, 387, 406). Optional token saving |
| #798 | CRLF breaks `\` line continuation | **Ported 2026-12-19** (`95f3d5c`; CRLF inside strings fixed too). Was: **Reproduces**: `ERR: line 1: unexpected character '\'` (`pipeline.rs:126`) |
| #799 | `inset()` works per triangle on boolean-triangulated faces | **Ported 2026-12-19** (`13e557a`, merge `4d31503`): flat regions inset as one. Was: **Reproduces**: `box(2,2,1) \| cut(cyl(0.3,2)) \| inset("top", 0.05, -0.05)` fails with `amount 0.05 does not fit face 15` |
| #800 | Example idea: a Meshy-generated mesh in an assembly under `--strict` | Skip (vendor example request) |
| #801 | OBJ ignores the up axis; `load(yup=)` has no effect on `.obj`, no warning | **Ported 2026-12-19** (`adbc221`): `yup=` and `# up:` for OBJ, `obj_up("y")` export, warning for formats that ignore `yup=`. Was: **Reproduces**: a Y-up OBJ box loads as `size=[1.00,3.00,1.00]` with `yup=true`, `false` or unset |

---

## 0000. Upstream issues #790-#791 (filed 2026-12-17)

Checked on 2026-12-18. No hidden Unicode or agent instructions in the issue text.

| Issue | What | CodeSculpt status |
|---|---|---|
| #790 | `SKILL.md` at the repository root makes skill installers copy the whole repository | **Done here**: `skills/codesculpt/SKILL.md`, an exact copy of the root file (test `skill_folder.rs`); the guard treats `skills/**` as agent-facing |
| #791 | A third-party web app asks to use the Sculta name | Skip (a question for upstream) |

---

## 000. Upstream issues #773-#789 (filed 2026-12-16 and 2026-12-17)

Checked against CodeSculpt 0.7.0 (`target/release/codesculpt`) on 2026-12-17. Issue text is the
reporters' data: no hidden Unicode or agent instructions found; scripts from it were run here.
Comments on #774, #776 and #777 link patches on a third-party fork (milnet01/forma); nothing was
taken from it. Our fixes were written from the issue reports and went through the guard.

| Issue | What | CodeSculpt status |
|---|---|---|
| #773 | CI: test without LTO; stdin race in sculta-print tests | Skip (CI infra; a workflow edit is a guard BLOCK). We already build tests without LTO locally |
| #774, #777 | A mesh list assigned to a name makes no part, with no warning | **Fixed here**: a `WARN` names the line, the variable and the fix (`named_mesh_list.rs`) |
| #775 | `extrude2d()` holes outside, touching or overlapping get unrelated cutter/bevel advice | **Fixed here**: holes are checked first, the error names the hole (`extrude2d_hole_check.rs`). Separate open bug: many valid holes on a fine circle can still fail `--strict` |
| #776 | `mat()` / `color()` clamp out-of-range values silently (`color=(255,128,0)` is yellow) | **Fixed here**, plus `vcolor()`: each clamp warns, with a 0-255 hint (`colour_clamp_warning.rs`) |
| #778 | `smooth_union` / blend radius | Missing. Candidate (feature) |
| #779 | `offset` / `conform` helpers | Missing. Candidate (feature) |
| #780 | 2D profile helpers (`rrect`, `superellipse`, `lens`) | Missing. Candidate (feature) |
| #781 | Loft: smooth interpolation between stations | Missing. Candidate (feature) |
| #782 | Nested `for` comprehensions and list indexing | Already works here |
| #783 | Hints when a boolean on curved tools is rejected | Candidate (diagnostics) |
| #784 | Procedural detail maps (optional add-on) | Candidate (feature, later) |
| #785 | README: add an agent VM link | Skip (promotion) |
| #786 | Car body showcase | Skip (no code) |
| #787 | Nix packaging | Skip for now (packaging infra) |
| #788 | `--render` crease lines differ on symmetric bevel corners | **Fixed here**: one 30.5 deg crease rule from mesh angles (`render.rs` `crease_tests`) |
| #789 | STEP export flattens `group()` paths | **Fixed here**: `--scene` STEP writes nested sub-assemblies (`step_analytic_brep.rs`, OCCT suite case `grouped_assembly`) |

---

## 00. Upstream issues #763-#772 (filed 2026-12-15)

Checked against CodeSculpt main on 2026-12-16 (native build of main, the CHANGELOG and the code).
Issue text is the reporters' data; scripts from it were run here, nothing else was taken.

| Issue | What | CodeSculpt status |
|---|---|---|
| #763 | `add()`/`cut()` of a 360-point outline on a box fails | **Fixed here** (CHANGELOG Unreleased; `many_point_outline_boolean.rs`) |
| #764 | `subsurf(1)` after `add()` wrinkles the seam; `--strict --critique` reports nothing | **Reproduces**: the issue script gives the same counts here (edges sharper than 15 deg: 0 convex / 48 concave before `subsurf(1)`, 72 / 210 after) and `--critique` is silent. Candidate (a seam-aware subsurf, or a lint warning) |
| #765 | `text3d()` turns lowercase into capitals | **Fixed here**: only the `font="pixel"` block font has capitals only; it now warns (`pixel_font_case.rs`) |
| #766 | `cargo build` fails for mise users: no Rust version set | Not applicable as filed: `Cargo.toml` sets `rust-version = "1.82"` and the README says Rust 1.82+. We have no `rust-toolchain.toml` either; adding one is a toolchain pin (guard BLOCK, human review) |
| #767 | `shell(t)` on a small-module gear fails for a band of thicknesses | **Fixed here** (CHANGELOG Unreleased; `shell_offset_pinch.rs`) |
| #768 | `-cad import-step` skips faces whose surface or trim curve is a `COMPLEX` instance | **Applies** (by code): `codesculpt-cad/src/step_import.rs` `parse_nurbs_surface` returns early unless the entity is `B_SPLINE_SURFACE_WITH_KNOTS`, and `sample_edge_curve` has no `COMPLEX` arm. Candidate (STEP import correctness) |
| #769 | `-cad import-step` tessellates B-spline faces without trimming (open shell) | **Applies** (by code): the NURBS branch of `tessellate_solid` tessellates the whole patch and never calls `collect_face_loops`. Candidate, with #768 |
| #770 | `sweep(..., scales=[...])`: per-station profile scales | Missing (we have `scale_end` and `twist`). Candidate (feature; in [ROADMAP.md](ROADMAP.md)) |
| #771 | `deform("noise", ...)` displacement for rocks and terrain | Missing (`displace()` has knurl/weave/ribs/dots/brick/image patterns, no noise). Candidate (feature; in ROADMAP.md) |
| #772 | `mat(..., faces=slope(a, b))`: material by face slope | Missing (`faces=` takes `top`, `bottom`, `sides`, `all`). Candidate (feature; in ROADMAP.md) |

---

## 0a. Triage of 2026-12-15 (upstream/main `739a894..f50ff23`)

One `port:` commit per upstream merge, subject `port: <title> (upstream wrong-nebula/sculta#<merge>)`,
body naming the original PR; git author is the original PR author (wrong-nebula for maintainer-only
work), committer Amay, no tool-attribution lines. "Covered" means we already carry the PR the merge
integrates; the maintainer's integration commits for those were not taken unless listed.

| Merge | What | Status |
|---|---|---|
| #503 | Tear session models (maintainer test harness) | skip: Tear harness and bundled wasm only |
| #467 | GLB import keeps TEXCOORD_0 (Tadeu Tupinambá) | **Ported** `b3c5040` |
| #505 | embedded GLB textures and samplers (#481 Gregory Luneau, #467) | skip: textured GLB round trip (game assets), adds a texture store to materials |
| #504 | loft corners with exact mode (#399) | **Ported** `cbedc84`: covered by our #399 port; took the clamp-warning fix and doc row (we have no `exact=`) |
| #506 | default export, undo history, preview freshness | **Ported** `6ca7a38` (+ `98be403`, `6fda9bc`: tests read notes/warnings from the observation) |
| #507 | exact edge/vertex contacts, tangent cuts (#377 adapted) | **Ported** `80c99fc`: #377 we had; took edge-touching-face, tangent-cutter skip (also in batches), cavity-edge fix (bug reproduced: 64-seg cylinder touching a box failed `--strict`) |
| #509 | two-box exact boolean path (`boolean/boxes.rs`) | skip: on our kernel only sub-micron gaps (1e-9 at mm scale) differ and the tests rely on bcdb155 `op_id` tagging; a second boolean path to maintain |
| #510 | materials/metadata on localized disjoint fast paths (#418 Alex9001, #492) | **Ported** `0ab98cc` (bug reproduced: 4 new tests failed); tool vertex colours kept; tangents/decals left out (bcdb155) |
| #511 | guarded decimation (#417 Alex9001) | **Ported** `1d819ac`, inside our #314 shell-separation guard; a decimated hollow cube now simplifies its cavity (test adapted) |
| #512 | GLB group paths, duplicate node names (#442, #487) | covered (our ports of #442/#487); maintainer follow-ups skipped (GLB scene graph) |
| #513 | rim chamfers vs cylinders (#415 Brixton Pham), cavities (#439) | **Ported** `368d896` (#415 with the sagitta allowance); #439 covered |
| #514 | half-edge bevels, deform refinement (#454, #489) | covered |
| #515 | MCP preview validation, partial export receipts (#403, #410) | **Ported** `aec09dc` |
| #516 | exact OBJ/STL welding (#316), GLB inspect (#441) | #441 covered; #316 skip: exact-bit welding would leave cracks in STLs whose exporters jitter coincident vertices; our bounds-scaled weld grid is 1e-5 of the part |
| #493 | drop wall-clock limit in fin overlap test | **Ported** `150dce6` |
| #517 | unknown/mistyped/conflicting MCP arguments (#436, #437, #407) | **Ported** `6ec42c3` (native list keeps our `print`) |
| #518 | CLI missing values, PNG options, WASM sizes (#405, #406, #412) | **Ported** `03c68e5`; native `--out x.png` added |
| #519 | multiple `--out`, `.blend` names (#400) | covered (our #400 port and repeated `--out`) |
| #520 | box intersect retry (issue #455) | covered (ported 2026-12-14 as `014ec56`) |
| #521 | Blender Python errors (#404) | **Ported** `5dabc34` (native already had `--python-exit-code`) |
| #522 | omitted parts once in JSON (#443) | covered |
| #523 | report Booleans computed on a shifted tool (#497 Lyrapower) | skip: 1242 lines across scene history, CLI, MCP and npm; reports sub-micron nudges that do not change a print |
| #524 | pinched torus, zero extrude (#401, #402) | covered |
| #525 | name-only `mat()` warning (#426) | **Ported** `a5f6862` |
| #526 | discarded mesh expressions (#388) | covered |
| #527 | ambiguous instance scales (#425) | **Ported** `a3b35bb` |
| #528 | strict policy for shifted Booleans (#498) | skip: depends on #523; would fail scripts whose nudged result prints fine |
| #529 | GLB triangle strips (#315) | covered |
| #530 | bisect keeps open boundaries (#313) | covered |
| #536 | shared-edge pixels (#478), vertex colour blend in previews (#479) | **Ported** `880fd6d` (#478 only); #479 skip: needs upstream's RenderTri layout |
| #537 | translucent face order (#480) | skip (scope: not kernel): preview rendering |
| #539 | translucent preview bands after GLB reload | skip (scope: not kernel): preview rendering |
| #540 | shell inner wall (#284) | covered |
| #541 | revolve ring warning (#538 cykaan) | **Ported** `e29f785`, alongside our #237 open-profile rules |
| #543 | ASCII STL facet boundaries (#49) | **Ported** `b6954b3` (welding unchanged) |
| #544 | bevel/remesh/decimate argument checks | **Ported** `6e22241` (tests; checks came with #336) |
| #545 | STEP import reports untessellated faces (#434) | **Ported** `511dea4` |
| #546 | WASM local file URLs (#542) | **Ported** `1ee4b45` |
| #549 | binary STL face limit (#208) | **Ported** `c207db2` (wasm32 overflow part; #208 covered) |
| #550 | curved STEP seams | **Ported** `6efe003` |
| #551 | undo history across queries | **Ported** `80b0e9b` |
| #552 | FLOATING_SHELL for `at=[...]` (#419 ege-arhan; issue #396) | **Ported** `65b5e0b` |
| #553 | empty-scene lint (#435) | covered (#494 port) |
| #555 | quantized GLB in the print pre-check (#371) | **Ported** `004b522` (test; check came with #371) |
| #557 | leading UTF-8 BOM | **Ported** `43cf920` (test; we already strip it) |
| #558 | one-point tuple element (#548) | **Ported** `80d6ce7` |
| #559 | `len()` / `sum()` | **Ported** `a2b3ddb` (we had both; stricter checks) |
| #560 | box dimension minimum in errors | **Ported** `b4b70f5` |
| #561 #562 #563 #564 #565 | (#469, #470, #448, #486, #452) | covered; maintainer test additions skipped |
| #568 | zero loft segments (#566) | covered: our kernel clamps `segs` (no exact mode) |
| #569 #570 | (#453, #451) | covered |
| #572 | WASM engine entry points (#408) | **Ported** `250f737` |
| #573 | MCP journal write failures (#411) | **Ported** `d75c5d3` |
| #574 #575 | (#438, #482) | covered |
| #576 | bare axis letters (#501) | **Ported** `ab69d12` |
| #577 #578 #579 #580 #583 #584 | (#484, #485, #468, #457, #440, #483) | covered; maintainer wording follow-ups skipped |
| #585 | subcommand help (#382 Greg Lum) | covered by our own per-command `--help` |
| #586 #587 | GLB group pivots and rigid axes (#567, #582) | skip (scope: not kernel): glTF scene-graph pivots for game engines |
| #589 | duplicate render tests (#547) | **Ported** `04eb728` |
| #590 | quad views (#534) | covered (ported 2026-12-14) |
| #591 | transparent PNG previews and optional labels (#571) | skip (scope: not kernel): preview option, 7 conflicts in render.rs |
| #592 | icosphere (#531 Sukhpal Gill, #554 MSedge) | **Ported** `c862297` |
| #593 | string + number joins (#532) | **Ported** `f67496d` |
| #594 | list iteration, tuple unpacking, `//` (#499 and #391/#194) | covered (our #391/#194 ports and issue #460 work); trailing comma in tuple targets taken with #597 |
| #595 | line numbers after multi-line strings (#508 Manoj Kumar) | **Ported** `9e412eb` |
| #596 | comments start with `#` (#427) | **Ported** `67cd54a` (our line-start `//` comments kept) |
| #597 | GBNF grammar vs repository scripts (#500) | **Ported** `75fc41b`; fixed three grammar gaps it found |
| #598 #599 #606 | (#494/#495, #449, #450) | covered |
| #600 | bevel export triangle counts (#423 Mustafa Duran) | **Ported** `94d55f1` |
| #603 | clipped camera previews keep corner colours (#601) | **Ported** `68e571c` |
| #604 | perspective edge bias behind opaque faces (#602) | **Ported** `d8dab4b` (last port before the scope rule) |
| #605 | gear bore guidance (#444) | skip (scope: not kernel): docs and a test |
| #607 | subdivided gear hub regression (#280) | **Ported** `2e5f067` (test; passes) |
| #622 #623 | perspective depth across the near plane, vertex colours in perspective (#608, #609) | skip (scope: not kernel): render pipeline |
| #624 | union=false pattern copies in lint (#617) | skip (scope: not kernel): lint only |
| #626 | OBJ line continuations (#619 Bortlesboat) | **Ported** `e5b052f` |
| #627 | KHR_texture_transform on GLB UVs (#614) | skip (scope: not kernel): texture UVs only, no geometry change |
| #628 | warn when GLB import drops texture features (#615) | skip (scope: not kernel): warnings only |
| #629 | batch-size hints for range and Boolean limits (#610) | skip (scope: not kernel): error wording |
| #630 | point 3MF round trips at GLB (#611) | skip: docs, and CodeSculpt imports 3MF itself |
| #631 | supported formats for unsupported extensions (#556) | skip (scope: not kernel): error wording |
| #634 | required KHR_meshopt_compression (#633 2SinceJuly) | **Ported** `b835509`: such files were read as plain buffers (wrong geometry) |
| #638 | lint contact pair budget counts (#632) | skip (scope: not kernel): lint report detail |
| #662 | CLI checks every output extension before writing (#636) | skip (scope: not kernel): CLI |
| #663 #664 | npm CLI empty arguments, JS export targets (#653, #635) | skip (scope: not kernel): npm |
| #376 #746 | release 0.4.7 workflows and install scripts; 0.4.8-dev bump | skip: upstream release and versioning |

**bcdb155 (photorealism geometry), decision: stay deferred.** Re-checked against this pass: it is
about 6000 lines over boolean.rs, export.rs, mesh.rs, ops.rs, scene.rs and pipeline.rs, all files
we have changed heavily (localized booleans with #377/#320/#21 on top, Bambu export, print checks,
maker recipes). Its parts are weighted-normal grouping and tangents (shading in game engines),
decal anchors and boolean seam tags (texturing), and micro-displacement (we already have
`displace()` and `heightmap()`). None changes a printed part or helps an LLM build one, and later
upstream work leans on it (per-face `op_id` tags in #509, RenderTri layout in #479 and #476), so
those stay out with it. Estimated effort: two to three days of hand merging plus re-verifying the
boolean fuzz and print checks. Revisit only if tangent-space GLB export becomes a goal.

**#476 (corner-normal adjacency, compact RenderTri), re-evaluated: still skipped.** It is a
render-pipeline speed-up built on the bcdb155 weighted-normal grouping; out of scope under the
2026-12-15 rule and still conflicting with our prepared-mesh cache.

**Found while porting:** #551 makes the scene drop warnings and notes after each eval (they are
in the observation), so two of our tests that read `scene.take_warnings()` after `eval_script`
were changed to read `obs.warnings` / `obs.text` (`98be403`, `6fda9bc`). The npm smoke test also caught that
the npm CLI ignored `--size`/`--view` for `--out x.png` and that the native MCP lists our `print=`
argument (`f5a4c69`).

---

## 0. Ports of 2026-12-14 (PRs #413-#496, issues #455 and #462)

One `port:` commit per PR on `main`, upstream author kept, committer Amay, no tool-attribution
lines. Most of these PRs are by tupizz (Tadeu Tupinambá) and were merged upstream between
2026-12-11 and 2026-12-13.

**Deferred: upstream/main commit `bcdb155`** (merged with #424, 2026-12-11), "Phase 1-3
photorealism geometry pipeline" (weighted normals grouping, tangents, decal anchors, boolean seam
tags, micro-displacement), about 6000 lines across mesh.rs, render.rs, boolean.rs and the
pipeline. Not ported: large, aimed at game/film shading, and it is the reason several PRs below
no longer apply to our files as written (their context has the per-face `op_id` tag table and
the weighted-normal grouping from it). Revisit only if we want its tangents/decals.

| PR | Title (short) | Head | Status |
|---|---|---|---|
| #492 | keep vertex colors through booleans, mirror, decimate | `98ebbe8` | **Ported** `dd6aad5`. Our tag table has no per-face `op_id` (bcdb155), so only the `ColorSrc` parts were taken. |
| #489 | deform cuts only at planes across the axis | `6f79351` | **Ported** `856679b`. `subdivs=` now sets the slab count; a twisted gear stays light. |
| #487 | refuse a part and an instance with the same node name | `dcc5863` | **Ported** `37dfe03` |
| #454 | vertical bevel up to half the edge (stadium ends) | `5c1355f` | **Ported** `8620423` |
| #439 | sealed cavity is not a FLOATING_SHELL | `5b511d6` | **Ported** `3190902`, through our `lint_part_invariants_with_wall` (#348). |
| #442 | `load_scene` keeps GLB group parents | `cf94ad5` | **Ported** `797a3a0`; `.3mf`/`.blend` parts get no group. |
| #441 | `inspect` checks each GLB node on its own | `67feed7` | **Ported** `d463262` |
| #438 | MCP starts in the first `--root` when launched outside every root | `63a58ec` | **Ported** `ddda14a` (native and npm). Relative `out` paths now land in the root. |
| #486 | name the bad edges of an invalid solid with strict off | `df6a0e8` | **Ported** `d4b53fe` |
| #485 | nesting-limit error says how deep | `3c62a5f` | **Ported** `098197b` |
| #484 | `at=` count over 512 points to `inst()` | `2f7e671` | **Ported** `a47c5f9` |
| #483 | real `--contact-tolerance` default in `--help` | `fb08442` | **Ported** `2d09e40` (our shared `KEY_OPTIONS` text). |
| #482 | each accepted name once in unknown-function errors | `64f9a5f` | **Ported** `cfd3c99` (test uses a name with no suggestion, since we show a verified fix otherwise). |
| #448 | open imported surface points to `solidify` | `d84042f` | **Ported** `8431d9c` |
| #452 | say why a part line is WT=BAD (`NMV=`, `CW=BAD`, `NaN=`) | `f3fef1c` | **Ported** `c1320ad` |
| #457 | `load()` of a STEP file names `codesculpt-cad import-step` | `0d45e67` | **Ported** `14f7ddb` (supported list keeps `.3mf`). |
| #468 | `camera()`/`light()` point to the render step | `d4c9e7a` | **Ported** `6b7c7e0`, pointing at `--render x.studio.png` instead of upstream's Jolteon. |
| #469 | name a required Draco/meshopt extension on GLB import | `3333b0a` | **Ported** `71583e2` |
| #470 | `.fbx` export names the `.glb` route | `ff4bad1` | **Ported** `aa95c0b` (lists keep `.html`). |
| #451 | `undo()` with nothing to undo explains it reverts a whole eval | `96842c7` | **Ported** `27d84e3` |
| #453 | WASM tx checkpoint text names the revision | `c5a9d93` | **Ported** `288693d` |
| #443 | last-part-only export note in `--json` warnings | `641cd34` | **Ported** `045c900` |
| #440 | overlapping-shells hint names options that exist | `2bb7ab8` | **Ported** `0a8d8aa` |
| #475 | shared sort helpers, release profiles | `df8f98e` (open) | **Partly ported** `3bbf300`: `sort_util.rs` and the `wasm-opt --converge` flags. **Not** the profile change (fat LTO, `opt-level = "s"` outside core): we keep thin LTO at opt-level 3, since the print checks and renderer live outside `codesculpt-core` and fat LTO slows every release build. |
| #477 | dual-tree Bvh4 self-intersection traversal | `f550970` (open) | **Ported** `96f796f` |
| #488 | skip disjoint shells in the overlap check | `0723e97` (open) | **Ported** `5813e66` (`adversarial_soundness` 17 s -> 1.2 s) |
| #491 | self-intersection world pass runs past its probe when a sample fits | `8c9b558` (open) | **Ported** `61e7cd9`, adapted onto #477's traversal. |
| #476 | array adjacency in corner normals, compact `RenderTri` | `efa7712` (open) | **Skipped**: 12 conflicting hunks in render.rs and mesh.rs. Upstream's versions carry the bcdb155 weighted-normal grouping and per-corner colour blending; ours has the prepared-mesh cache and #356 critique modes. Redo by hand if corner normals show up in a profile. |
| #496 | Anycubic Kobra 3 V2 printer profile (Luca Tiengo) | `e798bfa` (open) | **Ported** `0108240`; counts go to 20 (we already had the A2L), row added to the `--print` printer table. The PR's AI co-author line is not carried. |
| #449 | round-trip table: vertex colour and normals rows | `b0f7e32` | **Ported** `d3ebd94`, adapted (we write no tangents; `--smooth DEG` named). |
| #450 | SKILL.md/llms.txt: `sheet`, `group`, `inst`, `vcolor` | `c1337cc` | **Ported** `9affb62`, adapted (no `tangents()` here). The installed copy at `~/.claude/skills/codesculpt/SKILL.md` is a copy, not a link; resync it. |
| #494 | lint codes table + `EMPTY_SCENE` + doc test | `4c6eaa1` | **Ported** `0606859`; the table lists our codes and thresholds (measured `THIN_WALL` p01, `--min-wall`; no `BOOLEAN_APPROXIMATE`). `lint_codes_doc.rs` keeps docs and code in step. |
| #495 | lint profiles do not check overhangs | `120fa63` | **Ported** `8e82950`, pointing at `eval --print` too. |
| #520 | (fixes issue #455) retry a box intersect with the other face diagonals | `7c9e13c` | **Ported** `014ec56`, box check written inline (no `boolean/boxes.rs` here); Tear test and wasm left out. |
| #534 + #590 | (fixes issue #462) swap edge-on quad panels for alternate isometrics | `45d12f6` / `513d05d` | **Ported** `39da6a6` (author of #534, Sukhpal Gill), also for the `--mode` quad; docs line from #590. |

**Issue #455** (intersect leaves a 4-edge sliver hole at one height): did **not** reproduce as a
failure in CodeSculpt. On the issue's `relief.obj`, 201 band cuts at z = 12.800..13.800 (step
0.005) were all watertight before the port, but three came back with both planes nudged by up to
2.5 um (12.91, 13.065, 13.265); after #520 only 12.91 is still nudged, by 0.05 um (bottom plane
12.909949). Upstream's own fix for the hole was #507, not ported (our #377 handles it).

**Issue #462** (quad preview of a flat part spends two panels on its edge): reproduced (fixed
F/R/T/ISO panels); fixed by the #534 port. A 100 x 60 x 3 mm plaque now renders ISO-B / ISO-L /
T / ISO.

---

## 1. Upstream commits on main since the fork

`git log ef4024e..upstream/main`: 3 merges (#385, #392, #397) carrying 10 commits, all from
2026-12-09/10. They are one piece of work: a rewrite of the boolean engine for speed (localized
booleans, exact CDT splitting, certificates, SIMD, a shared 4-wide BVH). No new language features.

**Status: merged into main** (ported 2026-12-11 on branch `upstream-boolean`, `68c50ea` .. `d391721`), one commit per upstream commit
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

### Regression in CodeSculpt from our #377 port (done)

**Done, checked 2026-12-16:** the script below gives `OK ... WT=ok NM=0 B=0 g=3 vol=118.551` on a
native build of main and in the npm WASM build. **Fixed on `upstream-boolean`** (now on main): the conformed seam is now finished alongside the unconformed one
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
| #120 #122 #251 #252 #266 #309 #363 #373 #381 | Upstream README/docs. #381 asked for a SECURITY.md; ours is [SECURITY.md](SECURITY.md). |

### 2.6 Recommended port order

1. ~~Fix our #377 regression (`mill_min.sculpt` above)~~ (done; passes on main 2026-12-16).
2. Tiny fixes: ~~#402, #401 (with its test change), #284, #47~~ (done), #375, the `[profile.release]` block
   from `be9172a`, and ~~`cargo update -p serde_json` (issue #355)~~ (done).
3. ~~#399 loft corners, #388 discarded statements, #400 (#394/#395 parts only)~~ (done 2026-12-10).
4. #359 and the npm batch #403-#412 (only if the npm package stays).
5. ~~Upstream main boolean series on its own branch, keeping #377 (fixed), #320 and #21 on top~~ (merged into main).
6. ~~Language: #390 spline revolve, then #391 and the nested-comprehension part of #194, then #133 assert~~ (done 2026-12-12).
7. Output extras: #389 hidden lines, #383 camera path, #369 STEP, #387 security.

---

## 3. Open issues (48)

### 3.1 Bugs checked against CodeSculpt

| Issue | Problem | Reproduces in CodeSculpt | Upstream fix |
|---|---|---|---|
| #763 | `add()`/`cut()` of a 360-point knob outline on a box fails (`SCULTA_BOOLEAN_APPROXIMATE` upstream) | **Yes**, worse: non-manifold (NM=17) for the issue script and 15 of 63 rows of its table widened to 60-480 points and three start offsets (240-480 points failed). **Fixed here** 2026-12-15: sub-weld arrangement segments merge instead of refusing the face, and up to 2048 points per face; whole table exact (`many_point_outline_boolean.rs`) | none (open) |
| #767 | `gear(20, m=0.1, h=0.3) \| shell(t)` fails for t = 0.074-0.088 ("exceeds wall or notch width") while 0.072 and 0.090 work | **Yes** (same band; also `gear(8)` and `gear(12)`). **Fixed here** 2026-12-15, the issue's idea (keep the largest loop where the offset crosses itself) taken further: edge collapses in time order, the split made where the fronts first meet and the offset continued from the main loop, and a wall-distance check on every offset; the sweep is monotonic and thick gear shells keep the full wall (`shell_offset_pinch.rs`) | none (open; patch in the issue) |
| #765 | `text3d()` silently turns lowercase into capitals | Only with `font="pixel"` (our default outline font has lowercase). **Fixed here** 2026-12-15: one `WARN` line naming the drawn text (`pixel_font_case.rs`); docs updated | none (open) |
| #398 | `loft()` cuts profile corners (up to 2.5 mm) and passes `--strict` | Fixed by our #399 port (was vol 4335.866 vs 4455.800, height 46.92 vs 47.60; now identical to `extrude2d`) | PR #399 |
| #193 | Many-hole booleans scale badly | **Yes**: 400-hole panel 5.45 s (upstream main 0.34 s). Also: a single `cut(cyl(3, 20, at=[400 points]))` on a 400 mm plate **fails `--strict`** (non-manifold, 111 s with 32 segments, 37 s with 16). 100 holes pass. Fails the same way on upstream main and with #199; not yet reported upstream. **Fixed on `upstream-boolean`** (now on main): a tool of 8+ pieces with pairwise-disjoint boxes is cut as a batch of its pieces (400 holes in 1.3 s; failure started at 68 holes on the 400 mm plate) | Upstream main for speed; the single-cut fix is ours (could go upstream) |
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
| #274 | npm provenance | Done: `.github/workflows/npm-publish.yml` publishes with `npm publish --access public --provenance` |
| #379 | private security reporting | [SECURITY.md](SECURITY.md) (GitHub private vulnerability reporting must be turned on in the repository settings) |
| #191 | size budgets | Release profile taken (thin LTO, one codegen unit, stripped symbols; releases use full LTO): the 0.6.0 CLI is 4.2 MB (macOS arm64, Linux aarch64) to 5.5 MB (Linux x86_64), the WASM module 2.4 MB |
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
