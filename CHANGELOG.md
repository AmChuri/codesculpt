# Changelog

## Unreleased

- `def` macros are no longer capped at 2048 calls per run (a 61 x 61 terrain grid built with a
  height `def` makes 7442 and failed), and the 8192 steps all comprehensions of a run shared are
  now 1,000,000. Both are 1,000,000 per run, under a deterministic work budget (50 M tokens the
  interpreter steps through, plus 16 per call, about 5 s) that bounds the time instead; a 200 x 200
  def-built grid evaluates in about half a second. The recursion depth stays 16. Each error now names
  its limit and how to restructure (`total macro calls exceed limit (1000000 def calls per run); call
  a def once per row instead of once per point ...`). The limits are listed in
  `docs/reference/language-and-formats.md`.

- `sweep(profile, path, closed=true)` on a path that does not lie in a plane no longer pinches at
  the seam. Parallel transport round a closed knot comes back turned about the tangent (153 deg on
  the gallery trefoil), and all of that turn fell in the closing segment. The turn is now spread
  over the loop by arc length, so the seam rolls like every other segment (under 1 deg) and the
  trefoil's volume is profile area x length to 0.05% (was 0.33% short). `tube()` loops get the same
  fix. A sweep path that repeats its first point at the end is welded into a closed loop (it was
  "duplicate adjacent points"), and a closed `twist=360` sweep turns evenly all the way round.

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
- `fit()` names match in any case: `fit("Slip")`, `lidbox(..., fit="SLIP")`.
- Docs: `gear(bore=)` is the shaft hole's radius (spec, `maker.md` has a `gear` section now,
  `language-and-formats.md`, SKILL.md, llms.txt).

- `lay_flat()` scores a resting face with its holes filled. A shelf bracket (60 x 60 side with a
  triangular window, 45 deg brace) flipped onto its brace when its two bolt holes grew from 3.6 to 4 mm:
  the side counted only its raw face area (window left out) and the bigger holes' down-facing halves tipped
  the balance. Both sizes, and 3-5 mm holes, now lie on the 60 x 60 side. The reported bed contact is
  still the real face area.

- `--print` no longer reports engraved-text notches and thread crests as thin walls
  (`box(60, 20, 5) | cut(text3d("g", height=7, depth=1, at=(0, 0, 4.4)))` gave "wall 0.01 < 0.84 mm",
  `thread(3.3, 4, 1.25, 8)` "wall 0.37"). The knife-edge test stepped back the full distance a wedge needs
  to grow by one wall, which leaves a small feature (the corner of solid between two strokes, the last turn
  of a thread) and counted that as "not a wedge". It now samples a quarter, half and all of the way, skips
  samples outside the solid and needs every sample inside to show the wedge growing. Even fins (0.3 mm),
  tapering fins, needles, thin shells (smooth, ribbed or woven) and thin walls between pockets are still
  reported; every repo script gives the same `PRINT` line as before.

- `shell(t, open_top=true)` keeps the opening at the part's top on walls that lean: the inner rim was
  offset along the wall normal, so a flaring cup grew taller (`cone(20, 30, 50) | shell(2, open_top=true)`
  was 50.39 mm, the playground vase 130.51 instead of 130) and a tapering one got a sloped rim. The inner
  rim now slides along the wall back to the top, flat at the original height (cones, revolves, lofts).
  A shell whose inner wall turns inside out reports that before the self-intersection it causes.

- `text3d(..., font="pixel")` says when it changes the text: the 5 x 7 block font has capitals only, so
  `"Hello"` now gives `WARN: text3d: font="pixel" has capitals only: "Hello" is drawn as "HELLO" (the
  default font has lowercase)` (upstream issue #765). The default outline font is unchanged. Docs say so
  (`maker.md`, `language-and-formats.md`, whose `text3d` row still described the pixel font as the default).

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

- Playground: 17 more examples, grouped in the picker (Everyday prints, Joints & fits, Text & art, Shapes &
  mechanical, Language features): low-poly tealight holder, phone stand, cable clip, honeycomb coaster,
  magnet-lid box, fit test strip, dovetail, door sign, PNG relief, evenodd SVG inlay, gears, bolt and nut,
  knurled knob, spline vase, twisted loft cup, battery holder (sizes + `assert`) and a `lay_flat()` bracket.
  Each is 4-10 lines in `examples/playground/`, watertight and `PRINT a1/pla: ok`; `#ex=<id>` opens any of
  them. The self-test runs every example and checks its files, exports, share link and a 2 s run budget.

- README scene picture redone in the brand style: dark and light renders that follow GitHub's theme, brand
  filament colours, a tighter layout facing the camera, and newer parts (rounded-rim pot and box, gear, knurled
  knob, two-colour name tag). `examples/maker/shelf.sculpt` builds it.

- `install.sh`: one-line install for macOS and Linux
  (`curl -fsSL https://raw.githubusercontent.com/AmChuri/codesculpt/main/install.sh | sh`). Picks the release build
  for the machine, checks its SHA-256 (release `.sha256` file or GitHub's asset digest), installs `codesculpt` and
  `codesculpt-mcp` to `~/.local/bin`, prints the PATH line if needed. README and site install sections rewritten:
  script, manual download per platform, npm (and what is native-only), Homebrew, Cargo, check, agent setup,
  optional slicer/Blender, uninstall. Linux release tarballs now ship a `.sha256` file too.

- Website at <https://amchuri.github.io/codesculpt/> (`site/`, deployed by `.github/workflows/pages.yml`):
  a landing page in the brand style (dark and light, the banner's sourced numbers linked to their
  bench files, the six renders, install, `from-blender`, slicers), a live playground that runs the
  npm WASM build in a Web Worker (examples, run as you type, verified one-click fixes, attach SVG,
  PNG, mesh and font files, download `.bambu.3mf`, `.3mf`, `.stl`, `.glb`, `.html`, `.studio.png`
  and `.sculpt`, share links that carry the script in the URL), and the docs rendered with search.
  `python3 site/build.py` builds it with the Python standard library only; `selftest.html` checks
  every example and export in the browser. README and package.json link to it.
- Brand kit in `assets/brand/`: design tokens for light and dark (`tokens.css`, filament colours on
  near-black or warm paper), bundled OFL fonts (Space Grotesk, Inter, JetBrains Mono), a logo (a
  "C" made of printed layers) and its wordmarks. The README hero is a new banner in dark and light
  (`<picture>`), plus `assets/social-card.png`; every number and badge on them is real output, rebuilt
  by `python3 assets/brand/build.py` (renders, `eval --print`, OrcaSlicer slicing, headless Chrome).
- The HTML viewer (`--out x.html`, `codesculpt view`) uses the brand tokens: light and dark themes that
  follow the system until toggled, a frosted side panel, size/part/triangle pills, check badges
  (`watertight` or `N open parts`, total volume), and theme, PNG and panel buttons at the top right.
  Small font subsets are embedded (about 35 KB), so the page stays offline; every feature and URL
  option is kept.
- Studio renders take a dark studio: `--bg dark` (or `CODESCULPT_STUDIO_BG=dark`) gives a near-black
  sweep, dimmed walls and a rim light behind the part. The light studio is unchanged (same pixels).
- Bench results 2026-12-15: `bench/results/three_way_2026-12-15.md` (CodeSculpt 0.6.0 passes 7/7
  maker tasks, Sculta 0.4.6 6/7) and `bench/results/csg_vs_sculta_2026-12-15.md` (booleans
  2.0-15.8x faster than Sculta 0.4.6 where both build the same solid, plate100 13x).
  `bench/three_way.py` writes portable binary paths.
- Merged from upstream Sculta (upstream/main up to `f50ff23`; authors kept on each commit, the
  original PR author where the maintainer integrated someone's PR):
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
  - New: #592 `icosphere(r, subdiv=1)` (compact `ico`), 20 * 4^subdiv near-equal triangles
    (#531 Sukhpal Gill, #554 MSedge); #593 (#532, Sukhpal Gill) `"tile_" + i` joins strings and
    numbers.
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
- 3MF import takes up to 8M triangles (`CODESCULPT_3MF_MAX_FACES` to change).
- `codesculpt slice` keeps the prime tower on the bed: a plate with 4 or more colours on the A1
  (or 2 colours on a tall part) failed in OrcaSlicer with "found gcode in unprintable area", because
  the slicer CLI keeps the preset tower spot (15, 220) whatever the tower size. The tower footprint
  is estimated the way OrcaSlicer does and the tower is moved down just enough (a `NOTE:` says where).
- `codesculpt inspect` stays fast on huge meshes: above 300,000 faces the plane and cylinder search
  (about 25 us a face on fine organic meshes) is skipped with a `NOTE:` line (`features.skipped` in
  `--json`); size, symmetry and wall thickness are still measured. `--full` forces the search. A
  4.85M-triangle 9-up slicer plate: 2.5 min -> 9 s. `features::extract_features_bounded` is the API.
- `fillet(r)` with no edge selector is faster on hollow and round parts: the every-edge attempt
  only rounds a box, and elsewhere it built a whole-mesh chamfer that was always thrown away, so
  it now runs first only on a box and last (only for the "how much room" message) elsewhere.
  `pot(40, 45) | fillet(2)` takes 0.23 s instead of 0.53 s; every result is the same.
- 3MF slicer projects with several plates: Bambu Studio and OrcaSlicer keep plates 2+ at grid
  offsets (1.2 bed widths apart, rows going to negative y), so imports landed far off the bed. The
  plate list in `Metadata/model_settings.config` is now read: by default each plate is moved back
  onto the bed and the plates are laid left to right, bed width + 20 mm apart, with part names
  prefixed `p1_`, `p2_` ... and a note; `load("x.3mf", plate=N)` / `load_scene(..., plate=N)` reads
  one plate where it stands on the bed. `inspect` and `view` print a plate-count `NOTE:` (`plates` in
  `inspect --json`). One-plate projects and plain 3MF files are read as before.
- Removed upstream Sculta's old images that the README no longer shows: `assets/readme_benchmarks.png`,
  `assets/readme_quad_views.png` and the `assets/launch/` pack, with the only page that used the pack
  (`docs/showcase.html`, also dropped from `docs/README.md`) and its generator
  `bench/build_launch_assets.py` (about 3.2 MB less in the repository and the npm `docs/` folder).
- Playground: an example's own file (`logo.svg` of the SVG coaster) is attached and listed under
  Files only for a script that names it, not for every example; the self-test runs each example
  with just those files and checks that only the coaster gets `logo.svg`.
- `--print` says first when a script never set its unit. Without `units()` or `--unit`, 1.0 is 1 m
  (unchanged), so a 70 mm name tag reported "'name+tag' 69998x25999x4191 mm does not fit 256x256x256
  (scale down or split)" with bridge, wall and watertight errors. The line now starts with
  `fix: no units() set, so 1.0 = 1 m; add units("mm") (or --unit mm) for print parts;` (also `fix` in
  the `--json` print object), and a part more than ten times the bed in a unit other than mm says
  `(1.0 = 1 m here: add units("mm"))` instead of "scale down or split". Scripts that set a unit get
  the same `PRINT` line as before.

### Fixed

- `--print` no longer reports engraved 6s and 9s as thin walls:
  `box(40, 20, 5, z0=0) | cut(text3d("60 90", height=5.5, depth=1, at=(0, 0, 4.4)))` gave
  "wall 0.04 < 0.84 mm" at heights 4.25 to 6 (Arial digits from 4 to 5.5), but not from 6.25 up. The
  solid cusp where a 6's or 9's tail meets its bowl is a 28 deg wedge whose tail side curves toward the
  bowl side. The knife-edge test stepped back from the tip beside that face, a few microns off it, so
  every sample left the solid and the reading was kept. Samples now step back along the wedge's
  bisector, halfway between the two faces, and only count when the straight path to them stays inside
  the solid. The gallery sword's lofted blade edge ("wall 0") is no longer reported either; the
  twisted column still reports its star-point tips at the top (0.08 mm, was 0). Even and tapering
  fins, needles, thin shells and 0.3 mm walls between pockets, grooves, round pockets or engraved
  strokes are still reported; every other gallery and playground `PRINT` line is unchanged.

### Fixed

- `.studio.png` renders show `vcolor()` vertex colours, as the `.png` preview and the GLB already
  did. The path tracer took each part's material colour only; it now blends the corner colours
  of every triangle at the hit point in linear light, times the material colour (glTF `COLOR_0`
  times `baseColorFactor`). On the gallery terrain the green of the land now runs from dark
  valleys to light ridges (5th to 95th percentile green 114 -> 165, was a flat 173 -> 187). Parts
  without vertex colours render byte for byte as before.
- Exported files name the real version: the OBJ comment, the binary STL header, the STEP
  `FILE_NAME` and the glTF `asset.generator` of plain `.glb` / `.html` exports said
  `codesculpt-core 0.4`; they now say `codesculpt-core 0.6.0` (the package version). All writers
  take it from one place, `codesculpt_core::VERSION` / `GENERATOR`, and a test fails on any
  version typed by hand. The 3MF `Application` value stays `CodeSculpt`.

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

