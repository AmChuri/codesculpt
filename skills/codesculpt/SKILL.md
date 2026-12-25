---
name: codesculpt
description: Code-first 3D modelling for LLM agents and makers with CodeSculpt (a pure-Rust headless engine): model, view, render and print watertight 3D models from short scripts. Use whenever a task involves 3D models to view or export (game assets, product mock-ups, rooms, mechanical parts, gears, enclosures, threads, lofts, booleans, .glb/.step/.obj, a one-file .html 3D viewer, .png previews, path-traced .studio.png stills, .svg blueprints) or 3D printing (pots, boxes with lids, plaques, joints, fits, text, SVG outlines, tracing a picture or drawing into a solid or stencil, image reliefs, textures, mesh repair, multi-colour Bambu Studio .bambu.3mf, batches of parts arranged on print plates).
---

# CodeSculpt — Headless 3D Modeling Skill

CodeSculpt is a pure-Rust headless 3D modelling engine for LLM agents and makers: model, view, render and print. It evaluates a compact declarative pipe language (`CodeSculpt-Pipe`) into strict, watertight polyhedral solid geometry in milliseconds with zero GPU required.

**Worked examples:** [`examples/gallery/`](https://github.com/AmChuri/codesculpt/tree/main/examples/gallery) holds 58 scripts of 6-15 lines each, one folder per kind of object: 28 models to view (`game-assets/`, `product/`, `architecture/`, `art/`, `mechanical/`, `scenes/`) and 30 things to print (`desk/`, `kitchen/`, `home/`, `workshop/`, `gadgets/`, `toys/`). Every script there evaluates with `--strict`; the print scripts are print-checked and sliced. Rendered: https://amchuri.github.io/codesculpt/gallery.html

## Maker workflow (3D printing, mm)

Recipes build whole printable parts in one call, resting on z=0 and centred. Full list: `codesculpt spec --topic maker` (MCP `inspect(topic="maker")`).

```python
units("mm")
BIG = true
W = 80 if BIG else 60                        # one script covers variants
base, lid = lidbox(W, 50, 30, fit="slip")    # box + plug lid, laid out side by side
tag = plaque(W, 24, t=3, border=2) | cut(magnet(15, 1) | rot(180, 0, 0)) | move(0, -60, 0) | color(0.93, 0.9, 0.82)
name = text3d("Hello", height=9, depth=1) | move(0, -60, 2.99) | color(0.83, 0.64, 0.22)
vase = pot(70, 50, neck=30) | displace("ribs", depth=0.7, repeat=(24, 1)) | move(-90, 0, 0)
```
```bash
codesculpt eval --strict --terse --scene --print --out x.bambu.3mf --out x.html --out x.studio.png x.sculpt
codesculpt slice x.sculpt            # print time, grams per colour (OrcaSlicer/Bambu/Prusa, headless)
```
One run checks every part, prints one line per healthy part (`--terse`), adds one `PRINT a1/pla: ok|issues` line (`--print p1s/petg` for others; fix overhangs with `| lay_flat()` or chamfers), and writes a multi-colour project for Bambu Studio / OrcaSlicer / PrusaSlicer (one filament per colour), a self-contained 3D viewer page and a path-traced still (5-20 s; `--spp 16` for a quick draft). Leave out `.studio.png` while iterating. MCP: `eval(code, scene=true, print="a1", out=["x.bambu.3mf", "x.html"])`, with the server started as `codesculpt-mcp --terse`.

- **Parts:** `pot(h, d, neck=, belly=, wall=2)` (`wall=0` solid), `tray(w, d, h, wall=2, r=4)`, `base, lid = lidbox(w, d, h, fit=)`, `plaque(w, d, t=2.4, border=0)`, `star(r, h, points=5)`, `rrect(w, d, r)` (points for `extrude2d`), `polyhedron(points, faces)`.
- **Joints:** `pin, hole = peg(d, h)`, `tail, socket = dovetail(w, h, len)`, `snap_hook(6, 1.2, 8, 0.5)` (w, t, len, bead), `magnet(d, h)` pocket, `teardrop(d, len)` support-free horizontal hole. Cutters hang below z=0: move them to the face they cut (`rot(180, 0, 0)` for a pocket under the part).
- **Fits:** `fit("press"|"snug"|"slip"|"loose"|"magnet"|"hole")` = per-side clearance in mm measured on FDM prints; add it to a radius: `cyl(7.5 + fit("magnet"), 1.2)`.
- **Text:** `text3d("Line 1\nLine 2", height=8, depth=1.2)` uses a built-in rounded outline font (capital H = height; default 10 mm in mm scenes). `font="x.ttf"` for any TrueType font, `font="pixel"` for the old block font. Devanagari and other shaped scripts: export SVG, use `outline()`.
- **Drawings and photos:** `outline("logo.svg", z0, z1, width=)` extrudes SVG shapes; `heightmap("img.png", width=, depth=1, base=1)` makes a relief (bright = high); `trace("drawing.png", 0, 3, width=80)` extrudes the dark shapes of a PNG drawing, logo or cut-out photo (`stroke=2.4` evens out pen lines into a stencil, `invert=true` traces light shapes).
- **Lithophane:** `lithophane("photo.png", width=100)` makes a backlit photo panel (dark = 3 mm thick, bright = 0.8 mm) standing on its own foot; `shape="curved"` bends it, `shape="cylinder", d=70` closes it into a lamp shade. Print upright, `| print(layer=0.12, infill=100)`, white PLA.
- **Text on curved parts:** `cup | emboss("ADA", height=10)` wraps raised text round a cylinder, cone or vase side (`at=(deg, z)`, 90 = the +x side); `on="front"|"top"|...` projects it onto other faces; `| deboss(...)` cuts it in (0.6 mm by default).
- **Finish:** `| displace("knurl"|"weave"|"ribs"|"dots"|"brick"|"tex.png", depth=, repeat=(u, v))` textures the sides of round parts; `map=xy` textures the top face instead. `| fillet(r)` rounds every edge (boxes) or the vertical edges and both rims (cylinders, extruded outlines); `fillet(top_rim, r)` picks edges; `| chamfer(w)`.
- **Imported meshes:** `load("scan.stl") | repair()` welds, fixes winding, fills holes and reports what it changed.
- **From Blender:** `codesculpt from-blender model.blend -o model.sculpt` turns a `.blend` into a script (primitives + Boolean/Bevel/Solidify/Array/Mirror as code, other objects as `.glb` assets), checked part by part against Blender; `load_scene("model.blend")` reads it directly. Needs a local Blender.
- **Colour printing:** each colour gets a filament slot; parts in the same `| group("x")` become one multi-part object (inlays); `color_change(z, slot)` swaps filament at that height. One nozzle, colours by height for the whole print: `layer_colors([(0, "white"), (3.2, "red"), (6, "black")])` (snaps to layer tops; written as slicer filament changes).
- **Too big for the bed:** `split_for_bed(big, printer="a1")` cuts a part into numbered pieces that fit, with dowel holes (`clearance="slip"`) and a `big_pin` part, arranged on plates.
- **Batches and plates:** `copies(tile, 12)` prints a part (or group) 12 times; `arrange(printer="a1")` packs every object onto beds and spills to plate 2, 3 ... (real plates in `.bambu.3mf`); `lid = lid | print(layer=0.12, ironing=true)` gives one object its own slicer settings.
- **Several models in one viewer page:** `codesculpt view a.sculpt b.stl -o models.html`.
- **Shots (stills, previews, `.glb`):** `camera("hero")`, `lights("product")` and `world("white")` set the camera, a light rig sized to the parts and the background in three lines; `.studio.png`, the `.png` preview and `.glb`/`.html` use them. One light: `light("area"|"point"|"spot"|"sun", at=, power=)` (only the kind is needed); an HDRI: `world(hdri="studio.hdr")` (Radiance `.hdr`; free CC0 maps at Poly Haven). Re-running replaces them, never doubles them; a named `--view` wins over the camera.
- **Customizable models:** `w = param("width", 60, min=40, max=120, step=1, label="Width (mm)")` returns the default, or the value given with `--set width=80` (CLI, repeatable) or MCP `eval(code, params={"width": 80})`; also `param("style", "round", choices=["round", "square"])`, `param("hollow", true)` and text `param("name", "ADA")`; `group="Size"` sorts the controls. Out-of-range numbers clamp with a `WARN`. The result lists them in one `params:` line. `--out x.html` of such a script is a customizer page (npm `codesculpt` / `codesculpt-mcp`, or native built with `--features customizer`): a slider or field per param, live updates in the browser, STL/3MF/Bambu downloads and share links (`x.html#p.width=80`).

## Cross-engine goal planner

For a standalone CAD operation, use CodeSculpt directly or define a CodeSculpt product. For cross-engine work, request named outputs through `achieve`; a render can consume the CodeSculpt mesh directly. [Goal planner guide](https://github.com/AmChuri/codesculpt/blob/main/examples/goal-planner/README.md)

## 1. Choose Your Interface

### Option A — MCP Server (preferred for iterative modeling)
Connect `codesculpt-mcp` (native binary) or `npx -y -p codesculpt codesculpt-mcp` (zero-install WASM via npm):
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
Exposed tools (4 tools, ~1,480 `o200k` tokens total, Native = WASM parity; optional `--log <path>` JSONL session journal):
- `eval` — Run transactional `CodeSculpt-Pipe` code (`strict: true` auto-rolls back any non-manifold result) and return a delta-first spatial diff (`WT`, `NM`, `g`, `vol`, `bbox`, `size`, tags; collapses unchanged healthy parts on >2-part edits and reports `sync:` staleness when prior renders/exports are outdated). Pass `out: ["preview.png", "scene.glb"]` (plus `scene`, `size`, `view`) to build, render, and export in **1 turn**.
- `inspect` — Read scene invariants without mutating state, drill into one part (`part: "name"`), run deterministic craftsmanship lint + pairwise contact graph (`lint: true`), or load domain specs (`topic: "maker"|"deform"|"curves"|"uv"|"remesh"|"scene"`).
- `tx` — Instant copy-on-write state control: `checkpoint`, `rollback`, `undo`, `reset`.
- `export` — Export to `.glb`, `.step`, `.3mf`, `.bambu.3mf`, `.stl`, `.obj`, `.ply`, `.off`, `.amf`, `.x3d`, `.dae`, `.usda`/`.usdz`, `.html` viewer, `.svg`, `.png` (~2.8 ms preview), `.studio.png` (path-traced still), or `.blend` (via local Blender bridge); supports `paths: [...]` batching, `scene: true` multi-part export/render, and `view: "quad|front|back|right|left|top|iso|camera"` (default: the script's `camera()` if any).

### Viewers (one file, no server)
- `codesculpt eval --scene --out model.html script.sculpt` (or MCP `export(path="model.html", scene=true)`) writes a self-contained 3D viewer page.
- `codesculpt view -o gallery.html a.sculpt b.stl c.glb --open` builds a gallery of several models.
- URL options for screenshots/embedding: `model.html#view=top&theme=dark&edges=1&explode=0.5&panel=0`.

### Option B — CLI (single-shot Unix pipes)
Use either the compiled native binary (`codesculpt`) or the cross-platform npm CLI (`npx -y codesculpt`):
```bash
codesculpt spec                                       # Print ~970-token core language reference
codesculpt spec --topic maker                         # Load a topic: maker | deform | curves | uv | remesh | scene
codesculpt spec --gbnf                                # Print GBNF grammar for constrained decoding
codesculpt lint --json script.sculpt                   # Deterministic Layer A lint + contact graph

# Multi-part export/render: ALWAYS pass --scene to include ALL named parts!
# (Omitting --scene exports ONLY the last-modified part.)
# --out (repeatable, one path each): .glb .blend .obj .3mf .bambu.3mf .stl .step .html .studio.png
# --terse: one short line per healthy part
# --render: --view quad|front|back|right|left|top|iso|camera (default: the script's camera(), else quad)
# Clips (native CLI/MCP): --render x.gif (or .studio.gif, .y4m, .png = x_0000.png...) after animate() or with --turntable
codesculpt eval --strict --terse --critique --scene \
  --out scene.glb --out scene.html \
  --render preview.png \
  --draw blueprint.svg <<'EOF'
...CodeSculpt-Pipe script...
EOF
```

---

## 2. Token-Efficient Modeling Workflow

Minimize round-trips and output tokens by treating `CodeSculpt-Pipe` as a parametric script rather than stepping one primitive per turn:

1. **Batch the whole part or assembly into 1–2 `eval` calls.** Define shared parameters as scalars (which persist across MCP `eval` calls), reuse geometry with `def name(p1, p2=default) = expr` macros and `[expr for i in range(n)]` comprehensions, and prefix temporary cutters/helpers with `_` (`_tmp = ...`) so they stay local and never pollute `scene.parts` or `scene: true` exports.
2. **Set coordinates (Z-up) and unit upfront.** Numbers default to meters; for mm/in parts, start with `units("mm")` (or `codesculpt eval --unit mm`) so `.3mf`/`.step` open at the right size (`.glb` scales to metres; `.stl`/`.obj` keep model units). Primitives center at `(0, 0, 0)` unless placed with `at=(x,y,z)` or `z0=Z` (`z0=` overrides Z if both are given).
3. **Skip routine checkpoints.** `eval` with `strict: true` (default) already auto-rolls back on any error or watertightness failure (`WT!=ok`, `NM>0`). Only call `tx(action="checkpoint", tag="...")` before genuinely risky or exploratory edits you may want to discard even if they succeed.
4. **State requirements with `expect()`; the run checks them.** End the script with lines such as `expect(lid, fits=base, clearance="slip")`, `expect(case, size=(80, 60, 40), min_wall=1.6, on_bed=true)` and `expect(printable="a1")`. All passing gives one `EXPECT: 5/5 ok` line; each failure gives `EXPECT FAIL line N: <measured>, want <wanted>; <fix>`. Apply the fix and rerun, with no separate query turn. Check fits while the parts are assembled (`lidbox(..., print=false)`). `--strict-expect` (CLI) or `strict_expect: true` (MCP) turns a failure into an error with rollback.
5. **Verify from the returned diff, then preview once.** Check `WT=ok NM=0`, `bbox`/`size`, `vol`, `genus`, and geometric queries (`clearance(a, b)`, `section(part, z)`) directly in the `eval` output. Preview the full assembly with `export({ path: "preview.png", scene: true })` (MCP) or `codesculpt eval --scene --render preview.png ...` (CLI) — **never boolean-merge (`add`) separate scene parts just to export or preview them together**; `--scene` / `scene: true` exports all named parts with their materials intact.
6. **Clean up & export.** Remove unwanted parts with `del("name")`, then export with `--scene` (CLI) or `scene: true` (MCP) for multi-part assemblies (`.glb`, `.blend`, `.obj`, `.3mf`, `.stl`, `.step`, `.png`, `.svg`). Without `--scene` / `scene: true`, only the last-modified part exports (a scene of only `inst()` instances exports all of them).

---

## 3. CodeSculpt-Pipe Language Reference

- **Syntax:** `name = expr | op | op`. A statement ends at the end of its line, except: a line that ends in an operator (`+ - * / // % < > <= >= == != = | and or not if else`) carries on to the next line; line breaks inside `( )` and `[ ]` are free; outside brackets, only a leading `|` continues a line. A line that starts with any other operator is an error, not a continuation.
- **Comments** start with `#` and run to the end of the line; a line that starts with `//` is a comment too. Elsewhere `//` is floor division. Block comments (`/* */`) are unsupported.
- **Parametric helpers:**
  - Persistent scalars across MCP `eval` calls (`m = 2.0`, `h = 8.0`; rolled back by `tx`).
  - Macros: `def name(p1, p2=default) = expr`
  - List comprehensions: `[expr for i in range(n)]` (`range(stop)`, `range(start, stop)`, `range(start, stop, step)`), over any list `[expr for p in pts]`, nested `[(x, y, 0) for x in range(4) for y in range(4)]`, unpacking `[(x, 0, z) for (x, z) in pairs]`.
  - A list of meshes acts as its boolean union wherever a mesh is expected: `[cyl(0.1, 1, at=(i, 0, 0)) for i in range(5)] | flat()`, `union([a, b, c])`, `plate | cut(_holes)` with `_holes` a list of different cutters.
  - A mesh list assigned to a name (`posts = [...]`) is a variable, not a part: it is not exported and gets a `WARN`. Use `posts = union([...])` (or `[...] | flat()`) for one part, or `_posts` for a helper.
  - With three placements in `inst(_part, at=..., scale=...)`, use `scale=[(1,2,3)]` for one shared XYZ scale or `scale=[(1,1,1),(2,2,2),(3,3,3)]` for three different sizes. A flat triple of unequal numbers is ambiguous.
  - Local mesh helpers: `_tmp = ...` stays local to the script and is excluded from `scene.parts` and `scene: true` exports.
  - Delete named part: `del("name")`.
  - Variants and lists: `a if cond else b` (only the chosen branch is built; chains), `< > <= >= == !=`, `and`/`or`/`not`, `xs[i]` (`xs[-1]` is the last), `a, b = [x, y]` or `a, b = lidbox(...)`, `[..] + [..]` and `"a" + "b"` join, `len(xs)`, `sum(xs)`, string escapes `\n \t`, `assert clearance(lid, base) >= 0.25, "lid fit"` (fails the run).
- **Animation:** one bare `animate()` line (48 frames at 24 fps; `frames=`, `fps=`, `seconds=`, `turntable=true`) re-runs the script per frame with `t` (seconds), `frame`, `frames`, `fps`. Helpers: `lerp(a, b, x)`, `ease(x)`, `pingpong(x)`, `wave(period)`. Spin `| rot(0, 0, 180 * t)`, bounce `| move(0, 0, 30 * abs(wave()))`, swing `| rot(-110 * ease(pingpong(t)), 0, 0)`. Write it with `--scene --render clip.gif` (CLI; `--frames N --fps F --turntable` win) or MCP `eval(code, scene=true, out=["clip.gif"])`: frame 0's diff plus one `ANIM: 48 frames @ 24 fps (2.0 s) -> clip.gif 110 KB in 0.3 s` line. Model exports hold frame 0; the npm CLI renders frame 0 only.
- **Math:** `+ - * / // % sqrt sin cos tan asin acos atan atan2 abs pi floor ceil round min max clamp pow rand(i, seed=0)`; `%` is floored as in Python (`-1 % 3` is `2`) and `rand` is a seeded hash in `[0, 1)` of whole numbers (loop index, literal seed), so `at=[(i % 3, floor(i / 3), 0) for i in range(12)]` is a grid and `at=[(rand(i, 1), rand(i, 2), 0) for i in range(n)]` a repeatable scatter.
- **Common primitive kwargs:** `at=(x,y,z)` or `at=[(x,y,z), ...]` (batch), `z0=Z`, `rot=(rx,ry,rz)`.

### Primitives
| Primitive | Notes |
|---|---|
| `box(sx, sy, sz, at=, z0=)` | Axis-aligned box |
| `cyl(r, h, segs=32, axis=x\|y\|z, at=, z0=)` | Cylinder (`axis=x`, `y`, or `z` unquoted, default `z`; `segs=6` gives hex vertices at `k*60°`) |
| `cone(r0, r1, h)` | Frustum / cone |
| `sphere(r, segs=32, rings=)` | UV sphere (`rings` = latitude bands, default `max(segs/2, 12)`; set both low for a faceted ball) |
| `icosphere(r, subdiv=1)` | Icosphere: near-equal triangles with no poles, `20 * 4^subdiv` faces (subdiv 0..5; the shape Blender calls Ico Sphere) |
| `torus(R, r, segs=32, rings=)` | Major radius `R`, tube radius `r` (`segs` around the ring, `rings` around the tube, default `max(segs/2, 12)`; `segs=6, rings=4` is a low-poly ring) |
| `pipe(ro, ri, h)` | Hollow cylindrical tube (`segs=32`, 3..128) |
| `gear(teeth, module=1.0, h=1.0, pressure_angle=20, bore=0)` | Involute spur gear, `bore` = shaft hole radius (tooth 0 on `+X`; mesh pair at center distance `m*(z1+z2)/2` with gear 2 rotated `180/z2` deg if `z2` is even, `0` deg if `z2` is odd) |
| `extrude2d([(x,y), ...], z0, z1, holes=)` | Extrude closed 2D polygon with optional inner holes |
| `revolve([(r,z), ...], segs=32)` | Lathe profile around Z (auto-closes at `r=0`; `segs` 3..128, so `segs=5` is a five-sided solid); `revolve(spline([(r,z), ...]))` for a smooth profile (passes through the end points only; `spline(..., interp=true)` through every point) |
| `loft([(z, [(x,y), ...]), ...], segs=24)` | Multi-section smooth loft (`segs` 8..128; warns if clamped) |
| `thread(r0, r1, pitch, turns)` | Watertight helical screw thread |
| `arc_tube(center=(x,y,z), rx=, rz=, start=-90, end=90, r=0.08)` | Curved handle / arc sweep |
| `tube([(x,y,z), ...], r=0.08)` | Polyline pipe sweep |
| `sheet([[(x,y,z), ...], ...], t=0.02)` | Thickened surface through a grid of points (cloth, canopy, curved panel) |
| `text3d("TEXT", height=, depth=, font=)` | Built-in rounded outline font (`\n` for lines, capital H = `height`); `font="x.ttf"` any TrueType, `font="pixel"` block font (capitals only) |
| `load("path.glb\|obj\|stl\|3mf", yup=, plate=)` | Import an existing `.glb`, `.obj`, `.stl` or `.3mf` mesh (or uploaded asset key in `codesculpt-server`); `plate=N` reads one plate of a slicer project; `yup=true` stands a Y-up `.obj` from Blender or three.js on Z (`obj_up("y")` writes `.obj` Y-up for them) |
| `outline("file.svg", z0, z1, scale=1, width=, height=, center=true, tol=)` | Extrude the filled shapes of an SVG (`path` incl. curves/arcs, `polygon`, `rect`, `circle`, `ellipse`, `transform=`); holes from winding or nesting; overlapping shapes are unioned; y flipped so it reads as drawn. `width=`/`height=` fit the drawing; `tol` = curve flattening (default 0.02 mm). Good for traced outlines and shaped text (any script) exported as SVG |

### Operations & Selectors
- **Booleans:** `add(b, at=)`, `cut(b, at=)`, `intersect(b)` — `at=[...]` runs fast batch CSG.
  - `fillet=r` on any boolean rounds the seam where the two solids meet: `plate | add(boss, fillet=0.1)` blends the boss into the plate, `| cut(cyl(0.5, 1), fillet=0.05)` rounds the rim of the hole. `segs=6` sets the smoothness (`segs=1` is a chamfer). The seam must be a simple closed loop, and an over-large radius is an error.
- **Features:**
  - `bevel(edges, w, segs=1)` — semantic selectors: `vertical`, `top_rim`, `bottom_rim`, `outer_rim`, `sharp`, `all` (never guess integer edge indices). `fillet(edges, r)` / `chamfer(edges, w)` are the rounded and flat forms; with no selector they take every edge.
  - `displace("knurl"|"weave"|"ribs"|"dots"|"brick"|"tex.png", depth=, repeat=(u, v), map=cyl|xy|box, where=sides|top|bottom|all)` — surface texture (xy defaults to the top). `repair()` — fix an imported mesh.
  - `shell(t, open_top=true)` — hollow solid with wall thickness `t`.
  - `subsurf(levels=1, crease=false)` — Catmull-Clark subdivision (`crease=true` preserves sharp rims).
  - `extrude(faces, d)` | `inset(faces, amt, depth=0)` — face selectors: `top`, `bottom`, `sides`, `all`. `inset` treats a flat cap that a `cut` split into triangles as one face: one border along its edge and round its holes.
  - `mirror(x|y|z)` | `pattern_linear(n, step=(dx,dy,dz))` / `array(n, step=)` | `pattern_radial(n, r=, axis=z)` / `radial(n, r=, axis=z)` | `decimate(ratio=0.5, faces=)` (QEM LOD reduction preserving watertightness)
- **Transforms & Relational Placement:**
  - `move(x, y, z)` | `rot(rx, ry, rz)` (degrees) | `scale(sx, sy, sz)`
  - `on(base)` (rests cleanly on top of `base`) | `align(x|y|z, min|center|max, val)` | `align_z0(z)`
- **Materials, State & Spatial Queries:**
  - `mat("name", color=(r,g,b[,a]), metallic=0.0, roughness=0.5, alpha=1.0, emissive=(r,g,b), emissive_strength=1.0, transmission=0.0, ior=1.5, double_sided=false, faces=)` | `color(r,g,b[,a], alpha=)`
    - Photo textures: `mat("oak", map="oak.jpg")` is enough (box projection on every face, tile size from the part). `maps="oak"` picks up a downloaded set (`oak_color`/`_rough`/`_normal`/`_bump`, JPEG or PNG). Also `rough_map=`, `bump_map=`, `normal_map=`, `bump=1` (relief from brightness), `tile=` (mm per repeat), `project="uv"` (after `unwrap()`). Drawn in `.studio.png`, `.png` and `.glb`; other outputs get the picture's mean colour.
    - `mat("wood")` creates a default grey material. Repeat the original arguments to reuse its appearance. CodeSculpt warns if both definitions remain on scene faces.
    - Two definitions under one name keep that name on export (valid glTF, but Blender renames the second `name.001`). For a colour palette, pass or build a distinct name per colour: `def book(c, n) = box(1,1,1) | mat("book_" + n, color=c)` — `+` joins strings and numbers (`"tile_" + i` → `tile_0`).
    - Colors are display **sRGB** (`0..1`) and automatically converted to linear RGB in glTF `.glb` export (matching CodeSculpt's PNG preview).
    - Channels are `0..1`, not 0-255: orange is `(1, 0.5, 0)` (divide 0-255 values by 255). Out-of-range values are clamped with a `WARN`.
    - Use `alpha=0.25` (or `opacity=0.25` / 4-tuple `color=(1,1,1,0.25)`) for translucent steam/smoke/tinted glass (`alphaMode: "BLEND"` in `.glb`), `transmission=0.85, ior=1.33` for refractive water/glass (`KHR_materials_transmission`), and `emissive=(1.0, 0.78, 0.45), emissive_strength=2.0` for glowing lamps/shoji/screens.
  - `del("name")` — remove a named part from the scene.
  - `section(part, z)` — returns 2D cross-section loop count & area at plane `Z`.
  - `clearance(a, b)` — returns exact minimum 3D distance between parts `a` and `b`.
  - `expect(part, key=value, ...)` — requirements checked in the same run, one line per result. Keys: `size min_size max_size tol fits clearance axis touches no_overlap min_wall volume mass density watertight bodies on_bed centered holes hole printable`.
- **Advanced Topics (load via `codesculpt spec --topic <name>` or MCP `inspect({ topic })`):**
  - `maker`: `pot`, `tray`, `lidbox`, `plaque`, `star`, `rrect`, `teardrop`, `peg`, `dovetail`, `snap_hook`, `magnet`, `fit`, `outline`, `heightmap`, `trace`, `polyhedron`, `displace`, `lay_flat`, `copies`, `arrange`, `print`, `.bambu.3mf`, `.html`, `.studio.png`
  - `deform`: `solidify(t, offset=-1.0, open_top=false)`, `deform("bend"|"twist"|"taper"|"curve"|"lattice", ...)`
  - `curves`: `bezier([...])`, `nurbs([...])`, `sweep(profile2d, path3d, scale_end=, twist=)`
  - `sketch`: `rect2d(60, 40) | fillet2d(6) | cut2d(circle2d(5))` 2D profiles (booleans, `offset2d`, `fillet2d`, `chamfer2d`) for `extrude2d`/`revolve`/`loft`/`sweep`; `smooth_add(b, r)` blends
  - `uv`: `smooth(angle=35)`, `flat()`, `unwrap()`, `vcolor()` (`COLOR_0`), `decimate(ratio=)`
  - `remesh`: `remesh(voxel_size=)`, `bisect(normal=, offset=)`
  - `scene`: `camera("hero")`, `light("area")`, `lights("studio")`, `world("sky"|hdri="x.hdr")` (the shot), `group("a/b")` parent nodes, `inst(proto, at=[...])` copies sharing one mesh (scatter with it, not `add`), `pivot("base")`, multi-part `--scene` / `scene: true` exports across `.glb`, `.blend`, `.obj`, `.3mf`, `.stl`, `.step`, `.png`, `.svg`

---

## 4. Verified Recipes

### Meshing Spur Gears (Single-Call Parametric Assembly)
```codesculpt
units("mm")
m = 2.0
z1 = 12
z2 = 24
h = 8.0
cd = m * (z1 + z2) / 2

def ring(n, r, z=0) = [(r * cos(2 * pi * i / n), r * sin(2 * pi * i / n), z) for i in range(n)]

_hole = cyl(2.5, h + 4)
pinion = gear(z1, module=m, h=h, bore=3, z0=0)
  | mat("steel", color=(0.62, 0.68, 0.76), metallic=0.9, roughness=0.25)
wheel = gear(z2, module=m, h=h, bore=4, z0=0)
  | cut(_hole, at=ring(6, 13, h / 2))
  | rot(0, 0, 180 / z2)
  | move(cd, 0, 0)
  | mat("brass", color=(0.82, 0.66, 0.28), metallic=0.88, roughness=0.28)
```
Then render/export both gears together in one call — MCP: `export({ paths: ["gears.png", "gears.glb"], scene: true })`, or CLI: `codesculpt eval --scene --out gears.glb --render gears.png gears.sculpt`. `_hole` stays local and does not appear in the exported scene.

### Brushed-Steel 5-Hole Mounting Flange
```codesculpt
flange = box(4, 2, 0.4)
  | mat("brushed_steel", color=(0.55, 0.68, 0.85), metallic=0.9, roughness=0.25)
  | cut(cyl(0.5, 1.0))
  | cut(cyl(0.25, 1.0), at=[(-1.4,-0.5,0), (-1.4,0.5,0), (1.4,-0.5,0), (1.4,0.5,0)])
section(flange, 0.0)
```

### Beveled Hollow Enclosure
```codesculpt
enclosure = box(3.0, 2.0, 1.0, z0=0)
  | bevel(vertical, 0.2, segs=3)
  | shell(0.15, open_top=true)
  | mat("anodized_teal", color=(0.18, 0.56, 0.60), metallic=0.7, roughness=0.35)
```

### Helical Threaded Hex Bolt
```codesculpt
_head = cyl(0.7, 0.4, segs=6, z0=0)
_shank = thread(0.32, 0.42, 0.16, 6) | align_z0(0.38)
bolt = _head | add(_shank)
  | mat("titanium", color=(0.74, 0.78, 0.84), metallic=0.92, roughness=0.22)
```

### Ceramic Mug (Shell + Arc Handle)
```codesculpt
_body = cyl(0.5, 1.0, segs=32, z0=0) | shell(0.08, open_top=true)
_handle = arc_tube(center=(0.48, 0, 0.5), rx=0.26, rz=0.28, start=-85, end=85, r=0.065)
mug = _body | add(_handle)
  | mat("terracotta", color=(0.72, 0.36, 0.24), metallic=0.0, roughness=0.72)
```

---

## 5. Troubleshooting & Best Practices

- **Through-cuts:** Always make cutting cylinders/boxes taller than the target solid (e.g., cut a `0.4`-thick plate with a `1.0`-tall cylinder) to avoid grazing coplanar ambiguity.
- **Overlapping joins:** When joining two solids with `add()` (like a bolt head + thread or mug body + handle), overlap them slightly (`0.02` units) rather than kissing at an exact zero-thickness plane.
- **Bevel order:** Apply `bevel(vertical, w)` *before* `shell(t)` when hollowing an enclosure so inner and outer walls stay clean and uniform.
- **Batch multi-hole cuts:** Pass a coordinate list (or comprehension `[... for i in range(n)]`) to `cut(cyl(r, h), at=...)` instead of chaining separate `cut()` calls — it is faster and produces cleaner topology.
- **Keep scenes clean:** Prefix intermediate meshes with `_` (`_cut`, `_body`) so only final parts enter `scene.parts`, or remove stale parts with `del("name")`.
- **3D-print readiness:** Decide `render-only` vs. `print` upfront—for printable parts, start with `units("mm")`, use higher segment counts (`segs=64`) on measured bores/cylinders, and model functional mating faces/holes before aesthetic bevels.
- **Strict verification:** Never deliver a mesh that fails `--strict` (`WT=ok NM=0`). `eval(strict=true)` auto-rolls back failures cleanly; use `tx(action="undo")` if a valid edit needs reverting.
