# How to print and share your models

Use this guide to send a CodeSculpt script to Bambu Studio as a multi-colour project, write several
output files in one run, share a model as an offline 3D viewer page, render a studio photo, keep
the command output short, and fix a broken STL before printing.

All commands use the native `codesculpt` binary. Scripts are in millimetres (`units("mm")`).

## Export a Bambu Studio project (`.bambu.3mf`)

Give the output file a name ending in `.bambu.3mf`:

```bash
codesculpt eval --strict --terse --scene --out sign.bambu.3mf sign.sculpt
```

Use `--scene` so every named part is included. Without it, only the last part is written, and the
CLI prints a `NOTE:` saying so.

### Control which colour goes to which filament

Every distinct part colour (set with `color()` or `mat(..., color=)`) becomes one filament slot.
Parts without a colour share a light grey slot. Slots are numbered in the order parts are listed in
the output, which is alphabetical by part name, so pick names that sort the way you want. Here
`body` sorts before `letters`, so the blue plate is filament 1 and the white letters filament 2
(`sign.sculpt`):

```python
units("mm")
body = plaque(80, 30, t=3) | color(0.1, 0.3, 0.6) | group("sign")
letters = text3d("OPEN", height=12, depth=1) | move(0, 0, 2.99) | color(1, 1, 1) | group("sign")
```

```text
OK [9.23ms] parts=2 unit=mm
- body ok size=[80,30,3] at=[-40,-15,0] vol=7176.279
- letters ok size=[44.12,12.07,1] at=[-22.25,-6.03,2.99] vol=231.542 g=2
diff: +body (vol=7176.279); +letters (vol=231.542)
```

The project file stores only the slot number of each part, not the colour. When you open it in
Bambu Studio, set up as many filaments as there are slots and choose the colour for each one. A
scene can use at most 16 colours; more is an export error
(`bambu 3mf: 17 colours, Bambu supports at most 16 filaments`).

### Keep inlays and raised letters registered with `group()`

Parts in the same group become one multi-part object in the project, so they keep their exact
positions relative to each other. Parts without a group become separate objects.

For a flush inlay, cut the pocket out of the base with the same shape you use for the inlay.
The examples below call this script `coaster.sculpt`:

```python
units("mm")
_star = star(25, 1, z0=3)
coaster = cyl(45, 4, z0=0, segs=96) | cut(_star) | color(0.1, 0.3, 0.6) | group("coaster")
inlay = _star | color(0.95, 0.75, 0.2) | group("coaster")
```

```text
OK [5.07ms] parts=2 unit=mm
- coaster ok size=[90,90,4] at=[-45,-45,0] vol=24727.068
- inlay ok size=[47.55,45.23,1] at=[-23.78,-20.23,3] vol=701.669
diff: +coaster (vol=24727.068); +inlay (vol=701.669)
```

The leading underscore in `_star` keeps the helper shape out of the export.

You can also group parts after they are made: `group("coaster", ["coaster", "inlay"])`.

### Change colour at a layer height with `color_change()`

`color_change(z, slot)` prints everything from height `z` upward with filament `slot`:

```python
units("mm")
base, lid = lidbox(60, 40, 30)
base = base | color(0.71, 0.33, 0.16)
lid = lid | color(0.93, 0.9, 0.82)
color_change(26, 3)
```

At export, each part that crosses `z` is split into stacked pieces (`base`, `base_1`, ...) on
different filaments. Because the swap is in the geometry, Bambu Studio (or any other slicer)
changes filament at that layer without extra settings. Notes:

- `z` is measured in the exported layout, after any `move()`.
- If `slot` is higher than the number of colours in the scene, placeholder slots are added up to
  it. Choose their filaments in Bambu Studio.
- `color_change` affects only `.bambu.3mf` files.

### What is (and is not) in the file

- The parts, in millimetres, centred as one layout on a 256 x 256 mm bed (plate 1).
- One object per group (or per ungrouped part), with each part's filament slot.
- No printer, process or filament settings. Bambu Studio applies the printer and filaments you
  have selected, so the same file works for any Bambu printer.
- The export does not check that the layout fits your bed. Check `size=` in the output, or look
  at the plate in Bambu Studio.

## Write several files in one run

`--out` can be given more than once. Each file type is picked from its ending:

```bash
codesculpt eval --strict --terse --scene \
  --out coaster.3mf --out coaster.stl --out coaster.glb --out coaster.step \
  --out coaster.html --out coaster.bambu.3mf --render coaster.png coaster.sculpt
```

| Ending | What you get |
| --- | --- |
| `.stl`, `.obj`, `.3mf`, `.glb`, `.step` | Mesh and CAD formats, as before |
| `.bambu.3mf` | Bambu Studio project (see above) |
| `.html` | Self-contained 3D viewer page |
| `.studio.png` | Path-traced studio photo |

The same path twice is an error (`ERR: --out 'a.stl' given more than once`, exit code 2).
`--render` and `--draw` still take one path each.

## Share an offline 3D viewer

### One model: `--out model.html`

```bash
codesculpt eval --strict --terse --scene --out coaster.html coaster.sculpt
```

The page is a single HTML file with the model embedded. It needs no network and no libraries, so
you can e-mail it, attach it to an issue, or put it on any static host.

In the page:

- Drag to orbit, right-drag or Shift-drag to pan, wheel or pinch to zoom.
- W, A, S, D move the camera; F fits the model in view.
- The side panel lists the parts (show or hide each one, change its colour), has an explode slider,
  view buttons (Iso, Front, Right, Top, Bottom, Fit), and toggles for the grid, feature edges, spin
  and dark mode, plus a Screenshot button.
- Drop a `.glb` or `.stl` file onto the page to view it too.

### Several models: `codesculpt view`

`codesculpt view` builds one page from any mix of `.sculpt` scripts (all named parts), `.glb`,
`.stl` and `.obj` files. With more than one file, the page shows a model list.

```bash
codesculpt view nametag.sculpt box.sculpt -o gallery.html --title "My prints"
```

```text
OK view: gallery.html (2 models, 132 KB)
```

Options:

| Option | Meaning |
| --- | --- |
| `-o`, `--out FILE` | Output page. Default: `<name>.html` for one file, `viewer.html` for several. |
| `--title T` | Page title. Default: the file name, or "CodeSculpt gallery". |
| `--unit U` | Unit for scripts that do not call `units()`, and for the size readout. Default: `mm`. |
| `--open` | Open the page in your default browser after writing it. |

Each script is evaluated from its own folder, so relative paths in `outline()`, `heightmap()` or
`load()` work wherever you run the command from. `.stl` and `.obj` files are read as millimetres.
`codesculpt view` is part of the native binary; the npm (WebAssembly) CLI does not have it.

### Open the page with preset options

Add options after `#` in the page address:

```text
gallery.html#view=top&theme=dark&edges=1&grid=0&spin=1&explode=0.5&model=1&panel=0
```

| Option | Values |
| --- | --- |
| `view` | `iso`, `front`, `right`, `top`, `bottom` |
| `theme` | `light`, `dark` (default follows the system setting) |
| `edges`, `grid`, `spin` | `1` on, `0` off (the grid is on by default) |
| `explode` | `0` to `1` |
| `model` | Which model of a gallery opens first, counting from 0 |
| `panel` | `0` hides the side panel |

## Render a studio photo

A `--render` path ending in `.studio.png` produces a path-traced still: soft key light and
softboxes, glossy part colours, a seamless floor that fades into the backdrop, a denoiser and
filmic tone mapping. It runs on the CPU; no GPU is needed.

```bash
codesculpt eval --strict --terse --scene --render coaster.studio.png coaster.sculpt
codesculpt eval --strict --terse --scene --render coaster-top.studio.png --spp 16 --view top coaster.sculpt
```

| Setting | Flag | Environment variable | Default |
| --- | --- | --- | --- |
| Quality (samples per pixel) | `--spp N` | `CODESCULPT_SPP` | 64 |
| Camera | `--view iso\|front\|back\|left\|right\|top` | `CODESCULPT_STUDIO_VIEW` | `iso` |
| Size | `--size W` (height is 7/9 of W) | `CODESCULPT_STUDIO_SIZE=WxH` (or `W`) | 900 x 700 |

Flags win over environment variables. An unknown view name (including `quad`) falls back to
`iso`. Lower `--spp` for quick drafts; it is the main factor in render time.

```bash
CODESCULPT_SPP=8 CODESCULPT_STUDIO_SIZE=600x400 CODESCULPT_STUDIO_VIEW=front \
  codesculpt eval --strict --terse --scene --out coaster.studio.png coaster.sculpt
```

You can also write the photo with `--out name.studio.png`, which lets you combine it with other
`--out` files. `--spp`, `--view` and `--size` work the same way there:

```bash
codesculpt eval --strict --terse --scene --out coaster.html --out coaster-top.studio.png --spp 16 --view top coaster.sculpt
```

## Keep the output short with `--terse`

`--terse` (or `CODESCULPT_TERSE=1`, or `codesculpt-mcp --terse` for the MCP server) prints one line
per healthy part. A part with a problem keeps the full diagnostic line, so problems stand out.
Save this as `bad.sculpt`:

```python
units("mm")
ok = box(10, 10, 10, z0=0)
open = polyhedron([(0,0,0),(10,0,0),(0,10,0),(0,0,10)], [(0,1,2),(0,1,3),(1,2,3)]) | move(30, 0, 0)
```

```bash
codesculpt eval --no-strict --terse --scene bad.sculpt
```

```text
ERR [0.52ms] parts=2 unit=mm
- ok ok size=[10,10,10] at=[-5,-5,0] vol=1000.000
- open: V=4 F=3 WT=BAD NM=0 B=3 g=0 vol=83.333 bbox=[30.00,0.00,0.00]..[40.00,10.00,10.00] size=[10.00,10.00,10.00]
  tags: repaired(3)
diff: +ok (vol=1000.000); +open (vol=83.333)
WARN: part 'open' invalid solid (WT=false CW=true NM=0 B=3 vol=8.333e1)
```

With `--strict` (the default) the same script stops at the bad part with exit code 3 and an
explanation. When a script fails on a mistake that CodeSculpt can correct, the error ends with a
`fix:` line containing the corrected statement:

```text
ERR: line 2: plaque(): unknown keyword argument 'boarder' — did you mean 'border'? (valid: w, d, t, r, border, border_h, rot, rotate, at, z0); fix: tag = plaque(70, 26, t=3, border=2)
```

## Fix a broken STL with `repair()`

Meshes from the internet, scans and other tools often have holes, flipped faces, duplicated faces
or loose specks. `--strict` refuses them. `repair()` fixes the common cases.

To follow along without a broken file of your own, make one first. Save this as
`make-broken.sculpt`; it leaves out one side face of a pyramid, and `--no-strict` lets the open
mesh be written anyway:

```python
units("mm")
pts = [(0,0,0), (20,0,0), (20,20,0), (0,20,0), (10,10,15)]
open = polyhedron(pts, [(0,1,2,3), (0,1,4), (1,2,4), (2,3,4)])
```

```bash
codesculpt eval --no-strict --terse --out broken.stl make-broken.sculpt
```

Then work through the steps:

1. Load the file in `check.sculpt` and run `codesculpt eval --strict --terse check.sculpt` to see
   what is wrong:

   ```python
   units("mm")
   part = load("broken.stl")
   ```

   ```text
   ERR: line 2: invariant violation on 'part': non-manifold result (WT=false, CW=true, NM=0, NMV=0, B=3, NaN=0); at (3.333, 10.000, 5.000) [3 bad edges, span=[10.000,20.000,15.000]]; extend cutter/overlap by +0.400 or nudge seam slightly (auto-rolled back)
   ```

   `B=3` means three open boundary edges: there is a hole.

2. Add `| repair()` in `fix.sculpt` and export the fixed mesh:

   ```python
   units("mm")
   part = load("broken.stl") | repair()
   ```

   ```bash
   codesculpt eval --strict --terse --out fixed.stl fix.sculpt
   ```

   ```text
   OK [0.14ms] parts=1 unit=mm
   - part ok size=[20,20,15] at=[0,0,0] vol=2000.000
   diff: +part (vol=2000.000)
   WARN: repair: welded 0 verts, removed 0 bad faces, flipped 0 faces, filled 1 holes
   ```

   The `WARN: repair:` line reports what was changed.

3. Tune it if needed:

   - `min_part=0.01` drops loose shells smaller than 1% of the largest one (specks and debris).
     On a mesh with a stray speck the report ends with `dropped 1 tiny shells`.
   - `tol=0.05` welds vertices up to 0.05 mm apart, for meshes whose faces do not quite meet.
   - `max_hole=2000` fills larger holes (the default is 500 boundary edges). Holes above the
     limit are left open and reported as `too large, left open`.
   - `holes=false` turns hole filling off.

If the mesh still fails, it probably intersects itself, which `repair()` does not fix. Use
`| remesh()` (a voxel rebuild) instead, at the cost of sharp detail.

## Related pages

- [Tutorial: Maker quickstart](../tutorials/maker-quickstart.md)
- [Reference: Maker toolkit](../reference/maker.md)
- [Reference: CLI](../reference/cli.md)
- [How to work with units and process existing meshes](units-and-mesh-processing.md)
