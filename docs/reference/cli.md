# CLI reference (codesculpt and codesculpt)

CodeSculpt ships two command-line executables backed by the same `codesculpt-lang` and `codesculpt-core` crates (`v0.5.0`):

- `codesculpt`: native Rust binary compiled from `crates/codesculpt-cli/src/main.rs`.
- `codesculpt` (alias `codesculpt` inside the npm package): Node.js (`>=18.0.0`) WebAssembly wrapper at `bin/codesculpt.mjs`.

For a task-oriented walk-through of the maker outputs (`.bambu.3mf`, `.html`, `.studio.png`, `view`, `--terse`), see [How to print and share](../how-to/print-and-share.md).

## Subcommands

| Subcommand | Native `codesculpt` | WASM `codesculpt` | Description |
| --- | --- | --- | --- |
| `eval` | Yes | Yes | Evaluate a script from a file path or stdin (`-` or omitted), print observation, and optionally export mesh, PNG, or SVG. |
| `lint` | Yes | Yes | Evaluate a script and run deterministic Layer A craftsmanship lint + pairwise assembly contact graph. |
| `render` | Yes | Yes | Evaluate a script and render a software PNG preview (`--out preview.png` required; pass `--scene` for all parts). |
| `draw` | Yes | Yes | Evaluate a script and generate a 3-view orthographic SVG blueprint (`--out blueprint.svg` required; pass `--scene` for all parts). |
| `spec` | Yes | Yes | Print the compiled `CodeSculpt-Pipe` or `CodeSculpt-DSL` specification, a progressive `--topic` spec, or the `--gbnf` grammar. |
| `view` | Yes | No | Build one self-contained HTML 3D viewer page from `.sculpt`, `.glb`, `.stl` and `.obj` files (see [`view`](#view)). |
| `mcp` | Separate binary (`codesculpt-mcp`) | Yes (`codesculpt mcp` / `codesculpt-mcp`) | Start the stdio JSON-RPC 2.0 MCP server. |
| `version` / `--version` / `-V` | Yes | Yes | Print the CLI version string (`codesculpt 0.5.0`). |
| `help` / `--help` / `-h` | Yes | Yes | Print usage summary. |

## `eval` options

| Flag | Default | Native `codesculpt` | WASM `codesculpt` | Behavior |
| --- | --- | --- | --- | --- |
| `--dialect`, `-d <pipe\|compact>` | `pipe` | Yes | Yes | Select `CodeSculpt-Pipe` (`pipe`) or `CodeSculpt-DSL` (`compact`). |
| `--unit`, `-u <m\|cm\|mm\|um\|in\|ft>` | `m` | Yes | Yes | Set initial scene model unit before evaluating script. |
| `--strict` | Enabled | Yes | Yes | Enforce watertightness, zero non-manifold edges, finite vertices, and non-degenerate volume. |
| `--no-strict` | Disabled | Yes | Yes | Disable strict invariant rejection and exit code `3`. |
| `--critique` | Disabled | Yes | Yes | Append deterministic craftsmanship lint & assembly contact diagnostics. |
| `--json` | Disabled | Yes | Yes | Print full `Observation` JSON to stdout instead of compact text. |
| `--terse` | Disabled | Yes | Yes | One short line per healthy part (`- base ok size=[..] at=[..] vol=..`); parts with problems keep the full diagnostic line. Also `CODESCULPT_TERSE=1`. |
| `--pivot <origin\|center\|base>` | `origin` | Yes | Yes | Default glTF node origin for every part (`.glb`/`.blend`): geometry is written relative to the pivot and the node is translated to it, so world placement is unchanged. `base` is the bottom centre engines expect. A script `pivot(...)` statement or `part \| pivot(...)` overrides it. A scene that uses pivots is exported without mesh deduplication. |
| `--smooth <deg>` | `35` | Yes | Yes | Auto-smooth angle for parts that never call `smooth()` / `flat()` (`0` = flat). A script `smooth(...)` / `flat()` statement overrides it. |
| `--scene` | Disabled | Yes | Yes | Export/render/draw ALL named parts together (`.glb`/`.blend` nodes, multi-object `.obj`/`.3mf`, multi-solid `.step`, combined `.stl`, and full-scene `.png`/`.svg`). Without `--scene`, only the last-modified part exports (a stderr `NOTE:` warns when `parts > 1`). |
| `--out`, `-o <path>` | None | Yes | Yes | Export mesh (`.glb`, `.obj`, `.stl`, `.3mf`, `.step`, `.blend` via Blender bridge), a Bambu Studio project (`.bambu.3mf`), a self-contained HTML viewer (`.html`) or a path-traced studio photo (`.studio.png`). Repeat `--out` to write several files in one run; the same path twice is an error (exit `2`). |
| `--render <path.png>` | None | Yes | Yes | Render PNG preview alongside `eval`. A path ending in `.studio.png` renders a path-traced studio still instead. Give `--render` once. |
| `--spp <N>` | `64` | Yes | Yes | Samples per pixel for `.studio.png` renders (from `--render` or `--out`). Also `CODESCULPT_SPP`. |
| `--view <view>` | `quad` | Yes | Yes | Camera view for `--render` / `render`: `quad`, `front`, `back`, `right`, `left`, `top`, `iso`. For `.studio.png` the camera is `iso`, `front`, `back`, `left`, `right` or `top` (other names, including `quad`, give `iso`). |
| `--size <px>` | `512` | Yes | Yes | Output PNG dimension in pixels (`quad` renders 4-view preview at `size`). For `.studio.png` it sets the width; the height is 7/9 of it (default 900 x 700). |
| `--mode <section\|wire\|scale>` | None | Yes | No | Native PNG critique mode. `section` cuts at the view bounding-box mid-plane, `wire` renders clay plus hidden-line edges with a density guard, and `scale` draws an orthographic ruler with model-unit labels. |
| `--draw <path.svg>` | None | Yes | Yes | Emit 3-view orthographic SVG engineering drawing. |
| `[file\|-]` | stdin | Yes | Yes | Script file path; reads stdin when omitted or `-`. |

## `render`, `draw`, and `spec` options

### `render`

- Native: `codesculpt render [--dialect pipe|compact] [--unit m|cm|mm|um|in|ft] [--scene] [--view quad|front|back|right|left|top|iso] [--size 512] [--mode section|wire|scale] --out preview.png [file|-]`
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

### `draw`

- Native: `codesculpt draw [--dialect pipe|compact] [--unit m|cm|mm|um|in|ft] [--scene] --out blueprint.svg [file|-]`
- WASM: `codesculpt draw [--dialect pipe|compact] [--unit m|cm|mm|um|in|ft] [--scene] --out blueprint.svg [file|-]`

### `spec`

- Both CLIs: `spec [--dialect pipe|compact] [--topic <maker|deform|curves|uv|normals|remesh|scene>] [--gbnf]` (also accepts topic as a positional argument, e.g. `codesculpt spec deform`).
- `codesculpt spec maker` lists the maker recipes, joints, fits, text, SVG and picture input, textures, and the Bambu, viewer and studio outputs. See [Reference: Maker toolkit](maker.md).

### `view`

- Native only: `codesculpt view [-o page.html] [--title T] [--unit mm] [--open] FILE...`
- `FILE` can be any mix of `.sculpt` scripts (every named part is shown), `.glb`, `.stl` and `.obj` files. Several files make a gallery with a model list.
- `-o`, `--out`: output page. Default: `<name>.html` for one file, `viewer.html` for several.
- `--title`: page title. Default: the file name, or `CodeSculpt gallery`.
- `--unit`: unit for scripts that do not call `units()`, and for the size readout (default `mm`). `.stl` and `.obj` files are read as millimetres.
- `--open`: open the page in the default browser after writing it.
- Each script is evaluated from its own folder, so relative asset paths resolve next to the script.
- Prints `OK view: <file> (<n> models, <size> KB)`.
- The page supports URL options after `#`, such as `#view=top&theme=dark&edges=1&explode=0.5&model=1&panel=0`. See [How to print and share](../how-to/print-and-share.md#share-an-offline-3d-viewer).

## Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Evaluation and all requested exports/renders succeeded. |
| `1` | Script syntax/evaluation error, export error, or file I/O error. |
| `2` | Invalid CLI argument, missing required flag value, or unknown subcommand. |
| `3` | Strict manifold/invariant check failed (`--strict` auto-rollback or `obs.ok == false`, e.g. `WT!=ok`, `NM>0`, self-intersection). |

## Environment variables

| Variable | Surface | Default | Effect |
| --- | --- | --- | --- |
| `BLENDER_BIN` | Native `codesculpt`/`codesculpt-mcp` and Node `codesculpt`/`codesculpt-mcp` | `blender` on `PATH` (or macOS `/Applications/Blender.app/Contents/MacOS/Blender`) | Path to local Blender binary invoked when exporting `.blend`. |
| `CODESCULPT_BIN` | `sandbox/codesculpt.py` | Auto-discovered | Explicit path to static `codesculpt` binary in air-gapped Python sandboxes. |
| `CODESCULPT_TERSE` | Native and WASM `eval`, `codesculpt-mcp` | Unset | `1` turns on `--terse` output. |
| `CODESCULPT_SPP` | `.studio.png` renders | `64` | Samples per pixel. `--spp` wins. |
| `CODESCULPT_STUDIO_SIZE` | `.studio.png` renders | `900x700` | Image size as `WxH`, or `W` (height 7/9 of it). `--size` wins. |
| `CODESCULPT_STUDIO_VIEW` | `.studio.png` renders | `iso` | Camera: `iso`, `front`, `back`, `left`, `right`, `top`. `--view` wins. |

## Native vs WASM parity matrix

| Capability | Native `codesculpt` | WASM `codesculpt` | Notes |
| --- | --- | --- | --- |
| `CodeSculpt-Pipe` and `CodeSculpt-DSL` evaluation | Yes | Yes | Identical `codesculpt-lang` and `codesculpt-core` code. |
| In-script `units("mm")` declaration | Yes | Yes | Portable across every runtime surface. |
| CLI `--unit` / `-u` flag | Yes | Yes | Sets initial unit before evaluating the script. |
| CLI `--view` single-angle PNG flag | Yes | Yes | Both CLIs support `quad`, `front`, `back`, `right`, `left`, `top`, `iso`. |
| CLI `--mode section\|wire\|scale` PNG critique modes | Yes | No | Native CLI only; MCP, WASM, and server APIs remain unchanged. |
| `.glb`, `.step`, `.3mf`, `.stl`, `.obj`, `.png`, `.svg` | Yes | Yes | Identical exporters and software rasterizer. |
| `.bambu.3mf`, `.html`, `.studio.png` outputs | Yes | Yes | Same exporters. The WASM studio render runs on one core, so it is slower. |
| Several `--out` files, `--terse`, `--spp` | Yes | Yes | |
| `view` subcommand | Yes | No | Native CLI only. |
| `.blend` stock-Blender bridge export | Yes | Yes (Node CLI/MCP) | Uses local Blender (`BLENDER_BIN` or `blender` on `PATH`). |
| Built-in `mcp` subcommand | Separate binary (`codesculpt-mcp`) | Yes (`codesculpt mcp`) | Native builds separate `codesculpt` and `codesculpt-mcp` binaries. |
