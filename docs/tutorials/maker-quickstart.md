# Maker quickstart: a name tag, a lidded box, and a multi-colour print

In this tutorial you will install CodeSculpt, model a name tag with a pocket for a fridge magnet,
model a box with a lid that slides on and off, export both as a Bambu Studio project with one
filament per colour, and share them as an offline 3D viewer page and a studio-style photo.

Every model is a short text script. You will not need Blender, a GPU, or a slicer plugin.

## Prerequisites

- A terminal and an empty working folder.
- One of: Homebrew (macOS or Linux), Node.js 18 or newer, or a Rust toolchain.
- Optional, for the last steps: Bambu Studio, and a web browser.

## Step 1: Install CodeSculpt

Pick one way to install:

```bash
# Homebrew (macOS, Linux)
brew install AmChuri/codesculpt/codesculpt

# or build from source (gives target/release/codesculpt)
git clone https://github.com/AmChuri/codesculpt.git && cd codesculpt
cargo build --release
```

The npm package (`npx -y codesculpt ...`) runs the same engine as WebAssembly and supports the
same `eval` flags, but not the `codesculpt view` command used in step 7. This tutorial uses the
native `codesculpt` binary.

Create a working folder and check the install:

```bash
mkdir maker-quickstart && cd maker-quickstart
codesculpt --version
```

```text
codesculpt 0.5.0
```

## Step 2: Start the name tag with a plaque

Create `nametag.sculpt`:

```python
units("mm")
tag = plaque(70, 26, t=3, border=2)
```

`units("mm")` makes every number a millimetre. `plaque(w, d, ...)` is a maker recipe: a 70 x 26 mm
plate, 3 mm thick, with a raised 2 mm border. Evaluate it:

```bash
codesculpt eval --strict --terse nametag.sculpt
```

```text
OK [8.17ms] parts=1 unit=mm
- tag ok size=[70,26,4] at=[-35,-13,0] vol=5797.251
diff: +tag (vol=5797.251)
```

Read the part line:

- `ok`: the part is a closed, watertight solid that a slicer will accept.
- `size=[70,26,4]`: 70 x 26 mm, and 4 mm tall (3 mm plate plus the 1 mm border).
- `at=[-35,-13,0]`: the lowest corner. Recipes sit on `z = 0`, centred on the origin.
- `vol=5797.251`: the volume in cubic millimetres.

`--strict` refuses any result that is not a valid solid, and `--terse` keeps healthy parts to one
line. If something is wrong, the line grows into a full diagnostic instead.

## Step 3: Add a magnet pocket

A 15 x 1.2 mm disc magnet will hold the tag on a fridge. The pocket goes into the bottom face,
which lies on the print bed, so the magnet is pressed in after printing. Update `nametag.sculpt`:

```python
units("mm")
tag = plaque(70, 26, t=3, border=2)
  | cut(magnet(15, 1.2) | rot(180, 0, 0))
```

`magnet(d, h)` is a pocket cutter for a disc magnet. It is `d` wide plus the `fit("magnet")`
clearance (0.05 mm per side, measured on real prints), and it reaches down from the top face. The
`rot(180, 0, 0)` flips it so it reaches up from the bottom face instead. Run it without `--terse`
this time to see the full report:

```bash
codesculpt eval --strict nametag.sculpt
```

```text
OK [12.83ms] parts=1 unit=mm
- tag: V=412 F=820 WT=ok NM=0 B=0 g=0 vol=5573.562 bbox=[-35.00,-13.00,0.00]..[35.00,13.00,4.00] size=[70.00,26.00,4.00]
  tags: bottom(231) hole(72) side(411) top(106)
diff: +tag (vol=5573.562)
```

The volume dropped by about 224 mm³, which is the pocket: π x 7.55² x 1.25. `WT=ok NM=0 B=0`
confirms the cut left a clean solid.

## Step 4: Add the name

Raised letters go on the face inside the border, which is at `z = 3`. Replace the script with:

```python
units("mm")
NAME = "Asha"
tag = plaque(70, 26, t=3, border=2)
  | cut(magnet(15, 1.2) | rot(180, 0, 0))
  | color(0.93, 0.9, 0.82)
  | group("nametag")
name = text3d(NAME, height=10, depth=1.2)
  | move(0, 0, 2.99)
  | color(0.83, 0.64, 0.22)
  | group("nametag")
```

What is new:

- `NAME` is a variable, so the next tag is a one-word change.
- `text3d()` uses the built-in rounded outline font. The capital letters are `height` tall and the
  letters are `depth` thick. In a millimetre script the defaults are 10 mm and 1.2 mm, so
  `text3d(NAME)` would give the same result here; writing them out makes the size easy to change.
- `move(0, 0, 2.99)` sets the letters 0.01 mm into the plate so the two parts overlap instead of
  just touching.
- `color()` gives each part its own colour, which becomes its filament in step 6.
- `group("nametag")` keeps the plate and the letters together as one object in the Bambu export.

Evaluate the whole scene and export a single-colour STL and a quick preview:

```bash
codesculpt eval --strict --terse --scene --out nametag.stl --render nametag.png nametag.sculpt
```

```text
OK [38.22ms] parts=2 unit=mm
- name ok size=[31.54,10.03,1.2] at=[-16.01,-5.01,2.99] vol=140.444 g=2
- tag ok size=[70,26,4] at=[-35,-13,0] vol=5573.562
diff: +name (vol=140.444); +tag (vol=5573.562)
```

`--scene` exports every named part. Without it, only the last part (`name`) would be written.
`g=2` on the name is the genus: the two closed counters in "A" and "a".

The repository ships a compact version of this design in
[`examples/maker/nametag.sculpt`](../../examples/maker/nametag.sculpt). It cuts the pocket with
a plain cylinder (`cyl(7.5 + fit("magnet"), 1.2, z0=-0.01)`) and does not group the parts. From
the root of a clone of the repository:

```bash
codesculpt eval --strict --terse --scene examples/maker/nametag.sculpt
```

```text
OK [17.94ms] parts=2 unit=mm
- name ok size=[33.48,10.03,1.2] at=[-16.47,-5.01,2.99] vol=158.618 g=2
- tag ok size=[70,26,4] at=[-35,-13,0] vol=5585.514
diff: +name (vol=158.618); +tag (vol=5585.514)
```

## Step 5: Make a box with a lid that fits

Create `box.sculpt`:

```python
units("mm")
base, lid = lidbox(60, 40, 30, fit="slip")
```

```bash
codesculpt eval --strict --terse --scene box.sculpt
```

```text
OK [7.77ms] parts=2 unit=mm
- base ok size=[60,40,30] at=[-30,-20,0] vol=15228.692
- lid ok size=[60,40,6] at=[36,-20,0] vol=6153.124
diff: +base (vol=15228.692); +lid (vol=6153.124)
```

`lidbox()` returns two parts, so `base, lid = ...` unpacks them. The lid is a plate with a ring
that plugs into the box. It is laid out plate-down beside the box (`at=[36,...]`), ready to print
without supports.

The `fit=` argument sets the clearance between the ring and the walls on each side:

| `fit` | Clearance per side | Feels like |
| --- | --- | --- |
| `"press"` | 0.10 mm | Has to be pressed on, holds by friction |
| `"snug"` | 0.15 mm | Firm by hand |
| `"slip"` | 0.25 mm | Slides on and off easily |
| `"loose"` | 0.40 mm | Drops on, lifts off |

These are measured on FDM prints, so start with them rather than guessing.

To check the fit before printing, put the lid on the box with `print=false` and look at a section
through the middle:

```python
units("mm")
base, lid = lidbox(60, 40, 30, fit="slip", print=false)
clearance(base, lid)
```

Save that as `box-check.sculpt` and run:

```bash
codesculpt eval --strict --terse --scene --render box-check.png --view front --mode section box-check.sculpt
```

```text
OK [9.86ms] parts=2 unit=mm
- base ok size=[60,40,30] at=[-30,-20,0] vol=15228.692
- lid ok size=[60,40,6] at=[-30,-20,26] vol=6153.124
diff: +base (vol=15228.692); +lid (vol=6153.124)
query: clearance(base, lid): CONTACT (min_dist=0.0000, aabb_gap=[-60.000,-40.000,-4.000])
```

`CONTACT` is expected: the lid plate rests on the rim. `box-check.png` shows the cut-away box
with the ring hanging inside the walls and a visible gap on each side.

## Step 6: Export a multi-colour Bambu Studio project

Give the box two colours and a contrasting band at the top. Update `box.sculpt`:

```python
units("mm")
FIT = "slip"
base, lid = lidbox(60, 40, 30, fit=FIT)
base = base | color(0.71, 0.33, 0.16)
lid = lid | color(0.93, 0.9, 0.82)
color_change(26, 3)
```

`color_change(26, 3)` means "from 26 mm up, print with filament 3". Now export both scripts as
Bambu Studio projects:

```bash
codesculpt eval --strict --terse --scene --out nametag.bambu.3mf nametag.sculpt
codesculpt eval --strict --terse --scene --out box.bambu.3mf box.sculpt
```

```text
OK [38.90ms] parts=2 unit=mm
- name ok size=[31.54,10.03,1.2] at=[-16.01,-5.01,2.99] vol=140.444 g=2
- tag ok size=[70,26,4] at=[-35,-13,0] vol=5573.562
diff: +name (vol=140.444); +tag (vol=5573.562)
OK [10.44ms] parts=2 unit=mm
- base ok size=[60,40,30] at=[-30,-20,0] vol=15228.692
- lid ok size=[60,40,6] at=[36,-20,0] vol=6153.124
diff: +base (vol=15228.692); +lid (vol=6153.124)
```

The `.bambu.3mf` ending selects the Bambu Studio project format. What you get:

- One filament slot per distinct part colour. Slots are numbered in the order the parts are
  listed in the output, which is alphabetical by part name. In the name tag, `name` (gold) is
  filament 1 and `tag` (cream) is filament 2.
- `nametag` is one object with two parts, because both parts are in `group("nametag")`. The
  letters stay registered on the plate.
- In the box, `color_change(26, 3)` split the base at 26 mm into `base` (filament 1) and `base_1`
  (filament 3). The lid (filament 2) is only 6 mm tall as laid out, so it is not split.
- Everything is centred on the bed, in millimetres.
- No printer or filament settings are embedded. Bambu Studio uses your own printer profile.

Open `nametag.bambu.3mf` in Bambu Studio, set up two filaments, pick the colours you have loaded
for slots 1 and 2, and slice. For `box.bambu.3mf`, set up three filaments.

## Step 7: Share an offline 3D viewer

Add `--out box.html` to any export to also write a self-contained viewer page. `--out` can be
repeated, so one run can write several files:

```bash
codesculpt eval --strict --terse --scene --out box.bambu.3mf --out box.html box.sculpt
```

`box.html` is a single file with the model inside it. It works offline, so you can e-mail it or put
it on any web host. Open it in a browser: drag to orbit, right-drag or Shift-drag to pan, use the
wheel or a pinch to zoom, and use the side panel to hide parts, change their colours, explode the
assembly, or take a screenshot.

To put several designs into one page, use `codesculpt view`:

```bash
codesculpt view nametag.sculpt box.sculpt -o gallery.html --title "My prints"
```

```text
OK view: gallery.html (2 models, 132 KB)
```

## Step 8: Render a studio photo

A file name ending in `.studio.png` asks for a path-traced still with soft lighting and a seamless
backdrop, useful for a shop listing or a project page:

```bash
codesculpt eval --strict --terse --scene --out nametag.bambu.3mf --out nametag.html --render nametag.studio.png nametag.sculpt
```

This one command writes the Bambu project, the viewer page and the photo. The render takes a few
seconds on a laptop CPU. `--spp` sets the quality (samples per pixel, default 64) and `--view`
the camera (`iso`, `front`, `back`, `left`, `right` or `top`).

The image at the top of the README comes from
[`examples/maker/shelf.sculpt`](../../examples/maker/shelf.sculpt), an eight-part scene with
textured pots, a lidded box, a name plaque, a coin and a star. Render it yourself from the root of
a clone of the repository:

```bash
codesculpt eval --strict --terse --scene --render shelf.studio.png --spp 32 examples/maker/shelf.sculpt
```

```text
OK [255.98ms] parts=8 unit=mm
- base ok size=[46,46,18] at=[7,7,0] vol=9667.204
- basket ok size=[71.21,71.21,60] at=[-35.61,-35.61,0] vol=36081.440
- coin ok size=[28,28,3] at=[-84,-69,0] vol=1832.062
- lid ok size=[46,46,6] at=[59,7,0] vol=5457.120
- name ok size=[42.83,9,1] at=[-21.23,-74.5,3] vol=165.006 g=2
- s ok size=[19.02,18.09,6] at=[45.49,-53.09,0] vol=673.602
- tag ok size=[70,24,3.4] at=[-35,-82,0] vol=4365.995
- vase ok size=[51.39,51.39,70] at=[-110.7,-10.69,0] vol=22384.335
diff: +base (vol=9667.204); +basket (vol=36081.440); +coin (vol=1832.062); +lid (vol=5457.120); +name (vol=165.006); +s (vol=673.602); +tag (vol=4365.995); +vase (vol=22384.335)
```

## What you achieved

You installed CodeSculpt, built a name tag with a magnet pocket and raised letters, built a box
whose lid fits with a measured clearance, checked the fit with a section render, exported both as
Bambu Studio projects with separate filaments and a layer colour change, and shared them as an
offline viewer page and a studio photo.

## Next steps

- Look up every recipe, joint, text option and texture: [Reference: Maker toolkit](../reference/maker.md).
- More export options, URL options for the viewer, render settings and mesh repair:
  [How to print and share](../how-to/print-and-share.md).
- Flags and exit codes: [Reference: CLI](../reference/cli.md).
- The general modelling tutorial (booleans, bevels, blueprints): [Build your first watertight part](first-part.md).
