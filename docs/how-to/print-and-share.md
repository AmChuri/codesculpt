# How to print and share your models

Use this guide to send a CodeSculpt script to your slicer as a multi-colour project, check that a
model will print, slice it from the command line to see the print time and filament, write several
output files in one run, share a model as an offline 3D viewer page, render a studio photo, keep
the command output short, and fix a broken STL before printing.

All commands use the native `codesculpt` binary. Scripts are in millimetres (`units("mm")`).

## Export a multi-colour project (`.bambu.3mf`)

A `.bambu.3mf` file is one multi-colour project that opens in Bambu Studio, OrcaSlicer,
PrusaSlicer and Cura. Despite the name, it is not only for Bambu printers. Give the output file a
name ending in `.bambu.3mf`:

```bash
codesculpt eval --strict --terse --scene --out sign.bambu.3mf sign.sculpt
```

Use `--scene` so every named part is included. Without it, only the last part is written, and the
CLI prints a `NOTE:` saying so (a scene of only `inst()` instances is written whole).

Re-exporting never overwrites a `.3mf` or `.bambu.3mf` that your slicer saved (print settings,
plates or G-code inside), or one that CodeSculpt did not write: the export stops with an error and
the file is left alone. This holds for the native CLI and MCP server and for the npm ones. Write to
a new name, or set `CODESCULPT_OVERWRITE_SLICER_3MF=1` to replace it anyway.

### Control which colour goes to which filament

Every distinct part colour (set with `color()` or `mat(..., color=)`) becomes one filament slot.
Parts without a colour share a light grey slot. Slots follow the order in which the script first
creates the parts: the first part's colour is filament 1, the next new colour filament 2, and so
on. Part names do not matter, and neither does the line where a colour is set: in
`a = box(...)`, `b = box(...)`, `b = b | color(1, 0, 0)`, `a = a | color(0, 0, 1)`, part `a` was
created first, so blue is filament 1.
Here the blue plate comes first, so it is filament 1, and the white letters are filament 2
(`sign.sculpt`):

```python
units("mm")
plate = plaque(80, 30, t=3) | color(0.1, 0.3, 0.6) | group("sign")
letters = text3d("OPEN", height=12, depth=1) | move(0, 0, 2.99) | color(1, 1, 1) | group("sign")
```

```bash
codesculpt eval --strict --terse --scene --out sign.bambu.3mf sign.sculpt
```

```text
NOTE: bambu slots: 1=#1A4D99 (plate) 2=#FFFFFF (letters)
OK [24.83ms] parts=2 unit=mm
- letters ok size=[44.12,12.07,1] at=[-22.25,-6.03,2.99] vol=231.542 g=2
- plate ok size=[80,30,3] at=[-40,-15,0] vol=7176.279
diff: +letters (vol=231.542); +plate (vol=7176.279)
```

The `NOTE: bambu slots:` line (on stderr) lists each slot with its colour and the first part that
uses it. The part lines below it are still sorted by name; only the slots follow the script.

To change the order, create the part you want on filament 1 first.

The project stores each part's slot number and the slot colours. When you open it, set up as many
filaments as there are slots and load the colour you want for each one. A scene can use at most 16
colours; more is an export error (`bambu 3mf: 17 colours, Bambu supports at most 16 filaments`).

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
  it. The slot list shows them as `(color_change)`. Choose their filaments in your slicer.
- `color_change` affects only `.bambu.3mf` files.

### Print a batch on several plates with `arrange()` and `copies()`

`copies(part, n)` prints a part (or a group, such as a two-colour tile) `n` times, and
`arrange()` packs everything onto your printer's plates, starting a new plate when one is full:

```python
units("mm")
base = plaque(50, 50, t=3) | color(0.83, 0.64, 0.22) | group("tile")
dot = cyl(10, 1.2, z0=2.99) | color(0.8, 0.1, 0.1) | group("tile")
box1, lid = lidbox(90, 60, 30)
copies("tile", 20)
arrange(printer="a1")
```

```text
query: arrange: 22 parts on 2 plates (a1 256x256): plate 1 13 parts 58%, plate 2 9 parts 34%; back-left corner kept for the prime tower
```

- Objects keep their orientation (the same face stays down) and may turn 90 degrees about z to
  fit. A group moves as one object.
- `gap=5` mm is kept between objects and from the bed edge; multi-colour plates keep the back-left
  corner free for the prime tower.
- The plates sit side by side in the scene, so `--out batch.html` and `--render` show them all.
- In the `.bambu.3mf`, Bambu Studio and OrcaSlicer open real plates: plate 1, plate 2 ..., each
  object where `arrange()` put it. `codesculpt slice` reports time and grams per plate.
- PrusaSlicer has no plates in 3MF: it loads the objects of every plate onto its one bed, the
  extra plates beside it, off the bed. Arrange there (`A`) and print in batches, or use Bambu
  Studio / OrcaSlicer for multi-plate projects.

See [Print plates](../reference/maker.md#print-plates) in the maker reference for every option of
`arrange()` and `copies()`.

### Set print settings per object with `| print()`

`| print(layer=0.12, infill=15, walls=3, ironing=true)` gives one object its own slicer settings,
for example fine layers and ironing on a lid while the box prints fast:

```python
units("mm")
box1, lid = lidbox(70, 50, 30)
lid = lid | print(layer=0.12, ironing=true)
box1 = box1 | print(infill=10, walls=2)
arrange()
```

Bambu Studio and OrcaSlicer show them as the object's own settings; they are also written as
PrusaSlicer object settings. Everything not named comes from the process preset you pick. Settings:
`layer`, `infill`, `pattern`, `walls`, `top`, `bottom`, `ironing`, `support`, `brim` (see
[Print plates](../reference/maker.md#print-plates)).
A plate with a prime tower (more than one colour) must have one layer height, so `arrange()` gives
objects with their own `layer=` plates of their own.

### What is (and is not) in the file

- The parts, in millimetres, centred as one layout on a 256 x 256 mm bed (plate 1). After
  `arrange()`, each object stays where it was placed instead, on its own plate: one Bambu Studio /
  OrcaSlicer plate per bed, at the slicer's plate positions, and a small
  `Metadata/codesculpt_layout.config` that records the bed (slicers ignore it; `load()` reads it).
- One object per group (or per ungrouped part), with each part's filament slot, written three
  ways so each slicer finds it:

  | Slicer | What it reads |
  | --- | --- |
  | Bambu Studio, OrcaSlicer | `Metadata/model_settings.config`: one filament per object and per part |
  | PrusaSlicer (and SuperSlicer) | `Metadata/Slic3r_PE_model.config`: one extruder per part |
  | Cura and other 3MF readers | 3MF colour groups: one named object per colour, which you assign to an extruder yourself |

- No printer, process or filament settings, apart from the per-object settings of `| print()`.
  Your slicer applies the printer and filaments you have selected, so the same file works for any
  printer.
- A part wider than the 256 mm layout (or the `arrange()` bed) adds a note, for example
  `NOTE: bambu: wider than a 256 mm bed (mm): 'shelf' 300x40`. Without `arrange()`, smaller beds
  are not checked by the export; use [`--print`](#check-that-a-model-will-print---print) for your
  printer. An arranged scene with several plates adds `NOTE: bambu: 2 plates (a1 256x256)`.

## Check that a model will print (`--print`)

Add `--print` to `eval` to get one extra line at the end of the report. It checks every part on
the plate the way a slicer would see it:

- **Overhangs** steeper than the material allows (50 degrees for PLA, 45 for PETG).
- **Unsupported ceilings**: flat faces facing down with nothing under them.
- **Bridges** longer than the printer can span (20 mm on the Bambu A1).
- **Thin walls** below two perimeters for the material (0.84 mm for PLA with a 0.4 mm nozzle).
  Knife edges and tips are left out: where two faces meet at 12 degrees or more and the part
  thickens away from the edge (a chamfered rim, a cone's point, the cusp inside an engraved 6 or 9),
  the slicer just prints the edge slightly blunted. A fin or wall that stays thin is still reported.
- **Bed contact**: parts that rest on a point or an edge, touch the bed with a tiny area, or tip
  over.
- **Bed fit**: a part, or the whole plate, bigger than the printer's bed.
- **Floating parts** that start above the bed.
- **Gaps** between separate parts so small that they may fuse.
- **Colours**: more part colours on the plate than the printer has filament slots (4 on an A1 with
  the AMS lite), counted the way the `.bambu.3mf` export assigns slots, plus any higher
  `color_change()` slot.

Parts that touch or overlap, such as letters sitting in a plaque or a handle on a mug, print as
one body, so they are checked together. Textures and text do not raise false alarms.

```bash
codesculpt eval --strict --terse --scene --print coaster.sculpt
```

```text
OK [7.89ms] parts=2 unit=mm
- coaster ok size=[90,90,4] at=[-45,-45,0] vol=24727.068
- inlay ok size=[47.55,45.23,1] at=[-23.78,-20.23,3] vol=701.669
diff: +coaster (vol=24727.068); +inlay (vol=701.669)
PRINT a1/pla: ok
```

A ball standing on the bed is a typical problem part (`ball.sculpt`):

```python
units("mm")
ball = sphere(10) | align_z0()
```

```bash
codesculpt eval --strict --terse --print ball.sculpt
```

```text
OK [2.05ms] parts=1 unit=mm
- ball ok size=[20,20,20] at=[-10,-10,0] vol=4121.942
diff: +ball (vol=4121.942)
PRINT a1/pla: 2 issues: 'ball' rests on a point or edge (lay_flat, or add a flat base); overhang 84° 182 mm² on 'ball' (chamfer to 45° or lay_flat)
```

### Choose the printer and material

Without a value, `--print` checks for a Bambu Lab A1 with PLA (`a1/pla`). Name another printer,
and optionally a material after a `/`:

```bash
codesculpt eval --strict --terse --print p1s/petg ball.sculpt
codesculpt eval --strict --terse --print=mk4s ball.sculpt
```

| Printer | Name for `--print` |
| --- | --- |
| Bambu Lab A1 mini, A1, A2L, P1S, X1 Carbon | `a1_mini`, `a1`, `a2l`, `p1s`, `x1c` |
| Bambu Lab H2D (one nozzle, two nozzles) | `h2d`, `h2d_dual` |
| Prusa MK4S, CORE One, XL | `mk4s`, `core_one`, `xl` |
| Voron 2.4 (250, 300, 350 mm) | `voron_24_250`, `voron_24_300`, `voron_24_350` |
| Creality K1C, K2 Plus | `k1c`, `k2_plus` |
| Anycubic Kobra 3 V2 | `kobra_3_v2` |
| Resin and powder printers | `mars_5_ultra`, `saturn_4_ultra`, `form_4`, `fuse_1p` |

Materials: `pla`, `petg`, `abs`, `asa`, `tpu`, `pa_cf`, `resin`, `tough_resin`, `pa12`. A
filament printer defaults to PLA, a resin printer to standard resin.

The list lives in
[`crates/codesculpt-print/src/profiles.rs`](../../crates/codesculpt-print/src/profiles.rs). If you
built from source, `codesculpt-print profiles` prints it with each printer's bed size and each
material's overhang limit and minimum wall. An unknown name is a usage error (exit code 2):

```text
ERR: --print: unknown material 'unobtainium' (pla, petg, abs, asa, tpu, pa_cf, resin, pa12)
```

Put the printer name right after `--print` (or write `--print=NAME`). A misspelt name stops with
`ERR: --print: unknown printer 'nope' (e.g. a1, a1_mini, p1s, ...)` and exit code 2.

### Read the result

`PRINT a1/pla: ok` means nothing needs fixing. Otherwise the line counts the issues and lists them,
separated by `;`, most often with the fix in brackets. Small things that are worth knowing but
do not stop a print follow `note:`:

```text
PRINT a1/pla: 1 issue: wall 0.3 < 0.84 mm on 'cup'
PRINT a1/pla: ok; note: 'wall' small bed contact 24 mm² (brim); 'wall' tall/slender h/w 33.3 (brim); wall 0.6 < 0.84 mm on 'wall'
```

The first line is for `cup = cyl(15, 30, z0=0, segs=64) | shell(0.3, open_top=true)`, a wall
too thin to print. The second is for `wall = box(40, 0.6, 20, z0=0)`: one perimeter still prints,
so the thin wall is only a note, together with the advice to use a brim.

At most six items are listed; the rest are counted as `+N more`.

A script without `units()`, run without `--unit`, is in metres: `plaque(70, 26)` is a 70 m tag.
The line then starts with the cause, before the issues it brings:
`PRINT a1/pla: fix: no units() set, so 1.0 = 1 m; add units("mm") (or --unit mm) for print parts; ...`,
and a part more than ten times the bed in a unit other than mm says
`does not fit 256x256x256 (1.0 = 1 m here: add units("mm"))`. With `--json` the `print` object
gains a `fix` string.

Parts that overlap without sharing a `group()` get the note `'name' and 'tag' overlap (print fused)`.
That is right for letters set into a plaque; put both parts in the same `group("...")` to say the
overlap is intended and the note goes away.

The check does not change the exit code. A script that evaluates exits with 0 even when the
`PRINT` line lists issues, so read the line. With `--json`, the observation gains a `print`
object (`ok` is false when there are issues):

```text
"print":{"issues":["'ball' rests on a point or edge (lay_flat, or add a flat base)","overhang 84° 182 mm² on 'ball' (chamfer to 45° or lay_flat)"],"line":"PRINT a1/pla: 2 issues: 'ball' rests on a point or edge (lay_flat, or add a flat base); overhang 84° 182 mm² on 'ball' (chamfer to 45° or lay_flat)","notes":[],"ok":false}
```

From the MCP server (`codesculpt-mcp`), pass `print` to `eval`: `"print": "p1s/petg"`, or
`"print": true` for `a1/pla`. The same line is added to the reply. The npm (WebAssembly) CLI and
MCP server do not have the print check.

### Fix what it finds

| The line says | What to do |
| --- | --- |
| `rests on a point or edge`, `touches the bed with only N mm²`, `tips over` | Add `\| lay_flat()` so the part lies on its best flat face. A part with no flat face (a ball, an egg) is turned onto the side that leaves the least overhang while it still stands, with the note `lay_flat: no flat face to rest on; ...`; it still touches the bed with very little, so cut a flat base: `\| cut(box(...))` under it, then `\| align_z0()`. A brim in the slicer helps with small contact. |
| `overhang N° ...` | Turn the part with `\| lay_flat()`, or add a 45 degree chamfer under the overhanging part (a `cone()` or `\| chamfer(...)`), or turn on supports in the slicer. |
| `unsupported ceiling ... from z=N` | Same as an overhang: `\| lay_flat()` to put the ceiling on the bed, a 45 degree chamfer under the edge, or supports. |
| `bridge N mm > M at z=...` | Shorten the span, add a pillar in the middle, or print the part on its side. |
| `wall N < M mm` | Make the wall at least as thick as the limit (two nozzle widths). |
| `floats N mm above the bed` | Move the part down (`\| align_z0()`), or onto the part it should sit on. For letters on a plaque, set them 0.01 mm into the plate. |
| `fix: no units() set ...`, `(1.0 = 1 m here: add units("mm"))` | Put `units("mm")` on the first line of the script (or run with `--unit mm`). |
| `does not fit ...`, `plate ... exceeds ... bed` | Scale down, split the part, or put parts on separate plates. |
| `gap N mm between 'a' and 'b' < M (may fuse)` | Move the parts apart, or join them on purpose. |
| `N colours > M AMS slots` | Give some parts the same colour, or put them on separate plates. |

An example with an overhang: a stand with a wide lip on top (`lip.sculpt`).

```python
units("mm")
stand = cyl(10, 20, z0=0, segs=64)
  | add(cyl(18, 3, z0=19.99, segs=64))
```

```text
PRINT a1/pla: 1 issue: unsupported ceiling 703 mm² from z=20 on 'stand' (support, chamfer or lay_flat)
```

Two ways to fix it. Add `| lay_flat()` at the end, and the stand prints upside down on its lip:

```text
OK [6.16ms] parts=1 unit=mm
- stand ok size=[36,36,22.99] at=[-18,-18,0] vol=9318.686
diff: +stand (vol=9318.686)
PRINT a1/pla: ok
```

Or keep it upright and fill under the lip with a 45 degree cone (8 mm tall, 8 mm wider):

```python
units("mm")
stand = cyl(10, 20, z0=0, segs=64)
  | add(cyl(18, 3, z0=19.99, segs=64))
  | add(cone(10, 18, 8, z0=12, segs=64))
```

```text
OK [17.06ms] parts=1 unit=mm
- stand ok size=[36,36,22.99] at=[-18,-18,0] vol=11854.361
diff: +stand (vol=11854.361)
PRINT a1/pla: ok
```

## Slice and read the print time (`codesculpt slice`)

`codesculpt slice` runs a slicer you already have installed, without opening its window, and tells
you how long the print takes and how much filament each colour uses. It takes a `.sculpt` script,
a `.3mf` (including your own saved project) or an `.stl`.

```bash
codesculpt slice --slicer orca nametag.sculpt
```

```text
print 25m17s, 6.78 g: slot1 6.17 g PLA #EDE6D1, slot2 0.61 g PLA #D4A338, 5 colour changes (flush 0.63 g), 21 layers
orca: Bambu Lab A1 0.4 nozzle | 0.20mm Standard @BBL A1 | Bambu PLA Basic @BBL A1
```

The first line is the print time, the total grams, the grams, type and colour of each filament
slot, the number of colour changes with the filament flushed for them, and the number of layers.
The second line names the slicer and the printer, process and filament presets it used, then
`-> file` when you keep the output. Slicer warnings follow on a `WARN:` line, and notes on stderr
as `NOTE:`.

A `.sculpt` script is evaluated with all its named parts (like `eval --strict --scene`) and made
into a `.bambu.3mf` first, so the colours, groups and `color_change()` are sliced exactly as they
export. A script that fails stops with its normal error, including the `fix:` line. Relative paths
in the script are read from the script's folder.

### Which slicer runs

Supported: OrcaSlicer, Bambu Studio and PrusaSlicer. CodeSculpt looks in this order:

1. `CODESCULPT_SLICER=/path/to/slicer`, if set. The path must say which slicer it is
   (`orca`, `bambu` or `prusa` in the name), or add `--slicer orca|bambu|prusa`.
2. With `--slicer orca|bambu|prusa`, only that slicer.
3. Otherwise (`--slicer auto`, the default): OrcaSlicer, then PrusaSlicer, then Bambu Studio (skipped while its window is open). Each
   is looked for in `/Applications` and `~/Applications` (macOS), the usual Linux and Windows
   install folders, and on `PATH` (`bambu-studio`, `orca-slicer`, `prusa-slicer`).

Presets are read from the slicer's bundled `profiles` folder and your own saved presets. Set
`CODESCULPT_SLICER_PROFILES=/path/to/profiles` if the slicer keeps its profiles somewhere else.

Cura has no headless slicing that CodeSculpt can drive. `--slicer cura` stops with
`ERR: Cura has no headless slicing here: open the .3mf in Cura (File > Open) and slice there`
(exit code 3). Export a `.bambu.3mf` and open it in Cura instead.

### It does not disturb your open slicer

- Every run uses its own temporary folder and a private slicer data folder, so your slicer
  settings, recent files and presets are never changed. The folder is deleted afterwards
  (`--keep` keeps it and prints its path).
- With `--slicer auto`, Bambu Studio is skipped while its window is open, and the next slicer is
  used. If Bambu Studio is the only one installed, the command stops and asks you to close it or
  pass `--slicer bambu`.
- `--timeout` (default 300 seconds) stops a slicer that hangs. Only the slicer process that
  CodeSculpt started is stopped.

### Choose printer, filament and layer height

```bash
codesculpt slice --slicer orca --printer P1S --filament PETG --layer 0.16 nametag.sculpt
```

```text
print 30m51s, 7.51 g: slot1 6.69 g PETG #EDE6D1, slot2 0.82 g PETG #D4A338, 7 colour changes (flush 0.94 g), 26 layers
orca: Bambu Lab P1S 0.4 nozzle | 0.16mm Optimal @BBL X1C | Bambu PETG Basic @BBL X1C
WARN: bed_temperature_too_high_than_filament
```

| Option | Default | Meaning |
| --- | --- | --- |
| `--slicer auto\|orca\|bambu\|prusa` | `auto` | Which slicer to run (see above). |
| `--printer NAME` | `Bambu Lab A1 0.4 nozzle` | Printer preset. A short name works when every word appears in the preset name (`P1S`, `X1C`, `A1M` for the A1 mini, `MK4S`); the 0.4 mm nozzle is preferred. For PrusaSlicer, a path to a `.ini` file also works. |
| `--process NAME` | Picked from `--layer` | Process (print settings) preset by its full name, such as `"0.20mm Standard @BBL A1"`. |
| `--filament NAME[,NAME...]` | `PLA` | Filament preset or type (`PLA`, `PETG`, or a full preset name). A comma list gives slot 1, slot 2, ...; the last one repeats for the remaining slots. |
| `--layer MM` | `0.2` | Layer height. Picks the "Standard" (or "Optimal"/"Balanced") process for that height; if none exists, the nearest process is used with the layer height changed, and a `NOTE:` says so. |
| `--plate N` | All plates | Slice only plate `N` of a multi-plate project. |
| `--out FILE` | Not kept | Keep the sliced result: `x.gcode.3mf` (Bambu Studio, OrcaSlicer) or `x.gcode`. A multi-plate project writes one `x_plateN.gcode` per extra plate. PrusaSlicer writes `.gcode` only. |
| `--timeout S` | `300` | Seconds before the slicer is stopped. |
| `--json` | Off | Print one JSON object instead of the two lines. |
| `--keep` | Off | Keep the temporary folder (input 3MF, flattened presets, slicer log). |

A `.3mf` that already holds slicer settings (a project you saved in Bambu Studio or OrcaSlicer) is
sliced with those settings when you give no `--printer`, `--process`, `--filament` or `--layer`.
A `NOTE:` says `sliced with the settings saved in the 3mf`.

On a printer whose bed is not 256 mm, the slicer arranges the parts on its own bed. A script
that calls `arrange()` is laid out by CodeSculpt instead: for a printer with another bed it is
arranged again for that bed (a `NOTE:` says so), and the slicer keeps every object where it was
placed. A saved `.bambu.3mf` laid out for another bed is left to the slicer to re-arrange; when it
needs more plates than the slicer makes on its own, the error says to slice the script instead.

### Multi-plate projects

A project with several plates (from `arrange()`, or a Bambu Studio / OrcaSlicer project) is sliced
plate by plate, every object where it stands. The first line adds the time and grams of each
plate. For the tile batch [above](#print-a-batch-on-several-plates-with-arrange-and-copies):

```bash
codesculpt slice --slicer orca batch.sculpt
```

```text
print 4h41m, 174.68 g: slot1 118.00 g PLA #D4A338, slot2 9.40 g PLA #CC1A1A, slot3 47.28 g PLA #CCCCCC, 23 colour changes (flush 2.92 g), 171 layers, 2 plates (1: 3h13m 117.83 g, 2: 1h28m 56.84 g)
orca: Bambu Lab A1 0.4 nozzle | 0.20mm Standard @BBL A1 | Bambu PLA Basic @BBL A1
```

`--plate 2` slices plate 2 alone (`..., 21 layers, plate 2`). `--json` adds
`"per_plate": [{"plate": 1, "time_s": ..., "time": "...", "grams": ..., "objects": ...}, ...]`.
`--out x.gcode` writes plate 1 to `x.gcode` and the others to `x_plate2.gcode`, `x_plate3.gcode` ...
PrusaSlicer has no plates and stops with an error on a multi-plate project; use `--slicer orca`.

Filament presets must suit each other: `--filament PLA,PETG` on one printer fails in OrcaSlicer
with `Selected nozzle temperatures are incompatible`.

### Machine-readable output

```bash
codesculpt slice --slicer orca --json nametag.sculpt
```

```json
{"colour_changes":5,"exe":"/Applications/OrcaSlicer.app/Contents/MacOS/OrcaSlicer","filaments":["Bambu PLA Basic @BBL A1","Bambu PLA Basic @BBL A1"],"flush_g":0.63,"grams":6.78,"layers":21,"notes":[],"ok":true,"out":null,"plates":1,"printer":"Bambu Lab A1 0.4 nozzle","process":"0.20mm Standard @BBL A1","slicer":"orca","slots":[{"colour":"#EDE6D1","grams":6.17,"metres":2.03,"slot":1,"type":"PLA"},{"colour":"#D4A338","grams":0.61,"metres":0.2,"slot":2,"type":"PLA"}],"summary":"print 25m17s, 6.78 g: slot1 6.17 g PLA #EDE6D1, slot2 0.61 g PLA #D4A338, 5 colour changes (flush 0.63 g), 21 layers","time":"25m17s","time_s":1517.0,"warnings":[]}
```

On failure, `--json` prints `{"ok": false, "code": N, "error": "..."}`.

### Exit codes and errors

| Code | Meaning | Example |
| --- | --- | --- |
| `0` | Sliced | |
| `1` | The script, a preset or the slicer failed, or the slicer timed out | `ERR: no printer preset matches 'Nope 9000'`, `ERR: slicer timed out after 1 s and was stopped (raise --timeout)` |
| `2` | Wrong usage, or the file does not exist | `ERR: 'nope.sculpt' does not exist`, `ERR: cannot slice 'x.obj': expected .sculpt, .3mf or .stl` |
| `3` | No slicer found (the message lists every place searched), or `--slicer cura` | `ERR: Cura has no headless slicing here: ...` |

## Write several files in one run

`--out` can be given more than once. Each file type is picked from its ending:

```bash
codesculpt eval --strict --terse --scene \
  --out coaster.3mf --out coaster.stl --out coaster.glb --out coaster.step \
  --out coaster.html --out coaster.bambu.3mf --render coaster.png coaster.sculpt
```

| Ending | What you get |
| --- | --- |
| `.stl`, `.obj`, `.3mf`, `.glb`, `.step` | Mesh and CAD formats, as before; with `--scene`, `.step` nests `group("a/b")` paths as sub-assemblies |
| `.svg` | Engineering blueprint, the same as `--draw` |
| `.bambu.3mf` | Multi-colour project for Bambu Studio, OrcaSlicer, PrusaSlicer and Cura (see above) |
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
- The side panel shows the model's size, part and triangle counts, and check badges measured when
  the page was written: `watertight` (every part is a closed, manifold solid; otherwise
  `N open parts` in red) and the total volume (cm³ for mm models). It lists the parts (show or hide
  each one, change its colour), and has an explode slider, view buttons (Iso, Front, Right, Top,
  Bottom, Fit) and toggles for the grid, feature edges and spin.
- The buttons at the top right switch light and dark mode (it follows the system setting until you
  press it), save a PNG screenshot, and show or hide the panel.
- Drop a `.glb` or `.stl` file onto the page to view it too (dropped files get no check badges).
- The page uses the CodeSculpt colours and fonts (small subsets embedded, about 35 KB), so it still
  needs no network.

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
| Backdrop | `--bg light\|dark` | `CODESCULPT_STUDIO_BG` | `light` |

Flags win over environment variables. An unknown view name (including `quad`) falls back to
`iso`. Lower `--spp` for quick drafts; it is the main factor in render time. `--bg dark` renders
the part in a dark studio: a near-black sweep, dimmed walls and an extra rim light behind the part,
for dark web pages and slides (the README's dark banner uses it); the light studio is unchanged.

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

A common slip is a cut written as its own line, without assigning it back. Once the scene has
parts, that line is an error instead of being silently dropped:

```python
units("mm")
plate = box(60, 40, 4, z0=0)
plate | cut(cyl(3, 10))
```

```text
ERR: line 3: standalone mesh expression would be discarded because the scene already has parts; prefix the statement with 'plate = ' (e.g. 'plate = plate | cut(...)'); fix: plate = plate | cut(cyl(3, 10))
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
