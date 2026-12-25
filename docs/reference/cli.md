# CLI reference (codesculpt and codesculpt-mcp)

CodeSculpt ships two command-line executables backed by the same `codesculpt-lang` and `codesculpt-core` crates (`v0.8.0`):

- `codesculpt`: native Rust binary compiled from `crates/codesculpt-cli/src/main.rs`.
- `codesculpt` from the npm package: Node.js (`>=18.0.0`) WebAssembly wrapper at `bin/codesculpt.mjs`.

For a task-oriented walk-through of the maker outputs (`.bambu.3mf`, `.html`, `.studio.png`, `view`, `--terse`), the print check (`--print`) and `slice`, see [How to print and share](../how-to/print-and-share.md).

## Subcommands

| Subcommand | Native `codesculpt` | WASM `codesculpt` | Description |
| --- | --- | --- | --- |
| `eval` | Yes | Yes | Evaluate a script from a file path or stdin (`-` or omitted), print observation, and optionally export mesh, PNG, or SVG. |
| `lint` | Yes | Yes | Evaluate a script and run deterministic Layer A craftsmanship lint + pairwise assembly contact graph. |
| `render` | Yes | Yes | Evaluate a script and render a software PNG preview (`--out preview.png` required; pass `--scene` for all parts). |
| `draw` | Yes | Yes | Evaluate a script and generate a 3-view orthographic blueprint: SVG, or an A4 PDF page for a `.pdf` path (`--out blueprint.svg` or `--out blueprint.pdf` required; pass `--scene` for all parts). |
| `spec` | Yes | Yes | Print the compiled `CodeSculpt-Pipe` or `CodeSculpt-DSL` specification, a progressive `--topic` spec, or the `--gbnf` grammar. |
| `view` | Yes | No | Build one self-contained HTML 3D viewer page from `.sculpt`, `.glb`, `.3mf`, `.stl` and `.obj` files (see [`view`](#view)). |
| `inspect` | Yes | Yes | Print the size, volume, watertightness and features of a `.glb`, `.gltf`, `.3mf`, `.obj`, `.stl`, `.ply` or `.off` file (see [`inspect`](#inspect)). |
| `convert` | Yes | Yes | Convert a mesh file to another format, optionally changing its unit (see [`convert`](#convert)). |
| `from-blender` | Yes | No | Convert a Blender `.blend` scene into a readable `.sculpt` script using a local Blender (see [`from-blender`](#from-blender)). |
| `slice` | Yes | No | Slice a `.sculpt`, `.3mf` or `.stl` with an installed OrcaSlicer, Bambu Studio or PrusaSlicer, headless, and print the time, grams per filament slot, colour changes and layers (see [`slice`](#slice)). |
| `doctor` | Yes | No | Check this install offline: version, customizer pages, `CODESCULPT_MCP_ROOT`, and where Blender, a slicer and Node.js are (see [`doctor`](#doctor)). |
| `mcp` | Separate binary (`codesculpt-mcp`) | Yes (`codesculpt mcp` / `codesculpt-mcp`) | Start the stdio JSON-RPC 2.0 MCP server. |
| `version` / `--version` / `-V` | Yes | Yes | Print the CLI version string (`codesculpt 0.7.0`). |
| `help` / `--help` / `-h` | Yes | Yes | Print usage summary. |

## `eval` options

| Flag | Default | Native `codesculpt` | WASM `codesculpt` | Behavior |
| --- | --- | --- | --- | --- |
| `--dialect`, `-d <pipe\|compact>` | `pipe` | Yes | Yes | Select `CodeSculpt-Pipe` (`pipe`) or `CodeSculpt-DSL` (`compact`). |
| `--unit`, `-u <m\|cm\|mm\|um\|in\|ft>` | `m` | Yes | Yes | Set initial scene model unit before evaluating script. |
| `--strict` | Enabled | Yes | Yes | Enforce watertightness, zero non-manifold edges, finite vertices, and non-degenerate volume. |
| `--no-strict` | Disabled | Yes | Yes | Disable strict invariant rejection and exit code `3`. |
| `--strict-expect` | Disabled | Yes | No | A failed [`expect()`](language-and-formats.md#requirements-expect) check is an error: the script is rolled back, nothing is written and the exit code is `4`. Without it, each failure is an `EXPECT FAIL line N: ...` line and the run carries on. |
| `--critique` | Disabled | Yes | Yes | Append deterministic craftsmanship lint & assembly contact diagnostics. |
| `--json` | Disabled | Yes | Yes | Print full `Observation` JSON to stdout instead of compact text. |
| `--terse` | Disabled | Yes | Yes | One short line per healthy part (`- base ok size=[..] at=[..] vol=..`); parts with problems keep the full diagnostic line. Also `CODESCULPT_TERSE=1`. |
| `--set NAME=VALUE` | None | Yes | Yes | Value for the script's `param("NAME", ...)` instead of its default, for this run; repeat for several (`--set width=80 --set name=BEN`). Numbers outside the param's `min..max` are clamped with a `WARN`, a value that is not one of its `choices` gives the default with a `WARN`, and a value that cannot be read as the param's type is an error (exit `1`). A name the script does not declare is a `WARN`. A missing `=`, a bad name, the same name twice or `--set` with `--dialect compact` is exit `2`. With params, `--out x.html` writes a customizer page (native: only a binary built with `--features customizer`; see the parity table below). See [Parameters](language-and-formats.md#parameters-param) and [Make a customizable model](../how-to/make-a-customizable-model.md). |
| `--pivot <origin\|center\|base>` | `origin` | Yes | Yes | Default glTF node origin for every part (`.glb`/`.blend`): geometry is written relative to the pivot and the node is translated to it, so world placement is unchanged. `base` is the bottom centre engines expect. A script `pivot(...)` statement or `part \| pivot(...)` overrides it. A scene that uses pivots is exported without mesh deduplication. |
| `--smooth <deg>` | `35` | Yes | Yes | Auto-smooth angle for parts that never call `smooth()` / `flat()` (`0` = flat). A script `smooth(...)` / `flat()` statement overrides it. |
| `--obj-up <y\|z>` | `z` | Yes | No (put `obj_up("y")` in the script) | Up axis of `.obj` exports. `y` writes `(x, y, z) -> (x, z, -y)` with a `# up: Y` line, for Blender, three.js and other tools that read OBJ as Y-up; `z` writes the model as it is (`# up: Z`). A script `obj_up(...)` statement overrides it, and works in every build. |
| `--scene` | Disabled | Yes | Yes | Export/render/draw ALL named parts together (`.glb`/`.blend` nodes, multi-object `.obj`/`.3mf`, multi-solid `.step`, combined `.stl`, and full-scene `.png`/`.svg`). Without `--scene`, only the last-modified part exports (a stderr `NOTE:` warns when `parts > 1`); a scene of only `inst()` instances exports all of them. |
| `--out`, `-o <path>` | None | Yes | Yes | Export mesh (`.glb`, `.obj`, `.stl`, `.3mf`, `.step`, `.ply`, `.off`, `.amf`, `.x3d`, `.dae`, `.usda`, `.usdz`, `.blend` via Blender bridge), a multi-colour slicer project for Bambu Studio, OrcaSlicer, PrusaSlicer and Cura (`.bambu.3mf`, prints `NOTE: bambu slots: ...` on stderr), a self-contained HTML viewer (`.html`), a path-traced studio photo (`.studio.png`), a preview (`.png`) or the engineering blueprint (`.svg` or an A4 `.pdf`, as `--draw`). Repeat `--out` to write several files in one run; the same path twice is an error (exit `2`). |
| `--render <path.png>` | None | Yes | Yes | Render PNG preview alongside `eval`. Edges sharper than 30.5 deg get a crease line (22 deg on `flat()` parts), the same from every view. A path ending in `.studio.png` renders a path-traced studio still instead. Give `--render` once. |
| `--render <path.gif\|path.y4m>` | None | Yes | No | For an [animated script](language-and-formats.md#animation) (`animate()`, `--frames` or `--turntable`), write the clip: `.gif` is a looping GIF from the preview renderer, `.studio.gif` a path-traced GIF, `.y4m` / `.studio.y4m` uncompressed YUV4MPEG2 4:2:0 video, and `.png` / `.studio.png` numbered frames (`x_0000.png`, ...). `--out` takes the same paths. Prints frame 0's summary and one `ANIM: 48 frames @ 24 fps (2.0 s) -> clip.gif 110 KB in 0.3 s` line; model files from `--out` hold frame 0. A failing frame stops the run with `ERR: animation: frame N (t=... s): ...` (exit `1`). |
| `--frames <N>` | Script's `animate()`, else `1` | Yes | No | Frames in the clip (1-3000). Wins over `animate(frames=)`. `--frames` alone animates a script without `animate()`; the time variables `t`, `frame`, `frames`, `fps` move with it. |
| `--fps <F>` | Script's `animate()`, else `24` | Yes | No | Frames per second (above 0, at most 120). Wins over `animate(fps=)`. GIF frame delays add up to the clip length; above 50 fps a GIF plays at 50. |
| `--turntable` | Off | Yes | No | Turn the whole scene once about the vertical axis over the clip (48 frames at 24 fps unless `--frames` / `--fps` or the script say otherwise), as `animate(turntable=true)`. Works on any still script: `codesculpt eval chair.sculpt --scene --turntable --render chair.gif`. |
| `--spp <N>` | `64` | Yes | Yes | Samples per pixel for `.studio.png` renders (from `--render` or `--out`); `16` for `.studio.gif` / `.studio.y4m` clips. Also `CODESCULPT_SPP`. |
| `--bg <light\|dark>` | `light` | Yes | No | Studio backdrop for `.studio.png` renders: the white sweep, or a near-black studio with a rim light. Anything else is exit `2`. Also `CODESCULPT_STUDIO_BG`. A script's `world("studio"\|"dark")` wins; other `world()`s replace the studio. |
| `--view <view>` | `auto` | Yes | Yes | Camera view for `--render` / `render`: `quad`, `front`, `back`, `right`, `left`, `top`, `iso`, or `camera` (the script's `camera()`). The default `auto` is the script's `camera()` when it has one, else `quad`. For `.studio.png` the camera is `iso`, `front`, `back`, `left`, `right` or `top` (other names, including `quad`, give `iso`); without `--view` a script `camera()` is used. A named `--view` always wins over the script's camera. The `.png` through a camera is one `size` x 7/9 `size` picture. Clips (`.gif`, `.y4m`, numbered `.png`) use the script's `camera()` too, else `iso` (`quad` gives `iso`). |
| `--size <px>` | `512` | Yes | Yes | Output PNG dimension in pixels (`quad` renders 4-view preview at `size`). For `.studio.png` it sets the width; the height is 7/9 of it (default 900 x 700). Clips default to 480 (`.gif`: 480 x 480, `.studio.gif`: 480 x 373). |
| `--mode <section\|wire\|scale>` | None | Yes | No | Native PNG critique mode. `section` cuts at the view bounding-box mid-plane, `wire` renders clay plus hidden-line edges with a density guard, and `scale` draws an orthographic ruler with model-unit labels. |
| `--draw <path.svg\|path.pdf>` | None | Yes | Yes | Emit the 3-view orthographic engineering drawing as SVG, or as one A4 landscape PDF page (vector lines, Courier text) for a `.pdf` path. |
| `--print [PRINTER[/MATERIAL]]` | Off; `a1/pla` when given without a value | Yes | No | Append one `PRINT` line that checks every part on the plate for printing: overhangs, unsupported ceilings, long bridges, thin walls, bed fit, floating parts and gaps that may fuse. Also `--print=p1s/petg`. With `--json` the result is a `print` object (`ok`, `line`, `issues`, `notes`). A script with no `units()` and no `--unit` (so 1.0 = 1 m) gets `fix: no units() set, so 1.0 = 1 m; add units("mm") (or --unit mm) for print parts` at the start of the line and as `fix` in the JSON. Only for `eval`; an unknown printer or material is exit `2`. See [Check that a model will print](../how-to/print-and-share.md#check-that-a-model-will-print---print). |
| `--` | None | Yes | Yes | Ends the options: the next argument is the script file even if it starts with `-` (`codesculpt eval --strict -- -draft.sculpt`). Also for `lint`, `render` and `draw`; only one file may follow. |
| `[file\|-]` | stdin | Yes | Yes | Script file path; reads stdin when omitted or `-`. |

## `render`, `draw`, and `spec` options

### `render`

The default `quad` shows front, right, top and isometric views. When a projected bounding box is more than 8 times as wide as it is tall or vice versa, that panel switches to an alternate isometric view (`ISO-B`, `ISO-L`, then `ISO-F` in panel order). To inspect a thin edge directly, request a single view such as `--view front`.

- Native: `codesculpt render [--dialect pipe|compact] [--unit m|cm|mm|um|in|ft] [--scene] [--view quad|front|back|right|left|top|iso|camera] [--size 512] [--mode section|wire|scale] --out preview.png [file|-]`
- A script's `camera()` (see [Camera, lights and world](language-and-formats.md#camera-lights-and-world)) is the default view; its first `light()` sets the preview's key light. `--camera frame.json` and a named `--view` win over it.
- Native `codesculpt eval --render preview.png --mode section|wire|scale` uses the same modes.
- `section` cuts each selected view at its bounding-box mid-plane and renders the capped far half.
- `wire` uses clay shading plus Z-buffer hidden-line edges and suppresses overlays that would obscure dense meshes.
- `scale` requires an orthographic view or camera and labels ruler ticks in model units. Tick values are offsets along the view's own axes (zero at the view centre for named views, at the camera eye for `--camera`), not absolute model coordinates.
- Modes apply only to PNG output; `--draw`, MCP, WASM, and server surfaces are unchanged.
- Native explicit camera: `codesculpt render --camera frame.json --out preview.png scene.sculpt`.
  One file describes one frame, e.g.
  `{"eye":[3,-4,2],"target":[0,0,0],"up":[0,0,1],"width":800,"height":600,"ortho_height":4}`.
  Vectors use CodeSculpt scene units and axes (Z up). Supply exactly one vertical projection
  parameter: `ortho_height` in scene units or `fov_y_degrees` between 0 and 180.
  Each image dimension accepts 1 through 2048 pixels. The near plane is 0.0001 times
  the eye-to-target distance. These frames can be stored in a list for a camera path.
- WASM: `codesculpt render [--dialect pipe|compact] [--unit m|cm|mm|um|in|ft] [--scene] [--view quad|front|back|right|left|top|iso] [--size 512] --out preview.png [file|-]`
- Native clips: `codesculpt render --out clip.gif [--frames N] [--fps F] [--turntable] [--scene] [--size 480] [--view iso] [file|-]` writes an animated GIF (also `.y4m`, `.studio.gif`, or a numbered `.png` sequence), as `eval --render clip.gif`. Every frame is drawn with one camera fitted to all frames, so moving parts do not change the framing; `--camera frame.json` fixes the camera yourself. `--mode` is refused for path-traced clips.

### `draw`

- Native: `codesculpt draw [--dialect pipe|compact] [--unit m|cm|mm|um|in|ft] [--scene] --out blueprint.svg|blueprint.pdf [file|-]`
- WASM: `codesculpt draw [--dialect pipe|compact] [--unit m|cm|mm|um|in|ft] [--scene] --out blueprint.svg|blueprint.pdf [file|-]`

### `spec`

- Both CLIs: `spec [--dialect pipe|compact] [--topic <maker|deform|curves|uv|normals|remesh|scene>] [--gbnf]` (also accepts topic as a positional argument, e.g. `codesculpt spec deform`).
- `codesculpt spec maker` lists the maker recipes, joints, fits, text, SVG and picture input, textures, and the Bambu, viewer and studio outputs. See [Reference: Maker toolkit](maker.md).

### `view`

- Native only: `codesculpt view [-o page.html] [--title T] [--unit mm] [--open] FILE...`
- `FILE` can be any mix of `.sculpt` scripts (every named part is shown), `.glb`, `.3mf`, `.stl` and `.obj` files. Several files make a gallery with a model list.
- A `.3mf` (Bambu Studio, OrcaSlicer or PrusaSlicer project, a plain 3MF download, or a CodeSculpt `.bambu.3mf`) shows every object on every plate as a named part, in the filament colours of the project. A multi-plate project shows its plates left to right (parts `p1_...`, `p2_...`) and prints a `NOTE:` line on stderr. A sliced `.gcode.3mf` holds no meshes and is an error.
- `-o`, `--out`: output page. Default: `<name>.html` for one file, `viewer.html` for several.
- `--title`: page title. Default: the file name, or `CodeSculpt gallery`.
- `--unit`: unit for scripts that do not call `units()`, and for the size readout (default `mm`). `.stl` and `.obj` files are read as millimetres; `.3mf` files use the unit they declare.
- `--open`: open the page in the default browser after writing it.
- Each script is evaluated from its own folder, so relative asset paths resolve next to the script.
- Prints `OK view: <file> (<n> models, <size> KB)`.
- The page supports URL options after `#`, such as `#view=top&theme=dark&edges=1&explode=0.5&model=1&panel=0`. See [How to print and share](../how-to/print-and-share.md#share-an-offline-3d-viewer).

### `inspect`

- Both CLIs: `codesculpt inspect [--unit m|cm|mm|um|in|ft] [--yup|--no-yup] [--json] [--full] FILE.(glb|gltf|3mf|obj|stl|ply|off)`
- Loads the file as one mesh in `--unit` (default `m`) and prints its invariants (vertices, faces, watertight, non-manifold and boundary edges, genus, volume, bounding box) and features (size, symmetry, wall thickness).
- `.glb`, `.gltf` and `.3mf` are converted from the unit they carry; `.obj`, `.stl`, `.ply` and `.off` are read as `--unit`. A `.gltf` reads its buffers from `data:` URIs or from files next to it (or below its folder).
- `--yup` / `--no-yup` override the up axis of a `.glb` or `.obj`, as `load(..., yup=)` does: `--yup` turns a Y-up file onto Z, `--no-yup` reads it as written. Without either, a `.glb` follows glTF (Y-up, legacy CodeSculpt Z-up files detected) and an `.obj` follows its `# up:` comment, else Z-up. On `.stl`, `.3mf`, `.ply` and `.off` (always Z-up) they have no effect and print a `WARN:` line on stderr.
- A `.3mf` is read with every build item placed by its transform. A multi-plate Bambu Studio or OrcaSlicer project is read plate by plate, each plate moved back onto the bed and the plates laid left to right (bed width + 20 mm apart), with a `NOTE:` line (`plates` in `--json`). In a script, `load("x.3mf", plate=N)` reads one plate.
- Planes and cylinders are searched only on meshes up to 300,000 faces: on a bigger mesh (a scan, a full slicer plate) that search takes minutes, so it is skipped and a `NOTE:` line (`features.skipped` in `--json`) says so. Size, symmetry and wall thickness are still measured. `--full` searches anyway (a 4.85M-triangle plate: about 9 s bounded, 2.5 min with `--full`).
- `--json` prints one JSON object (`ok`, `unit`, `invariants`, `features`, `text`).
- The npm CLI prints the same report. It reads the file itself (up to 256 MiB; `.glb`, `.obj` and `.stl` up to 32 MiB, as native) and hands it to the WASM engine; its `elapsed_ms` counts the inspection, not the file read. A missing or unreadable file prints `ERR: cannot read 'FILE': ...` (exit `1`).

### `convert`

- Both CLIs: `codesculpt convert IN.(glb|gltf|3mf|obj|stl|ply|off) OUT.(glb|obj|stl|3mf|bambu.3mf|step|ply|off|amf|x3d|dae|usda|usdz|html) [--from mm|cm|m|um|in|ft] [--to UNIT] [--scene] [--yup|--no-yup] [--force]`
- Reads `IN` and writes `OUT` in the format of its extension, then prints `OK convert 'IN' -> 'OUT' (unit, N parts)` and one summary line per part.
- `--from` (default `mm`) is the unit of the numbers in a file without a unit (`.stl`, `.obj`, `.ply`, `.off`). `.glb`, `.gltf`, `.3mf` and `.blend` (native only) carry their own unit, which is used; a `--from` other than `mm` on them prints a `NOTE:`.
- `--to` (default: `--from`) is the unit of the output: `codesculpt convert part.stl part.stl --from in --to mm` scales by 25.4; `codesculpt convert part.stl part.usdz --to m` writes a USD stage in metres.
- `--scene` keeps every part: the nodes of a `.glb` / `.gltf` (with their parent nodes as `group()` paths) or the objects of a `.3mf` (every plate). Without it, the file becomes one part named after it.
- `--yup` / `--no-yup`: as for `inspect` (only `.glb`, `.gltf` and `.obj`).
- An existing `OUT` is kept unless `--force` (`ERR: 'OUT' exists; pass --force to replace it`, exit `1`). An existing `.3mf` that CodeSculpt did not write, or that a slicer has saved since, is never replaced, with or without `--force`.
- Open meshes are converted as they are (no watertight check), so a scan or an open surface keeps its shape. The size limits of `load()` still apply.
- Exit codes: `0` written, `1` read or write error or refused overwrite, `2` usage error (wrong number of files, unknown flag or unit, an output extension `convert` does not write).
- The npm CLI does the same with the WASM engine; it reads the input (and a `.gltf`'s buffer files) itself.

### `from-blender`

- Native only: `codesculpt from-blender FILE.blend [-o OUT.sculpt] [--assets DIR] [--unit mm] [--scale K] [--blender PATH] [--max-faces N]`
- Runs Blender headless (`-b --factory-startup --disable-autoexec`) on a scratch copy of the file, so nothing is ever written next to your `.blend`. Blender is found through `--blender`, `BLENDER_BIN`, `blender` on `PATH`, then `/Applications/Blender.app` (macOS), `Program Files\Blender Foundation` (Windows) or `/snap/bin`, `/usr/bin` (Linux). Without one the error names what was tried and how to install it.
- Every visible mesh, curve, text, surface and metaball object (and collection or geometry-node instance) becomes one part. Objects used as a Boolean operand that are shown as wire/bounds or hidden from renders are cutters, not parts. Lights, cameras and empties are skipped.
- **Code** for plain primitives: an un-edited box (any 8-vertex axis-aligned box), cylinder or prism, cone or frustum, UV sphere and torus, with their rotation, scale and position (`box(20, 20, 2, at=(5, 0, 1))`, `cyl(1, 2, segs=6, rot=(90, -30, 0))`). Blender's vertex layout is kept (its cylinders start at +Y, CodeSculpt's at +X, so a `rot` z-offset appears).
- **Modifiers** on those primitives: Boolean (object operand) becomes `cut` / `add` / `intersect` with the operand as a local `_name` helper placed in the object's frame; Bevel (edges, Offset width, round profile) becomes `bevel(all | "sharp:30", w, segs=)`; Solidify (Simple, Even Thickness) becomes `solidify(t, offset=)`; Array (fixed count, relative and constant offsets) becomes `pattern_linear(n, step=)`; Mirror becomes `mirror(x|y|z)`.
- **Meshes** for everything else (sculpts, edited meshes, curves, text, other modifiers): the evaluated mesh (modifiers applied) is written to `DIR/<file>_<object>.glb` (default `assets/` next to the script) and loaded with `name = load("assets/....glb")`; the comment above the part says why. Meshes over `--max-faces` triangles (default and maximum `199999`, the `.glb` import limit) are decimated in Blender, and the comment gives the volume change.
- **Materials**: the first slot's Principled BSDF base colour (converted from Blender's linear colour to display sRGB), metallic, roughness and alpha become `| mat("Name", color=(...), metallic=, roughness=)`. **Collections** become `group("Parent/Child", [...])` lines when the parts sit in two or more collections (a group is one multi-part object in `.3mf` exports; delete the line to print the parts separately).
- **Units**: lengths are converted from Blender units with the scene's unit scale (`1 BU = 1 m` by default, `0.001` for a millimetre scene) into `--unit` (default `mm`). When the scale is the default 1 m but the model is more than 10 BU across, the model is taken as drawn in millimetres (said in the script header and on the console). `--scale K` sets the target units per Blender unit directly.
- **Checked against Blender**: each recognised primitive is evaluated and compared with Blender's own evaluated mesh (volume, bounding box, within 0.1%); one that does not match becomes a mesh instead. The finished script is evaluated once more and every part is compared (open meshes by surface area), one line per part, ending in `verified: N/N parts match`. A part that is not a clean closed solid gets a comment, and the header says to evaluate with `--no-strict`.
- Exit codes: `0` converted, `1` Blender missing or failed, or the script does not evaluate, `2` usage error.

### `slice`

- Native only: `codesculpt slice FILE.(sculpt|3mf|stl) [--slicer auto|orca|prusa|bambu|cura] [--printer NAME] [--process NAME] [--filament NAME[,NAME...]] [--layer 0.2] [--plate N] [--out x.gcode|x.gcode.3mf] [--timeout 300] [--json] [--keep]`
- A `.sculpt` script is evaluated with every named part (like `eval --strict --scene`) and turned into a `.bambu.3mf`; an `.stl` is read as millimetres; a `.3mf` is sliced as it is.
- `--slicer`: `auto` (default) tries OrcaSlicer, then PrusaSlicer, then Bambu Studio, and skips Bambu Studio while its window is open. `cura` only prints how to open the file in Cura. `CODESCULPT_SLICER` picks the program directly.
- `--printer` (default `Bambu Lab A1 0.4 nozzle`), `--process`, `--filament` (default `PLA`; a comma list gives one per slot) and `--layer` (default `0.2`) choose the slicer's own presets by name.
- Multi-plate projects (`arrange()` in the script, or a Bambu Studio / OrcaSlicer project with plates) are sliced plate by plate where the objects stand; the summary adds time and grams per plate (`2 plates (1: 3h13m 117.83 g, 2: 1h28m 56.84 g)`, JSON `per_plate`). `--plate N` slices plate `N` alone. A script arranged for another bed than `--printer`'s is arranged again for it. PrusaSlicer has no plates and refuses a multi-plate project.
- `--out` keeps the result as `.gcode` or `.gcode.3mf` (PrusaSlicer writes `.gcode` only). `--timeout` (seconds, default 300) stops a slicer that hangs. `--json` prints one JSON object. `--keep` keeps the work folder.
- Prints a summary line such as `print 25m17s, 6.78 g: slot1 6.17 g PLA #EDE6D1, slot2 0.61 g PLA #D4A338, 5 colour changes (flush 0.63 g), 21 layers`, then the slicer and presets used.
- Exit codes: `0` sliced, `1` script, preset or slicer error (including a timeout), `2` usage error or missing file, `3` no slicer found (or `--slicer cura`).
- Full guide: [Slice and read the print time](../how-to/print-and-share.md#slice-and-read-the-print-time-codesculpt-slice).

### `doctor`

- Native only: `codesculpt doctor [--json]`
- Prints what this install can do: version and platform, whether `.html` outputs of scripts with `param()`s become customizer pages (`--features customizer`), whether `CODESCULPT_MCP_ROOT` names usable folders (checked with the rules `codesculpt-mcp` uses), and where Blender (`.blend` export, `from-blender`), each slicer (`slice`) and Node.js (the npm package, `npx codesculpt-mcp`) are.
- Programs are found by looking at the usual install folders and `PATH` (and `BLENDER_BIN`); doctor runs none of them and uses no network. A missing program is reported, not an error.
- `--json` prints one object: `ok`, `cli` (`version`, `os`, `arch`, `exe`, `customizer`), `mcp_root` (`status` `unrestricted`, `ok` or `error`, `roots`, `error`), `blender`, `slicers` (`orca`, `prusa`, `bambu`: a path or `null`), `node`.
- Exit codes: `0` ok, `1` `CODESCULPT_MCP_ROOT` is set but names no usable folder, `2` usage error.

### `codesculpt-print` placement, spec and fit (opt-in crate)

`codesculpt-print` is a separate binary (`cargo build --release -p codesculpt-print`); `codesculpt-print --help` lists every command. Lengths are millimetres.

- **Placement.** `check` centres the part on the usable bed and drops it to z = 0 before it checks it (`--placement auto`, the default). `--placement fixed` checks the coordinates as they are, negative ones included, so a part placed for one nozzle's reach (the H2D's two-nozzle area starts at X = 25 mm) is checked where it stands. Reports carry `checked_pose`: `mode`, the `translation_mm` applied, the checked bounding box, and `transform_3mf` when the part moved.
- `export` writes the coordinates as they are (`--placement fixed`, the default). `--placement auto` keeps the geometry and puts the checked bed pose on the `.3mf` build item (`<item transform="1 0 0 0 1 0 0 0 1 dx dy dz"/>`), so the slicer shows the part where `check` checked it. The `.3mf` is otherwise the same file.
- **Spec gate.** `check --spec spec.json` measures bores (and an overall size) on the mesh in its own coordinates and fails the check (`printable: false`, exit `3`) when a required one is off. A bore is matched to at most one requirement.

  ```json
  {"units": "mm",
   "bores": [{"id": "pin", "axis": "z", "center_mm": [5, 4], "diameter_mm": 6.0, "kind": "through"},
             {"id": "shaft", "center_mm": [20, 4], "nominal_shaft_diameter_mm": 8, "fit": "slip"},
             {"id": "pocket", "center_mm": [-10, 0], "diameter_mm": 6, "kind": "blind", "depth_mm": 4}],
   "bbox_mm": {"size_mm": [40, 30, 6], "tol_mm": 0.1}}
  ```

  `axis` is `x`, `y`, `z` (default) or a vector; `center_mm` is the two coordinates across the axis or a full point. Tolerances: `pos_tol_mm`, `diameter_tol_mm` (both default 0.05), `depth_tol_mm`. `"required": false` reports a bore without failing the check. Instead of `diameter_mm`, a bore can give the shaft that goes in it: `nominal_shaft_diameter_mm` plus `radial_clearance_mm` (mm per side) or `fit` (a fit name). With neither, the clearance is `slip`. The expected bore is then the shaft plus twice the clearance, plus a measured correction when `--calibration` has one.
- **Fit names** are the ones `fit()` and `expect(clearance=)` use, with the same numbers (mm per side): `press` 0.10, `snug` 0.15, `slip` 0.25 (the default), `loose` 0.40, `magnet` 0.05, `hole` 0.15.
- **Calibration.** `--calibration cal.json` holds bore corrections you measured on test prints, one per printer, nozzle, material and bore orientation. `bore_undersize_diameter_mm` is how much smaller than drawn the bore printed (on the diameter). A horizontal bore never borrows a vertical number: a missing entry is reported as `calibration_status: "missing"`, with no correction.

  ```json
  {"units": "mm", "entries": [
    {"printer": "bambu_a1", "nozzle_mm": 0.4, "material": "PLA", "orientation": "horizontal",
     "bore_undersize_diameter_mm": 0.2, "notes": "8 mm test bores, 3 prints, calipers"}]}
  ```

- `codesculpt-print fit --shaft <mm> [--clearance <mm|fit name>] [--orientation vertical|horizontal|angled] [--printer ID] [--material ID] [--nozzle MM] [--calibration cal.json] [--json]` prints the bore to model for a shaft: the finished bore (shaft + 2 x clearance), the correction found, and the cutter diameter to draw. Example: `codesculpt-print fit --shaft 8 --clearance slip` gives an 8.500 mm bore.
- MCP (`codesculpt-print --mcp`): `print_check` takes `placement`, `nozzle`, `spec` and `calibration` (an object, JSON text, or a `.json` path inside the `--root` folders); `print_export` takes `placement` and `nozzle`; `print_profiles` with `fit: {shaft_mm, clearance, orientation}` answers like `fit --json`.

## Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Evaluation and all requested exports/renders succeeded. |
| `1` | Script syntax/evaluation error, export error, or file I/O error. |
| `2` | Invalid CLI argument, missing required flag value, or unknown subcommand. |
| `3` | Strict manifold/invariant check failed (`--strict` auto-rollback or `obs.ok == false`, e.g. `WT!=ok`, `NM>0`, self-intersection). For `slice`: no slicer found. |
| `4` | An `expect()` check failed and `--strict-expect` was given. |

Issues on the `--print` line do not change the exit code: a model that evaluates is exit `0` even when the line lists issues. Read the line (or `print.ok` in `--json` output).

Failed `expect()` checks do not change the exit code either, unless `--strict-expect` is given. Read the `EXPECT:` line (or `expect.ok` in `--json` output).

## Lint codes

`codesculpt lint`, `eval --critique`, MCP `inspect({ lint: true })` and JS `session.lint()` report these codes.
Thresholds are given for the `general` (default), `mechanical` and `print` profiles (`--profile`).
No profile checks overhangs, bridges, cantilevers or bed adhesion, so `--profile print` passes a part with an unsupported shelf.
The printability check [`eval --print`](../how-to/print-and-share.md) (and the opt-in `codesculpt-print check`) reports those.

| Code | Severity | Reported when |
| --- | --- | --- |
| `INVALID_SOLID` | warn | The part is not a valid closed solid: open, non-manifold, inconsistent winding, a non-finite vertex, or negligible volume. The other per-part checks are skipped for it. |
| `FLOATING_SHELL` | warn | One part has more than one shell (a part made only of `text3d` is exempt; a void sealed inside the part's own material is not a shell of its own). |
| `DEGENERATE_FACES` | warn | More than 0.5% of the part's faces are slivers (all profiles). |
| `THIN_WALL` | warn | The measured local wall (`p01` of inward rays) is under 0.5% / 0.5% / 1% of the part's bbox diagonal, or under `--min-wall LEN` when given. Without a measurement the mean wall `2 * volume / area` is used. |
| `EXTREME_ASPECT` | warn | Longest over shortest bbox side is over 45 / 25 / 20, or over 200 / 100 / 80 for a flat sheet (middle side at least 3x the shortest). |
| `RAW_BOX` | info | Only with `--raw-box`: the scene's single part is a plain 8-vertex, 6-face box. |
| `OVERLAPPING_SHELLS` | warn | Shells of one valid part, or of an instance prototype, pass through each other. |
| `SELF_INTERSECTION` | warn | Faces of one shell pass through each other. |
| `PART_INTERSECTION` | warn | Two parts interpenetrate (contact kind `INTERSECTING`). |
| `GRAZING_GAP` | warn | Two parts do not touch but are closer than 0.03% / 0.05% / 0.05% of the diagonal of their joint bbox, or than `--contact-tolerance LEN` when given (contact kind `NEAR_GAP`). |
| `CONTACT_CHECK_INCOMPLETE` | warn | The contact check reached its budget of 4,096 part pairs, so some pairs were not checked. Reported on `scene`. |
| `EMPTY_SCENE` | warn | The scene has no part or instance to check. Reported on `scene`; `eval --critique` leaves it out, because the observation already says `parts=0`. |

## Environment variables

| Variable | Surface | Default | Effect |
| --- | --- | --- | --- |
| `BLENDER_BIN` | Native `codesculpt`/`codesculpt-mcp` and Node `codesculpt`/`codesculpt-mcp` | `blender` on `PATH` (or macOS `/Applications/Blender.app/Contents/MacOS/Blender`) | Path to local Blender binary invoked when exporting `.blend`, for `from-blender` and for `load("x.blend")`. |
| `BLENDER_TIMEOUT_SECS` | Native Blender bridge | `60` (`.blend` export), `600` (reading a `.blend`) | Seconds before a Blender run is stopped (5..3600). |
| `CODESCULPT_CACHE_DIR` | Native `load("x.blend")` | `<temp>/codesculpt-blend-cache` | Where Blender's description of a `.blend` is cached (keyed by path, size and modification time). |
| `CODESCULPT_BIN` | `sandbox/codesculpt.py` | Auto-discovered | Explicit path to static `codesculpt` binary in air-gapped Python sandboxes. |
| `CODESCULPT_TERSE` | Native and WASM `eval`, `codesculpt-mcp` | Unset | `1` turns on `--terse` output. |
| `CODESCULPT_SPP` | `.studio.png` renders | `64` | Samples per pixel. `--spp` wins. |
| `CODESCULPT_STUDIO_SIZE` | `.studio.png` renders | `900x700` | Image size as `WxH`, or `W` (height 7/9 of it). `--size` wins. |
| `CODESCULPT_STUDIO_VIEW` | `.studio.png` renders | `iso` | Camera: `iso`, `front`, `back`, `left`, `right`, `top`. `--view` wins; when set, it also wins over a script's `camera()`. |
| `CODESCULPT_STUDIO_BG` | Native `.studio.png` renders (CLI and MCP) | `light` | Studio backdrop: `light` or `dark`. `--bg` wins; other values are ignored. |
| `CODESCULPT_SLICER` | `slice` | Unset (search) | Path to the slicer program. Add `--slicer bambu\|orca\|prusa` if the path does not say which one it is. |
| `CODESCULPT_SLICER_PROFILES` | `slice` | The slicer's bundled `profiles` folder | Folder of vendor profile folders to read presets from, when the slicer keeps them somewhere unusual. |
| `CODESCULPT_3MF_MAX_FACES` | `.3mf` import (`load()`, `load_scene()`, `inspect`, `view`) | `8000000` | Triangle budget over all parts of one imported `.3mf`; a positive whole number. A bigger file fails with `3MF exceeds max face budget (...); set CODESCULPT_3MF_MAX_FACES higher to load it anyway`. |
| `CODESCULPT_OVERWRITE_SLICER_3MF` | `.3mf` / `.bambu.3mf` export (native, and the npm CLI and MCP server; `codesculpt-print` export, orient and MCP) | Unset | `1` lets an export overwrite an existing `.3mf` that CodeSculpt did not write, or that a slicer has saved since (print settings, G-code). Without it the export fails and the file is left alone, so a tuned slicer project is never lost. A `codesculpt-print` `.3mf` holds slicer settings, so export it again under a new name. A heatmap PNG is never written over an existing `.3mf`. |
| `CODESCULPT_MCP_ROOT` | `codesculpt-mcp` (native and npm), `codesculpt-print --mcp`, `codesculpt-cad --mcp` | Unset (no restriction) | Folders (`DIR[:DIR]`) the MCP server may read and write, like `--root DIR`. See [File-access roots](apis.md#mcp-stdio-json-rpc-20-api). |
| `CODESCULPT_MCP_LOG` | `codesculpt-mcp` (native and npm) | Unset | Path of a JSONL session journal, like `--log PATH`. |

## Native vs WASM parity matrix

| Capability | Native `codesculpt` | WASM `codesculpt` | Notes |
| --- | --- | --- | --- |
| `CodeSculpt-Pipe` and `CodeSculpt-DSL` evaluation | Yes | Yes | Identical `codesculpt-lang` and `codesculpt-core` code. |
| In-script `units("mm")` declaration | Yes | Yes | Portable across every runtime surface. |
| CLI `--unit` / `-u` flag | Yes | Yes | Sets initial unit before evaluating the script. |
| CLI `--view` single-angle PNG flag | Yes | Yes | Both CLIs support `quad`, `front`, `back`, `right`, `left`, `top`, `iso`; the native CLI also `camera`. |
| Script `camera()`, `light()`, `lights()`, `world()` | Yes | Yes | The same renderers and `.glb` writer. `world(hdri="x.hdr")` reads the file like `load()` (WASM: a quoted path in the call). |
| CLI `--mode section\|wire\|scale` PNG critique modes | Yes | No | Native CLI only; MCP, WASM, and server APIs remain unchanged. |
| `.glb`, `.step`, `.3mf`, `.stl`, `.obj`, `.png`, `.svg` | Yes | Yes | Identical exporters and software rasterizer. |
| `.ply`, `.off`, `.amf`, `.x3d`, `.dae`, `.usda`, `.usdz` outputs; `.gltf`, `.ply`, `.off` inputs; `convert` | Yes | Yes | Same writers and readers. |
| `.bambu.3mf`, `.html`, `.studio.png` outputs | Yes | Yes | Same exporters. The WASM studio render runs on one core, so it is slower. |
| Several `--out` files, `--terse`, `--spp` | Yes | Yes | |
| Local files a script names: `load`/`import`/`load_scene`/`load_solid`, `trace`, `outline`, `heightmap`, `displace("x.png")`, `text3d(font=)` | Yes | Yes (Node CLI/MCP) | Relative paths start from the script's folder (stdin: the current folder); the MCP server reads inside `--root` only. WASM reads a path only when it is a quoted string in the call, not one held in a variable. `--no-fs` reads none. |
| `param()` values (`--set`, MCP `params`) | Yes | Yes | The same checks and `WARN`s. In JS use `session.eval(code, { params })`. |
| Customizer `.html` pages | With `--features customizer` | Yes | A customizer page carries the WebAssembly engine (about 1.4 MB packed). They come from the npm CLI and MCP server (`npx codesculpt eval x.sculpt --out x.html`), the playground, the hosted MCP Docker image, or a native binary built with `cargo build --release -p codesculpt-cli --features customizer` (`-p codesculpt-mcp` for the server). A default native binary stays lean: it writes the plain viewer and a `NOTE:`. In JS use `session.exportCustomizerHtml()`. |
| `view` subcommand | Yes | No | Native CLI only. |
| Animation: `--frames`, `--fps`, `--turntable`, `.gif` / `.y4m` / numbered `.png` clips | Yes (CLI and `codesculpt-mcp` `out: ["clip.gif"]`) | Library only | The npm session API has `session.animate(code, { format: "gif" \| "y4m", frames, fps, turntable, size, view, spp })`, which returns `{ text, bytes }` and runs on one core. The npm CLI and npm MCP server evaluate `animate()` scripts as stills (frame 0). |
| `eval --print` print check, `slice` subcommand | Yes | No | Native CLI only (MCP: native `codesculpt-mcp` `eval(print=...)`). |
| `.blend` stock-Blender bridge export | Yes | Yes (Node CLI/MCP) | Uses local Blender (`BLENDER_BIN` or `blender` on `PATH`). |
| Built-in `mcp` subcommand | Separate binary (`codesculpt-mcp`) | Yes (`codesculpt mcp`) | Native builds separate `codesculpt` and `codesculpt-mcp` binaries. |
