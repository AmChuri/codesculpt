# Changelog

## 0.8.0 — 2026-12-25

### Upgrade notes

- `inset()` on several flat faces that touch (for example a top cap that a boolean split into
  triangles, a `pipe` top or a `text3d` cap) now borders the whole flat region once, instead of
  each face. A selection that used to make one pit per face now makes one groove.
- `bevel("all")` and `bevel("horizontal")` skip edges between coplanar faces (triangulation
  edges of a flat cap), so a plate with a hole gets fewer, cleaner bevels (upstream #838).
- OBJ export writes per-corner normals (`vn`, faces as `v//vn`) that follow `smooth()`/`flat()`
  (upstream #897).
- Face selectors `max_z`, `min_x`, ... and the rim edge selectors use a tolerance scaled to the
  part. Parts under about 1.1 mm (or thinner than 0.011 mm along the tested axis) select only the
  faces at the extreme; larger parts select exactly as before.
- Flat-shaded faces turned away from the key light no longer get key light in `--render` previews,
  so the front face of a box in the iso view is a little darker.
- `codesculpt-print export` keeps the part where the script put it (`--placement fixed`, the new
  default) instead of re-centring it on the bed; pass `--placement auto` for the old behaviour.
- codesculpt-print no longer writes over an existing `.3mf` that a slicer saved or another program
  wrote. Its own print `.3mf` holds slicer settings, so re-exporting over it is refused too: write to
  a new name, or set `CODESCULPT_OVERWRITE_SLICER_3MF=1`.
- `| smooth(0)` now means flat shading. List comprehensions may make up to 2,048 items (was 512).
- New built-in names (`rect2d`, `circle2d`, `offset`, `merge`, `hull`, `noise`, `scatter`,
  `capsule`, `ellipsoid`, ...): a script's own `def` with the same name still wins.
- Native builds do not embed the customizer engine by default: an `.html` output of a script with
  `param()` is the plain viewer (with a NOTE) unless the binary is built with `--features customizer`.
  The npm CLI and MCP, the playground and the hosted MCP image make customizer pages.

### Added

- Scene camera, lights and world in scripts: `camera("hero")` (or `iso`, `front`, `top`, ...,
  `dir=`, or `at`/`look`/`fov`), `lights("studio"|"product"|"rim"|"outdoor"|"night")`,
  `light("area"|"point"|"spot"|"sun", at=, power=)` placed and powered from the parts when only
  the kind is given, and `world("white"|"dark"|"sky")` or `world(hdri="x.hdr")` (Radiance `.hdr`,
  importance-sampled). `.studio.png` renders through them, the `.png` preview uses the camera and
  key light, and `.glb`/`.html` carry the camera and `KHR_lights_punctual` lights. Re-running a
  script replaces them instead of adding more; `del("light:*")`, `del("camera")`, `del("world")`
  remove them. A script without them renders exactly as before. Example:
  `examples/scene/lit_product.sculpt`.
- Customizable models: `W = param("width", 64, min=44, max=120, step=1, label="Width (mm)")`
  (numbers, choices, booleans, text; `group=` for sections). Override with `eval --set width=80`,
  MCP eval `params: {"width": 80}` (that call only) or `session.setParams()`. An `.html` output of
  a script with params is a customizer page: sliders and menus re-run the script in the browser,
  STL/3MF/.bambu.3mf downloads and share links. The npm CLI and npm MCP server, the playground
  and the hosted MCP image make these pages; native builds do with `--features customizer` (off by
  default, so the binary stays small; without it the plain viewer is written with a NOTE).
- `expect(part, ...)`: requirements checked in the same run, so an agent states what it wants and
  reads one line per failure with the fix (`size=`, `min_size=`, `max_size=`, `fits=` with
  `clearance=`, `touches=`, `no_overlap=`, `min_wall=`, `volume=`, `mass=`, `watertight=`,
  `bodies=`, `on_bed=`, `centered=`, `holes=`, `printable="a1"`). Report-only by default
  (`EXPECT: 4/5 ok` plus `EXPECT FAIL` lines); `eval --strict-expect` (exit 4, nothing written) and
  MCP `strict_expect: true` roll the run back. `bench/expect_turns.py` measures the saved turns.
- Maker features: `lithophane("photo.png", width=100)` (backlit photo panel, dark = thick; flat,
  curved or cylinder lamp shade, stands on its own foot); `| emboss("ADA")` and `| deboss(...)`
  wrap text round a cylinder, cone or vase side or project it onto a face; `split_for_bed(part,
  printer="a1")` cuts a too-big part into numbered pieces with dowel holes (slip fit) and pins,
  arranged on plates; `layer_colors([(0, "white"), (3.2, "red"), (6, "black")])` swaps filament by
  height for the whole print (Bambu/Orca filament changes, PrusaSlicer `M600`). Examples in
  `examples/maker/`.
- Animation: one `animate()` line (48 frames at 24 fps; `frames=`, `fps=`, `seconds=`,
  `turntable=true`) re-runs the script per frame with `t` (seconds), `frame`, `frames` and `fps`;
  helpers `lerp`, `ease`, `pingpong`, `wave`. `--render clip.gif`, `clip.studio.gif`
  (path-traced), `clip.y4m` or a numbered PNG sequence; `--frames`, `--fps`, `--turntable` on the
  CLI. `camera()`, `light()` and `world()` are re-evaluated per frame, so a camera can orbit.
  Own GIF and Y4M writers (no new dependencies). The hosted MCP server returns clips as download
  links and refuses path-traced clips (30 s limit). Examples in `examples/animation/`.
- Photo textures: `mat("oak", map="oak.jpg")` (box-projected, tile size from the part), or
  `maps="oak"` for a downloaded set (`_color`/`_rough`/`_normal`/`_bump`, JPEG or PNG), with
  `rough_map=`, `bump_map=`, `normal_map=`, `bump=`, `tile=` and `project="uv"`. `.studio.png`
  draws colour, roughness and relief; the `.png` preview draws the colour; `.glb` embeds the
  pictures with generated UVs. Other outputs get the pictures' mean colour; STL/3MF geometry is
  unchanged. Own PNG and baseline-JPEG decoders (no new dependencies). The npm CLI and npm MCP
  server load the files too (`maps=` folders stay inside `--root`). Example:
  `examples/materials/photo_texture.sculpt`.
- Hosted MCP server: `codesculpt-mcp --http` serves the same tools over Streamable HTTP for
  claude.ai and ChatGPT connectors (files come back as download links; optional bearer token,
  per-session limits, `Dockerfile.mcp`). See `docs/how-to/remote-mcp.md`.
- `load("x.obj", yup=true)` stands a Y-up OBJ (Blender, three.js) on Z; a `# up: Y` or `# up: Z`
  comment in the file is honoured when `yup=` is not given. OBJ exports carry `# up: Z`, and
  `obj_up("y")` in a script (or `eval --obj-up y` on the native CLI) writes Y-up OBJ. `yup=` on
  STL, 3MF or `.blend` now warns instead of being ignored (upstream #801).
- npm CLI: `codesculpt inspect [--unit] [--yup|--no-yup] [--json] [--full] FILE`, the same report
  as the native CLI, and `session.inspectAsset()` in the library (upstream #794).
- Print MCP (`codesculpt-print --mcp`): with `heatmap_out` the heatmap PNG also comes back inline
  as an image block (upstream #797).

### Changed

- Faster kernel (upstream Sculta 0.5 speed series): Boolean splitting and welding, BVH builds,
  triangulation, validation, STL reading and PNG checksums. Bench scripts run about 20% faster
  (lattice-sphere 975 to 714 ms) and every example's output is byte-identical.
- Shorter language spec for LLMs: `codesculpt spec` went from 1,112 to 906 `o200k` tokens before the
  0.5 ports and 2D sketches; with all of them it is 972, and the four MCP tools are 1,484 (were 1,610). Details for parameters, animation and checks moved to new inspect
  topics `params` and `anim` (and `expect`, now listed); `mat` texture keys are in topic `uv`.
- Print MCP replies are compact JSON (about 30% fewer bytes), and `top_candidates` lists up to 5
  runner-up orientations by score without repeating `best` (upstream #797).

- `codesculpt doctor [--json]`: version, platform, MCP roots, slicers and Blender found, customizer
  build. It only checks files; it runs nothing and uses no network (upstream #757).
- MCP prompts (`print-part`, `fit-parts`, `review-model`) and the spec as resources
  (`codesculpt://spec` and `codesculpt://spec/<topic>`), in the native, npm and hosted servers.
  Resources are fixed text: no URI reads a file (upstream #859).
- codesculpt-print: `--placement fixed|auto` (export keeps your coordinates by default, check
  can report the bed pose), `--spec` bore/size contracts verified on the mesh, `--calibration`
  measured bore corrections, and a `fit` command for the bore of a shaft with a named clearance
  (default `slip`, 0.25 mm per side, the same presets as `fit()` and `expect()`).

- Render benchmark against Blender 5.2 (`bench/render_bench.py`, results in
  `bench/results/render_2026-12-25.md` with a contact sheet): studio, lit, HDRI, textured stills,
  quick previews and turntable GIFs, matched camera, lights, samples and denoising.

- Language features from upstream Sculta 0.5: comprehension filters (`[e for x in xs if c]`),
  chained comparisons, list and string slicing, `exp`/`log`/`sign`/`hypot`/`linspace`,
  `deform("shear")`, `hull()`, `ellipse`/`superellipse`/`lens` outlines, `nurbs_surface()`, helical
  gears (`gear(..., helix=)`), bevel and fillet profile `shape=`, `chord_tol()` (round parts get
  enough segments for a chord error you choose), function values (`(p, n) -> expr`) for
  `uv(fn=)` and `vcolor(fn=)`, and `box_uv()` grain and atlas UVs. Example:
  `examples/maker/gear-stand.sculpt`.

- Core mesh APIs for Rust users from upstream Sculta 0.5: `boundary::winding_plan`,
  `box_grid::box_frame`/`sharp_box_grid`, `bridge_loops`, `split_edge_fans`, soft-selection
  weights (`influence`), quad-ring cuts, per-face inset, island and topology reports, weld,
  dissolve, bisect and unsubdivide plans.
- codesculpt-cad: workplanes, joints, analytic trimmed solids (exact volume only where it is
  exact) and a 2D sketch constraint solver, with MCP tools `cad_resolve_workplane` and
  `cad_solve_sketch`.

- More file formats: export `.ply` (with vertex colours), `.off`, `.amf`, `.x3d`, `.dae`, `.usda` and
  `.usdz` (passes `usdchecker --arkit`, opens in AR Quick Look) from the CLI, both MCP servers and
  the JS API; `load()`, `load_scene()` and `inspect` read `.ply`, `.off` and `.gltf` (with its
  buffer files, kept below the `.gltf`'s folder and inside `--root`).
- `codesculpt convert IN OUT [--from UNIT] [--to UNIT] [--scene] [--force]` (native and npm): any
  mesh file we read to any format we write. An existing OUT needs `--force`, and a `.3mf` that a
  slicer saved or another program wrote is never replaced, even with `--force`.

- Geometry and data features from upstream Sculta 0.5: `ellipsoid()`, `capsule()`, `merge()` (one
  mesh without a boolean), `heightfield()` (`.asc` grids or lists), `load_csv()` and `load_json()`
  (through the same file checks as `load()`), `offset(d)`, `conform()`, seeded `noise()` and
  `deform("noise")` (same bits native and WASM), `scatter()`, `vcolor(ramp=)`, `| intent()` to mark
  lint findings as wanted, and A4 PDF blueprints (`--draw x.pdf`). Example:
  `examples/scene/rock-garden.sculpt`.

- 2D sketches: `rect2d`, `circle2d`, `poly2d`, `slot2d`, `text2d` and exact 2D booleans (`union2d`,
  `cut2d`, `intersect2d`, holes kept), `offset2d`, `fillet2d`, `chamfer2d`, moves and arrays, used by
  `extrude2d`, `revolve`, `loft` and `sweep`: `extrude2d(rect2d(60, 40) | fillet2d(6) |
  cut2d(circle2d(5)), 0, 5)`. `smooth_add`, `smooth_cut` and `smooth_intersect` blend two parts with
  a rounded seam. Inspect topic `sketch`; example `examples/sketch_plate.sculpt`.

### Fixed

- codesculpt-print never writes over a `.3mf` that a slicer saved or another program wrote
  (CLI and MCP export, orient and prep, and heatmap PNGs), the same rule as `codesculpt` itself.
  It was the one writer without the check.
- Cutting a sphere from a cylinder of the same radius on its axis no longer fails strict mode
  with "self-intersecting surface" (upstream #802).
- `bend()` (and other deforms) on a part with several shells no longer turns an outer shell
  inside out (wrong volume) under strict mode (upstream #819).
- `.glb` with translucent vertex colours gets a BLEND material, so viewers show the alpha
  (upstream #803).
- OBJ files with old Mac (CR-only) line ends load (upstream #845).
- `top_rim` on a part with a hole warns that it skipped the hole rim and names `horizontal`
  (upstream #839).
- The export NOTE for a scene of instances names the omitted parts, and `inspect`/`export` accept
  lint instance names such as `s_0` (upstream #808, #809).
- Hardening: STEP colour lookup no longer takes exponential time on a crafted file (upstream
  #906); NURBS degree and STEP knot multiplicities are bounded before allocating (upstream #682);
  the npm library reads wasm32 pointers above 2 GiB correctly (upstream #816).
- MCP `export` of a `.studio.png` ran the quick preview renderer; it now runs the path tracer.
- Loading the same texture picture from two threads at once could give two separate decoded
  copies; the first decode is now shared.
- The repair hints for `cboreHole(...)` and `cskHole(...)` never showed (the name was lowercased
  before matching).
- Scripts with Windows line endings (CRLF): `\` line continuation works, and strings that span a
  line break no longer keep the carriage return (upstream #798).
- `inset()` after `cut`, `union` or `bisect` no longer fails with "amount does not fit face" on the
  triangulated cap (upstream #799).
- `faces="max_z"` (and the other extreme selectors) no longer select every face of a sub-millimetre
  part in a metre scene; `X>0`, `Y<1`, `Z>0` work in upper case (upstream #795).
- Flat shading used `abs()` of the key-light angle, lighting faces from behind (upstream #796).

## 0.7.0 — 2026-12-17

### Upgrade notes

- A line that starts with `+ - * / % < > <= >= == != = and or else` (outside brackets) is now an
  error. It used to start a statement whose value was thrown away. End the line above with the
  operator or wrap the expression in `( )`; a leading `|` works as before.
- New run limits: 1,000,000 `def` calls and 1,000,000 comprehension steps per run (were 2,048 and
  8,192), and a work budget of 50 M interpreter steps (about 5 s).
- A script without `units()` (or `--unit`) gets a `fix:` prefix on its `PRINT` line and a `fix`
  field in the `--json` print object.
- The floating-island count and z on the `PRINT` line changed: each island is counted once (some
  counts halve), and the z is the lowest island's, the same on every run.
- The MCP servers (native and npm) refuse unknown or mistyped tool arguments before running
  anything.
- Small geometry changes: closed `sweep()` / `tube()` loops on paths that are not flat,
  `shell(t, open_top=true)` on leaning walls, and `lay_flat()` on parts with holes.
- Multi-plate Bambu Studio / OrcaSlicer 3MF imports lay the plates left to right with part names
  prefixed `p1_`, `p2_` ... (`load("x.3mf", plate=N)` reads one plate where it stands).
- GLB `TEXCOORD_0` UVs are kept.
- A GLB that requires `KHR_meshopt_compression` is refused.
- `codesculpt-cad import-step` refuses an incomplete import unless `--no-strict`.
- `codesculpt inspect` skips the plane and cylinder search above 300,000 faces (`--full` forces
  it).
- Removed files: `assets/readme_benchmarks.png`, `assets/readme_quad_views.png`, `assets/launch/`,
  `docs/showcase.html` and `bench/build_launch_assets.py`.
- New `WARN` lines (exit code unchanged, also under `--strict`): a mesh list assigned to a name
  (`posts = [...]`) is not a part and is not exported; `mat()`, `color()` and `vcolor()` warn for
  each value they clamp.
- `extrude2d(holes=)` stops with an error naming the hole when a hole touches or leaves the outline
  or holes overlap, touch or nest (a nested hole used to build a wrong solid).
- `--scene` STEP export nests `group()` paths as sub-assemblies; a scene with one grouped part is
  now an assembly.
- `--render` PNGs draw crease lines on edges sharper than 30.5 deg (was the 35 deg auto-smooth
  angle); a few models gain short lines.
- The npm CLI and MCP server refuse to overwrite a `.3mf` that a slicer saved or that CodeSculpt
  did not write, as the native tools do (`CODESCULPT_OVERWRITE_SLICER_3MF=1` allows it).
- `extrude2d(holes=)` refuses a wall thinner than 1e-6 of the part's size (such walls used to
  build only when they were above 1e-7).

### Added

- `--scene` STEP export keeps `group("a/b")` paths as nested sub-assemblies (one `PRODUCT` per
  group; upstream #789); scenes without groups write the same file as before.
- Print plates. `arrange(printer="a1")` (or `bed=(w, d)`, `gap=5`, `parts=`, `plate=`, `rotate=`,
  `tower=`) packs every object (a part, a `group()`, an instance) onto printer beds: bottom-left
  MaxRects on footprints, largest first, an object may turn 90 deg about z but keeps its face down, a new
  plate when one is full, each plate centred, `z = 0`. Multi-colour plates keep the back-left 60 mm corner
  for the prime tower, and an object with its own layer height gets its own plate there (Bambu/Orca refuse
  a prime tower over mixed layer heights). One line reports it:
  `arrange: 22 parts on 2 plates (a1 256x256): plate 1 13 parts 58%, plate 2 9 parts 34%`. Plates sit side
  by side in the scene (plate n at x = (n - 1) * (bed + 20 mm)); `--print` checks each plate on its own.
- `copies(part, n)` prints a part, or its whole group, n times: the copies are instances named
  `tile_2` ... (one `instances:` line), each its own object, with the part's colour and print settings.
- `.bambu.3mf` writes real slicer plates after `arrange()`: one Bambu Studio / OrcaSlicer `<plate>` per
  bed, objects at the slicer's plate grid offsets (the rule `load()` already decoded, now shared in
  `codesculpt_core::arrange`), and `Metadata/codesculpt_layout.config` with the bed so `load()` reads
  other beds back right. PrusaSlicer has no plates in 3MF and loads every plate onto its one bed.
  Instances in a `group()` now form one object, like parts.
- Per-object slicer settings: `part | print(layer=0.12, infill=15, walls=3, top=, bottom=, ironing=,
  support=, brim=, pattern=)` or `print(part_or_group, ...)` write Bambu/Orca object keys
  (`layer_height`, `sparse_infill_density`, `wall_loops`, `ironing_type` ...) and PrusaSlicer object keys.
  Checked with OrcaSlicer 2.4: 0.12 mm layers on one object beside 0.2 mm, ironing on one object, and
  infill/walls raising that object's grams.
- `codesculpt slice` slices multi-plate projects at the places they were laid out (`--arrange 0`),
  reports time and grams per plate (`2 plates (1: 3h13m 117.83 g, 2: 1h28m 56.84 g)`, JSON `per_plate`),
  takes `--plate N`, sets the prime tower spot on every plate (plates 2+ kept Orca's default and ran off
  an A1 mini), and arranges a script again when `--printer` has another bed. PrusaSlicer stops on a
  multi-plate project.
- New `trace("img.png", z0, z1, width=|height=|scale=, threshold="auto", invert=false, smooth=0,
  simplify=, min_area=, stroke=, holes=true, center=true)`: extrudes the dark shapes of a drawing,
  logo, silhouette or photo of a cut-out (transparent pixels are background). Sub-pixel marching
  squares at the Otsu mid-tone, Douglas-Peucker that never lets outlines cross, holes by nesting,
  any number of holes per piece (constrained Delaunay caps, no booleans). `stroke=2.4` grows or
  thins every line of line art to 2.4 mm, so a pen drawing becomes a stencil; `min_area` drops
  specks. Traced the star-tile stencil reference (1254 px) in 75 ms with the hand-made stencil's
  area to 0.1% and its 18 holes; a 1000 x 1000 picture with 196 holes in one plate takes about
  0.1 s. Works on uploaded assets (WASM `insertAsset`). The PNG reader unfilters row by row,
  3.5x faster on a 12 MP photo, and names JPEG, GIF, WebP, BMP, TIFF and HEIC files it cannot
  read instead of "unsupported format".
- `spline()`, `bspline()` and `nurbs()` take `interp=true` for a curve through every point (centripetal
  Catmull-Rom, no loops on uneven spacing; `segs=` pieces in all, every point a sample). The docs now say
  the default curve approximates: it passes through the first and last point only.
- From upstream Sculta (the other merged changes are under Fixed): #592 `icosphere(r, subdiv=1)`
  (compact `ico`), 20 * 4^subdiv near-equal triangles (#531 Sukhpal Gill, #554 MSedge); #593 (#532,
  Sukhpal Gill) `"tile_" + i` joins strings and numbers.
- Studio renders take a dark studio: `--bg dark` (or `CODESCULPT_STUDIO_BG=dark`) gives a near-black
  sweep, dimmed walls and a rim light behind the part. The light studio is unchanged (same pixels).
- `install.sh`: one-line install for macOS and Linux
  (`curl -fsSL https://raw.githubusercontent.com/AmChuri/codesculpt/main/install.sh | sh`). Picks the release build
  for the machine, checks its SHA-256 (release `.sha256` file or GitHub's asset digest), installs `codesculpt` and
  `codesculpt-mcp` to `~/.local/bin`, prints the PATH line if needed. README and site install sections rewritten:
  script, manual download per platform, npm (and what is native-only), Homebrew, Cargo, check, agent setup,
  optional slicer/Blender, uninstall. Linux release tarballs now ship a `.sha256` file too.
- Homebrew: `brew install AmChuri/codesculpt/codesculpt` installs the prebuilt release binaries (no Rust
  needed) from the `AmChuri/homebrew-codesculpt` tap. The formula in `packaging/homebrew/codesculpt.rb`
  was moved to v0.6.0, and `scripts/update_formula.sh vX.Y.Z` points it at each new release.
- `scripts/upstream_guard.py` scans upstream ports and pull requests for supply-chain and
  prompt-injection risks. BLOCK: CI and automation, build and install scripts, cargo config,
  toolchain pins, git hooks, filters and submodules, npm bin and lifecycle scripts, new dependencies
  or non-crates.io sources, prebuilt binaries, JS process spawning, `eval` of strings, Rust network
  clients, secrets from the environment, credential and AI agent config paths, encoded blobs, prompt
  injection in agent-facing text, chat-template markers and hidden Unicode. REVIEW: agent-facing
  text, Rust process spawning, unsafe/FFI, embeds, lockfiles, unknown links and hidden HTML comments.
  Modes `--range`, `--commit`, `--pr`, `--diff`, `--patch`, `--tree`, and `--allow RULE[:glob]`.
  `scripts/port_upstream.py` runs it before each step and stops on BLOCK (`--allow` after a human
  review), refuses a dirty tree instead of resetting it, and drops AI co-author trailers. Every GitHub
  Action is pinned to a commit SHA, and a CI job runs the guard from `main` (so a pull request cannot
  weaken it) on the whole tree and on each pull request's diff. CONTRIBUTING.md documents the policy.

### Changed

- A line that starts with an operator is an error instead of a statement whose value is thrown
  away. `_xs = [1, 2]` followed by `   + [3, 4]` gave `len(_xs) == 2` with no message (a list of
  numbers on its own line was evaluated and dropped; only mesh lists already failed). Now
  `line 3: a line cannot start with '+' ...; fix: end line 2 with '+' (_xs = [1, 2] +) or wrap the
  expression in parentheses (_xs = ([1, 2] ... + [3, 4]))`, for `+ - * / % < > <= >= == != = and
  or else`. A line that ends in one of these operators (or `|`, `not`, `if`) now carries on to the
  next line, so that fix works; a leading `|` and line breaks inside `( )` and `[ ]` work as
  before. The GBNF grammar follows: a bare statement never starts with `+`/`-`, a line break may
  follow an operator, and inside brackets it may also come before one (three gallery scripts with
  `(...\n + ...)` were refused by the grammar).
- A line holding only a negative number (`x = 3` then `-1`) now gets `fix: delete line 2, or assign
  it (e.g. 'name = -1')` instead of `end line 1 with '-' (x = 3 -)`, which would change `x`. A spaced
  minus (`- 1`), a minus before a name or call, and other leading operators (`+ [3, 4]`) keep the
  join-or-parenthesize fix.
- `def` macros are no longer capped at 2048 calls per run (a 61 x 61 terrain grid built with a
  height `def` makes 7442 and failed), and the 8192 steps all comprehensions of a run shared are
  now 1,000,000. Both are 1,000,000 per run, under a deterministic work budget (50 M tokens the
  interpreter steps through, plus 16 per call, about 5 s) that bounds the time instead; a 200 x 200
  def-built grid evaluates in about half a second. The recursion depth stays 16. Each error now names
  its limit and how to restructure (`total macro calls exceed limit (1000000 def calls per run); call
  a def once per row instead of once per point ...`). The limits are listed in
  `docs/reference/language-and-formats.md`.
- `--print` says first when a script never set its unit. Without `units()` or `--unit`, 1.0 is 1 m
  (unchanged), so a 70 mm name tag reported "'name+tag' 69998x25999x4191 mm does not fit 256x256x256
  (scale down or split)" with bridge, wall and watertight errors. The line now starts with
  `fix: no units() set, so 1.0 = 1 m; add units("mm") (or --unit mm) for print parts;` (also `fix` in
  the `--json` print object), and a part more than ten times the bed in a unit other than mm says
  `(1.0 = 1 m here: add units("mm"))` instead of "scale down or split". Scripts that set a unit get
  the same `PRINT` line as before.
- `text3d(..., font="pixel")` says when it changes the text: the 5 x 7 block font has capitals only, so
  `"Hello"` now gives `WARN: text3d: font="pixel" has capitals only: "Hello" is drawn as "HELLO" (the
  default font has lowercase)` (upstream issue #765). The default outline font is unchanged. Docs say so
  (`maker.md`, `language-and-formats.md`, whose `text3d` row still described the pixel font as the default).
- `fit()` names match in any case: `fit("Slip")`, `lidbox(..., fit="SLIP")`.
- The HTML viewer (`--out x.html`, `codesculpt view`) uses the brand tokens: light and dark themes that
  follow the system until toggled, a frosted side panel, size/part/triangle pills, check badges
  (`watertight` or `N open parts`, total volume), and theme, PNG and panel buttons at the top right.
  Small font subsets are embedded (about 35 KB), so the page stays offline; every feature and URL
  option is kept.
- 3MF slicer projects with several plates: Bambu Studio and OrcaSlicer keep plates 2+ at grid
  offsets (1.2 bed widths apart, rows going to negative y), so imports landed far off the bed. The
  plate list in `Metadata/model_settings.config` is now read: by default each plate is moved back
  onto the bed and the plates are laid left to right, bed width + 20 mm apart, with part names
  prefixed `p1_`, `p2_` ... and a note; `load("x.3mf", plate=N)` / `load_scene(..., plate=N)` reads
  one plate where it stands on the bed. `inspect` and `view` print a plate-count `NOTE:` (`plates` in
  `inspect --json`). One-plate projects and plain 3MF files are read as before.
- 3MF import takes up to 8M triangles (`CODESCULPT_3MF_MAX_FACES` to change).
- `codesculpt inspect` stays fast on huge meshes: above 300,000 faces the plane and cylinder search
  (about 25 us a face on fine organic meshes) is skipped with a `NOTE:` line (`features.skipped` in
  `--json`); size, symmetry and wall thickness are still measured. `--full` forces the search. A
  4.85M-triangle 9-up slicer plate: 2.5 min -> 9 s. `features::extract_features_bounded` is the API.
- `fillet(r)` with no edge selector is faster on hollow and round parts: the every-edge attempt
  only rounds a box, and elsewhere it built a whole-mesh chamfer that was always thrown away, so
  it now runs first only on a box and last (only for the "how much room" message) elsewhere.
  `pot(40, 45) | fillet(2)` takes 0.23 s instead of 0.53 s; every result is the same.
- `npm test` fails when the version in `Cargo.toml` (`[workspace.package]`), `package.json` and the
  engine in `wasm/codesculpt.wasm` disagree, and checks the npm CLI `--version` and MCP `serverInfo`
  against it (the old CLI `--version` check compared `package.json` with itself).

### Fixed

- A scene of only `inst()` instances exports `.bambu.3mf` and `.studio.png` without `--scene`,
  each instance an object as with `--scene`; it failed with "scene has no parts to export".
- The npm CLI and MCP server never overwrite a `.3mf` that a slicer saved or that CodeSculpt did not
  write, as the native ones already did (`CODESCULPT_OVERWRITE_SLICER_3MF=1` allows it). The npm
  CLI no longer says "exported only the last part" for a scene of only instances.
- `codesculpt eval --out x.svg` without `--scene` writes the engineering blueprint (the same file
  as `--draw x.svg`); it failed with an unsupported-extension error.
- `extrude2d(holes=)` builds fine round holes on small parts (0.1 mm holes in metres folded its caps
  and `--strict` blamed a bevel, shell or solidify) and is about 5x faster with many holes; a wall
  thinner than 1e-6 of the part's size gets an error naming the hole and the gap.
- Exports are the same bytes on every run: `displace()` numbered its new vertices and `repair()`
  filled holes in hash-map order (a fresh seed per process), so STEP, OBJ, 3MF and `--draw` SVG
  files of textured parts (knob, pen cup), and any export of a repaired mesh, changed every run.
- A list of meshes assigned to a name (`posts = [...]`) is no longer dropped from the scene without
  a word: a `WARN` gives the line, the name and the fix (upstream #774, #777).
- `mat()`, `color()` and `vcolor()` / `bake_color()` still clamp out-of-range values but now warn
  for each one, with its line (upstream #776): `mat: color=(255, 128, 0) clamped to (1, 1, 0)
  (colour channels are 0..1; divide 0-255 values by 255)`.
- `--render` PNGs draw a crease line on every mesh edge sharper than 30.5 deg (flat-shaded meshes:
  22 deg as before), so the 31.4 deg miters of a twice-chamfered box show at every corner instead
  of hiding under the 35 deg auto-smooth angle (upstream #788).
- `extrude2d(holes=)` checks its holes first (upstream #775): a hole that touches or leaves the outline,
  or holes that overlap, touch or nest, get an error naming the hole, not wrong `--strict` advice.
- `unwrap()`'s UV choice sums edge angles in a fixed order, so it cannot flip between runs.
- `sweep(profile, path, closed=true)` on a path that does not lie in a plane no longer pinches at
  the seam. Parallel transport round a closed knot comes back turned about the tangent (153 deg on
  the gallery trefoil), and all of that turn fell in the closing segment. The turn is now spread
  over the loop by arc length, so the seam rolls like every other segment (under 1 deg) and the
  trefoil's volume is profile area x length to 0.05% (was 0.19% short). `tube()` loops get the same
  fix. A sweep path that repeats its first point at the end is welded into a closed loop (it was
  "duplicate adjacent points"), and a closed `twist=360` sweep turns evenly all the way round.
- `--print` no longer reports engraved text, thread crests or lofted blade edges as thin walls.
  Engraved-text notches and thread crests (`box(60, 20, 5) | cut(text3d("g", height=7, depth=1,
  at=(0, 0, 4.4)))` gave "wall 0.01 < 0.84 mm", `thread(3.3, 4, 1.25, 8)` "wall 0.37"): the
  knife-edge test stepped back the full distance a wedge needs to grow by one wall, which leaves a
  small feature (the corner of solid between two strokes, the last turn of a thread) and counted that
  as "not a wedge". It now samples a quarter, half and all of the way, skips samples outside the solid
  and needs every sample inside to show the wedge growing. Engraved 6s and 9s
  (`box(40, 20, 5, z0=0) | cut(text3d("60 90", height=5.5, depth=1, at=(0, 0, 4.4)))` gave
  "wall 0.04 < 0.84 mm" at heights 4.25 to 6 (Arial digits from 4 to 5.5), but not from 6.25 up): the
  solid cusp where a 6's or 9's tail meets its bowl is a 28 deg wedge whose tail side curves toward the
  bowl side, and the test stepped back from the tip beside that face, a few microns off it, so every
  sample left the solid and the reading was kept. Samples now step back along the wedge's bisector,
  halfway between the two faces, and only count when the straight path to them stays inside the solid.
  The gallery sword's lofted blade edge ("wall 0") is no longer reported either; the twisted column
  still reports its star-point tips at the top (0.08 mm, was 0). Even fins (0.3 mm), tapering fins,
  needles, thin shells (smooth, ribbed or woven) and 0.3 mm walls between pockets, grooves, round
  pockets or engraved strokes are still reported; every other gallery, playground and repo `PRINT`
  line is unchanged by this fix.
- The print check counts each floating island once. Its two passes (low points of the surface and
  slices with nothing under them) both found most islands and each counted it, so one floating cube
  read `2 floating islands` and eight boxes `16`. A loop the slice pass finds is now the same island as
  a low point it grows from (the surface under it, back down to the slice below), and an island only
  one pass finds still counts. Gallery counts halve where both passes saw the island (lattice-sphere
  96 -> 48, terrain 21 -> 13, still-life 6 -> 3); the reported z and the marked faces are unchanged.
- `--print` gives the same line on every run: `N floating islands from z=...` named whichever island a
  hash map listed first (the gallery lattice sphere gave z=20.9, 29.8 or 50 from the same binary and
  script). It now names the lowest island, where the first one starts printing. The wall-thickness tip
  search no longer depends on hash-map order either.
- `shell(t, open_top=true)` keeps the opening at the part's top on walls that lean: the inner rim was
  offset along the wall normal, so a flaring cup grew taller (`cone(20, 30, 50) | shell(2, open_top=true)`
  was 50.39 mm, the playground vase 130.51 instead of 130) and a tapering one got a sloped rim. The inner
  rim now slides along the wall back to the top, flat at the original height (cones, revolves, lofts).
  A shell whose inner wall turns inside out reports that before the self-intersection it causes.
- `shell()` on a prism (gears, extruded outlines) no longer fails for a band of thicknesses that thinner and
  thicker walls handle (upstream issue #767: `gear(20, m=0.1, h=0.3) | shell(t)` refused t = 0.074-0.088
  with "exceeds wall or notch width"). The inner offset now follows the wavefront: collapsed edges are
  dropped in the order they collapse, and where the offsets of a tooth's flanks cross at its neck the
  outline is split at the moment they meet, the main loop kept (the tooth tips stay solid) and offset on
  from there. Thick shells also keep their full wall: `gear(30, m=1, h=5) | shell(4)` left 3.54 mm at the
  tooth roots, `gear(8, m=0.1) | shell(0.099)` had thin spots. Every inner outline is checked to stay a
  wall thickness from the part's outline (refused otherwise), and once a gear's shell is refused, every
  thicker one is too.
- Booleans: a many-point outline joined to or cut from a large face is now exact (upstream issue #763:
  `box(30, 30, 3) | add(knob)` with a 360-point five-lobed knob failed `--strict` as non-manifold, as did
  240-480 points with lobes 0.3-1). An outline vertex a hair off the face's diagonal made a sub-weld
  segment, and a face crossed by more than 192 outline edges was refused; both sent the whole face to the
  plane splitter. Short segments now merge into one vertex in the exact split, which takes up to 2048
  points per face. `bench/csg_fuzz.py` (4000 models): no new failures, 4 volume and 6 area oracle misses fixed.
- `lay_flat()` scores a resting face with its holes filled. A shelf bracket (60 x 60 side with a
  triangular window, 45 deg brace) flipped onto its brace when its two bolt holes grew from 3.6 to 4 mm:
  the side counted only its raw face area (window left out) and the bigger holes' down-facing halves tipped
  the balance. Both sizes, and 3-5 mm holes, now lie on the 60 x 60 side. The reported bed contact is
  still the real face area.
- `codesculpt slice` keeps the prime tower on the bed: a plate with 4 or more colours on the A1
  (or 2 colours on a tall part) failed in OrcaSlicer with "found gcode in unprintable area", because
  the slicer CLI keeps the preset tower spot (15, 220) whatever the tower size. The tower footprint
  is estimated the way OrcaSlicer does and the tower is moved down just enough (a `NOTE:` says where).
- `.studio.png` renders show `vcolor()` vertex colours, as the `.png` preview and the GLB already
  did. The path tracer took each part's material colour only; it now blends the corner colours
  of every triangle at the hit point in linear light, times the material colour (glTF `COLOR_0`
  times `baseColorFactor`). On the gallery terrain the green of the land now runs from dark
  valleys to light ridges (5th to 95th percentile green 114 -> 165, was a flat 173 -> 187). Parts
  without vertex colours render byte for byte as before.
- Exported files name the real version: the OBJ comment, the binary STL header, the STEP
  `FILE_NAME` and the glTF `asset.generator` of plain `.glb` / `.html` exports said
  `codesculpt-core 0.4`; they now say `codesculpt-core` with the package version. All writers
  take it from one place, `codesculpt_core::VERSION` / `GENERATOR`, and a test fails on any
  version typed by hand. The 3MF `Application` value stays `CodeSculpt`.
- The npm CLI and MCP server read the files a script names. The WASM engine opens no files, so
  `node bin/codesculpt.mjs` failed `trace()`, `outline()`, `heightmap()`, `displace("x.png")`,
  `text3d(font=)` and `load("x.stl")` with `filesystem import disabled in sandboxed mode`, and the npm
  MCP read only `load()`/`import()` files. Both now find every quoted path in a file-reading call
  (`load`, `import`, `load_scene`, `load_solid`, `trace`, `outline`, `heightmap`, a `displace` image,
  a `text3d` font) and pass the file to the engine. The CLI reads from the script's folder, then the
  current directory with the native CLI's note; stdin scripts use the current directory, and `--no-fs`
  reads none. The MCP reads inside `--root` under the same `..` and symlink rules as before. A missing
  file says where it was looked for (`cannot read 'logo.png': no such file in '...'`); a path held in
  a variable is not read, and the error says to quote it in the call.
- Native `codesculpt-mcp` lists `.html`, `.bambu.3mf` and `.studio.png` in the `export` tool
  description, as the npm server does (it already exported them); a test keeps the native and npm
  tool descriptions the same.
- The Linux release now publishes a `.sha256` next to each asset:
  `codesculpt-linux-<arch>-musl.tar.gz.sha256` was written but never uploaded (so `install.sh` fell
  back to GitHub's digest), and `codesculpt-server-linux-<arch>-musl.tar.gz` and
  `codesculpt-sandbox-linux-<arch>.zip` get one too.
- `scripts/update_formula.sh` stops on a missing or empty release asset instead of writing the
  empty-file sha256 (`e3b0c442...`) into the Homebrew formula: bash with `set -euo pipefail`,
  `curl -f` downloads, the empty hash refused, the release's own `.sha256` checked when there is one,
  and all hashes taken before the formula is edited.
- Merged from upstream Sculta (upstream/main up to `f50ff23`; authors kept on each commit, the
  original PR author where the maintainer integrated someone's PR; the new `icosphere()` and string
  joins are under Added):
  - Booleans: #507 an edge that only touches a face is not an overlap (a 64-segment cylinder
    touching a box failed `--strict`), a cutter whose bounds only touch the part is skipped
    (also inside a batch), and a cavity sharing an edge with the outside is not a second solid;
    #510 (#418, Alex9001) a disjoint tool inside the part's bounds keeps its material slots,
    tags and colours, and a disjoint cut keeps the part's materials (multi-colour parts could
    export in one colour).
  - Mesh ops: #511 (#417, Alex9001) `decimate()` never makes a clean part self-intersect;
    #541 (#538, cykaan) `revolve()` warns when an open outline that could be a ring is joined
    to the axis (our own open-profile rules stay); #504 the loft `segs` clamp warns only when
    profiles of different sizes are resampled; #544 tests for bevel/remesh/decimate argument
    checks; #600 (#423, Mustafa Duran) exported triangle counts match after a bevel; #607 a
    guard for `gear | subsurf | cut`.
  - Import: #543 (#49, ShuaixinHuang) ASCII STL facets are read whole (no vertices borrowed
    from the next facet); #549 the binary STL length check cannot wrap on wasm32; #626 (#619,
    Bortlesboat) OBJ lines continued with `\`; #634 (#633, 2SinceJuly) a GLB that requires
    `KHR_meshopt_compression` is refused instead of read as plain buffers; #467 GLB
    `TEXCOORD_0` is kept; #545 (#434, robbiebusinessacc) and #550 `codesculpt-cad import-step`
    names faces it could not tessellate, refuses an incomplete import unless `--no-strict`,
    and keeps trimmed surfaces and curved seams.
  - Lint and print: #552 (#419, ege-arhan) `cyl(..., at=[...])` is not a `FLOATING_SHELL`
    (one body per point is expected); #513 (#415, Brixton Pham) a box with chamfered rims is not
    reported as a cylinder; #555 test for the quantized-GLB print pre-check.
  - Language and session: #506 the default export follows the newest surviving assignment
    through `del()`, undo and rollback; #551 a query-only eval leaves no undo step and an edit
    after `undo()` in the same eval is one step; #525, #527, #558, #559, #560, #576, #595,
    #596 clearer errors and checks (name-only `mat()`, ambiguous instance scales, bad point
    elements, `len`/`sum` arguments, box minimum, bare axis letters, line numbers after
    multi-line strings, comment rules); #597 a test matches every script in the repository
    against the GBNF grammar (it fixed `#` comments in the grammar and trailing commas in
    `for (i, j,) in pairs`).
  - CLI, MCP and npm: #515, #517, #518, #521, #546, #572, #573 (ShuaixinHuang and Tadeu
    Tupinamba): MCP tools refuse unknown or mistyped arguments before running, preview options
    are checked before an eval, a partial export lists the files already written, journal write
    failures warn once, a flag that needs a value does not swallow the next flag, `--` ends the
    options, `--out x.png` writes a preview in the native CLI too, and Blender Python errors
    fail a `.blend` export.
  - Previews: #536 (#478) no dashed background line along face diagonals; #603, #604 camera
    previews keep clipped corner colours and hide edges behind opaque walls; #589 duplicate
    render tests removed.
  - Tests: #493.

### Removed

- Upstream Sculta's old images that the README no longer shows: `assets/readme_benchmarks.png`,
  `assets/readme_quad_views.png` and the `assets/launch/` pack, with the only page that used the pack
  (`docs/showcase.html`, also dropped from `docs/README.md`) and its generator
  `bench/build_launch_assets.py` (about 3.2 MB less in the repository and the npm `docs/` folder).

### Docs and site

- Website at <https://amchuri.github.io/codesculpt/> (`site/`, deployed by `.github/workflows/pages.yml`):
  a landing page in the brand style (dark and light, the banner's sourced numbers linked to their
  bench files, the six renders, install, `from-blender`, slicers), a live playground that runs the
  npm WASM build in a Web Worker (examples, run as you type, verified one-click fixes, attach SVG,
  PNG, mesh and font files, download `.bambu.3mf`, `.3mf`, `.stl`, `.glb`, `.html`, `.studio.png`
  and `.sculpt`, share links that carry the script in the URL), and the docs rendered with search.
  `python3 site/build.py` builds it with the Python standard library only; `selftest.html` checks
  every example and export in the browser. README and package.json link to it.
- Gallery: 58 example models in `examples/gallery/<category>/<id>.sculpt` (30 to print, 28 to
  model), 6 to 15 lines each, units mm, watertight under `--strict`. The print models (desk,
  kitchen, home, workshop, gadgets, toys) are checked with `eval --print` (29 of 30 pass; the cable
  chain reports one issue, which the gallery explains: its snap pins print as short overhangs) and sliced in OrcaSlicer for time and grams; the
  modelling ones (game assets, product design, architecture, procedural art, mechanical, scenes) use
  materials, `inst()`, loft, sweep, revolve and multi-part scenes. `site/make_gallery.py` checks,
  slices and renders every model (light and dark studio, 800 x 600 WebP in `assets/gallery/`) and
  writes `examples/gallery/gallery.json`. The site's gallery page has All / 3D printing / 3D
  modelling, category chips, search, cards with print time and grams or parts, triangles and size,
  and a detail panel with the script, a live 3D view, Open in playground and in-browser downloads
  (STL, 3MF, `.bambu.3mf`; GLB, OBJ, STL, HTML viewer). It is linked from the nav, footer, landing
  page, README and maker quickstart.
- Playground: 17 more examples, grouped in the picker (Everyday prints, Joints & fits, Text & art, Shapes &
  mechanical, Language features): low-poly tealight holder, phone stand, cable clip, honeycomb coaster,
  magnet-lid box, fit test strip, dovetail, door sign, PNG relief, evenodd SVG inlay, gears, bolt and nut,
  knurled knob, spline vase, twisted loft cup, battery holder (sizes + `assert`) and a `lay_flat()` bracket.
  Each is 4-10 lines in `examples/playground/`, watertight and `PRINT a1/pla: ok`; `#ex=<id>` opens any of
  them. The self-test runs every example and checks its files, exports, share link and a 2 s run budget.
- Playground: nine "Gallery picks" in the picker (spice rack, egg holder, fidget spinner, dice tower,
  wristwatch, desk lamp, spiral staircase, trefoil knot, low-poly cottage), an OBJ download, and
  scenes made only of instances (`inst()` with no named part) now show and export. The self-test
  checks the OBJ export and runs and exports every gallery model.
- Playground: an example's own file (`logo.svg` of the SVG coaster) is attached and listed under
  Files only for a script that names it, not for every example; the self-test runs each example
  with just those files and checks that only the coaster gets `logo.svg`.
- A Compare page (same task in CodeSculpt, Sculta and Blender with a live 3D view; headline numbers
  with baseline, spread, runs and source; what CodeSculpt adds over Sculta with code evidence; "Will
  it print?" plates with real PRINT lines on six printer profiles and a real OrcaSlicer slice;
  script-to-print stages; limits). A "For agents" strip with llms.txt, SKILL.md, the grammar and a
  copy-ready setup prompt; a wireframe view in the playground; a "Repair a broken STL" playground
  example; the landing page presents model, view, render and print; the install card's MCP tab sits
  inside its card again.
- Brand kit in `assets/brand/`: design tokens for light and dark (`tokens.css`, filament colours on
  near-black or warm paper), bundled OFL fonts (Space Grotesk, Inter, JetBrains Mono), a logo (a
  "C" made of printed layers) and its wordmarks. The README hero is a new banner in dark and light
  (`<picture>`), plus `assets/social-card.png`; every number and badge on them is real output, rebuilt
  by `python3 assets/brand/build.py` (renders, `eval --print`, OrcaSlicer slicing, headless Chrome).
- README scene picture redone in the brand style: dark and light renders that follow GitHub's theme, brand
  filament colours, a tighter layout facing the camera, and newer parts (rounded-rim pot and box, gear, knurled
  knob, two-colour name tag). `examples/maker/shelf.sculpt` builds it.
- CodeSculpt is described as code-first 3D modelling for LLM agents and makers: model, view, render and
  print (README lead and Why bullets, llms.txt, SKILL.md, AGENTS.md, docs/README.md, package.json and
  workspace descriptions).
- `language-and-formats.md` matches the code: `.3mf` and `.blend` (native, local Blender) import, GLB
  `TEXCOORD_0` UVs survive load and re-export (#467), rows for `.bambu.3mf`, `.html` and `.studio.png`,
  import limits per format (3MF up to 8M triangles, `CODESCULPT_3MF_MAX_FACES`), and a `maker` topic row
  so `trace`, `arrange`, `copies` and `print` are reachable; duplicate primitive rows removed.
- `cli.md` documents `--` (end of options for eval, lint, render and draw) and the
  `CODESCULPT_3MF_MAX_FACES`, `CODESCULPT_OVERWRITE_SLICER_3MF`, `CODESCULPT_MCP_ROOT` and
  `CODESCULPT_MCP_LOG` variables; `apis.md` lists the export formats, options and session methods
  `lib/index.d.ts` declares.
- Measured numbers replace stale ones: the four MCP tool definitions are about 1,280 o200k tokens (1,259
  for the npm server; docs said 721, 900 and "<800"), `codesculpt spec` about 830 (was "~485"), release
  binaries 4-5.5 MB native per platform and the WASM module 2.4 MB (was 1.7 / 0.8 MB), the `FROM scratch`
  image about 10 MB (was "< 5 MB").
- SKILL.md, AGENTS.md and llms.txt point to the 58 gallery scripts as worked examples, state the
  line-break rule, and cover `arrange`/`copies`/`| print()` with multi-plate `.bambu.3mf`, `trace`,
  `interp=`, `--bg` and the `def` limits. The README gallery paragraph says 29 of the 30 print models pass
  `eval --print` (the cable chain reports one issue).
- `gear(bore=)` is the shaft hole's radius (spec, `maker.md` has a `gear` section now,
  `language-and-formats.md`, SKILL.md, llms.txt).
- ROADMAP.md rewritten; UPSTREAM.md refreshed (#377 regression done, npm provenance, upstream at #772 with
  pull requests turned off, status of upstream #763-#772); new SECURITY.md (private vulnerability
  reporting is on).
- Bench results 2026-12-15: `bench/results/three_way_2026-12-15.md` (CodeSculpt 0.6.0 passes 7/7
  maker tasks, Sculta 0.4.6 6/7) and `bench/results/csg_vs_sculta_2026-12-15.md` (booleans
  2.0-15.8x faster than Sculta 0.4.6 where both build the same solid, plate100 13x).
  `bench/three_way.py` writes portable binary paths.

## 0.6.0

- `codesculpt from-blender FILE.blend [-o x.sculpt] [--assets DIR] [--unit mm] [--scale K]
  [--blender PATH]` converts a Blender scene into a readable CodeSculpt script with a local
  Blender (run headless on a scratch copy, so the `.blend` is never touched). Plain boxes,
  cylinders/prisms, cones, UV spheres and tori become code with their rotation and scale, and
  their Boolean, Bevel, Solidify, Array and Mirror modifiers become `cut`/`add`/`intersect`,
  `bevel`, `solidify`, `pattern_linear` and `mirror`; everything else (sculpts, edited meshes,
  curves, text, other modifiers) becomes a `.glb` in `assets/` loaded with `load()`, with a
  comment saying why. Materials become `mat(...)` (linear to sRGB), collections `group()`, and
  the scene unit scale is converted (millimetres by default). Each recognised primitive is
  checked against Blender's evaluated mesh (volume and bounding box) and falls back to the mesh
  when it does not match; the finished script is evaluated and compared part by part.
- `load("x.blend")` and `load_scene("x.blend")` read Blender files through a local Blender
  (cached per file; native only, refused with `--no-fs` and in WASM with a clear message).
  The `.blend` export bridge now shares the Blender lookup (also `~/Applications`, Windows
  `Program Files` and Linux `/snap/bin`) and fails with an install hint when Blender is missing.

- `outline()` honours SVG `fill-rule` (`evenodd`, `nonzero`, also from `style` and parent
  groups), fills each shape on its own and unions the shapes, so a ring drawn as two same-way
  circles keeps its hole and a separate shape inside it (a star in a ring logo) stays solid.
  Without a fill-rule, same-way nested rings still become holes as before. Long traced paths
  check crossings with a sweep instead of every pair.

- Merged from upstream Sculta pull requests (authors kept on each commit; Tadeu Tupinambá
  unless named):
  #492 vertex colours survive booleans (interpolated on split faces), `mirror()` and
  `decimate()`; #489 `deform()` cuts a part only at `subdivs - 1` planes across its axis, so a
  twisted gear stays light and `subdivs=` counts slabs; #487 a part and an instance may not
  export the same node name; #454 `bevel(vertical, r)` reaches half the shortest edge (a
  stadium end); #439 a void sealed inside a part is no longer a `FLOATING_SHELL`; #442
  `load_scene("x.glb")` keeps the file's parent nodes as `group()` paths; #441 `inspect` checks
  each node of a multi-node GLB on its own and lists them; #438 the MCP servers start in the
  first `--root` when launched outside every root, so `out: ["b.glb"]` lands there; #486 with
  strict mode off an invalid solid names its bad edges; #485 the nesting-limit error says how
  deep a script can nest; #484 an `at=` list over 512 points to `inst()`; #483 `--help` gives the
  real `--contact-tolerance` default; #482 unknown-function errors list each name once; #448 an
  open imported surface points to `| solidify(t)`; #452 a `WT=BAD` line says why (`NMV=`,
  `CW=BAD`, `NaN=`); #457 `load()` of a `.step` names `codesculpt-cad import-step`; #468
  `camera()`/`light()` point to the render step; #469 a GLB needing Draco or meshopt says so;
  #470 `.fbx` export names the `.glb` route; #451 `undo()` with nothing to undo explains it
  steps back a whole eval; #453 the WASM checkpoint text names the revision; #443 the
  last-part-only export note is in the `--json` warnings; #440 the overlapping-shells hint
  names options that exist. Speed: #477 dual-tree self-intersection check (upstream measured
  `subsurf(4)` strict eval about 40% faster), #488 disjoint shells skipped in the overlap check,
  #491 the self-intersection pass runs past its probe when a sample says it fits, #475 shared
  sort helpers (its release-profile change is not taken). Print: #496 Anycubic Kobra 3 V2 profile
  `kobra_3_v2` (Luca Tiengo). Lint: #494 `codesculpt lint` of an empty scene reports
  `EMPTY_SCENE` instead of passing, and docs/reference/cli.md lists every lint code with its
  thresholds (a test keeps the list in step); #495 says the lint profiles do not check
  overhangs. Docs: #449, #450.
  Issues: upstream #455 (a box `intersect` of a relief could nudge both cut planes by a few um):
  the intersect is retried with the box's other face diagonals first (upstream #520,
  wrong-nebula). Upstream #462: the `quad` preview swaps a panel that would only show an edge
  (more than 8:1) for an isometric from another corner, `ISO-B`, `ISO-L`, `ISO-F`; also in
  `--mode section|wire|scale` (upstream #534, Sukhpal Gill, and #590).
- Language, merged from open upstream Sculta pull requests (authors kept on each commit):
  #390 smooth profiles in `revolve()`: `bezier()` and `nurbs()` (aliases `bspline`, `spline`)
  take 2D points and return 2D points, so `revolve(spline([(20,0),(30,15),(12,40)]))` is a smooth
  pot or vase; planar 3D (r, z, 0) / (r, 0, z) profiles work too (Greg Lum);
  #391 `a // b` floored division as in Python, `[e for x in xs]` over any list (points, numbers,
  meshes), `[..] | union()`, and a `for x in xs:` loop now points at comprehensions (Greg Lum);
  #194 (parts) nested comprehensions `[(x, y, 0) for x in range(4) for y in range(x)]` (one-line
  hole grids) and `//` comments at the start of a line (lesterppo);
  #133 `assert cond[, "msg"]`: `assert clearance(lid, base) >= 0.25, "lid fit"` fails and rolls
  back the run, showing both values (Faris Basha TM).
  Also (upstream issue #460): `for (x, z) in pairs` / `for x, z in pairs` unpack tuples. List
  and string `+` are capped (65536 items) so doubling cannot exhaust memory.
- Print check (`eval --print`, MCP `eval(print=)`): knife edges and tips (faces meeting at 12
  degrees or more that thicken away from the edge, such as an 18 degree chamfered rim) no longer
  read as thin walls, while even or slowly tapering fins still do; colours are counted over the
  whole plate against the printer's filament slots (`5 colours > 4 AMS slots`); about 2.6x faster
  on textured parts (`examples/maker/shelf.sculpt` 1.8 s -> 0.7 s): rays cast in parallel, one
  probe ray per tiny facet, no tip probes on smooth facets, height-bucketed slicing.
  `| lay_flat()` turns a part without a usable flat face (a ball, an egg) onto the convex-hull
  facet with the least overhang that still stands, and says so in a note.
- Rounded rims on hollow parts: `fillet(top_rim, r)` / `bottom_rim` on a tray, pot, lidbox, tube
  or cut-out box rounds both edges of each wall, each up to half the wall (a bullnose), instead
  of a 0.0002 - 0.14 mm chamfer; leaning walls (a pot's lip) are followed. No-selector
  `fillet(r)` on these parts now rounds the top rim and bottom edge instead of leaving them
  unchanged. New `rim=` on `tray`, `pot` and `lidbox`. A selector that finds no sharp edge
  (`fillet(vertical, 2)` on a tray with rounded corners) warns and keeps the part instead of
  failing with "matched 0 edges".
- 3MF import: `load("x.3mf")`, `load_scene("x.3mf")`, `codesculpt view x.3mf` and
  `codesculpt inspect x.3mf` read Bambu Studio, OrcaSlicer and PrusaSlicer projects, plain 3MF
  downloads and CodeSculpt's own `.3mf` / `.bambu.3mf`. Components with `p:path` references
  (`3D/Objects/*.model`), build item and component transforms, the model unit, object names, and
  colours (Bambu filament slot colours, else `basematerials` / `colorgroup`) are kept; each build
  item becomes a named part. Modifier and negative volumes are skipped. Stored and deflate zip
  entries, zip64 sizes; no new dependencies.
- Faster inflate (64-bit bit buffer, 10-bit Huffman lookup table): about 4x faster for large
  `.3mf` entries, and for compressed PNGs in `heightmap()` / `displace()`.

## 0.5.0 — first CodeSculpt release

- Forked from Sculta 0.4.6 and renamed to CodeSculpt: `codesculpt` / `codesculpt-mcp` binaries,
  `codesculpt` npm package, `.sculpt` script files, `CODESCULPT_*` environment variables,
  `CodeSculpt-Pipe` language. See [NOTICE.md](NOTICE.md).
- New `outline("file.svg", z0, z1, width=, height=, scale=, center=true, tol=)`: extrude the
  filled shapes of an SVG (paths with curves and arcs, polygons, rects, circles, ellipses,
  transforms). Holes from winding or nesting, overlapping shapes unioned. Works for traced
  outlines and for shaped text in any script exported as SVG.
- New `heightmap("img.png", width=|height=, depth=1, base=1, invert=false, res=200, smooth=0, center=true)`:
  a watertight relief solid from a picture (bright = high, flat bottom). Built-in dependency-free
  PNG (8/16-bit gray, RGB, RGBA, palette) and PGM/PPM readers.
- Merged from open upstream Sculta pull requests (authors kept on each commit):
  #377 exact booleans for solids touching at an edge or vertex (wrong-nebula),
  #371 quantized glTF positions in the print pre-check (heojunfo),
  #336 reject silent no-op arguments, `len`/`sum`, BOM stripping (lesterppo),
  #313 remesh/bisect keeps open boundaries, #314 decimate keeps closed cavities,
  #315 glTF triangle strips, #320 retry a failed cut in a reflected frame, #321 gear hub caps,
  #322 multi-segment box bevels, #51 full-precision OBJ/3MF coordinates (ShuaixinHuang),
  #208 clearer STL face-budget error (cykaan), #237 hollow bowl `revolve()` (Sinfinal),
  #263 `text3d` punctuation (Tom Myers), #303 `--max-faces` (Rafael Braz),
  #136 repeated `--out`/`--render`/`--draw` is an error (Faris Basha TM),
  #402 `extrude(faces, 0)` is an error, #401 `torus(R, r)` needs r < R (nmnhut0208),
  #284 `shell()` reports an inner wall turned inside out where the part is thinner than the wall (cykaan),
  #47 checkpoint eviction in save order (test only; ShuaixinHuang),
  #399 `loft()` keeps the input polygon corners (issue #398: a 47.6 mm wall came out 46.92 mm),
  #400 single-part `.blend` object named after the part, bevel/fillet warnings name the line and part,
  `gear()` names `teeth (z)`, unknown `_name` hint (Sukhpal Gill),
  #388 a standalone `plate | cut(...)` statement after parts exist is an error with a
  `fix: plate = plate | cut(...)` line instead of silently dropping the cut (Greg Lum).
  serde_json 1.0.157 for RUSTSEC-2026-0649/0650/0659 (upstream issue #355).
  Already fixed upstream, not needed: #202, #203, #283, #316, #147.
- Also merged: #366 failed scripts end with a verified corrected line (`fix: ...`) (wrong-nebula),
  #21 rounded seams on booleans, `add/cut/intersect(..., fillet=r)` (Lutz Paelike),
  #348 local wall-thickness lint and `--min-wall`, #356 section/wire/scale preview modes (TryWorld),
  #353 printer profiles from JSON and the Bambu Lab A2L (deep3390),
  #164 browser GLB preview page with WASD navigation (Evgeny Yurchenko).
  Too far behind current code to port (to rebuild where useful): #218, #209, #216, #41, #16, #18, #19, #160, #162.
- Faster booleans from upstream Sculta main (wrong-nebula, PRs #385, #392, #397, after the fork):
  localized booleans that only rebuild the faces near the tool, an exact constrained-Delaunay
  split step, self-intersection and manifold certificates, a shared 4-wide SIMD BVH, SIMD
  rasterizer, and a release build with thin LTO and stripped symbols. Hole patterns and chained
  cuts are 2-16x faster (400-hole panel with 20 row cuts: 4.4 s -> 0.35 s; `bench/csg_bench.py`
  plate100 2.2 s -> 0.14 s). Our #377 (touching solids stay exact), #320 (reflected retry) and #21
  (`fillet=` seams) are kept on the new engine. New `bench/csg_bench.py`, `csg_parity.py` and the
  differential `csg_fuzz.py`.
- Fixed: a slot pocket followed by a row of small drilled holes came out non-manifold (a
  regression from the #377 port); one `cut()` whose tool is an instanced hole pattern
  (`cut(cyl(3, 20, at=[...400 points]))`) on a large plate failed `--strict`; it is now cut as a
  batch of its pieces (400 holes in about 1.3 s).
- New viewer kit: `--out model.html` (CLI and MCP export) writes a single self-contained HTML 3D
  viewer, and `codesculpt view [-o page.html] [--title T] [--open] FILE...` builds a gallery from any
  mix of `.sculpt` scripts, `.glb`, `.stl` and `.obj`. Hand-written WebGL2 (no network, no
  libraries): orbit/pan/zoom/touch, parts list with show/hide and colour pickers, explode, standard
  views, feature edges, grid, spin, dark mode, screenshot, drag-and-drop of `.glb`/`.stl`, and URL
  options (`#view=top&theme=dark&edges=1&explode=0.5&model=2&panel=0`).
- Language: `a if cond else b` (lazy: only the chosen branch is built, chains), comparisons
  `< > <= >= == !=`, `and`/`or`/`not`, and `+` joins lists and strings. One parametric script can
  now cover variants, which keeps LLM scripts short.
- Maker recipes (`codesculpt spec --topic maker`, MCP `inspect(topic="maker")`): `pot()` smooth
  matki/vase (hollow or solid), `tray()`, `base, lid = lidbox(...)` with a plug lid and print layout,
  `plaque()` with optional raised border, `star()`, `teardrop()` support-free horizontal hole
  cutter, `rrect()` rounded-rect points, and `fit("press"|"snug"|"slip"|"loose"|"magnet"|"hole")`
  per-side clearances from measured FDM prints. A whole print set is a handful of lines.
- Language: list indexing `xs[i]` (negative from the end) and multi-assign `a, b = [..]`.
- `--terse` (CLI and `codesculpt-mcp --terse`, or `CODESCULPT_TERSE=1`): a healthy part reports one
  short line (`- base ok size=[50,50,16] at=[-25,-25,0] vol=10200.289`); parts with problems keep
  the full diagnostic line. About 58% fewer characters on a 7-part print set.
- `repair(tol=, holes=true, max_hole=500, min_part=0)` pipe step for imported meshes: welds
  near-coincident vertices, drops degenerate and duplicated faces (opposite-facing duplicates both
  go), orients every shell consistently outward, fills holes (planar ear clipping, fan fallback),
  drops tiny loose shells, and reports what it changed.
- `polyhedron(points, faces)` (OpenSCAD-style) builds a part from raw lists; face winding is made
  consistent and outward automatically.
- `text3d(..., font="file.ttf", index=, tol=)`: any TrueType font (dependency-free reader: glyf
  simple and composite outlines, cmap 4/12, advances, .ttc collections). Capital H = `height`,
  multi-line text centred. Scripts needing shaping (Devanagari) keep using SVG + `outline()`.
- String escapes `\n \t \\ \" \'` (other backslashes are kept, so Windows paths still work).
- `fillet(edges, r)` (rounded, smoothness chosen from the radius) and `chamfer(edges, w)` pipe
  steps: the names models reach for, mapped onto `bevel`.
- `| displace("knurl"|"weave"|"ribs"|"dots"|"brick"|"texture.png", depth=, map=cyl|xy|box,
  where=sides|top|bottom|all, repeat=(u, v))`: surface texture without UV work. Even refinement
  with shared midpoints (no cracks), outside-only on cylindrical maps, smoothed push directions and
  curvature fading so tight turns do not fold, edges and the base stay put. Built-in seamless
  patterns need no texture file.
- `fillet(r)` / `chamfer(w)` with no edge selector round or chamfer every edge (the CadQuery habit).
- Joints in matching pairs, fitted with the measured clearances: `pin, hole = peg(d, h)` (entry
  chamfer, cutter reaches down from z = 0), `tail, socket = dovetail(w, h, len, angle=15)`,
  `snap_hook(w, t, len, bead)` (30 deg lead-in, 45 deg catch, prints without support) and the
  `magnet(d, h)` pocket cutter.
- Bambu Studio export: `--out name.bambu.3mf` (CLI or MCP). One filament slot per part colour (in
  order of first use), parts in the same `group("x")` become one multi-part object (aligned colour
  inlays), the layout is centred on the bed in mm. `color_change(z, slot)` splits parts at that
  height into stacked pieces on different filaments, so every slicer swaps colour at that layer.
  No printer settings are embedded: Bambu Studio applies your own printer and filaments.
- `text3d()` without `font=` now uses a built-in outline font (Nunito Bold, SIL OFL 1.1, packed to
  46 KB): smooth letters that print cleanly, Latin-1 accents, `₹ € – “ ” …`, capital H = height.
  `font="pixel"` keeps the old 5x7 block font. Fonts whose glyphs overlap themselves (most
  statics exported from variable fonts) are cleaned to simple outlines, so any `.ttf` now
  gives a watertight solid. Outline-font letters count as text in lint (no floating-shell warning).
- `codesculpt eval` takes several `--out` files in one run (`--out a.bambu.3mf --out a.html
  --out a.studio.png`); the same path twice is still an error, as are repeated `--render`/`--draw`.
- Printing: `codesculpt eval --print [PRINTER[/MATERIAL]]` (MCP `eval(print=...)`) appends one
  `PRINT` line: overhangs, unsupported ceilings, long bridges, thin walls, bed fit, floating parts,
  gaps that may fuse. Touching parts are checked as one printed body; textures and text on plaques
  no longer raise false alarms. `| lay_flat()` rests a part on its best flat face at z=0.
- `codesculpt slice FILE.(sculpt|3mf|stl)` slices with OrcaSlicer, Bambu Studio or PrusaSlicer
  headless (private data dir, timeout, never touches a running slicer window) and reports print
  time, grams per colour slot, colour changes, flush and layers (`--json` for fields). Printer,
  filament and layer presets by name (`--printer P1S --filament PETG --layer 0.16`).
- `.bambu.3mf` is now one multi-colour file for Bambu Studio, OrcaSlicer (model_settings) and
  PrusaSlicer (Slic3r_PE_model.config), with 3MF colour groups for other readers; filament slots
  follow script order and the CLI prints the slot list and parts too big for the bed.
- Your slicer projects are safe: CodeSculpt never overwrites an existing `.3mf` it did not write
  itself, or one a slicer has saved since (print settings or G-code inside). Write to a new name,
  or set `CODESCULPT_OVERWRITE_SLICER_3MF=1` to force. `slice` only reads its input from a copy.
- Studio renders: `--render shot.studio.png` (or `--out shot.studio.png`, also from MCP export) path
  traces a product-style still: soft key light and softboxes, glossy part colours, a seamless floor
  that fades into the backdrop, an edge-aware denoiser and filmic tone mapping. About 3-10 s on a
  laptop. `--spp N` (or `CODESCULPT_SPP`) sets quality, `CODESCULPT_STUDIO_SIZE=WxH` the size and
  `--view iso|front|back|left|right|top` (or `CODESCULPT_STUDIO_VIEW`) the camera. No GPU needed.

