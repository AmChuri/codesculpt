# CodeSculpt Roadmap

What works today and what comes next. See [`CONTRIBUTING.md`](CONTRIBUTING.md) to get started, and
[`UPSTREAM.md`](UPSTREAM.md) for what we take from upstream Sculta.

## Works Today

- **Kernel:** watertight pure-Rust mesh kernel with strict manifold checks and rollback; fast
  localized booleans (hole patterns in one batch), `fillet=` seams, bevel/fillet/chamfer, shell,
  subsurf, remesh, decimate, repair; loft, sweep, revolve with spline profiles, thread, gear,
  `text3d` (built-in outline font or any TrueType font), groups, instancing, materials and vertex
  colours.
- **Language:** `CodeSculpt-Pipe` with `def` macros, comprehensions, conditionals, `assert`, verified
  `fix:` lines on errors, a GBNF grammar, and progressive `spec --topic` references.
- **Maker toolkit:** recipes (`pot`, `tray`, `lidbox`, `plaque`, `star`), joints and measured fits
  (`peg`, `dovetail`, `snap_hook`, `magnet`, `fit()`), `outline()` for SVG, `heightmap()` reliefs,
  `trace()` for drawings and photos, `displace()` textures, `lay_flat()`.
- **Printing:** multi-colour `.bambu.3mf` projects for Bambu Studio, OrcaSlicer and PrusaSlicer;
  `copies()` and `arrange()` with real slicer plates; per-object `| print()` settings;
  `eval --print` printability check; `codesculpt slice` runs a slicer headless for time and grams;
  slicer `.3mf` projects load back with their plates and colours.
- **From Blender:** `codesculpt from-blender` turns a `.blend` into a script; `load("x.blend")`
  reads one through a local Blender.
- **View and render:** one-file `.html` viewer and `codesculpt view` for several models, `.png`
  previews with section/wire/scale modes, path-traced `.studio.png` stills (light or dark studio),
  `.svg` blueprints.
- **Formats:** import `.glb`, `.obj`, `.stl`, `.3mf` (and `.blend` natively); export `.glb`,
  `.step`, `.3mf`, `.bambu.3mf`, `.stl`, `.obj`, `.html`, `.png`, `.studio.png`, `.svg`, `.blend`.
- **Examples and site:** 58 gallery scripts in [`examples/gallery/`](examples/gallery/) (28 to
  view, 30 to print), and the [website](https://amchuri.github.io/codesculpt/) with the gallery, a
  live playground running the WASM build in the browser, and the docs.
- **For agents:** `codesculpt-mcp` (4 tools, `--root` file confinement, `--terse`), `SKILL.md`,
  `AGENTS.md`, `llms.txt`.
- **Distribution:** release binaries for macOS and Linux with an install script and a Homebrew
  tap, the npm package (WASM library, CLI and MCP server, also on Windows), the opt-in
  `codesculpt-server` with a Dockerfile, and an offline sandbox kit.

## Next

- **General modelling:**
  - materials, image textures and whole scenes (lights, cameras, environments);
  - organic and SDF-style modelling;
  - procedural noise and terrain: noise displacement (upstream #771) and `mat()` by face slope
    (upstream #772);
  - viewer upgrades such as AR view and measuring;
  - simple animation;
  - more export formats.
- **Language:** per-station profile scales in `sweep()` (upstream #770), so a profile can bulge
  and pinch along its path.
- **Bugs:** `shell(2)` on a twisted `loft()` leaves walls as thin as 0.29 mm (`--print` reports it;
  the playground's twisted cup cuts an inner loft instead).
- **Platforms:** native Windows builds (today Windows uses the npm package or the Linux build
  in WSL).

## Out of Core Scope

Rigging, skinning and animation retargeting, texture painting and map baking, and film-quality
rendering stay with Blender or companion tools that read CodeSculpt's `.glb` output. Big domain
pipelines go in crates of their own (`codesculpt-print`, and `codesculpt-cad` and
`codesculpt-server`, which a default build leaves out); the blueprints in
[`contribute/`](contribute/README.md) describe planned ones.
