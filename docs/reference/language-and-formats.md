# Language, units, and formats reference

Authoritative specification for CodeSculpt's two modeling dialects, semantic selectors, progressive topic extensions, unit system, and import/export formats (`v0.7.0`). For the exact live compiled prompt text, run `codesculpt spec` or `npx codesculpt spec`.

## Coordinate system and evaluation rules

- **Axes**: Right-handed Z-up internally. `glTF` (`.glb`) export automatically converts to Y-up (`[x, z, -y]`). `.obj` is written Z-up unless `obj_up("y")` (or the native CLI's `--obj-up y`) asks for Y-up, and read Z-up unless `load(..., yup=true)` or the file's `# up: Y` comment says otherwise. `.stl` and `.3mf` are always Z-up.
- **Default unit**: `1.0` equals one meter (`Unit::Meter`) unless overridden by `units("...")`, `--unit`, JS `{ unit }`, or HTTP `unit`.
- **Export target**: The last assigned or modified part exports by default unless a specific `part` or multi-part `scene` export/render (`scene: true` / `--scene` for `.glb`, `.blend`, `.obj`, `.3mf`, `.bambu.3mf`, `.stl`, `.step`, `.ply`, `.off`, `.amf`, `.x3d`, `.dae`, `.usda`, `.usdz`, `.html`, `.png`, `.studio.png`, or `.svg`) is requested.
- **Variables & scope**: Scalar variables persist across stateful `eval` calls (such as MCP sessions) and roll back with `tx`. Mesh variables prefixed with `_` (for example `_tmp = ...`) stay local to the script and do not pollute `scene.parts` or `scene: true` exports. Use `del("name")` to delete a named part from `scene.parts`. A list of meshes assigned to a name (`posts = [...]`) is a variable, not a part, and is not exported; a `WARN` says so unless the name starts with `_`. Use `posts = union([...])` or `posts = [...] | flat()` for one part.
- **Comments** start with `#` and run to the end of the line in both dialects. Put one on its own line or after a statement such as `base = box(4, 2, 0.4)  # plate`. CodeSculpt-Pipe keeps a quoted `#` as text, also treats a line that starts with `//` as a comment, uses `//` elsewhere for floor division and rejects `/* */` comments.
- **Undo and rollback** apply to the session. A successful edit creates one undo step for the entire `eval_script` call. Read-only queries and checkpoints leave the undo stack unchanged. If a statement fails or violates strict invariants, CodeSculpt restores the previous geometry, scalar variables, units and history. To return to a point within a script, use `checkpoint("x")` before editing and `rollback("x")` to restore it. In Compact, use `ckpt x` and `rb x`.
- **Error fixes**: When a `CodeSculpt-Pipe` script fails, the error ends with `; fix: <corrected line>`. Several fixed lines appear as `; fix line N: ...`, and an error that still remains further down appears as `; next: ...`. Fixes cover common foreign idioms, such as method chaining (`box(...).cut(...)`), mesh `+`/`-`, OpenSCAD `cube`/`difference`/`$fn`/`center=true`/vector arguments, `fillet`/`chamfer`, named colours, and misspelt names or keywords. A fix is shown only if the patched script evaluates past that line on a scratch copy of the scene, so the grammar is unchanged and working scripts behave as before. When nothing verifies, the error may end with `; hint: ...` instead.

## Dialects

| Dialect | CLI `--dialect` values | Structure | Formal grammar |
| --- | --- | --- | --- |
| `CodeSculpt-Pipe` (default) | `pipe`, `codesculpt-pipe`, `a`, `default` | Expression pipeline: `name = prim \| op \| op` with multi-line `\|` (see [Line breaks](#line-breaks)), macros (`def name(p1, p2=default) = expr`), list comprehensions (`[expr for i in range(n)]`, 1/2/3-arg `range`, `if cond` filters), [function values](#function-values) for `fn=` (`(p, n) -> expr`), arithmetic (`+ - * / % sqrt sin cos tan asin acos atan atan2 abs exp log hypot sign deg rad floor ceil round min max clamp pow rand len sum linspace pi`, slices `xs[a:b:c]`, see [Expression maths](#expression-maths)), keyword arguments, and coordinate lists `at=[(x,y,z), ...]`. | `grammar/codesculpt_pipe.gbnf` (`spec --gbnf`) |
| `CodeSculpt-DSL` (compact) | `compact`, `dsl`, `codesculpt-dsl`, `b` | Line-oriented imperative statements (`new`, `add`, `sub`, `int`, `bev`, `shl`, `ext`, `ins`, `subdiv`, `mov`, `rot`, `scl`, `z0`, `mir`, `del`, `ckpt`, `rb`, `undo`, `units`). | Built-in EBNF (`spec --dialect compact`) |

## Line breaks

A statement ends at the end of its line, except in four cases:

- A line that starts with `|` carries on the pipe of the line above.
- Inside `( )` and `[ ]`, line breaks are free.
- A line that ends in an operator (`+ - * / // % < > <= >= == != = | and or not if else`) carries on to the next line.
- A line that ends in `\` carries on to the next line.

Scripts may use LF or Windows CRLF line endings; both read the same, including `\` continuations, strings that span lines, and the line numbers in errors.

Any other line that starts with an operator is an error. `xs = [1, 2]` followed by `   + [3, 4]` would otherwise be a statement of its own whose value is thrown away, so the error names the line above and the fix: end it with the operator (`xs = [1, 2] +`), or wrap the whole expression in parentheses.

```text
_xs = [1, 2] +
      [3, 4]
_ys = ([1, 2]
       + [3, 4])
```

## Run limits

A script runs under limits that stop a runaway loop in the playground or on a server:

| Limit | Per run | Restructure |
| --- | --- | --- |
| `def` calls inside one another | 16 | Build repeated values with a list comprehension, not recursion. |
| `def` calls | 1,000,000 | Call a `def` once per row (`def row(y) = [(x, y, h) for x in range(n)]`) or write the expression inline. |
| Items in one `range()` or list a comprehension walks | 2,048 | Use a coarser grid or `array()`/`radial()`/`inst()`. |
| Comprehension steps, all comprehensions together | 1,000,000 | Use a coarser grid or `array()`/`radial()`/`inst()`. |
| Evaluation work (tokens stepped through, plus 16 per `def` call) | 50,000,000 (about 5 s) | Fewer or coarser points, shorter `def` bodies. |

A 200 x 200 terrain grid built through two `def`s takes 80,000 calls and about 3,000,000 units of work.

## Expression maths

Every expression in `CodeSculpt-Pipe` can use these, inside `at=[...]` comprehensions as well as in scalar assignments.

| Name | Meaning | Error |
| --- | --- | --- |
| `a % b` | Floored remainder, as in Python: the result has the sign of `b`, so `-1 % 3` is `2`. Binds like `*` and `/`. | `b` is `0` |
| `floor(x)`, `ceil(x)` | Largest whole number not above `x`, smallest not below it. | - |
| `round(x)` | Nearest whole number; halves go away from zero (`round(2.5)` is `3`, `round(-2.5)` is `-3`). | - |
| `min(a, b, ...)`, `max(a, b, ...)` | Smallest or largest of two or more numbers. Bare `min` and `max` are still selector keywords, as in `align(z, min)`. | Fewer than two numbers |
| `clamp(x, lo, hi)` | `x` held inside `[lo, hi]`. | `lo > hi` |
| `"tile_" + i` | When either operand is a string, join strings and numbers from left to right. Use parentheses for arithmetic, as in `"tile_" + (i + 1)`. | Invalid operand or more than 16 MiB of combined join results in one evaluation |
| `len(xs)` | Count the top-level items in a list or the Unicode scalar values in a string. | The input is neither a list nor a string |
| `sum(xs)` | Add the numbers in a list from left to right. An empty list gives zero. | The input is not a numeric list or the total is non-finite |
| `pow(base, exp)` | `base` raised to `exp`. | A result that is not finite, such as `pow(-8, 1/3)` |
| `exp(x)`, `log(x)` | `e` raised to `x`; natural logarithm. | `log` of `x <= 0`; a result that is not finite |
| `hypot(x, y)` | Length of `(x, y)`, `sqrt(x*x + y*y)` without overflow. | - |
| `sign(x)` | `-1`, `0` or `1`. | - |
| `linspace(start, stop, n)` | A list of `n` evenly spaced numbers from `start` to `stop`, both included (`n = 1` gives `[start]`). Use it in a comprehension: `[cyl(1, 5, at=(x, 0, 0)) for x in linspace(-20, 20, 5)]`. | `n` is not a whole number from 1 to 2,048 |
| `xs[a:b]`, `xs[a:b:c]` | Slice of a list or string, as in Python: from `a` up to but not including `b`, every `c`th item. Bounds may be left out (`xs[1:]`, `xs[:-1]`) and count from the end when negative; `xs[::-1]` reverses. Out-of-range bounds are clipped. A string also takes a single index (`s[0]` is its first character). | A bound or step that is not a whole number, or a step of `0` |
| `noise(x, y=0, z=0, seed=0)` | Smooth seeded noise in `[0, 1]` (0.5 on average), about one bump per unit; nearby points give nearby values. Built from integer hashing, `+`, `-`, `*` and `floor` only, so the same arguments give the same bits natively and in WASM. Multiply the inputs to change the bump size: `noise(x / 20, y / 20, seed=3)`. | A `seed` that is not a whole number from `-2^32` to `2^32`, or an input that is not finite |
| `scatter(part, n, seed=0, faces=)` | `n` points `(x, y, z)` spread over the part's surface (or the faces a selector such as `"top"` picks) with an even chance per unit of area, fixed by `seed`, for `inst(proto, at=points)`. | `n` above 512, a part with no area, a selector that picks no faces |
| `rand(i, seed=0)` | A number in `[0, 1)` fixed by `i` and `seed`. It has no state, so the same whole-number arguments give the same number on every run, platform and call order; use the loop index and a literal seed, as in `rand(i, 7)`. | `i` or `seed` is not a whole number from `-2^32` to `2^32` |

A zero result is always `0`, never `-0`, and a result that is not finite is an error.
Pass one input to `len` or `sum`, either by position or with the keyword `xs=` or `list=`.
For example, `p = box(len([1,2,3]), sum([1,2,3]), len("abcd"))` builds a 3 × 6 × 4 box.

`sin`, `cos`, `atan2` and `pow` come from the platform maths library and can differ in the last bit between native and WASM.
`floor`, `ceil`, `round` and `%` of such a value can therefore differ between the two when it sits exactly on a boundary, as in any language that uses the platform library.
`rand` takes whole numbers so that passing such a value straight in fails with an error on at least one of the two instead of moving a part; a whole number computed from it, for example with `round` or a subtraction, can still differ.
`rand` is SplitMix64 over the IEEE-754 bits of both arguments, with `-0` taken as `0`: `(mix(bits(i) ^ mix(bits(seed))) >> 11) / 2^53`.

```text
tiles  = box(0.9, 0.9, 0.1, at=[(i % 3, floor(i / 3), 0) for i in range(12)])
apples = sphere(0.04, at=[(0.3 * rand(i, 1), 0.2 * rand(i, 2), 0.04) for i in range(21)])
```

## Animation

One bare `animate()` line turns a script into a clip. The script runs once per frame, each time in a fresh scene, with the time variables set for that frame:

```text
units("mm")
animate()                                            # 48 frames at 24 fps (2 s)
arm = box(40, 4, 4, at=(20, 0, 2)) | rot(0, 0, 180 * t)
ball = sphere(6) | move(0, 0, 6 + 30 * abs(wave()))
```

`codesculpt eval clip.sculpt --scene --render clip.gif` writes the clip and prints frame 0's usual summary plus one line, for example `ANIM: 48 frames @ 24 fps (2.0 s) -> clip.gif 110 KB in 0.3 s`.

| Name | Value in a clip | Value in a still |
| --- | --- | --- |
| `t` | Seconds from the start of the clip: `frame / fps` | `0` |
| `frame` | Frame number, from `0` | `0` |
| `frames` | Frames in the clip | `1` |
| `fps` | Frames per second | `24` |

A script that assigns one of these names (`t = 6`), or a part with that name, keeps its own value. Keyword arguments such as `plaque(..., t=3)` and loop variables such as `for t in range(4)` are not affected.

`animate(frames=48, fps=24, seconds=, turntable=false)`:

- `animate()` gives 48 frames at 24 fps. `animate(seconds=3)` gives `3 * fps` frames; give `frames` or `seconds`, not both. `animate(96, 30)` is `frames=96, fps=30`.
- `turntable=true` turns the whole scene once about the vertical axis through frame 0's centre over the clip. The model turns, not the camera, so the light stays put. With a script `camera()`, that camera circles the parts' centre instead (lights stay where they are).
- The CLI flags `--frames N`, `--fps F` and `--turntable` win over the script. `--turntable` alone (or `--frames N`) animates a script that has no `animate()`.
- Limits: 1 to 3000 frames, fps above 0 and at most 120.

Helpers for motion (all take and give numbers, so they work anywhere an expression does):

| Helper | Meaning |
| --- | --- |
| `lerp(a, b, x)` | `a + (b - a) * x`. |
| `ease(x)` | Smooth 0 to 1 S-curve, `3x² - 2x³` with `x` held to `0..1`. `lerp(0, 90, ease(t / 2))` eases in and out over 2 s. |
| `pingpong(x)` | Triangle wave from 0 up to 1 at `x = 1` and back to 0 at `x = 2`. `ease(pingpong(t))` swings out and back over the default 2 s clip. |
| `wave(period=clip)` | `sin(2π t / period)`, from -1 to 1. The default period is the clip length, so the clip loops without a jump. |
| `clamp(x, lo, hi)` | `x` held inside `[lo, hi]` (see the table above). |

One-line recipes: turntable `animate(turntable=true)`; spin `| rot(0, 0, 180 * t)`; bounce `| move(0, 0, 30 * abs(wave()))`; swing a lid `| rot(-110 * ease(pingpong(t)), 0, 0)`; grow `box(10, 10, 10 + 40 * ease(t / 2))`.
Camera orbit: `camera(dir=(cos(pi * t), sin(pi * t), 0.5))` circles the model once in a 2 s clip. `camera()`, `light()` and `world()` run again in every frame like the rest of the script.

The output's extension picks the format. Every frame uses one camera, fitted to the union of all frames, so the view does not jump as parts move. A script `camera()` is used as written in each frame (it frames the union of all frames); a `--view` (MCP `view`) wins over it.

| Output | Clip written |
| --- | --- |
| `x.gif` | Looping GIF from the preview renderer: 480 x 480 by default (`--size` wins; 480 x 373 through a script `camera()`), the script's `camera()` or else the `iso` view (`--view` wins; `quad` gives `iso`). Pixels that do not change are stored once, so a 480 px turntable of one model is about 100-800 KB. |
| `x.studio.gif` | Path-traced GIF: 480 x 373 at 16 samples per pixel by default (`--size`, `--spp` win). Each frame takes about as long as a `.studio.png` still at that size, so the CLI notes the expected time; a clip estimated at over 30 minutes is refused with the flags to lower. |
| `x.y4m`, `x.studio.y4m` | Uncompressed YUV4MPEG2 4:2:0 video, BT.601: `ffmpeg -i x.y4m x.mp4` makes an MP4. |
| `x.png`, `x.studio.png` | Numbered frames `x_0000.png`, `x_0001.png`, ... (`x_0000.studio.png` ...). |
| `.glb`, `.stl`, `.3mf` and other model files | Frame 0 (`t = 0`), with a `NOTE` that says so. |

A frame that fails stops the run and names the frame, its time and the fix, for example `ERR: animation: frame 5 (t=0.208 s): line 3: box(): ... ; fix: keep it valid for every frame, e.g. max(1, 10 - 2 * frame) or clamp(x, lo, hi)`. A warning that later frames repeat is printed once (`WARN: later frames: ...`), and a clip whose frames are all the same gets a `NOTE` with an example of motion. Animated outputs follow the same overwrite rules as other outputs.

Frames are evaluated and drawn on every core in the native CLI and MCP server. The npm package's WebAssembly session has `session.animate(code, { format: "gif" })`, which runs on one core; the npm CLI and npm MCP server render frame 0 only.

## Function values

`uv(fn=...)` and `vcolor(fn=...)` take a function and call it once for every corner of every face
(or of the faces `faces=` picks), with the corner's position `p` and its face's normal `n`, each
an `(x, y, z)` list. Write the function inline as `(p, n) -> expr` or `p -> expr`, keep it in a
variable (`f = (p, n) -> ...`, then `fn=f`), or name a `def` (`fn=shade` or `fn="shade"`).

- `uv(fn=...)` gives a `(u, v)` pair. It sets those UVs and nothing else: `angle=` and `margin=`
  belong to the automatic `unwrap()`.
- `vcolor(fn=...)` gives `(r, g, b)` or `(r, g, b, a)` from 0 to 1 (larger and smaller values are
  held to that range). `multiply=true` multiplies the colours already on the face.
- A conditional is part of the body: `p -> (1, 0, 0) if p[2] > 0 else (0, 0, 1)`. The body ends
  at the `,` or `)` that ends the argument.
- One call runs the function at most 262,144 times (corners); `decimate()` a dense part or pick
  `faces=`. The calls count towards the run's `def` call limit.

```python
units("mm")
def shade(p, n) = (0.4 + 0.6 * n[2], 0.3, 0.2)
tile = box(40, 40, 4) | uv(fn=(p, n) -> (p[0] / 40, p[1] / 40), faces=top)
dish = cyl(20, 6) | vcolor(fn=shade) | move(60, 0, 0)
cone_top = cone(10, 0, 20) | vcolor(fn=p -> (1, 0.8, 0) if p[2] > 0 else (0.2, 0.2, 0.2)) | move(110, 0, 0)
```

## Box UVs

`part | box_uv(scale=1, axis=, rect=)` projects every face onto the plane of its main normal axis,
`scale` UV units per model unit, so a texture tiles at the same size on every side (follow it with
`mat(..., map="wood.jpg", project="uv")`).

- `axis=x|y|z` is the direction of a board's grain: faces that run along it get V along the grain
  and U across it.
- `rect=(u0, v0, u1, v1)` fits every face into that tile of a texture atlas. Along a grain, V stays
  at world scale from `v0`, so a long board repeats the tile instead of stretching it.

```python
units("mm")
plank = box(400, 30, 8) | box_uv(scale=0.005, axis=x, rect=(0, 0, 0.25, 1))
```

## Data files

`load_csv()`, `load_json()` and `heightfield()` read numbers from a file. They follow the same rules
as `load()`: an asset attached to the session (MCP, server, npm), or a file inside the `--root`
folders; `--no-fs` turns file reading off. A file may be up to 16 MiB with up to 250,000 values.
Nothing is fetched from the network.

- `load_csv("t.csv", header=false, sep=",")` gives a list of rows. Cells that read as numbers are
  numbers, others are strings, and a quoted cell (`"12"`) stays a string. `header=true` skips the
  first row. Blank lines and lines starting with `#` are skipped.
- `load_json("cfg.json", key=)` gives the whole file or the value at a dotted path (`"box.w"`,
  `"holes.0"`). Numbers, strings and `true`/`false` keep their type, `null` is `0`, an array is a
  list and an object is a list of `[key, value]` pairs in key order. A missing key names the keys
  that are there.

```python
units("mm")
rows = load_csv("posts.csv", header=true)          # x, y, h
posts = [cyl(3, r[2], at=(r[0], r[1], 0)) for r in rows]
w = load_json("box.json", key="size.w")
lid = box(w, w, 2)
land = heightfield("dem.asc", cell=0.5, z_scale=2)
```

## Core `CodeSculpt-Pipe` primitives

| Primitive | Signature | Notes |
| --- | --- | --- |
| `box` | `box(sx, sy, sz, at=, z0=)` | Centered at origin unless `at` or `z0` is given. |
| `cyl` | `cyl(r, h, segs=32, axis=z, at=, z0=)` | `segs=6` places vertices at `k * 60` degrees. |
| `cone` | `cone(r0, r1, h, segs=32)` | Tapered frustum or cone when `r1=0`. |
| `sphere` | `sphere(r, segs=32, rings=)` | Closed watertight UV/polyhedral sphere. `segs` sets the longitude sectors and `rings` the latitude bands (default `max(segs/2, 12)`, range 3-48), so `sphere(r, segs=6, rings=4)` gives a low-poly ball. |
| `ellipsoid` | `ellipsoid(rx, ry=rx, rz=ry, segs=32, rings=)` | Closed sphere with its own radius on each axis (an egg or pebble); equal radii give `sphere(rx)`. |
| `capsule` | `capsule(r, h=1, segs=32, axis=z)` | Closed rod with hemispherical ends: `h` is the straight part, so the full length is `h + 2r`. `axis=x\|y\|z` lays it along that axis. |
| `heightfield` | `heightfield(source, cell=1, base=0, z_scale=1, cell_x=, cell_y=)` | Closed terrain block from a grid of heights: `source` is an ESRI ASCII grid (`.asc`, `NODATA` cells become 0, the file's `cellsize` is the default `cell`), a text file of rows of heights (comma, semicolon or space separated, `#` comments), or a list of rows `[[z, ...], ...]`. Row 0 is the back (+Y) edge. The bottom sits at `base` (or just under the lowest point). Up to 65,536 heights. Files follow the rules of [Data files](#data-files). |
| `conform` | `conform([(x, y), ...], onto=part, t=0.05, dir=(0, 0, -1), offset=0)` | A badge or label on a curved part: the 2D outline, centred on the part and seen along `dir` (x to the right, y up), is projected onto the first surface it meets and made `t` thick along the surface normal, `offset` off the surface. It is split finer while the surface under it bends. A point that misses the part is an error. |
| `icosphere` | `icosphere(r, subdiv=1)` | Closed watertight icosphere: an icosahedron with every triangle split into four per subdivision level and the new vertices pushed out to `r`. `subdiv` 0-5 gives `20 * 4^subdiv` near-equal triangles (20 to 20,480) with no poles. Compact syntax is `new p ico 1 2` for radius 1 and level 2. Both dialects reject negative, fractional and over-limit levels. |
| `torus` | `torus(R, r, segs=32, rings=)` | Major radius `R`, minor tube radius `r`. `segs` sets the segments around the ring (range 3-96) and `rings` the segments around the tube (default `max(segs/2, 12)`, range 3-48), so `torus(R, r, segs=6, rings=4)` gives a low-poly ring. |
| `revolve` | `revolve([(r, z), ...], segs=32)` | Lathe profile around Z; open single-wall profiles auto-close to `r = 0`. `segs` ranges 3-128, so a low count gives a faceted solid (`segs=5` is five-sided). For a hollow bowl, trace outer wall, rim, and inner wall back to `r = 0` (e.g. `revolve([(0,0),(50,0),(55,20),(48,20),(32,2),(0,2)], segs=48)`), or close an annular wall loop by repeating the first `(r, z)` point. `revolve(spline([(r, z), ...]))` gives a smooth profile. |
| `sheet` | `sheet([[(x, y, z), ...], ...], t=0.02, closed=false)` | Thickened surface through a grid of points (rows of equal length). |
| `arc_tube` | `arc_tube(center=(x, y, z), rx=, rz=, start=-90, end=90, r=0.08)` | Swept tube along an XZ elliptical arc (degrees). |
| `tube` | `tube([(x, y, z), ...], r=0.08)` | Circular tube along a 3D polyline or `bezier()`/`nurbs()` path. |
| `extrude2d` | `extrude2d([(x, y), ...], z0, z1, holes=)` | Also takes a [2D sketch](#2d-sketches) with its holes: `extrude2d(s, z0, z1)`. Watertight 2D polygon extrusion with optional inner hole loops (up to 32), each strictly inside the outline and apart from the others, with walls of at least 1e-6 of the part's size. |
| `pipe` | `pipe(ro, ri, h)` | Hollow cylinder (outer radius `ro`, inner radius `ri`); `segs=32`, range 3-128. |
| `gear` | `gear(teeth, module=1.0, h=1.0, pressure_angle=20, bore=0, helix=0, helix_steps=)` | Involute spur gear; `bore` is the shaft hole's radius (0 = none; a 5 mm shaft is `bore=2.5 + fit("hole")`). Tooth 0 on `+X`; meshing pair at center distance `m*(z1+z2)/2` with gear 2 rotated `180/z2` degrees when `z2` is even, `0` degrees when `z2` is odd). `helix=deg` (-60 to 60) twists the teeth into a helical gear; its mate takes `-helix`. `helix_steps` sets the number of twist bands (default one per 4 degrees of twist, 4-32). |
| `hull` | `hull(a, b, ...)`, `[a, b] \| hull()`, `part \| hull()` | Convex hull of parts and `(x, y, z)` points (lists of them too), as one watertight solid. Two cylinders give a rounded slot; spheres give a capsule. Up to 50,000 points: `decimate()` large parts first. Points that all lie in one plane are an error. |
| `nurbs_surface` | `nurbs_surface(grid, degree_u=3, degree_v=3, tol=, t=0.02, wrap_u=false, weights=)` | Smooth NURBS surface through a control grid (rows of `(x, y, z)` of equal length, up to 4,096 points), refined until the chord error is below `tol` (default 1/500 of the grid's size), then thickened `t` into a solid like `sheet`. `wrap_u=true` (alias `closed`) closes each row into a loop, for a vase wall. `weights` is a grid of positive numbers of the same shape. |
| `ellipse`, `superellipse`, `lens` | `ellipse(rx, ry=rx, segs=32, at=(x, y))`, `superellipse(a, b=a, n=4, segs=64, at=)`, `lens(a, b, segs=32, at=)` | 2D outlines `[(x, y), ...]` for `extrude2d`, `loft` and `sweep`, centred on `at`. `superellipse` with `n=2` is an ellipse, a bigger `n` is squarer (`n` from 0.1 to 64). `lens` is an almond `a` long and `b` wide, pointed at both ends; `b` may not exceed `a`. |
| `loft` | `loft([(z, [(x, y), ...]), ...])` | Lofted solid between planar cross-sections at heights `z`. Equal-size profiles connect their original corners directly. With different vertex counts, `segs` (default 24, range 8-128) sets the ring size: shorter profiles gain points along edges, longer ones are resampled by perimeter and may lose corners. |
| `thread` | `thread(r0, r1, pitch, turns)` | Helical screw thread solid (`r0`/`r_minor`, `r1`/`r_major`). |
| `sweep` | `sweep(profile2d, path3d, scale_end=1.0, twist=0.0, closed=false)` | Parallel-transport 3D rail sweep with optional taper and twist. `closed=true` joins the last point to the first; on a path that does not lie in a plane (a knot) the frame's turn round the loop is spread evenly, so the seam does not pinch. A path that repeats its first point at the end is closed. |
| `text3d` | `text3d("TEXT", height=0.5, depth=0.1)` | Watertight 3D extruded text (`size=` alias supported). Built-in rounded outline font (upper and lowercase, Latin-1 accents); `font="x.ttf"` any TrueType font; `font="pixel"` 5x7 block font with capitals only (lowercase is drawn as capitals, with a `WARN`), 0-9, space and `- . _ : / , ' ! ? ( ) [ ] + = % # & ; < > * $`. |

## Core `CodeSculpt-Pipe` operators and queries

| Category | Operators |
| --- | --- |
| Booleans | `add(b, at=)`, `cut(b, at=)`, `intersect(b)` (`at` accepts `(x,y,z)` or `[(x,y,z), ...]`; `fillet=r, segs=6` rounds the seam where the two solids meet). `smooth_add(b, r)`, `smooth_cut(b, r)` and `smooth_intersect(b, r)` (or `smooth_add(a, b, r)`) are the same booleans with `fillet=r`. |
| Patterns and symmetry | `mirror(x\|y\|z)`, `array(n, step)` / `pattern_linear(n, step)`, `radial(n, r=, axis=z)` / `pattern_radial(n, r=, axis=z)` |
| Combining without a boolean | `merge([a, b])`, `[a, b] \| merge()`, `a \| merge(b)`: one mesh holding every part as it is (materials kept), for parts that touch or are far apart; overlapping parts stay overlapping, so union them with `add` instead. |
| Offset | `part \| offset(d)` or `offset(part, d)`: every side moves out by `d` (in for a negative `d`); a box stays a box, corners are mitred. A shrink that would turn the part inside out is an error. |
| Lint intents | `part \| intent("seated"\|"reveal"\|"display"\|"sheet")` (put it last in the pipe; several names allowed): tells `lint` a finding is meant. `seated`: overlapping another part (a rock sunk into the ground); `reveal`: a hairline gap; `display` or `sheet`: thin or very long on purpose. The finding is then `Info`, says `intended: ...`, and the scene stays clean. |
| Topology modifiers | `shell(t, open_top=true)`, `subsurf(levels=1, crease=false)`, `bevel(edges, w, segs=1, shape=0.5)` (`shape` bends the round profile: lower is flatter, higher is squarer; see [Edges](maker.md#edges)), `extrude(faces, d)`, `inset(faces, amt, depth=0)` (a border `amt` wide, the inner part moved `depth` along the normal; selected faces that share edges in one plane, such as a cap a boolean split into triangles, are inset as one region: one border along its outer edge and round each hole, and an edge that shrinks to nothing on the way drops out) |
| Transforms and placement | `move(x, y, z)`, `rot(rx, ry, rz)`, `scale(sx, sy, sz)`, `align(x\|y\|z, min\|center\|max, val)`, `on(base, gap=0)`, `align_z0(z)` |
| Materials | `mat(name, color=(r, g, b[, a]), metallic=0.0, roughness=0.5, alpha=1.0, emissive=(r, g, b), emissive_strength=1.0, transmission=0.0, ior=1.5, double_sided=false, faces=)`, `color(r, g, b[, a], alpha=)` (display sRGB converted to linear RGB in glTF `.glb` export; channels are `0..1`, so divide 0-255 values by 255, and out-of-range values are clamped with a `WARN`). Photo maps: `mat(name, map=, rough_map=, bump_map=, normal_map=, maps=, bump=, tile=, project=)`, see [Photo textures](#photo-textures). |
| Export pivots & smoothing | `pivot("origin"\|"center"\|"base")` and `smooth(50)` / `flat()` as bare statements set scene export defaults (parts are auto-smoothed at 35 degrees otherwise); `part \| smooth(0)` is `part \| flat()`, so that part stays flat whatever the scene default; `part \| pivot("base")` or `part \| pivot((x, y, z))` sets one part's glTF node origin; bare `obj_up("y"\|"z")` sets the up axis of `.obj` exports (default `"z"`) |
| Queries, state, and units | `clearance(a, b)`, `section(part, z)`, `units("m\|cm\|mm\|um\|in\|ft")`, `chord_tol(d)` (round parts made after it get facets at most `d` inside the circle; see [Smooth circles](maker.md#smooth-circles)), `checkpoint(tag)`, `rollback(tag)`, `undo()`, `del(name)` |
| Camera | `camera("iso"\|"hero"\|"front"\|"back"\|"left"\|"right"\|"top", fov=35, part=)` frames every rendered part (or the part `part=`) from that side; `camera(dir=(x, y, z))` frames from any direction (where the camera sits, seen from the parts); `camera(at, look, fov=35, up=(0, 0, 1))` places it (`at` and `look` positional or keyword; `look` defaults to the middle of the parts); `ortho=true` and `scale=` (view height, model units; implies `ortho`) for an orthographic view. `fov` is the vertical angle in degrees, as in glTF and three.js. |
| Lights | `light("area"\|"point"\|"spot"\|"sun", at=, look=, dir=, power=, strength=, color=(1, 1, 1), size=, shape="rect"\|"disc", angle=, name=)`. Only the kind is needed: a light without `at=` is placed above and in front of the parts (`dir=` picks the side, in the same terms as `camera(dir=)`), aims at their middle (or `look=`), and gets the power that lights the parts like the default studio key; such power shows as `~` in the scene line. `power=` is watts for area, point and spot lights; `strength=` (or `power=`) is W/m² for the sun. `size=` is the area light's side (`s` or `(w, h)`; the diameter with `shape="disc"`) or the soft radius of a point or spot light. `angle=` is the spot's full cone (default 40) or the sun's angular diameter (default 1; larger = softer shadows). Lights without `name=` are `light1`, `light2` ... in script order; a light with an existing name replaces it. |
| Light rigs | `lights("studio"\|"product"\|"rim"\|"outdoor"\|"night")` adds a rig sized to the parts: `studio` key, fill and rim area lights; `product` a key and two tall strip lights; `rim` two back lights and a dim fill; `outdoor` a warm sun plus a cool sky fill; `night` a dim cool moon and a warm lamp. A later `lights()` replaces the earlier rig and keeps hand-made lights; `lights("none")` removes every light. |
| World | `world("studio"\|"dark"\|"white"\|"sky")`, `world(color=(r, g, b), strength=1)`, or `world(hdri="studio.hdr", strength=1, rotate=0)` (also `world("studio.hdr")`); `backdrop=false` removes the floor. See [Camera, lights and world](#camera-lights-and-world). |
| Removing them | `del("light:key")`, `del("light:*")`, `del("camera")`, `del("world")` (a part with that name is deleted first) |

## 2D sketches

A sketch is a flat region with holes. Draw it, combine and round it in 2D, then make it a solid.
The booleans are exact: holes are kept, edges that touch merge, and an outline that crosses itself
is an error that names the point (unless `fill=` says how to fill it). Topic `sketch` holds the
same list for agents.

| Kind | Calls |
| --- | --- |
| Make | `rect2d(w, h=w, at=(x, y), r=0, segs=32)` (centred; `r` rounds the corners), `circle2d(r, at=, segs=32)` (or `d=`), `slot2d(len, w, at=, angle=0)` (`len` between the centres of the round ends, along x), `poly2d([(x, y), ...], fill=)` (one outline that must not cross itself, or with `fill="nonzero"\|"evenodd"` filled like SVG; a list of rings fills even-odd, so nested rings are holes), `text2d("Text", height=, font="x.ttf", at=)` |
| Combine | `s \| union2d(b, ...)` (alias `add2d`), `s \| cut2d(b, ..., at=(x, y)\|[(x, y), ...])` (`at=` places copies of `b`), `s \| intersect2d(b)`; each also as a call, `cut2d(s, b)`. A list of operands stands for their union. `fillet=r` or `chamfer=d` rounds only the corners where the two shapes meet. |
| Shape | `offset2d(d, round=true, segs=32)` (out by `d`, in for a negative `d`; `round=false` mitres), `fillet2d(r, segs=32)` (every corner, convex and concave; a corner whose sides are too short gets a smaller radius and a `WARN`), `chamfer2d(d)`. `segs` is points per full turn; `chord_tol()` sets it from the radius. |
| Place | `move2d(x, y)`, `rot2d(deg, at=)`, `scale2d(sx, sy=sx)`, `mirror2d(x\|y, union=true)`, `array2d(n, (dx, dy))`, `radial2d(n, r=0, at=)` |
| Solids | `extrude2d(s, z0, z1)`, `revolve(s, segs=32)` (x is the radius and y the height; nothing may lie at x < 0), `loft([(z, s), ...])` (every section has the same number of outlines and holes; they are matched by position), `sweep(s, path3d, scale_end=1, twist=0, closed=false)`. All keep the holes and are watertight. |

An outline `[(x, y), ...]` (from `ellipse`, `rrect`, `bezier`, `spline` ...) works wherever a sketch
does, and so does a list of sketches (their union). A sketch is not a part: a script that only draws
sketches exports nothing and says so; a sketch piped into a 3D op is an error that names the 2D op.

```python
units("mm")
plate = extrude2d(rect2d(60, 40) | fillet2d(6) | cut2d(circle2d(5), at=[(20, 10), (-20, 10)]), 0, 5)
flange = extrude2d(circle2d(30) | cut2d(circle2d(12)) | cut2d(circle2d(3) | radial2d(6, r=22)), 0, 4)
l = rect2d(40, 8, at=(20, 4)) | union2d(rect2d(8, 30, at=(4, 15)), fillet=5) | fillet2d(1)
bracket = extrude2d(l, 0, 10) | smooth_add(cyl(2, 6, at=(20, 4, 12)), 1)
```

## Requirements: `expect()`

`expect(part, key=value, ...)` writes a requirement into the script; the run measures it and reports it, so checking a model costs no extra turn.
When every check passes the observation ends with one line, `EXPECT: 5/5 ok`.
Each failed check adds one line with the measured value, the wanted value and the fix:

```text
units("mm")
base, lid = lidbox(80, 60, 40, fit="snug", print=false)   # lid on the box, to check the fit
expect(lid, fits=base, clearance="slip")
expect(base, size=(80, 60, 40), min_wall=1.8, on_bed=true, printable="a1")
```

```text
EXPECT: 4/5 ok
EXPECT FAIL line 3: lid fits base: clearance 0.15 per side, want 0.25±0.05 (fit("slip")); too tight: make lid 0.2 smaller across (0.1 per side)
```

| Key | Checks | Passes when |
| --- | --- | --- |
| `size=(x, y, z)` | Bounding-box size | Each axis within `tol` |
| `min_size=(x, y, z)`, `max_size=(x, y, z)` | Bounding-box size | Each axis at least / at most the value |
| `fits=other` | Per-side clearance between the part and `other` in sections across `axis` (default `z`), over the height they share | The tightest section is within `clearance`; neither part runs into the other's material |
| `clearance=` | Wanted clearance for `fits=`: a number (± 0.05 mm), a `(low, high)` range or a fit name (`"snug"` = `fit("snug")` ± 0.05 mm) | Default `(0.1, 0.4)` mm, `fit("press")` to `fit("loose")` |
| `axis=x\|y\|z` | Direction `fits=` slides in | Default `z` |
| `touches=other` | Surface contact (within 0.05 mm, or overlapping) | The parts meet |
| `no_overlap=other` | Volume overlap | The parts do not interpenetrate (flush contact is fine) |
| `min_wall=t` | Measured wall thickness (1st percentile, as `lint --min-wall`) | Thinnest 1% is at least `t` |
| `volume=v`, `mass=g` | Enclosed volume (model units³); solid mass in grams at `density=` g/cm³ (default `1.24`, PLA) | Within 1%, or inside a `(low, high)` range |
| `watertight=true` | Closed, consistently wound, manifold solid | As given |
| `bodies=n` | Separate solid pieces (a sealed inner cavity is not a piece) | Equal, or inside a `(low, high)` range |
| `on_bed=true` | Lowest point at z = 0 | Within `tol` |
| `centered=true` | Bounding-box centre at x = y = 0 | Within `tol` |
| `holes=n`, `hole=d` | Round bores found by `features()` (`hole=` filters them by diameter) | `n` bores (of diameter `d` ± `tol` when both are given); `hole=` alone: at least one |
| `printable="a1"` | The `--print` check (`"p1s/petg"`, `true` = `a1/pla`) of the part alone, or of the whole plate with no part: `expect(printable="a1")` | No blocking issues |
| `tol=` | Length tolerance of `size`, `hole`, `on_bed`, `centered` and `fits` | Default 0.1 mm (0.05 mm for clearances), in model units |

- **Where it is checked.** An `expect()` measures the parts as they are on its line. Put expects at the end of the script to check the final parts, or right after an assembly step to check a fit before the parts are laid out for printing (as `lidbox(..., print=false)` above).
- **Report-only by default.** A failed check does not fail the run: the scene is kept and exported, and the exit code is unchanged. `codesculpt eval --strict-expect` and MCP `eval({ strict_expect: true })` turn a failed check into an error: the script is rolled back, nothing is written, and the CLI exits `4`.
- **Errors.** A malformed `expect()` is a script error, as any other call: an unknown key lists the valid ones (`unknown keyword argument 'fit' — did you mean 'fits'? (valid: size, min_size, ...)`).
- **Output.** `--json` adds an `expect` object (`ok`, `passed`, `total` and every check with its `line`, `part`, `check`, `ok` and `text`). A script without `expect()` gives exactly the output it gave before.
- **Cost.** Measurements reuse the per-part caches of `lint` and `features()`; `printable=` costs as much as `--print`. A script without `expect()` does no extra work.
- `printable=` needs the print checker of the native CLI or `codesculpt-mcp`; elsewhere (WASM, `codesculpt-server`) it is reported as `EXPECT SKIP` and not counted.
- `expect()` returns `true` when every check on its line passed, so `assert expect(lid, fits=base)` makes one check hard in any build.

> **`on(base, gap=0)` is a Z-only, absolute placement.** It sets the part's lowest point to `base`'s highest point plus `gap`, and leaves the part's own X/Y untouched — it does **not** centre the part on `base`. Chain `| move(x, y, 0)` afterwards to offset or centre it. Because the placement is absolute, a part authored at `z=100` and one authored at `z=-100` land in the same place.

## Photo textures

`mat()` takes pictures for its colour, roughness and relief. No UVs are needed: the pictures are
box-projected onto the part, and they stay on it when it is moved, turned or scaled later.

```text
board = box(140, 80, 12) | mat("oak", map="oak.jpg")                 # colour only: enough for a good result
board = box(140, 80, 12) | mat("oak", maps="tex/oak_veneer_01")       # a downloaded set, one argument
board = box(140, 80, 12) | mat("oak", map="oak.jpg", bump=1, tile=60) # relief from the picture's brightness, 60 mm repeats
```

| Argument | Meaning |
| --- | --- |
| `map="x.jpg"` | Colour map (display sRGB). `color=` then tints it (multiplies); without `color=` the picture shows as it is. |
| `rough_map=` | Roughness map (linear grey; a colour picture is read as its luminance). `roughness=` then multiplies it. |
| `bump_map=` | Height map (bright = high), turned into shading relief. |
| `normal_map=` | Tangent-space normal map, OpenGL style (green = up). A file named like `_nor_dx` / `NormalDX` is DirectX style and has its green flipped. |
| `maps="oak"` | One pattern for a whole set: every JPEG/PNG in the folder named `oak_*` (or the pattern with a `*`, `"tex/Wood049_*"`) is sorted by its suffix: `_color` / `_albedo` / `_diff` / `_basecolor` (colour), `_rough` / `_roughness`, `_normal` / `_nor_gl` / `_nor_dx`, `_bump` / `_disp` / `_height`. Other maps (`_ao`, `_arm`, `_metal`, ...) and other formats (EXR, TIFF) are skipped and named in the note. A file with no role word (`oak_2k.jpg`) is the colour map. Explicit `map=` and the other arguments win over the set. |
| `bump=1` | Relief strength (0 = off, up to 20). With a bump map the default is 1. With only `map=`, `bump=` makes relief from the colour map's brightness. A set's height map is not used when the set has a normal map (they show the same relief) unless `bump=` is given. |
| `tile=` | Size of one picture repeat in model units. Default: the part's largest dimension (rounded to 2 digits), so the picture covers the part once from its lower corner. The note says which value was used. |
| `project="box"` | Box projection (the default): each face takes the picture along the axis it faces, blended where a curved surface turns between two axes. `project="uv"` uses the part's UVs from `\| unwrap()` instead (`tile=` is then UV units per repeat, default 1). |

Each textured `mat()` adds one `query:` line saying what it used, for example
`mat("oak") map oak_diff_1k.jpg 1024x1024, rough oak_rough_1k.jpg, normal oak_nor_gl_1k.jpg; tile=140 (auto: part size); skipped oak_veneer_01_arm_1k.jpg`.

- **Pictures:** baseline JPEG (any chroma subsampling, restart markers, EXIF orientation) and PNG (every colour type, 8 and 16 bit; not interlaced). Progressive or arithmetic JPEG, CMYK JPEG, WebP, TIFF and EXR give an error that says how to re-save the file. At most 4096 x 4096 pixels and 128 MB a file. Colour maps are read as sRGB, roughness, bump and normal maps as linear values; alpha is ignored.
- **Files** load like `load()` and `heightmap()`: relative to the script, inside the MCP `--root` folders, or from uploaded request assets keyed by the path as written (WASM / npm). Decoded pictures are cached by file content, so re-running a script (or rendering many animation frames) decodes each file once.
- **Studio renders** (`.studio.png`) sample colour, roughness and the bump/normal-mapped normal at every hit. **Previews** (`.png`) draw the colour map per pixel, along each face's main axis (no blending, no relief). **GLB** export writes per-corner UVs from the same projection (vertices split at the projection seams) and embeds the pictures: `baseColorTexture` (the file as it is), `metallicRoughnessTexture` (a grey roughness file as it is when the part is not metallic, else a PNG with roughness in G), and `normalTexture` (the normal map, or a PNG baked from the bump map at its `bump=` strength; with both, the normal map). Files turned by EXIF orientation, and DirectX normal maps, are re-encoded as PNG.
- **Where textures are not drawn** (3MF, `.bambu.3mf` filament slots, the HTML viewer, OBJ, STEP, blueprints) the material's colour and roughness are the pictures' mean values (times `color=` / `roughness=`), so a slicer gets a sensible colour. Printing is unaffected.
- **Free photo textures:** CC0 sets from [ambientCG](https://ambientcg.com) and [Poly Haven](https://polyhaven.com/textures) work with `maps=` as downloaded (pick the JPG or PNG variant). See [`examples/materials/photo_texture.sculpt`](../../examples/materials/photo_texture.sculpt).

## Parameters (`param()`)

`param()` declares a value that people can change without editing the script. It returns the
value to use: the default, or the value given for that run. See also
[Make a customizable model](../how-to/make-a-customizable-model.md).

```python
units("mm")
w = param("width", 60, min=40, max=120, step=1, label="Width (mm)", group="Size")
style = param("style", "round", choices=["round", "square"], label="Shape")
name = param("name", "ADA", label="Text")
hollow = param("hollow", false)
```

| Argument | Meaning |
| --- | --- |
| `name` (1st) | The parameter name: letters, digits and `_`, starting with a letter, at most 64 characters. It is the name in `--set NAME=VALUE`, MCP `params` and share links (`#p.NAME=...`). |
| `default` (2nd) | A number, `true`/`false` or a string. Its type is the parameter's type. |
| `min=`, `max=`, `step=` | Numbers only. Either end may be left out. `step=` is the slider step (it does not round values). |
| `choices=[...]` | A list of numbers or of strings; the default must be one of them. Not with `min=`/`max=`/`step=`. |
| `label=`, `group=` | The text shown next to the control, and a heading that groups controls. |

Rules:

- A value given for the run replaces the default. Numbers outside `min..max` are clamped, with a
  `WARN: param width=200 clamped to 120 (range 40..120)`. A value that is not one of the choices
  gives the default and a `WARN`. A value that cannot be read as the parameter's type (`width=abc`,
  `hollow=maybe`) is an error. `true`/`false` also read `1`/`0`, `yes`/`no` and `on`/`off`. The
  rules are the same with `--strict` and `--no-strict`.
- A given name that no `param()` declares is a `WARN` naming the closest parameter (a typo in
  `--set`), and the value is ignored.
- Number parameters are ordinary numbers in the script, so they persist like other scalars. The
  same `param()` may run more than once (in a `def` or a loop) and gives the same value; two
  declarations of one name with different settings are an error.
- Values are given with `codesculpt eval --set NAME=VALUE` (repeatable), MCP `eval` `params:
  {"width": 80}`, or the JS session (`session.eval(code, { params })`, `session.setParams()`). They
  hold for that run only, except `setParams()`, which holds until it is changed.
- The observation lists the parameters: one text line (also with `--terse`),
  `params: width=60 [40..120], style=round {round,square}, name="ADA", hollow=false`, and a
  `params` array in JSON: `name` and `value` always, `default` when the run's value differs from
  it, and `min`, `max`, `step`, `choices`, `label` and `group` when the script gives them. A
  script without `param()` has neither.
- `--out x.html` of a script with parameters writes a customizer page (below). The compact dialect
  (`CodeSculpt-DSL`) has no `param()`.

## Semantic selectors

| Selector kind | Built-in selectors |
| --- | --- |
| Edge selectors (`bevel`) | `vertical`, `horizontal` (hole rims included), `top_rim`, `bottom_rim`, `outer_rim` (outer boundary rims only), `sharp`, `sharp:<deg>`, `boundary`, `all` |
| Face selectors (`extrude`, `inset`, `mat`) | `top`, `bottom`, `front`, `back`, `left`, `right`, `sides`, `all`, `max_z`, `min_z`, `max_x`, `min_x`, `max_y`, `min_y`, `x>N`, `x<N`, `y>N`, `y<N`, `z>N`, `z<N`, `tag:<name>` |

`max_z` ... `min_y` pick the faces whose centre lies on that side of the part's bounding box, and `top_rim`, `bottom_rim` and `outer_rim` pick the edges lying in its top or bottom plane (on a plate with through-holes they bevel the outer rim only and warn; `horizontal` takes the hole rims too). `all` and `horizontal` skip edges between nearly coplanar faces (under 2°), such as the triangulation edges of a flat cap. The tolerance scales with the part: at most 0.001 model units (so millimetre models select as before), and no more than 0.1% of the part's size or 10% of its thickness along that axis, so a 1 mm plate modelled in metres (`box(0.01, 0.01, 0.001)`) selects only its top face. `x>N` ... `z<N` pick faces by the coordinate of their centre; the axis letter may be upper or lower case (`X>0` is `x>0`). Any other word is a face tag, matched case-sensitively.

## Progressive `spec_topic` domains

Query via `codesculpt spec --topic <name>`, `npx codesculpt spec --topic <name>`, `GET /spec?topic=<name>`, `getSpecTopic(name)`, or MCP `inspect({ topic })`.

| Topic | Aliases | Exposed operators / behavior |
| --- | --- | --- |
| `maker` | `maker`, `recipes` | Printable parts in mm, on z=0 and centred: `pot`, `tray`, `lidbox`, `plaque`, `star`, `teardrop`, `rrect`, `polyhedron`, `ellipsoid`, `capsule`; joints `peg`, `dovetail`, `snap_hook`, `magnet` and `fit("press"\|"snug"\|"slip"\|"loose"\|"magnet"\|"hole")`; `text3d` fonts; `outline("f.svg", ...)`, `heightmap("img.png", ...)`, `trace("img.png", z0, z1, ...)`; `lithophane("photo.png", ...)`; `\| emboss(...)` / `\| deboss(...)` text on curved faces; `\| displace(...)`, `\| lay_flat()`; `.bambu.3mf` filament slots, `group()` objects, `color_change(z, slot)` and `layer_colors([(z, colour), ...])`; `split_for_bed(part, printer=)`; print plates `copies(part, n)`, `arrange(printer=, bed=, gap=)`, per-object `\| print(layer=, infill=, ...)`; `.html` viewer, `.studio.png` still and `.svg` / `.pdf` drawing; `chord_tol(d)` circle accuracy; `fillet(..., shape=)` / `bevel(..., shape=)` profile. Full reference: [Maker toolkit](maker.md), plates in [Print plates](maker.md#print-plates). |
| `deform` | `deform` | `solidify(t, offset=-1.0, open_top=false)`, `deform("bend"\|"twist"\|"taper", axis=, angle=, factor=, subdivs=)`, `deform("shear", axis=z, factor=0.5 \| angle=, dir=x\|-x\|y\|-y)` (lean with the low end of `axis` kept in place; volume unchanged), `deform("curve", path=, axis=)`, `deform("lattice", corners=[8 Vec3 points in (x,y,z) bit order])`, `deform("noise", amount, scale=1, octaves=4, seed=0)` (seeded bumps along the normals, at most `amount` high and about `1/scale` across, on a dense mesh), `noise(x, y, z, seed=)`, `offset(d)`, `conform(outline, onto=, t=, dir=)` |
| `curves` | `curves` | `bezier([(x,y,z), ...], segs=24)`, `nurbs([(x,y,z), ...], degree=3, segs=32, weights=)` (alias `bspline`, `spline`; passes through the end points only, `interp=true` through every point), `extrude2d(outer, z0, z1, holes=...)`, `outline(...)`, `heightmap(...)`, `trace(...)`, `sweep(profile2d, path3d, scale_end=1.0, twist=0.0, closed=false)`, `ellipse`, `superellipse`, `lens` outlines, `hull(...)`, `nurbs_surface(grid, ...)`, `gear(..., helix=)` |
| `sketch` | `sketch`, `sketches`, `2d` | 2D sketches: `rect2d`, `circle2d`, `slot2d`, `poly2d`, `text2d`; `union2d`/`add2d`, `cut2d`, `intersect2d` (`at=`, `fillet=`, `chamfer=`); `offset2d`, `fillet2d`, `chamfer2d`; `move2d`, `rot2d`, `scale2d`, `mirror2d`, `array2d`, `radial2d`; sketches into `extrude2d`, `revolve`, `loft`, `sweep`; `smooth_add`, `smooth_cut`, `smooth_intersect` (see [2D sketches](#2d-sketches)) |
| `uv` | `uv`, `normals` | `smooth(angle=35, weighted=true)`, `flat()`, `unwrap(angle=45, margin=0.01)`, `vcolor(color=, low=, high=, axis=z, sun=, ...)` (glTF `COLOR_0`; `ramp=[(pos, (r, g, b)), ...]` colour stops at model-unit positions along `axis`, two stops at one position give a sharp line), `decimate(ratio=0.5, faces=)`, your own mapping with a [function value](#function-values) `uv(fn=(p, n) -> (u, v), faces=)` and `vcolor(fn=(p, n) -> (r, g, b), faces=, multiply=false)`, `box_uv(scale=1, axis=x\|y\|z, rect=(u0, v0, u1, v1))` (see [Box UVs](#box-uvs)) |
| `remesh` | `remesh` | `repair(tol=, holes=true, max_hole=500, min_part=0)`, `remesh(voxel_size=0.0)` (`0` = auto `diag/28`), `bisect(normal=(0,0,1), offset=0.0, clear_inner=false)`, `load("path.glb\|3mf\|obj\|stl", yup=, plate=)`, `load("x.blend")` (native, local Blender), `features(part)`, `load_csv`, `load_json`, `heightfield` (see [Data files](#data-files)) |
| `scene` | `scene` | `camera()`, `light()`, `lights()`, `world()` (the shot, see below), `group("a/b")` parent nodes, `inst(proto, at=[...], rot=, scale=, group=)` shared-mesh copies, `pivot("base"\|"center"\|"origin")`, `merge(...)`, `scatter(part, n, seed=)`, `\| intent(...)`. Multi-object export & rendering (`--scene` in CLI, `scene: true` in MCP `eval`/`export`, for `.glb`, `.blend`, `.obj`, `.3mf`, `.bambu.3mf`, `.stl`, `.step`, `.html`, `.png`, `.studio.png`, and `.svg`; `exportSceneBytes(format)` in JS/TS); `_`-prefixed locals and `del("name")`. |
| `expect` | `expect`, `checks`, `requirements` | Every `expect()` key with its tolerance and the report-only / strict behaviour (see [Requirements: `expect()`](#requirements-expect)). Not listed in the spec's `Topics` line; the spec's `Check:` line points to it. |

## Camera, lights and world

`camera()`, `light()`, `lights()` and `world()` set up the shot. They make no geometry and are stored on the scene, so every render of the scene reads them: the `.studio.png` path tracer, the `.png` preview, `.glb` / `.html` / `.blend` exports, the MCP server and the WebAssembly session. Each call replaces its earlier self (lights by name, rigs as a whole), so running a script again never doubles them. They are undone with the parts (`undo()`, a failed run, `rollback()`).

```text
units("mm")
cup = pot(80, 70) | mat("ceramic", color=(0.85, 0.35, 0.2), roughness=0.3)
camera("hero")          # or camera((140, -220, 120), (0, 0, 40), fov=30)
lights("product")       # or light("area", at=(-120, -120, 200), power=3, size=80) ...
world("white")          # or world(hdri="studio.hdr", rotate=90)
```

With none of the four calls, every output is byte for byte what it was before they existed.

**Where they apply.**

| Output | Camera | Lights | World |
| --- | --- | --- | --- |
| `.studio.png` (path tracer) | Used unless an explicit `--view` / MCP `view` names another view (`--view camera` asks for it) | Replace the built-in softboxes. With no `world()` the studio's backdrop sweep stays, its walls at half strength as a dim fill. Soft shadows from every light (next-event estimation with multiple importance sampling), deterministic | Replaces the studio walls and backdrop. `backdrop=false` drops the floor; an HDRI then shows behind the parts. `--bg light\|dark` picks the studio backdrop when there is no `world()` (and the plain backdrop of an HDRI world without `color=`); `world("studio"\|"dark")` wins over it |
| `.png` preview | The default view (`auto`) becomes one `size` x 7/9 `size` picture through the camera; an explicit view (`quad`, `iso` ...) is unchanged | The first light sets the key light direction | Not shown (the raster preview keeps its own background) |
| `.glb`, `.html`, `.blend` | A `camera` node (perspective `yfov`, or orthographic `xmag`/`ymag`) aimed down its local -Z, with `extras.codesculpt.target`; the `.html` viewer opens at it | `KHR_lights_punctual` nodes `light_<name>` aimed down local -Z: point and spot intensity in candela (`W x 683 / 4π`), the sun as a directional light in lux (its `strength`); an area light becomes a 90-degree spot (`W x 683 / π` candela) with its size in `extras`, and the export prints one `WARN` line | Not written (glTF has no environment); the same `WARN` line says so |

Positions and sizes are in model units; `.glb` stores them in metres, converted to Y-up like the meshes (`(x, y, z) -> (x, z, -y)`). Lights use physical units: a point light of `P` watts gives `P / (4π d²)` W/m² at `d` metres (an area light `P / (π d²)` facing it), and about 3 W/m² is a good exposure, which is what lights without `power=` get. A light whose power gives under 1/40 or over 12 times that at the parts gets a `WARN` with the power that would. `color=` is sRGB `0..1`, like `mat(color=)`. Importing a `.glb` ignores its cameras and lights.

The eval summary gets one line when any of them is set, for example `scene: camera hero fov=35 | 3 lights (area key ~0.084 W, area left ~0.038 W, area right ~0.038 W) | world white`.

**HDRI environment maps.** `world(hdri="studio.hdr")` lights the parts with an equirectangular Radiance `.hdr` map (RGBE, flat or run-length encoded, `-Y H +X W` or `+Y H +X W`; Z up, the map's centre column faces +X, `rotate=` turns it counter-clockwise about Z in degrees). The path tracer samples the map by brightness (with multiple importance sampling against the lights and the surfaces), so a small bright sun in the map gives clean shadows. With the default `backdrop=true` the parts stand on a floor in front of a plain backdrop (`color=` sets it); `backdrop=false` shows the map itself. The file loads like `load()` and `heightmap()` files: from the script's folder, inside `--root` for the MCP server, and from preloaded assets (by key) in the WebAssembly build. Limits: 256 MB per file and 8192 x 8192 pixels; maps wider than 2048 pixels are box-filtered down while they are read, and a decoded map is cached by content for the next render. OpenEXR (`.exr`) is not read: convert it to `.hdr` (Blender, GIMP, or `magick x.exr x.hdr`). Free CC0 maps: [Poly Haven HDRIs](https://polyhaven.com/hdris) (download the `.hdr` file).

## Invariant metrics (`MeshInvariants`)

| Field | Observation key | Strict requirement |
| --- | --- | --- |
| `watertight` | `WT=ok` / `WT=OPEN` | Must be `true` (`boundary_edges == 0` and every undirected edge shared by 2 half-edges). |
| `non_manifold_edges` | `NM=0` | Must be `0`. |
| `boundary_edges` | `B=0` | Must be `0`. |
| `consistent_winding` | Included in `ok` | Opposite half-edge orientation across shared edges. |
| `nan_verts` | Included in `ok` | Must be `0` (all vertex coordinates finite). |
| `degenerate_faces` | Included in `ok` | Area below `1e-12` or fewer than 3 vertices. |
| `volume`, `surface_area` | `vol=...` | Positive volume; compactness `volume / surface_area^1.5 >= 1e-9` (`MIN_COMPACTNESS`). |
| `verts`, `faces`, `genus` | `V=`, `F=`, `g=` | Reported for every named part along with `bbox`, `size`, and `tags`. |

## Unit conversion table (`crates/codesculpt-core/src/units.rs`)

| Symbol | Accepted aliases (case-insensitive) | Meters per unit | 3MF `model/@unit` |
| --- | --- | --- | --- |
| `um` | `micron`, `microns`, `micrometer`, `micrometers`, `micrometre`, `micrometres` | `1e-6` | `micron` |
| `mm` | `millimeter`, `millimeters`, `millimetre`, `millimetres` | `1e-3` | `millimeter` |
| `cm` | `centimeter`, `centimeters`, `centimetre`, `centimetres` | `1e-2` | `centimeter` |
| `m` (default) | `meter`, `meters`, `metre`, `metres` | `1.0` | `meter` |
| `in` | `inch`, `inches` | `0.0254` | `inch` |
| `ft` | `foot`, `feet` | `0.3048` | `foot` |

## Export and import formats

Import and export support are tracked separately below for core CodeSculpt (the native `codesculpt` CLI and `codesculpt-mcp` server, the npm WebAssembly build, and `codesculpt-server`):

| Format | Extension | Import (core) | Export (core) | Unit handling | Axis / notes |
| --- | --- | --- | --- | --- | --- |
| Binary glTF 2.0 | `.glb` | Yes (`load()`, `load_scene()`, `inspect`) | Yes (`--out`, `--scene`) | Scaled to meters (`meters_per_unit()`) on export; converted back to scene unit on import | Y-up ↔ Z-up conversion, PBR material factors, `TEXCOORD_0` UVs (kept from an imported file, or generated via `unwrap()`); the script's `camera()` and `light()`s as a camera node and `KHR_lights_punctual` lights (see [Camera, lights and world](#camera-lights-and-world)); supports multi-node `--scene` / `scene: true`. See the round-trip matrix below. |
| Wavefront OBJ | `.obj` | Yes (`load()`, `inspect`) | Yes (`--out`, `--scene`) | Raw model units (format has no unit field) | Z-up by default, with a `# up: Z` comment line. OBJ has no axis field and Blender, three.js and Maya write it Y-up: `load("x.obj", yup=true)` (or `inspect --yup`) turns such a file `(x, y, z) -> (x, -z, y)`, the same turn as `.glb`, and `yup=false` reads it as written. Without `yup=`, a `# up: Y` or `# up: Z` comment in the file's header decides, and a file without one is read Z-up. `obj_up("y")` (native CLI: `--obj-up y`) writes Y-up `(x, y, z) -> (x, z, -y)` with `# up: Y`, which those tools open upright. Export writes corner normals (`vn`, faces as `v//vn`) that follow `smooth()` / `flat()` like `.glb`, turned with the vertices under `obj_up("y")`. Polygons/triangles (`v`, `f` geometry only on import; CR, LF and CRLF line ends); supports multi-object `o <name>` `--scene` / `scene: true`. |
| Binary / ASCII STL | `.stl` | Yes (`load()`, `inspect`) | Yes (binary `.stl`) | Raw model units (format has no unit field) | Z-up both ways (slicers read STL Z-up); `yup=` has no effect and gives a `WARN`. Triangulated mesh; supports combined `--scene` / `scene: true`. |
| glTF 2.0 (JSON) | `.gltf` | Yes (`load()`, `load_scene()`, `inspect`, `convert`) | No (write `.glb`) | As `.glb` | Read like `.glb`. Buffers come from `data:` URIs or from files next to the `.gltf` (or in a folder below it), read under the same folder rules (`--root`) and the same 32 MiB limit as the `.gltf`; a buffer `uri` with a scheme, an absolute path or `..` is refused, and nothing is fetched from the network. A WASM session needs the buffer files attached with `insertAsset()` under the `.gltf`'s folder (the npm CLI and MCP server do this). |
| Stanford PLY | `.ply` | Yes (`load()`, `inspect`, `convert`; ASCII, binary little- and big-endian) | Yes (binary little-endian; `--out`, `--scene` merges the parts) | Raw model units (format has no unit field) | Z-up both ways (`yup=` has no effect and gives a `WARN`). Triangles; vertex colours (`red green blue [alpha]`) from `vcolor()` and material colours, read back as colours. A file with no faces (a point cloud) is refused. |
| Object File Format | `.off` | Yes (`load()`, `inspect`, `convert`; `OFF`, `COFF`, `NOFF`, `STOFF` headers) | Yes (`--out`, `--scene` merges the parts) | Raw model units (format has no unit field) | Z-up both ways. Geometry only on export (triangles); face colours are read on import. |
| Additive Manufacturing File | `.amf` | No | Yes (`--out`, `--scene`) | Written in millimetres (`unit="millimeter"`), scaled from the scene unit | Z-up. One object per part, one volume per material, colours as AMF materials. Opens in slicers such as OrcaSlicer. |
| X3D | `.x3d` | No | Yes (`--out`, `--scene`) | Scaled to meters, the X3D unit | Y-up, as X3D expects. XML encoding; `group()` paths as nested `Group` nodes, one `Shape` per material with `Material` colour and transparency, `creaseAngle` from `smooth()`. |
| Collada 1.4.1 | `.dae` | No | Yes (`--out`, `--scene`) | Model units, declared in `<unit>` | Z-up declared in `<up_axis>`. `group()` paths as nested nodes, Lambert effects with colour and transparency, per-corner normals that follow `smooth()` / `flat()`. |
| Universal Scene Description | `.usda`, `.usdz` | No | Yes (`--out`, `--scene`) | Model units, declared as `metersPerUnit` | Y-up stage. `group()` paths as nested `Xform`s, `UsdPreviewSurface` materials (colour, metallic, roughness, opacity, emission), `displayColor`, normals that follow `smooth()` / `flat()`. `.usdz` is an uncompressed, 64-byte-aligned package that also carries the photo textures of `mat(maps=...)`; it passes `usdchecker --arkit` (AR Quick Look). |
| STEP AP214 | `.step`, `.stp` | No in core (opt-in `codesculpt-cad` crate: `codesculpt-cad import-step part.step --out part.glb`, then `load()` the `.glb`) | Yes (`--out`, `--scene`) | Declares model unit in header | Lifts analytic B-Rep surfaces (`PLANE`, `CYLINDRICAL_SURFACE`, `CONICAL_SURFACE`, `SPHERICAL_SURFACE`, `TOROIDAL_SURFACE`) with exact analytic edges on tagged primitives/booleans, and falls back to watertight planar facets (`PLANE` faces) on untagged, imported, or deformed meshes; supports multi-solid `--scene` / `scene: true` as an AP214 assembly, where `group("a/b")` paths become nested sub-assemblies. |
| 3D Manufacturing Format | `.3mf` | Yes (`load()`, `load_scene()`, `load_solid()`, `inspect`, `view`, `slice`) | Yes (`--out`, `--scene`) | Declares `model/@unit`; on import, converted from the file's `unit` (millimetres if none) to the scene unit | Z-up by the 3MF spec (`yup=` has no effect and gives a `WARN`). Plain 3MF files and Bambu Studio / OrcaSlicer / PrusaSlicer projects: every build item becomes a part, colours come from filament slots or 3MF materials, `plate=N` reads one plate of a multi-plate project ([details](maker.md#loadfile3mf-plate-and-load_scenefile3mf-plate)); supports multi-object `--scene` / `scene: true`. |
| Bambu Studio project | `.bambu.3mf` | Yes (read as `.3mf`) | Yes (`--out`, `--scene`) | Written in millimetres | Multi-colour slicer project for Bambu Studio, OrcaSlicer and PrusaSlicer: one filament slot per colour, `group()` parts as one object, `color_change(z, slot)`, `layer_colors()` filament swaps by height (Bambu/Orca layer-slider changes, PrusaSlicer `M600`), real plates after `arrange()`, per-object `\| print(...)` settings. See [How to print and share](../how-to/print-and-share.md#export-a-multi-colour-project-bambu3mf). |
| HTML viewer | `.html` | No | Yes (`--out`, `--scene`; `codesculpt view` for several models) | Shows sizes in the scene unit | One self-contained offline WebGL page with the model embedded as glTF. |
| PNG preview | `.png` | No (`heightmap()` and `trace()` read PNG pictures, not meshes) | Yes (`--render`, `codesculpt render`) | Scale-invariant framed view | Pure-Rust software rasterizer (4-view `quad` default; single views `front\|back\|right\|left\|top\|iso`); supports `--scene` / `scene: true`. |
| Studio still | `.studio.png` | No | Yes (`--out`, `--render`, `--scene`) | Scale-invariant framed view | Path-traced product shot (`--spp`, `--view`, `--size`; `--bg dark` on the native CLI). |
| Animated GIF | `.gif`, `.studio.gif` | No | Yes (`--out`, `--render`; native CLI and MCP, WASM `session.animate`) | One framing for the whole clip | Looping clip of an [animated script](#animation) or a turntable (`--turntable`): preview renderer, or path-traced for `.studio.gif`. |
| YUV4MPEG2 video | `.y4m`, `.studio.y4m` | No | Yes (as `.gif`) | One framing for the whole clip | Uncompressed 4:2:0 frames for `ffmpeg`. A `.png` / `.studio.png` output of a clip writes numbered frames instead. |
| SVG blueprint | `.svg` | No (`outline()` extrudes SVG shapes) | Yes (`--draw`, `codesculpt draw`) | Dimensioned in model units | 3-view orthographic engineering drawing; supports `--scene` / `scene: true`. |
| PDF blueprint | `.pdf` | No | Yes (`--draw x.pdf`, `codesculpt draw --out x.pdf`, `--out x.pdf`) | Dimensioned in model units | The same drawing on one A4 landscape page (vector lines, Courier text); supports `--scene` / `scene: true`. |
| Data | `.csv`, `.json`, `.asc` | Yes (`load_csv()`, `load_json()`, `heightfield()`) | No | Numbers as written | See [Data files](#data-files). |
| Blender scene | `.blend` | Native only, through a local Blender (`load()`, `load_scene()`, `codesculpt from-blender`) | Yes (CLI & MCP via local Blender bridge) | Scaled to meters via `.glb` bridge on export; the file's unit scale converted on import | Both directions run a local Blender executable (`BLENDER_BIN` or `blender` on `PATH`): export imports CodeSculpt's `.glb` and saves `.blend`; import reads every visible object with its modifiers applied, on a scratch copy. Refused in WASM and with `--no-fs`. |
| Autodesk FBX | `.fbx` | No | No | — | Not supported directly; convert to or from `.glb` in Blender or your DCC tool. |

### Converting files (`codesculpt convert`)

`codesculpt convert IN OUT` reads any importable mesh file and writes it in the format of `OUT`'s
extension (`.glb`, `.obj`, `.stl`, `.3mf`, `.bambu.3mf`, `.step`, `.ply`, `.off`, `.amf`, `.x3d`,
`.dae`, `.usda`, `.usdz`, `.html`), the same in the native CLI and `npx codesculpt convert`:

- `--from UNIT` is the unit of the numbers in a file without one (`.stl`, `.obj`, `.ply`, `.off`;
  default `mm`). `.glb`, `.gltf`, `.3mf` and `.blend` carry their own unit, which is used.
- `--to UNIT` is the unit of the output (default: `--from`), so `--from in --to mm` scales by 25.4.
- `--scene` keeps every part (glTF nodes and their `group()` paths, 3MF objects); without it the
  file is merged into one part named after it.
- An existing `OUT` is kept unless `--force`. An existing `.3mf` that CodeSculpt did not write, or
  that a slicer has saved since, is never replaced, `--force` or not.

Open meshes convert as they are (no watertight check); the size limits of `load()` still apply. See also
[CLI reference](cli.md#convert).

### Customizer pages (`.html` of a script with `param()`)

When the script declares parameters, an `.html` output (`codesculpt eval --out x.html`, MCP `eval`
`out`, the playground's `.html` download) is the 3D viewer plus a **Customize** panel: a slider and
number box for numbers with `min` and `max`, a number box for other numbers, a list for `choices`,
a checkbox for `true`/`false` and a text field for text. Changing a value runs the script again in
the page with the CodeSculpt WebAssembly engine, which the page carries (packed with deflate, about
1.7 MB for the whole page), so it works offline and nothing is sent anywhere. The panel also has
Reset, Copy link, and STL, 3MF and `.bambu.3mf` downloads of the current values (named like
`tag-width-80.stl`). The page opens with the values of the run that wrote it; a link
`x.html#p.width=80&p.name=BEN` opens it with other values (other viewer hash options such as
`view=top` still work). It needs a browser with WebAssembly and `DecompressionStream` (Chrome 80+,
Firefox 113+, Safari 16.4+).

Customizer pages come from the npm CLI and MCP server (`npx codesculpt eval x.sculpt --out
x.html`), the playground, the hosted MCP Docker image, and native `codesculpt` / `codesculpt-mcp`
binaries built with `--features customizer`. A default native binary does not carry the engine: it
writes the plain viewer and a `NOTE:` that says where pages come from.

A script that reads files (`load`, `outline`, `heightmap`, `trace`, a `.ttf` font, a picture in
`displace`) cannot run again in the page: the native CLI prints a `NOTE:`, and the page shows the model as
written and an error when a value changes. A script without `param()` gets the plain viewer, byte
for byte the same as before.

### What survives a `.glb` import → export round trip

`load("asset.glb")` is a geometry and PBR-factor importer, not a full glTF scene passthrough. Distinguish between attributes preserved from an input `.glb` and attributes generated fresh by CodeSculpt operators before export:

| glTF 2.0 data | Imported on `load()` | Exported on `.glb` write | Notes |
| --- | --- | --- | --- |
| Positions & triangles (`POSITION`, `indices`, mode `4`) | Yes | Yes | Y-up converted to Z-up on import (legacy Z-up GLBs auto-detected; override with `yup=true\|false`), scaled between meters and `Scene.unit`, and vertices welded. |
| Node hierarchy, world transforms & `EXT_mesh_gpu_instancing` | Baked to world coordinates | Re-emitted per named part/instance | `load()` merges visual primitives into one part in world space; `read_glb_parts()` splits per visual node while skipping `UCX_*` collision and `*_LOD1+` helper nodes. `load_scene()` keeps each part's named ancestor nodes as its `group()` path, so a `--scene` export writes those parent nodes again; their transforms stay baked into the parts, and the re-emitted parents carry the identity transform. Export writes clean single-part or `--scene` node hierarchies. |
| PBR scalar/color factors (`name`, `baseColorFactor`, `metallicFactor`, `roughnessFactor`, `emissiveFactor`, `doubleSided`, `KHR_materials_emissive_strength`, `KHR_materials_transmission`, `KHR_materials_ior`) | Yes | Yes | Linear ↔ display sRGB conversion; `alpha < 1` exports `alphaMode: "BLEND"`. |
| Image textures (`baseColorTexture`, normal/roughness/metallic/AO maps, `images`, `samplers`) | Dropped | Yes, for `mat(map=...)` photo maps | `baseColorTexture`, `metallicRoughnessTexture` and `normalTexture` with generated `TEXCOORD_0` (see [Photo textures](#photo-textures)); an imported file's textures are not kept. |
| UV coordinates (`TEXCOORD_0`) | Yes (float, normalized unsigned byte or short) | Yes, when the part has UVs | Imported UVs are written back unchanged; they survive `move`, `rot` and `scale`, while booleans such as `cut` drop them. `\| unwrap(...)` generates new LSCM UVs. A part with no UVs exports none, unless it has photo maps (their projection is written as UVs). |
| Normals (`NORMAL`) & tangents (`TANGENT`) | Dropped | Recomputed on export | Normals are angle-weighted and smooth across edges under 35 degrees, so curved surfaces shade smooth and sharper edges stay hard; `\| smooth(angle)` or `\| flat()` changes one part, a bare `smooth(...)` or `flat()` (or `--smooth DEG`) every part. Tangents are not written. |
| Vertex colors (`COLOR_0`) | Yes | Yes, for parts that have them | `\| vcolor(...)` paints per-corner colors. Moving, rotating, scaling, `smooth()`, `mirror()`, `decimate()` and booleans (`add`, `cut`, `intersect`) preserve them. Booleans interpolate colors on split faces. Faces from an unpainted part keep their material color. `.png` previews and `.studio.png` renders show them too, times the part's material color. |
| Cameras & lights (`cameras`, `KHR_lights_punctual`) | Dropped | The script's `camera()` and `light()`s | An imported file's cameras and lights are ignored. Export writes one camera node and one node per light, in metres and Y-up; area lights become 90-degree spot lights and `world()` is not written (one `WARN` line). |
| Skeletons, skin weights (`JOINTS_0`/`WEIGHTS_0`), morph targets, animations | Dropped | Not exported | Handled downstream in Blender or dedicated companion tools. |

Import safety budgets:

- `.glb`, `.obj` and `.stl` (`crates/codesculpt-core/src/import.rs`): 32 MB max file size and 200,000 faces per import; a `.glb` also stops at 4,096 mesh instances and 16,384 node visits.
- `.3mf` (`crates/codesculpt-core/src/import_3mf.rs`): 256 MB max file size, 512 MB per decompressed zip entry, 8,000,000 triangles over all imported parts (set `CODESCULPT_3MF_MAX_FACES` to change it), and components nested at most 16 deep.
- After import, a part over the scene's per-part face budget (200,000 by default) needs `--max-faces N` (`0` turns the budget off); `codesculpt view` has no per-part budget.

### Blender interoperability and companion boundaries

CodeSculpt focuses on fast headless procedural solid/mesh modeling, strict-by-default manifold booleans, CAD/slicer exports, engineering blueprints, and lightweight studio previews:

- **Use CodeSculpt** to construct parametric geometry, run CSG booleans/bevels/shells, verify watertightness and clearances, and export `.glb`, `.step`, `.3mf`, `.bambu.3mf`, `.stl`, `.obj`, `.html`, `.svg`, `.png`, `.studio.png`, or hand-off `.blend` files. It reads existing `.blend` files through a local Blender (`load()`, `load_scene()`, `codesculpt from-blender`).
- **Hand off to Blender or companion tools** for editing `.blend` scenes, rigging and skinning, keyframe animation, organic sculpting, image texture painting / map baking, and film-quality rendering. See [`ROADMAP.md`](../../ROADMAP.md) for the companion-app boundary and the [Goal Planner guide](../../examples/goal-planner/README.md) for multi-engine pipelines (`Hullyeah` for mesh conditioning/colliders, `BoneDry` for rigging/animation, `Jolteon` for lighting/rendering).
