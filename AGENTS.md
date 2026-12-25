# Using CodeSculpt with AI Agents

CodeSculpt is code-first 3D modelling for LLM agents and makers: model, view, render and print. It is a pure-Rust headless engine (a 4-5.5 MB native binary per platform, a 2.4 MB WASM module for npm) that lets an LLM or coding agent create, inspect, view, render and export watertight 3D models in milliseconds with few tokens: GLB/STEP/OBJ for other tools, a one-file HTML viewer, studio renders, and print-ready STL/3MF or a multi-colour Bambu Studio / OrcaSlicer project.

Worked examples: [`examples/gallery/`](examples/gallery/) holds 58 scripts of 6-15 lines each, one folder per kind of object: 28 models to view (`game-assets/`, `product/`, `architecture/`, `art/`, `mechanical/`, `scenes/`) and 30 things to print (`desk/`, `kitchen/`, `home/`, `workshop/`, `gadgets/`, `toys/`). [`examples/gallery/gallery.json`](examples/gallery/gallery.json) lists each one's size, print check and slicer time and grams; the rendered gallery is <https://amchuri.github.io/codesculpt/gallery.html>.

---

## 1. Connect via MCP (`codesculpt-mcp`) — Recommended

`codesculpt-mcp` is a stateful stdio JSON-RPC 2.0 server with **4 tools** totaling **~1,430 `o200k` tokens** (including the compact `CodeSculpt-Pipe` syntax spec and advertised topic ops), with full Native ↔ WASM parity, automatic zero-token-when-clean lint on `eval`, and optional `--log <path>` / `CODESCULPT_MCP_LOG` JSONL session journaling.

Build the binary once:
```bash
cargo build --release
```

Add to your MCP client config (Claude Code, Cursor, Codex, Antigravity, etc.) — either zero-install via npm (`codesculpt`) or pointing directly at the compiled native binary:
```json
{
  "mcpServers": {
    "codesculpt": {
      "command": "npx",
      "args": ["-y", "-p", "codesculpt", "codesculpt-mcp"]
    }
  }
}
```

> Also see [`docs/agent-setup.md`](docs/agent-setup.md) for an agent-driven interactive setup runbook and [`SKILL.md`](SKILL.md) for a compact, drop-in Agent Skill file ready for LLM skill loaders.

### Exposed Tools
| Tool | Purpose |
|---|---|
| `eval` | Execute transactional `CodeSculpt-Pipe` code (`strict: true` auto-rolls back any non-manifold result); scalar variables persist across `eval` calls; delta-first `observe()` collapses unchanged healthy parts on >2-part incremental edits and emits `sync:` only when prior renders/exports go stale. Pass `out: ["preview.png", "part.glb", ...]` (with optional `scene`, `size`, `view`) to build, render, and export in **1 turn**. `print: "a1"` (or `"p1s/petg"`, or `true`) appends one `PRINT a1/pla: ok` / `PRINT ...: N issues: ...` print-check line (native `codesculpt-mcp`). |
| `inspect` | Inspect scene invariants without mutating state, drill into one part with compiled CAD facts (`part: "name"` — invariants, sync status, planes, cylindrical bores/bosses, symmetry, `min`/`p01`/`med` wall thickness), run deterministic Layer A craftsmanship lint + pairwise assembly contact graph (`lint: true`), or load a progressive spec (`topic`: `maker`, `deform`, `curves`, `uv`, `remesh`, `scene`). |
| `tx` | O(1) copy-on-write state control: `checkpoint`, `rollback`, `undo`, `reset` (rolls back both geometry and scalar variables). |
| `export` | Export to `.glb` (glTF 2.0 Y-up, PBR + UVs via `unwrap()`), analytic B-Rep `.step` (AP214), `.3mf`, `.bambu.3mf` (multi-colour project for Bambu Studio, OrcaSlicer, PrusaSlicer and Cura), `.html` (offline 3D viewer), `.studio.png` (path-traced still), `.stl`, `.obj`, `.ply`, `.off`, `.amf`, `.x3d`, `.dae`, `.usda`/`.usdz` (USD, AR Quick Look), `.svg` blueprint, `.blend` (via Blender bridge), or render a zero-GPU studio `.png` preview (`~20–75 KB` in ~2.8 ms). Supports `paths: [...]` batching, `scene: true` multi-part export/render, and `view: "quad\|front\|back\|right\|left\|top\|iso"`. |

---

## 2. Use via Shell / Unix CLI (`codesculpt`)

If your agent already has a shell tool, you don't even need MCP—pipe scripts directly into `codesculpt`:

```bash
# 1. Read the compact zero-shot language spec (~940 o200k tokens) and optional topics
codesculpt spec
codesculpt spec --topic maker    # also: deform, curves, uv, remesh, scene

# 2. Build, verify watertightness + zero-overhead critique, export CAD/mesh, and render a 4-view preview in ~15 ms
#    (Add --scene for multi-part scripts so ALL named parts export/render together!)
codesculpt eval --strict --critique --scene --out part.glb --render preview.png --draw blueprint.svg <<'EOF'
flange = box(4, 2, 0.4)
  | mat("steel", color=(0.55, 0.68, 0.85), metallic=0.9, roughness=0.25)
  | cut(cyl(0.5, 1))
  | cut(cyl(0.25, 1), at=[(-1.4,-0.5,0), (-1.4,0.5,0), (1.4,-0.5,0), (1.4,0.5,0)])
section(flange, 0.0)
EOF

# 3. Standalone deterministic geometric lint + pairwise assembly contact graph
codesculpt lint --json script.sculpt
```

Example compact diagnostic returned to the agent (~85 tokens):
```text
OK [6.92ms] parts=1
- flange: V=265 F=546 WT=ok NM=0 B=0 g=5 vol=2.576 bbox=[-2.00,-1.00,-0.20]..[2.00,1.00,0.20] size=[4.00,2.00,0.40]
  tags: back(2) bottom(196) front(2) left(2) right(2) side(146) top(196)
diff: +flange (vol=2.576)
query: section(part, z=0.000): loops=6 area=6.4393 perim=21.4096 xy=[-2.000,-1.000]..[2.000,1.000] size=[4.000,2.000]
```

### Export two named parts in one GLB

The pin sits on the base. Use `--scene` to export both parts together.

```bash
codesculpt eval --strict --scene --out assembly.glb <<'EOF'
units("mm")
base = box(40, 30, 5, z0=0)
pin = cyl(2, 10, z0=5)
EOF
```

For the same export over MCP, pass these arguments to `eval` in a fresh session.

```json
{
  "code": "units(\"mm\")\nbase = box(40, 30, 5, z0=0)\npin = cyl(2, 10, z0=5)",
  "strict": true,
  "scene": true,
  "out": ["assembly.glb"]
}
```

Open `assembly.glb` in a glTF viewer. The scene tree should contain two independently selectable mesh nodes, `base` and `pin`. Exporting one merged mesh is a separate workflow ([#68](https://github.com/AmChuri/codesculpt/issues/68)).

---

## 3. Maker Workflow (3D Printing)

For printable objects, start with `units("mm")` and the maker recipes. Each recipe builds a whole part on z=0, centred, in one call; `codesculpt spec --topic maker` (MCP `inspect({ topic: "maker" })`) lists them all.

```bash
codesculpt eval --strict --terse --scene --print --out tag.bambu.3mf --out tag.html --out tag.studio.png <<'EOF'
units("mm")
NAME = "Hello"
W = 70 if len(NAME) < 8 else 90
tag = plaque(W, 26, t=3, border=2) | cut(cyl(7.5 + fit("magnet"), 1.2, z0=-0.01)) | color(0.93, 0.9, 0.82)
name = text3d(NAME, height=10, depth=1.2) | move(0, 0, 2.99) | color(0.83, 0.64, 0.22)
EOF
```

```text
NOTE: bambu slots: 1=#EDE6D1 (tag) 2=#D4A338 (name)
OK [58.08ms] parts=2 unit=mm
- name ok size=[33.48,10.03,1.2] at=[-16.47,-5.01,2.99] vol=158.618 g=2
- tag ok size=[70,26,4] at=[-35,-13,0] vol=5585.514
diff: +name (vol=158.618); +tag (vol=5585.514)
PRINT a1/pla: ok; note: 'name' and 'tag' overlap (print fused)
```

The note is expected here: the letters are set 0.01 mm into the plate. Put both parts in one `| group("tag")` to say the overlap is intended (and to keep them one object in `.bambu.3mf`).

Then save the script as `tag.sculpt` (`slice` reads a file, not stdin) and slice it with an installed slicer (OrcaSlicer, Bambu Studio or PrusaSlicer, run headless in a private data folder; Bambu Studio is skipped while its window is open) to get the print time and grams per colour:

```bash
codesculpt slice tag.sculpt                                   # or tag.bambu.3mf / x.stl
codesculpt slice --printer P1S --filament PETG --layer 0.16 --json tag.sculpt
```

| Need | Call |
|---|---|
| Everyday objects | `pot(h, d, neck=, belly=, wall=2)` (`wall=0` solid), `tray(w, d, h)`, `base, lid = lidbox(w, d, h, fit="slip")`, `plaque(w, d, t=, border=)`, `star(r, h)`, `rrect(w, d, r)` |
| Joints and fits | `pin, hole = peg(d, h)`, `tail, socket = dovetail(w, h, len)`, `snap_hook(w, t, len, bead)`, `magnet(d, h)` pocket, `teardrop(d, len)` support-free hole; `fit("press"\|"snug"\|"slip"\|"loose"\|"magnet"\|"hole")` = per-side clearance in mm from real FDM prints |
| Text | `text3d("Line 1\nLine 2", height=8, depth=1.2)` built-in rounded outline font (capital H = `height`), `font="x.ttf"`, `font="pixel"`; shaped scripts such as Devanagari: SVG + `outline()` |
| Drawings and photos | `outline("logo.svg", z0, z1, width=)`, `trace("drawing.png", 0, 3, width=80, stroke=2.4)` (PNG to outline), `heightmap("photo.png", width=, depth=1, base=1)` |
| Surface finish | `\| displace("knurl"\|"weave"\|"ribs"\|"dots"\|"brick"\|"tex.png", depth=, repeat=(u, v))` on the sides of round parts (`map=xy` for a flat top), `\| fillet(r)`, `\| fillet(top_rim, r)`, `\| chamfer(edges, w)` |
| Imported meshes | `load("scan.stl") \| repair()`, `polyhedron(points, faces)` |
| Multi-colour | `.bambu.3mf`: one file for Bambu Studio, OrcaSlicer, PrusaSlicer and Cura; one filament slot per colour in script order (`NOTE: bambu slots: ...`); `\| group("x")` joins parts into one multi-part object; `color_change(z, slot)` swaps filament at a height |
| Plates and batches | `copies(tile, 12)` prints a part or group 12 times; `arrange(printer="a1")` (or `bed=(w, d)`, `gap=5`) packs every object onto beds, spilling to plate 2, 3 ... (`.bambu.3mf` gets real Bambu/Orca plates); `part \| print(layer=0.12, infill=15, walls=3, ironing=true)` per-object slicer settings; `codesculpt slice` reports each plate, `--plate N` |
| Will it print | `--print [a1\|p1s/petg\|...]` (MCP `print:`) adds one `PRINT` line: overhangs, ceilings, bridges, thin walls, bed contact and fit, floating parts, gaps; fix with `\| lay_flat()` (best flat face at z=0), a 45° chamfer, or supports. Exit code stays 0: read the line |
| Slice | `codesculpt slice x.sculpt [--slicer orca] [--printer P1S] [--filament PETG] [--layer 0.16] [--out x.gcode.3mf] [--json]`: time, grams per slot, colour changes, flush, layers |
| Show it | `.html` single-file 3D viewer, `codesculpt view a.sculpt b.stl -o gallery.html`, `.studio.png` path-traced still (5-20 s; `--spp 16` for a draft) |
| Variants | `a if cond else b`, `< > <= >= == !=`, `and`/`or`/`not`, `xs[i]`, `a, b = [..]`, `len`, `sum` |

Cutters from `peg`, `magnet` and `dovetail` hang below z=0: move them to the face they cut. A pipe written as its own line after parts exist (`plate | cut(...)`) is an error with a `fix: plate = plate | cut(...)` line: assign the result back. Always give `text3d` a `height` in mm (the default is sized for metres).

---

## 4. Token-Efficient Agent Loop

1. **Spend Few Tokens**: run with `--terse` (CLI) or start the server as `codesculpt-mcp --terse` (or `CODESCULPT_TERSE=1`) so each healthy part reports one short line; reach for a recipe (`pot`, `lidbox`, `plaque`, `peg` ...) before hand-built booleans; ask for every file in one eval (`--out a.bambu.3mf --out a.html --out a.studio.png`, or MCP `out: [...]`). One parametric script with `a if cond else b` covers size and option variants.
2. **Batch Into 1 Turn With Fused `eval(out=[...])`**: Write the complete part or assembly parametrically and pass `out: ["preview.png", "assembly.glb", "blueprint.svg"]` (with `scene: true`, `view: "iso"|"quad"`) directly to `eval` to build, render, and export in a single tool call (`6.0 -> 1.0` median turns). Use persistent scalars, `def name(p1, p2=default) = expr` macros, `[expr for i in range(n)]` list comprehensions, `gear(...)`, `tan`/`atan`/`atan2`, and `%`/`floor`/`min`/`max`/`clamp`/`pow`/`rand(i, seed)` for grids and repeatable scatters. Prefix temporary helpers with `_` (`_tmp = ...`); use `del("name")` to remove stale parts.
3. **Verify Invariants, Contacts & Critique**: Check `WT=ok NM=0 B=0`, `size=[x,y,z]`, `vol`, and Euler genus `g` in the delta-first diff (on >2-part edits, unchanged healthy parts collapse to one line). Use `inspect({ part: "name" })` to drill into one part (-82% tokens) or `inspect({ lint: true })` / CLI `--critique` to detect floating shells, paper-thin walls, grazing gaps, and volumetric part interpenetration (0 extra tokens on clean builds).
4. **Skip Routine Checkpoints & Watch `sync:` Staleness**: `eval(strict=true)` auto-rolls back on any error or non-manifold result. Only call `tx(action="checkpoint", tag="v1")` before genuinely exploratory edits. If `sync: rev=rN render=rM(stale) export=rM(stale)` appears after an edit, re-export before finishing.
5. **Preview Multi-Part Assemblies Cleanly**: Render a `quad` (`Front / Right / Top / Iso`) or single (`iso`/`front`/`top`) studio preview via `eval(out=["preview.png"], scene=true, view="iso")` or `export(paths=["preview.png", "scene.glb"], scene=true)` in ~2.8 ms with zero GPU. `scene: true` renders all named scene parts together with their materials — do not boolean-merge a dummy assembly just to preview.

---

## 5. Zero-Syntax-Error Constrained Decoding (GBNF)

For local or self-hosted inference engines (`llama.cpp`, `vLLM`, `XGrammar`), export the formal GBNF grammar directly from the CLI or repo:

```bash
codesculpt spec --gbnf > codesculpt_pipe.gbnf
# or use grammar/codesculpt_pipe.gbnf directly
```

The grammar covers every call and pipe op (maker recipes, `fillet`, `chamfer`, `displace`, `repair` ...), `a if c else b`, comparisons, `and`/`or`/`not`, `xs[i]`, `a, b = ...` and string escapes.

---

## 6. Common Pitfalls & Best Practices

- **Line breaks:** a statement ends at the end of its line. A line that ends in an operator (`+ - * / // % < > <= >= == != = | and or not if else`) carries on to the next line, and line breaks inside `( )` and `[ ]` are free. Outside brackets, only a leading `|` continues a line; a line that starts with any other operator (`+ [3, 4]`) is an error, so end the line above with the operator or wrap the expression in parentheses.
- **Cutting through-holes cleanly:** Make cutting cylinders slightly taller than the target plate (e.g., `cyl(0.5, 1.0)` for a `0.4` thick plate) to avoid grazing coplanar caps.
- **Blending one form into another:** Add `fillet=r` to the boolean that joins them (`plate | add(boss, fillet=0.1)`); it rounds exactly the seam between the two operands, concave for `add`, convex for `cut`/`intersect`. `bevel(...)` is for a single solid's own edges.
- **Multi-hole patterns:** Pass `at=[(x1,y1,z1), ...]` or a list comprehension `at=[(r*cos(2*pi*i/n), r*sin(2*pi*i/n), 0) for i in range(n)]` in a single `| cut(...)` or `| add(...)` call—CodeSculpt automatically batches pairwise-disjoint booleans in one pass.
- **Meshing spur gears:** `gear(z, module=m, h=h, bore=...)` places tooth 0 on `+X`; position a mating gear at center distance `m * (z1 + z2) / 2` and rotate it around Z by `180 / z2` degrees when `z2` is even (`0` degrees when `z2` is odd).
- **Sharp revolved/mechanical subsurf:** Use `subsurf(1, crease=true)` if you want smooth curvature without shrinking sharp rims.
- **Multi-part scenes & translucency:** Always pass `--scene` (CLI) or `scene: true` (MCP) when exporting/rendering scripts with multiple named parts — never boolean-merge separate objects just to export them together (`--scene` supports `.glb`, `.blend`, `.obj`, `.3mf`, `.stl`, `.step`, `.png`, `.svg`). For steam, glass, water, or lamps, use `mat(..., color=(r,g,b[,a]), alpha=, transmission=, ior=, emissive=(r,g,b), emissive_strength=, double_sided=)` (colors are display sRGB and automatically converted to linear RGB in `.glb`).
- **Exporting for downstream tools:** Use `.glb` for web/Blender/Three.js (glTF 2.0 Y-up, sRGB→linear PBR materials + `alphaMode: "BLEND"` + `KHR_materials_transmission`/`emissive_strength` + LSCM UVs via `unwrap()`; pass `--scene` / `scene: true` for multi-part scenes), analytic B-Rep `.step` (watertight ISO 10303-21 AP214 solid lifting planes, cylinders, cones, spheres, and tori with exact intersection curves; supports multi-solid `--scene`), `.3mf`/`.stl` for 3D printing (model in mm? start the script with `units("mm")` so `.3mf`/`.step` declare millimetres; `.3mf` supports multi-object `--scene`; `.stl`/`.obj` have no unit field and keep model units; `.obj` supports multi-object `o <name>` `--scene`), `.svg` for dimensioned blueprints (supports `--scene` / `scene: true`), and `.blend` via Blender bridge.
