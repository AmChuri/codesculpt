# Maker toolkit reference

This page lists every maker call that CodeSculpt adds on top of the Sculta kernel: the print recipes,
joints and fits, text, SVG and picture input, print orientation, multi-colour helpers, print plates
(arrange, copies, per-object slicer settings), mesh repair, edge rounding, surface textures, the
language additions that let one script cover several variants, and the checks that turn silent
mistakes into errors.

All examples use millimetres (`units("mm")`) and were run with:

```bash
codesculpt eval --strict --terse --scene example.sculpt
```

The output shown under an example is the real output of that command. In `--terse` mode a healthy
part reports one line: `size` is the bounding-box size, `at` is the bounding-box minimum corner,
`vol` is the volume, and `g` (when present) is the genus, the number of through-holes.

The same list is available from the binary at any time:

```bash
codesculpt spec maker        # maker recipes, joints, text, SVG, Bambu, viewer, studio
codesculpt spec remesh       # repair(), remesh(), bisect(), load()
codesculpt spec              # the whole CodeSculpt-Pipe cheat sheet, including the language rules
```

## Conventions

- Recipes return watertight solids sitting on `z = 0` and centred on the Z axis, unless the entry
  says otherwise. Place them afterwards with `| move(x, y, z)`.
- Recipes that return two parts (`lidbox`, `peg`, `dovetail`) return a list; unpack it with
  `a, b = ...`.
- Most recipes also accept the placement keywords `rot=(rx, ry, rz)`, `at=(x, y, z)` and `z0=`
  (shift so the bottom sits at that height). Each entry lists exactly which keywords it takes.
  An unknown keyword is an error that names the valid ones.
- Cutters (`peg` hole, `dovetail` socket, `magnet`, `teardrop`) are ordinary meshes. If you give
  a cutter a name without a leading underscore, it becomes a part and is exported with `--scene`.
  Name helpers `_hole`, `_socket` and so on to keep them local.
- Defaults are the numbers in the signatures, in millimetres.
- Relative file paths (in `outline`, `heightmap`, `trace`, `displace`, `text3d(font=)` and `load`) are read
  from the script's own folder, wherever you run `codesculpt eval`, `view` or `slice` from. A
  script read from stdin uses the current directory. An older script whose files sit in the
  current directory instead still works, with a `NOTE: asset paths were resolved from the current
  directory ...` line.
- `codesculpt eval --print` adds a one-line check that every part will print. See
  [Check that a model will print](../how-to/print-and-share.md#check-that-a-model-will-print---print).

## Fits

### `fit(kind)`

Returns a per-side clearance in millimetres, measured on FDM prints (Bambu Lab A1, PLA).

| `kind` | Aliases | Value (mm per side) | Use |
| --- | --- | --- | --- |
| `"press"` | `"tight"` | 0.10 | Pressed in, holds without glue |
| `"snug"` | | 0.15 | Firm by hand |
| `"slip"` | `"sliding"` | 0.25 | Slides in and out by hand (lids, drawers) |
| `"loose"` | `"free"` | 0.40 | Moves freely (hinges, lids that lift off) |
| `"magnet"` | | 0.05 | Disc magnet pressed into a pocket |
| `"hole"` | | 0.15 | Vertical round hole around a pin |

Returns: a number.

```python
units("mm")
gap = fit("slip")
pocket = cyl(7.5 + fit("magnet"), 1.2, z0=0)
```

```text
OK [0.34ms] parts=1 unit=mm
- pocket ok size=[15.1,15.1,1.2] at=[-7.55,-7.55,0] vol=213.516
diff: +pocket (vol=213.516)
```

Gotchas:

- The value is per side. A 15 mm magnet needs a pocket of diameter `15 + 2 * fit("magnet")`, which
  is the same as radius `7.5 + fit("magnet")`.
- Horizontal holes print about 0.3 mm small; use `teardrop()` with `d + 0.3` instead of `fit("hole")`.
- Kind names are matched in any case: `fit("Slip")` is `fit("slip")`.
- An unknown kind is an error: `fit("wobbly")` gives
  `fit: unknown kind 'wobbly' (press, snug, slip, loose, magnet, hole)`.
- Every recipe that takes `fit=` (`lidbox`, `peg`, `dovetail`, `magnet`) accepts either a kind
  name or a number in millimetres, for example `fit=0.3`.

## Everyday objects

### `pot(h, d, base=0.6*d, neck=0.65*d, lip=max(wall, 1.5), belly=0.45, wall=2, segs=96, rim=0)`

A smooth pot, matki or vase made by revolving a curved profile. `h` is the height and `d` the
widest diameter, reached at `belly` (a share of the height). The profile closes from the `base`
diameter at the bottom to the `neck` diameter, then flares out by `lip` at the top.

- `wall > 0`: hollow, open at the top, floor `wall` thick.
- `wall = 0`: a solid body, for vase-mode printing or as a blank to texture.
- `rim > 0`: rounds the top of the lip in the profile itself, both edges for a hollow pot. The
  round follows the flaring lip, so it stays smooth. It is clamped to half the lip's top width (a
  full bullnose); the default pot's lip is about 1 mm wide on top, so `rim=1` gives about 0.5.

Keywords: `h, d, base, neck, lip, belly, wall, segs, rim, rot, at, z0`. Positional: `h, d`.

Returns: one solid on `z = 0`.

```python
units("mm")
matki = pot(60, 70)
vase = pot(120, 60, base=40, neck=25, lip=3, belly=0.35, wall=0) | move(80, 0, 0)
```

```text
OK [122.82ms] parts=2 unit=mm
- matki ok size=[70,70,60] at=[-35,-35,0] vol=25812.350
- vase ok size=[60,60,120] at=[50,-30,0] vol=212563.910
diff: +matki (vol=25812.350); +vase (vol=212563.910)
```

Gotchas:

- `belly` is clamped to 0.15 - 0.85 and `segs` to 16 - 128.
- The wall must be well under the narrowest width: `wall * 2.5` has to be less than both `neck`
  and `base`. `pot(60, 20, wall=5)` fails with
  `pot: wall must be >= 0 and well under the neck and base widths`.
- Only two positional arguments are accepted; pass `wall=` and the rest by name.

### `tray(w, d=w, h, wall=2, r=4, floor=wall, rim=0)`

An open box or dish with a rounded-rectangle footprint `w` x `d`, height `h`, side walls `wall`
and a floor `floor` thick. `r` is the outer corner radius. `rim` rounds both top edges of the
wall: `rim = wall / 2` gives a full bullnose, more than that is an error.

Keywords: `w, d, h, wall, r, floor, rim, rot, at, z0`. Positional: `w, d, h`.

Returns: one solid on `z = 0`.

```python
units("mm")
dish = tray(80, 50, 15)
deep = tray(80, 50, 15, wall=1.6, r=10, floor=2) | move(0, 60, 0)
square = tray(60, h=12) | move(90, 0, 0)
```

```text
OK [10.95ms] parts=3 unit=mm
- deep ok size=[80,50,15] at=[-40,35,0] vol=12762.929
- dish ok size=[80,50,15] at=[-40,-25,0] vol=14386.832
- square ok size=[60,60,12] at=[60,-30,0] vol=11706.460
diff: +deep (vol=12762.929); +dish (vol=14386.832); +square (vol=11706.460)
```

Gotchas:

- Needs `h > floor > 0` and `0 < 2 * wall < min(w, d)`.
- The inner corner radius is `r - wall`, so with `r <= wall` the inside corners are sharp.
- `tray(80, 50, 15, rim=1.5)` (more than half the 2 mm wall) fails with
  `tray: rim=1.5 does not fit: a rim takes at most half the wall here (rim <= 1.00)`.

Rounded rims:

```python
units("mm")
dish = tray(80, 50, 15, rim=1)
bowl = pot(50, 60, rim=1) | move(0, 70, 0)
edge = tray(80, 50, 15) | fillet(top_rim, 0.6) | move(90, 0, 0)
```

```text
OK [96.31ms] parts=3 unit=mm
- bowl ok size=[60,60,50] at=[-30,40,0] vol=18367.711
- dish ok size=[80,50,15] at=[-40,-25,0] vol=14277.842
- edge ok size=[80,50,15] at=[50,-25,0] vol=14342.404
diff: +bowl (vol=18367.711); +dish (vol=14277.842); +edge (vol=14342.404)
```

### `lidbox(w, d=w, h, wall=2, r=4, lid=6, fit="slip", print=true, rim=0)`

A box (a `tray` with floor `max(wall, 1.2)`) and a matching plug lid. The lid is a plate
`max(wall, 1.6)` thick with a ring that fits inside the box walls with `fit` clearance per side.
`lid` is the total lid height (plate plus ring).

- `print=true` (default): the lid lies plate-down next to the box (`w + 6` mm along +X), ready
  for the print bed.
- `print=false`: the lid sits closed on the box, for checking the fit.
- `rim`: rounds the box's top rim as in `tray` (up to `wall / 2`). The inner round also eases
  the lid's plug in.

Keywords: `w, d, h, wall, r, lid, fit, print`. Positional: `w, d, h`.

Returns: a list `[box, lid]`.

```python
units("mm")
base, lid = lidbox(60, 40, 30, fit="slip")
```

```text
OK [7.77ms] parts=2 unit=mm
- base ok size=[60,40,30] at=[-30,-20,0] vol=15228.692
- lid ok size=[60,40,6] at=[36,-20,0] vol=6153.124
diff: +base (vol=15228.692); +lid (vol=6153.124)
```

Check the closed box with a section render:

```python
units("mm")
base, lid = lidbox(60, 40, 30, fit="slip", print=false)
clearance(base, lid)
```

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

`CONTACT` is expected: the lid plate rests on the rim. The gap that matters is between the ring
and the inner walls, which the section image shows.

Gotchas:

- `lidbox` does not take `rot=`, `at=` or `z0=`. Move both parts afterwards:
  `base = base | move(0, 50, 0)` and `lid = lid | move(0, 50, 0)`.
- The ring is at least 2 mm tall: with a small `lid`, the ring height is `max(lid - plate, 2)`.

### `plaque(w, d, t=2.4, r=3, border=0, border_h=1)`

A flat tag or sign: a rounded rectangle `w` x `d`, `t` thick, corner radius `r`. A `border`
greater than 0 adds a raised rim that wide and `border_h` high, so the total height becomes
`t + border_h`.

Keywords: `w, d, t, r, border, border_h, rot, at, z0`. Positional: `w, d, t`.

Returns: one solid on `z = 0`. The face inside the border is at `z = t`.

```python
units("mm")
sign = plaque(100, 40)
framed = plaque(100, 40, t=3, r=5, border=3, border_h=1.5) | move(0, 50, 0)
```

```text
OK [4.11ms] parts=2 unit=mm
- framed ok size=[100,40,4.5] at=[-50,30,0] vol=13112.434
- sign ok size=[100,40,2.4] at=[-50,-20,0] vol=9581.023
diff: +framed (vol=13112.434); +sign (vol=9581.023)
```

Gotchas:

- To put raised letters on the face, move them to `t - 0.01` so they overlap the plate slightly
  (see the [maker quickstart](../tutorials/maker-quickstart.md)).

### `star(r, h, points=5, inner=0.382)`

A star prism with outer radius `r`, inner radius `r * inner` and height `h`. One point faces +Y.

Keywords: `r, h, points, inner, rot, at, z0`. Positional: `r, h`.

Returns: one solid on `z = 0`.

```python
units("mm")
s = star(15, 4)
s6 = star(15, 4, points=6, inner=0.55) | fillet(vertical, 1) | move(40, 0, 0)
```

```text
OK [0.78ms] parts=2 unit=mm
- s ok size=[28.53,27.14,4] at=[-14.27,-12.14,0] vol=1010.403
- s6 ok size=[25.06,28.72,4] at=[27.47,-14.36,0] vol=1483.879
diff: +s (vol=1010.403); +s6 (vol=1483.879)
```

Gotchas:

- `points` is clamped to 3 - 64. Sharp star tips print slightly long; a small vertical fillet
  helps.

### `rrect(w, d=w, r=0, segs=8)`

Rounded-rectangle outline points, centred on the origin and counter-clockwise, for `extrude2d`,
`loft` or `holes=`. `segs` is the number of segments per corner.

Keywords: `w, d, r, segs`. Positional: `w, d, r, segs`.

Returns: a list of `(x, y)` points (not a mesh).

```python
units("mm")
outer = rrect(40, 20, 4)
inner = rrect(36, 16, 2)
frame = extrude2d(outer, 0, 3, holes=[inner])
```

```text
OK [0.73ms] parts=1 unit=mm
- frame ok size=[40,20,3] at=[-20,-10,0] vol=640.372 g=1
diff: +frame (vol=640.372)
```

Gotchas:

- `r` is clamped to just under `min(w, d) / 2`. With `r = 0` you get the four corners only.

## Joints and cutters

### `teardrop(d, len)`

A horizontal hole cutter that prints without support: a circle of diameter `d` with a 45 degree
roof whose point faces +Z. It runs along +Y from `y = 0` to `y = len`, with the circle centre
on `z = 0`.

Keywords: `d, len, rot, at, z0`. Positional: `d, len`.

Returns: one solid (use it as a cutter).

```python
units("mm")
block = box(30, 20, 15, z0=0) | cut(teardrop(5 + 0.3, 30) | move(0, -15, 7.5))
```

```text
OK [3.65ms] parts=1 unit=mm
- block ok size=[30,20,15] at=[-15,-10,0] vol=8529.154 g=1
diff: +block (vol=8529.154)
```

Gotchas:

- Horizontal holes print about 0.3 mm small; add 0.3 to `d` for a pin to slide through.
- Make `len` longer than the wall and start it outside the part, as above, so the cut goes all
  the way through.

### `pin, hole = peg(d, h, fit="hole")`

A peg and the matching hole cutter. The peg (diameter `d`, `h` tall, with a small chamfer at the
tip) stands on `z = 0`. The hole cutter is `d + 2 * fit` wide, reaches from `z = +0.01` down to
`z = -(h + 0.4)` and has an entry chamfer, so you place it at the top face of the part you drill.

Keywords: `d, h, fit`. Positional: `d, h`.

Returns: a list `[peg, hole_cutter]`.

```python
units("mm")
pin, _hole = peg(5, 8)
block = box(20, 20, 10, z0=0) | cut(_hole | move(0, 0, 10))
pin = pin | move(20, 0, 0)
```

```text
OK [3.60ms] parts=2 unit=mm
- block ok size=[20,20,10] at=[-10,-10,0] vol=3813.850
- pin ok size=[5,5,8] at=[17.5,-2.5,0] vol=155.445
diff: +block (vol=3813.850); +pin (vol=155.445)
```

Gotchas:

- Needs `h > 0.6`.
- `fit` must be given by name: `peg(5, 8, fit="snug")` or `peg(5, 8, fit=0.2)`. A third
  positional argument is an error.
- The default `"hole"` fit (0.15) is for vertical holes. For pins printed lying down, use a
  `teardrop` instead.

### `tail, socket = dovetail(w, h=w/2, len, angle=15, fit="slip")`

A dovetail key and its socket cutter. The tail is a trapezoid `w` wide at its root (`z = 0`),
widening by `angle` degrees on each side up to height `h`, running along +Y from `y = 0` to
`len`. The socket is the same outline grown by `fit` per side, 0.2 mm longer at each end.

Stand the tail on the top face of one part, and cut the socket into the bottom face of the part
that slides onto it.

Keywords: `w, h, len, angle, fit`. Positional: `w, h, len`.

Returns: a list `[tail, socket_cutter]`.

```python
units("mm")
tail, _socket = dovetail(10, 5, 20)
tail = tail | move(0, -40, 0)
lid = box(30, 24, 8, z0=0) | cut(_socket | move(0, -12, 0))
```

```text
OK [0.45ms] parts=2 unit=mm
- lid ok size=[30,24,8] at=[-15,-12,0] vol=4504.125
- tail ok size=[12.68,20,5] at=[-6.34,-40,0] vol=1133.975
diff: +lid (vol=4504.125); +tail (vol=1133.975)
```

Gotchas:

- Needs `w, h, len > 0` and `0 <= angle < 60`.
- `angle` and `fit` must be given by name; at most three positional arguments are accepted.
- To skip `h`, name `len`: `dovetail(10, len=20)`.

### `snap_hook(w=6, t=1.2, len=8, bead=0.5)`

A cantilever snap hook standing on `z = 0`: a beam `w` wide (along X, centred), `t` thick (along
Y, from `y = 0`) and `len` tall, with a bead of height `bead` on its +Y face near the tip. The
bead has a 30 degree lead-in on top, so it pushes in easily, and a 45 degree catch underneath,
so it holds and still prints without support.

Keywords: `w, t, len, bead, rot, at, z0`. Positional: `w, t, len, bead`.

Returns: one solid.

```python
units("mm")
wall = box(20, 3, 15, z0=0)
hook = snap_hook(6, 1.2, 10, 0.5) | move(0, 1.5, 15)
```

```text
OK [0.14ms] parts=2 unit=mm
- hook ok size=[6,1.7,10] at=[-3,1.5,15] vol=74.049
- wall ok size=[20,3,15] at=[-10,-1.5,0] vol=900.000
diff: +hook (vol=74.049); +wall (vol=900.000)
```

Gotchas:

- Needs `len > 4 * bead`.
- The mating part needs a ledge `bead` deep, with `fit("slip")` of clearance below the catch.
- The hook is returned on its own. Join it to its part with `add()` or place it so it overlaps.

### `magnet(d=15, h=1, fit="magnet")`

A pocket cutter for a disc magnet: a cylinder of diameter `d + 2 * fit`, reaching from
`z = +0.01` down to `z = -(h + 0.05)`. Place it at the top face you want to pocket.

Keywords: `d, h, fit, rot, at`. Positional: `d, h`.

Returns: one solid (use it as a cutter).

```python
units("mm")
disc = cyl(10, 3, z0=0) | cut(magnet(10, 2) | move(0, 0, 3))
tag = plaque(70, 26, t=3) | cut(magnet(15, 1.2) | rot(180, 0, 0)) | move(0, 40, 0)
```

```text
OK [15.08ms] parts=2 unit=mm
- disc ok size=[20,20,3] at=[-10,-10,0] vol=772.308
- tag ok size=[70,26,3] at=[-35,27,0] vol=5212.591
diff: +disc (vol=772.308); +tag (vol=5212.591)
```

Gotchas:

- To pocket the bottom face (the usual place on a tag or a fridge magnet), flip the cutter with
  `| rot(180, 0, 0)`: it then reaches from `z = -0.01` up to `h + 0.05`.
- `magnet` does not take `z0=`; use `move()`.

### `gear(teeth, module=1, h=1, pressure_angle=20, bore=0, helix=0)`

An involute spur gear around the Z axis, centred on `z = 0` (pass `z0=0` to stand it on the bed),
tooth 0 on `+X`. The outside diameter is `module * (teeth + 2)`.

- `bore` is the **radius** of the shaft hole (`bore_r` is an alias), `0` for none. A 5 mm shaft
  needs `bore=2.5 + fit("hole")`, not `bore=5`.
- Two gears of the same module mesh at centre distance `module * (z1 + z2) / 2`; turn the second
  by `180 / z2` degrees when `z2` is even.
- `helix=deg` (-60 to 60) makes a helical gear: the teeth turn round the axis by
  `h * tan(helix) / pitch_radius` from bottom to top. Two helical gears on parallel shafts mesh when
  one takes `helix=a` and the other `helix=-a`. `helix_steps=` sets how many bands the twist is
  split into (default one per 4 degrees of twist, 4 to 32).

Keywords: `teeth` (aliases `z`, `n`), `module` (`m`), `h` (`height`), `pressure_angle` (`pa`),
`bore` (`bore_r`), `helix`, `helix_steps`, `rot, at, z0`. Positional: `teeth, module, h,
pressure_angle, bore, helix, helix_steps`.

Returns: one solid.

```python
units("mm")
g = gear(20, module=2, h=6, bore=2.5 + fit("hole"), z0=0)
```

```text
OK [7.99ms] parts=1 unit=mm
- g ok size=[44,44,6] at=[-22,-22,0] vol=7166.414 g=1
diff: +g (vol=7166.414)
```

## Text

### `text3d(text, height=10 mm, depth=1.2 mm, font=, index=0, tol=0.02 mm)`

Extruded text, centred on the origin in X and Y, from `z = 0` up to `depth`.

- Without `font=`, the built-in outline font (Nunito Bold) is used. It covers Latin text with
  Latin-1 accents and `₹ € – “ ” …`. The capital H is `height` tall.
- `font="pixel"` uses the old 5 x 7 block font. It has capitals only: lowercase is drawn as capitals
  and the run says so in one `WARN` line.
- `font="path/to/Font.ttf"` uses any TrueType font (`.ttf`, or `.ttc` with `index=` choosing the
  face in the collection). The capital H is `height` tall.
- `\n` starts a new line; lines are centred.
- `tol` is the curve flattening tolerance, 0.02 mm by default.

Keywords: `text, height` (aliases `size`, `h`), `depth` (aliases `d`, `t`), `font, index, tol,
rot, at, center, z0`. Positional: `text, height, depth`.

Returns: one solid (several letters are one part).

```python
units("mm")
hello = text3d("Hello", height=10, depth=1.2)
block = text3d("HELLO", height=10, depth=1.2, font="pixel") | move(0, 20, 0)
two = text3d("Asha\nRavi", height=8, depth=1) | move(0, 50, 0)
money = text3d("₹ 250 – “Café”…", height=8, depth=1) | move(0, 80, 0)
```

```text
OK [21.95ms] parts=4 unit=mm
- block ok size=[41.37,9.94,1.2] at=[-20.69,15.03,0] vol=167.299
- hello ok size=[33.48,10.03,1.2] at=[-16.47,-5.01,0] vol=158.618 g=2
- money ok size=[82.27,8.71,1] at=[-41.34,75.65,0] vol=187.159 g=3
- two ok size=[25.23,21.89,1] at=[-12.8,39.05,0] vol=142.229 g=4
diff: +block (vol=167.299); +hello (vol=158.618); +money (vol=187.159); +two (vol=142.229)
```

A TrueType font, here one that ships with macOS:

```python
units("mm")
t = text3d("Hello", height=10, depth=1.2, font="/System/Library/Fonts/Supplemental/Arial.ttf")
```

```text
OK [5.50ms] parts=1 unit=mm
- t ok size=[30.2,10.16,1.2] at=[-14.8,-5.08,0] vol=125.784 g=2
diff: +t (vol=125.784)
```

Gotchas:

- The default size depends on the scene unit. In `mm`, `cm` and `in` scenes, `text3d("Hi")` is
  10 mm high and 1.2 mm deep (a size that prints well). In a metre scene (no `units()` call) the
  upstream defaults stay: 0.5 x 0.1 units.
- A character the font does not have is an error, for example
  `font has no glyph for 'न' (U+0928): the built-in font covers Latin text; pass font="file.ttf", or for Devanagari etc. make an SVG and use outline()`.
- `text3d` does not shape text. Scripts that need shaping (Devanagari, Arabic and similar) should
  be laid out in a drawing program, exported as SVG paths and extruded with `outline()`.

### `| emboss(text, on="side", at=, height=, depth=0.6, font=)` and `| deboss(...)`

Raised (`emboss`) or sunk (`deboss`) text on a part's surface, in one call. On `on="side"` (the
default) the letters wrap round a cylinder, cone, pot or vase: each letter follows the curve,
reads left to right from outside and stands upright. On `front`, `back`, `left`, `right`, `top`
or `bottom` the text is projected onto whatever surface the part has there (curved or flat),
reading as seen from that side. The text is the `text3d` outline font (or `font="x.ttf"`), joined
to the part with a boolean, so the result stays one watertight part.

- `at`: on the side, `(angle, z)` or just `angle`, in degrees from the front (-y) counter-clockwise
  seen from above (90 = the +x side); `z` defaults to the middle of the part. On a face, the text
  centre in world coordinates: `(x, z)` on front/back, `(y, z)` on left/right, `(x, y)` on
  top/bottom, or a point `(x, y, z)`. Default: the middle of the face.
- `height`: capital letter height; default a third of the part's height, 4 to 10 mm.
- `depth`: how far the letters stand out (or sink in), 0.6 mm by default.
- The letters reach a little into the surface so they join it without gaps.

Keywords: `text` (positional), `on, at, height` (aliases `size`, `h`), `depth, font, index, tol`.

```python
units("mm")
cup = cyl(30, 80, segs=128, z0=0) | emboss("ADA", height=12)
mug = cup | deboss("2026", at=(180, 15), height=6)
tag = plaque(60, 25, t=4) | emboss("HI", on="top", height=10, depth=1) | move(0, 80, 0)
```

```text
OK [83.67ms] parts=3 unit=mm
- cup ok size=[60,60.6,80] at=[-30,-30.6,0] vol=226205.593
- mug ok size=[60,60.6,80] at=[-30,-30.6,0] vol=226175.939
- tag ok size=[60,25,5] at=[-30,67.5,0] vol=6027.197
diff: +cup (vol=226205.593); +mug (vol=226175.939); +tag (vol=6027.197)
query: emboss: text 36.57x12 mm wrapped on the side (r 30) at 0deg, z=40, raised 0.6 mm
query: deboss: text 19.15x6.03 mm wrapped on the side (r 30) at 180deg, z=15, sunk 0.6 mm
query: emboss: text 12.5x10 mm on the top at (0, 0), raised 1 mm
```

Gotchas:

- Text longer than the way round the part fails with
  `the text is ... mm long, more than the ... mm round the part: make height= smaller`.
- Text that runs off a face fails and says where; move it with `at=` or make it smaller.
- The side axis is the part's vertical centre line. For a part that is not round about it, use
  `on="front"` (or another face) instead.
- Embossed letters on a side print best at 0.6 mm or more and 6 mm or taller; sunk letters
  under 5 mm high fill in at 0.2 mm layers.

## Drawings and pictures

### `outline(path, z0=0, z1=1, scale=1, width=, height=, center=true, tol=0.02 mm)`

Extrudes the filled shapes of an SVG file from `z0` to `z1`. Supported elements: `<path>`
(M L H V C S Q T A Z, absolute and relative), `<polygon>`, `<polyline>`, `<rect>`, `<circle>`,
`<ellipse>`, and `transform=` on any element or `<g>`. Shapes inside `<defs>`, `<clipPath>`,
`<mask>`, `<symbol>`, `<marker>` and `<pattern>`, and shapes with `fill="none"`, are skipped.
Holes come from nesting or opposite winding, and overlapping shapes are unioned. SVG Y points
down, so the drawing is flipped to read correctly from above.

- `scale`: model units per SVG unit.
- `width=` or `height=`: fit the drawing to that size instead (`width` wins if both are given).
- `center=true`: centre the drawing on the origin. With `false`, SVG coordinates are kept
  (Y flipped).

Keywords: `path` (alias `file`), `z0, z1, scale, width, height, center, tol, rot, at`.
Positional: `path, z0, z1`.

Returns: one solid.

Example `logo.svg`:

```xml
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 60">
  <rect x="0" y="0" width="100" height="60" rx="8"/>
  <circle cx="30" cy="30" r="15" fill="white"/>
  <path d="M60 15 L85 30 L60 45 Z"/>
</svg>
```

```python
units("mm")
logo = outline("logo.svg", 0, 2, width=50)
```

```text
OK [0.66ms] parts=1 unit=mm
- logo ok size=[50,30,2] at=[-25,-15,0] vol=2460.271 g=2
diff: +logo (vol=2460.271)
```

The circle and the triangle sit inside the rounded rectangle, so they become two through-holes
(`g=2`). The `fill="white"` is ignored: only `fill="none"` skips a shape.

Gotchas:

- `<text>` elements are not read. Convert text to paths in your drawing program first
  (in Inkscape: Path > Object to Path).
- Use the positional `z0, z1` for the extrusion range. Do not also pass `z0=`: it replaces the
  positional bottom instead of moving the part.
- Known limitation: `width=` and `height=` measure the drawing from the end points of its curve
  segments, not from the curves themselves. When the outermost point of a drawing lies in the
  middle of a curve (for example a circle drawn with two arcs), the result comes out at the wrong
  size. Check `size=` in the output; if it is off, use `scale=` instead.
- Known limitation: a shape drawn only with one or two curve segments (for example a closed
  `C` curve, or a circle made of two `A` arcs with nothing else in the file) is reported as
  `svg: no filled shapes found`. Shapes that also contain straight segments, and `<circle>`,
  `<ellipse>` and `<rect>` elements, are not affected.

### `heightmap(path, width= | height=, depth=1, base=1, invert=false, res=200, smooth=0, center=true)`

A relief solid from a picture: bright pixels are high. The bottom is flat at `z = 0`, the
relief top is at `base + depth * brightness`, and the sides are vertical. Reads PNG (8 and 16
bit grey, RGB, RGBA, palette) and PGM/PPM.

- Give `width=` or `height=`; the other side follows the picture's aspect ratio. Giving both
  stretches the picture.
- `res`: at most this many samples along the longer side (the picture is never upsampled).
- `smooth`: number of box-blur passes (up to 32).
- `invert=true`: dark pixels are high (for a stamp or a lithophane).

Keywords: `path` (alias `file`), `width, height, depth, base, invert, res, smooth, center, rot,
at, z0`. Positional: `path`.

Returns: one solid.

Example `sq.pgm` (a 4 x 4 grey image with a bright square in the middle):

```text
P2
4 4
255
0 0 0 0
0 255 255 0
0 255 255 0
0 0 0 0
```

```python
units("mm")
r = heightmap("sq.pgm", width=20, depth=2)
```

```text
OK [0.85ms] parts=1 unit=mm
- r ok size=[20,20,3] at=[-10,-10,0] vol=725.926
diff: +r (vol=725.926)
```

Gotchas:

- `width=` or `height=` is required; without either the call fails with
  `heightmap: give width= or height= (model units)`.
- `base` must be greater than 0, and so must `base + depth`.
- JPEG is not supported: convert the picture to PNG first.

### `trace(path, z0=0, z1=1, width= | height= | scale=, threshold="auto", invert=false, smooth=0, simplify=, min_area=, stroke=, holes=true, center=true)`

Extrudes the shapes of a picture from `z0` to `z1`: a drawing, a logo, a silhouette, line art, or
a photo of a paper cut-out. Dark pixels are the shape; transparent pixels are always background,
whatever their colour. Reads PNG (8 and 16 bit grey, RGB, RGBA, palette) and PGM/PPM. The
outlines follow the picture to a fraction of a pixel (an anti-aliased edge is traced at its 50%
point), holes come from nesting, and a piece inside a hole is a piece again.

- `width=`, `height=` or `scale=`: fit the traced shapes' bounding box to that width or height
  (`width` wins), or give the size of one pixel in model units. Two traces of one picture line up
  when both use the same `scale=` and `center=false`.
- `threshold`: the brightness cut, 0 to 1. Pixels darker than it are the shape (lighter with
  `invert=true`). `"auto"` splits the picture's two main tones (Otsu) and traces halfway between
  them. Pass a number for photos: shadows, glare and coloured areas confuse the automatic cut.
- `invert=true`: trace the light parts, for white lines on black or a light logo on a
  transparent background.
- `smooth`: box-blur passes before the cut (up to 32), for pixel steps and ragged edges.
- `simplify`: the largest distance an outline may move when points are dropped, in model units.
  The default is a quarter pixel, at least 0.02 mm. A simplified outline never crosses another.
- `min_area`: drop pieces and holes smaller than this area (model units squared), such as dust
  and speckle. The default drops anything under 2 x 2 pixels.
- `stroke`: for line art. Every line is grown or thinned from the drawing's line width to this
  width, so pen and pencil lines become printable lines of one width. Junctions and line ends stay
  as drawn, and lines closer than the new width merge.
- `holes=false`: fill the holes (and drop what sits inside them), for a solid silhouette.
- `center=true`: centre the traced shapes on the origin. With `false`, the picture's bottom-left
  corner is the origin.

Each call adds a `query:` line with the picture size, the threshold used, the number of pieces and
holes, and the pixel size. A trace that fills most of the picture up to its edges usually traced
the background; it adds a warning that suggests `invert=`.

Keywords: `path` (alias `file`), `z0, z1, width, height, scale, threshold, invert, smooth,
simplify, min_area, stroke, holes, center, rot, at`. Positional: `path, z0, z1`.

Returns: one solid.

Example `frame.pgm` (an 8 x 6 grey picture of a dark frame):

```text
P2
8 6
255
255 255 255 255 255 255 255 255
255   0   0   0   0   0   0 255
255   0 255 255 255 255   0 255
255   0 255 255 255 255   0 255
255   0   0   0   0   0   0 255
255 255 255 255 255 255 255 255
```

```python
units("mm")
f = trace("frame.pgm", 0, 2, width=30)
```

```text
OK [8.87ms] parts=1 unit=mm
- f ok size=[30,20,2] at=[-15,-10,0] vol=800.000 g=1
diff: +f (vol=800.000)
query: trace("frame.pgm"): 8x6 px, threshold 0.50 (auto), 1 piece(s), 1 hole(s), 1 px = 5 mm
```

A stencil from a pen drawing (black lines on white), every line 2.4 mm wide, and a white logo cut
from a transparent PNG:

```python
units("mm")
patti = trace("rangoli.png", 0, 4, width=240, stroke=2.4)
logo = trace("logo.png", 0, 1.2, width=50, invert=true, min_area=0.5)
```

Gotchas:

- One of `width=`, `height=` or `scale=` is required.
- JPEG, GIF, WebP and HEIC are not read: the error names the format. Save the picture as PNG.
- Use the positional `z0, z1` for the extrusion range, as with `outline()`.
- Pictures over 8 million pixels are averaged down by a whole factor first (a 12 MP phone photo
  is traced at 2016 x 1512).
- `stroke` measures one line width for the whole drawing: lines drawn much thicker or thinner
  than the rest keep that difference.

### `lithophane(path, width=, t_min=0.8, t_max=3, shape="flat", border=3, invert=false, stand=true)`

A backlit picture panel: thin where the picture is bright, thick where it is dark, so it shows the
picture when a lamp shines through it. The part stands upright the way it prints: the smooth face
looks at -y (towards you), the relief is on the +y side (towards the lamp), and the picture's top
is up. Reads the same pictures as `heightmap` (PNG, PGM/PPM; transparent pixels count as white).

- `width` (or `height`): the overall size in mm, border included; the other side follows the
  picture. For `shape="cylinder"`, `width` is the circumference, or give `d=` (diameter).
- `t_min`, `t_max`: thickness of the brightest and darkest pixels. Brightness goes to thickness
  through `gamma=0.7`, which keeps mid-tones even (light falls off quickly in thick PLA).
- `shape`: `"flat"`, `"curved"` (bent round the z axis by `angle=120` degrees, smooth face
  outside) or `"cylinder"` (a closed ring, a lamp shade: relief inside).
- `border`: a `t_max` frame round the picture (top and bottom only on a cylinder).
- `stand`: a foot under a flat panel so it stands on a shelf (default on for flat; not for
  curved or cylinder shapes, which stand on their own).
- `invert=true`: bright pixels thick.
- Resolution: one sample every 0.2 mm (`pitch=`), never finer than the picture's own pixels, at
  most `res=600` along the longer side, and within the part face budget. Samples are area-averaged,
  so the relief has no stair steps.

Keywords: `path` (alias `file`), `width, height, d, t_min, t_max, shape, angle, border, invert,
gamma, stand, res, pitch, rot, at, z0`.

Returns: one solid. The run adds a print note.

```python
units("mm")
panel = lithophane("moon.png", width=100)
shade = lithophane("moon.png", shape="cylinder", d=70, t_max=2.6) | move(120, 0, 0)
arc = lithophane("moon.png", width=100, shape="curved", angle=90) | move(0, 90, 0)
```

```text
OK [1299.20ms] parts=3 unit=mm
- arc ok size=[90.03,20.77,76.5] at=[-45.02,79.62,0] vol=17017.951
- panel ok size=[100,12,79.5] at=[-50,-6,0] vol=20945.705
- shade ok size=[70,70,170.93] at=[85,-35,0] vol=70443.936 g=1
diff: +arc (vol=17017.951); +panel (vol=20945.705); +shade (vol=70443.936)
query: lithophane: 100x79.5 mm flat, 214x164 samples (0.47 mm), 0.8-3 mm thick; print it standing as placed, layer 0.12, infill 100% (`| print(layer=0.12, infill=100)`), white PLA, light behind
query: lithophane: 219.91x170.93 mm cylinder d70, 200x157 samples (1.1 mm), 0.8-2.6 mm thick; print it standing as placed, layer 0.12, infill 100% (`| print(layer=0.12, infill=100)`), white PLA, light behind
query: lithophane: 100x76.5 mm curved 90deg r63.66, 214x164 samples (0.47 mm), 0.8-3 mm thick; print it standing as placed, layer 0.12, infill 100% (`| print(layer=0.12, infill=100)`), white PLA, light behind
```

`moon.png` is [examples/maker/moon.png](../../examples/maker/moon.png), made by
`examples/maker/make_lithophane_png.py`.

Gotchas:

- Print it standing as placed, with 100% infill (or at least 3 walls), 0.12 mm layers and white
  PLA: `panel = panel | print(layer=0.12, infill=100)`.
- `shape="heart"` and other outlines are not built in: make a flat panel and `| intersect()` it
  with an extruded outline.
- A small picture limits the detail: the panel never has more samples than pixels.

### `polyhedron(points, faces)`

Builds a part from raw lists, like OpenSCAD: `points` is a list of `(x, y, z)` and `faces` a
list of index lists (triangles or larger polygons). Face winding is made consistent and outward
automatically, so you do not need to get the order right.

Keywords: `points, faces, rot, at, z0`. Positional: `points, faces`.

Returns: one solid.

```python
units("mm")
pts = [(0,0,0), (20,0,0), (20,20,0), (0,20,0), (10,10,15)]
faces = [(0,1,2,3), (0,1,4), (1,2,4), (2,3,4), (3,0,4)]
pyramid = polyhedron(points=pts, faces=faces)
```

```text
OK [0.14ms] parts=1 unit=mm
- pyramid ok size=[20,20,15] at=[0,0,0] vol=2000.000
diff: +pyramid (vol=2000.000)
```

Gotchas:

- `polyhedron` does not fill gaps. If a face is missing, `--strict` rejects the part; add
  `| repair()` to close it.
- An index outside the point list is an error, for example `face 0 has index 1 (points: 1)`.

## Slicer projects

### `load("file.3mf", plate=)` and `load_scene("file.3mf", plate=)`

Reads 3MF files: Bambu Studio, OrcaSlicer and PrusaSlicer projects, plain 3MF downloads from
Printables or MakerWorld, and CodeSculpt's own `.3mf` and `.bambu.3mf`.

- `part = load("project.3mf")` gives one mesh with every object of the build.
- `load_scene("project.3mf")` makes one named part per object (build item), named as in the
  slicer (`saraswati.stl` becomes `saraswati`; repeats get `_2`, `_3`). `load_solid()` unions them.
- Each object keeps its placement: build item and component transforms, including Bambu's
  `3D/Objects/*.model` files.
- Coordinates are converted from the file's `unit` (millimetres if none) to the script's `units()`.
- Colours become materials. A Bambu or OrcaSlicer part uses the colour of its filament slot
  (`filament 2`, from the project's `filament_colour`); otherwise the 3MF `basematerials` or
  `colorgroup` colour is used. Faces with no colour get the default material.
- Modifier, negative and support-blocker volumes, `support` objects, MMU painting and textures
  are skipped.
- Plates: Bambu Studio and OrcaSlicer keep plates 2, 3 ... in a grid beside and below the first
  plate (each 1.2 bed widths further on; the bed comes from the project's printer, or from the
  layout an `arrange()`d `.bambu.3mf` records, else 256 mm). CodeSculpt reads the plate list in
  `Metadata/model_settings.config` (objects missing from it go by where they stand) and:
  - with no `plate=`, moves each plate's objects back onto the bed and lays the plates left to
    right, plate `N` shifted `(N - 1) * (bed width + 20 mm)` along x (276 mm on a 256 mm bed). Part
    names get the plate as a prefix: `p1_base`, `p2_lid`. A `query:` line says how many plates
    there were. `inspect` and `view` show the project the same way, with a `NOTE:` line.
  - with `plate=N` (from 1), reads only the objects of plate `N`, where they stand on the bed, with
    the slicer's names (no prefix). A plate number the project lacks, or an empty plate, is an
    error.
  - A one-plate project or a plain 3MF keeps its coordinates and names; `plate=1` reads it.
- A sliced `.gcode.3mf` holds only G-code and gives an error; open the project `.3mf` instead.
- Limits: 256 MB file, 8,000,000 triangles in total (`CODESCULPT_3MF_MAX_FACES` to change). A part over the scene's face budget (200,000
  by default) needs `--max-faces`; `view` has no per-part budget.
- In WASM (`codesculpt_session_insert_asset`) and `codesculpt-server` request assets, give the asset a
  name ending in `.3mf` and `load()` it by that name.

```
units("mm")
load_scene("kumkum_test_kit.3mf")   # p1_base, p2_lid, p3_tile_top, ... as parts, in their filament colours
lid = load("kumkum_test_kit.3mf", plate=2)   # plate 2 only, where it stands on the bed
```

### `load("file.blend")` and `load_scene("file.blend")`

Reads a Blender file through a local Blender (native CLI and MCP only; see
[`from-blender`](cli.md#from-blender) for finding Blender and for turning the file into a
readable script instead).

- `part = load("model.blend")` gives one mesh with every visible object: meshes, curves, text,
  instances, with all modifiers applied, in world position. Separate objects stay separate shells
  in that one mesh, so a scene of several objects needs `--no-strict`; use `load_scene()` or
  `load_solid()` (union) for that.
- `load_scene("model.blend")` makes one part per visible object, named as in Blender, with the
  first material slot's colour, metallic and roughness. Hidden objects and boolean cutters (an
  operand shown as wire or bounds, or hidden from renders) are left out.
- Units follow the scene's unit scale (a millimetre scene stays millimetres); a default-scale
  scene more than 10 Blender units across is read as drawn in millimetres.
- Blender runs headless on a copy of the file with `--factory-startup --disable-autoexec`, so the
  `.blend` is never written to and its scripts never run. The result is cached per file (path,
  size, modification time) in `CODESCULPT_CACHE_DIR`, so only the first load pays Blender's
  start-up (about a second).
- Errors: no Blender installed (the message says how to install it or set `BLENDER_BIN`),
  `--no-fs` / sandboxed servers, uploaded assets, and WASM (which has no Blender); export a
  `.glb` from Blender there.

```
units("mm")
load_scene("deepstamb_assembly.blend")   # BASE, COLUMN_LOWER, ... as parts
```

## Print orientation

### `| lay_flat()`

Turns a part so it rests on its best flat face and drops it onto `z = 0`. Candidate faces are the
flat faces on the outside of the part; each is scored by stability (the centre of mass over the
contact patch), the area that would overhang more than 45 degrees, and the contact area. The
part keeps its current orientation unless another is clearly better, and its XY bounding-box
centre stays where it was. A part that already lies on its best face is only moved down to the
bed.

A part with no usable flat face (no flat face covering at least 1% of its surface, such as a ball,
an egg or a torus) is instead turned onto the facet of its convex hull that leaves the least
overhang while it still stands (centre of mass over the footprint, footprint not tiny next to the
height: `sphere(10) | scale(1, 1, 2) | lay_flat()` lies on its side). The report then carries a note such as
`lay_flat: no flat face to rest on; turned to the least overhang (431 mm² facing down), touching the bed with 7.6 mm² (add a flat base, or use a brim)`.

Use it on parts that were modelled standing up or upside down, and when the `--print` line says
`rests on a point or edge`, `tips over`, `overhang` or `unsupported ceiling` with `lay_flat` in
the advice.

Keywords: none. Positional: none. Also works as a function: `lay_flat(box(2, 30, 10))`.

Returns: the turned part.

```python
units("mm")
sign = plaque(60, 20, border=2) | rot(90, 0, 0) | move(0, 0, 25) | lay_flat()
cap = cone(15, 5, 4) | rot(180, 0, 0) | lay_flat() | move(60, 0, 0)
```

```bash
codesculpt eval --strict --terse --scene --print example.sculpt
```

```text
OK [25.01ms] parts=2 unit=mm
- cap ok size=[30,30,4] at=[45,-15,0] vol=1352.626
- sign ok size=[60,20,3.4] at=[-30,-11.7,0] vol=3157.995
diff: +cap (vol=1352.626); +sign (vol=3157.995)
PRINT a1/pla: ok
```

Without the two `lay_flat()` steps the sign stands on its edge 15 mm up and the cap balances on
its narrow end:

```text
PRINT a1/pla: 2 issues: overhang 68° 673 mm² on 'cap' (chamfer to 45° or lay_flat); 'sign' floats 17 mm above the bed (move it down or onto its base); note: 'sign' tall/slender h/w 5.9 (brim)
```

Gotchas:

- A part without a flat face still touches the bed with very little. For a print that sticks,
  cut a flat base: `sphere(10) | cut(box(30, 30, 10, z0=-17)) | align_z0()`.
- It turns each part on its own. Apply it to the finished part, not to pieces before an `add()`,
  and not to letters or inlays that must stay registered on a base (turn the whole group by hand
  with `rot()`).
- It takes no arguments: `lay_flat(2)` is an error
  (`takes at most 0 positional argument(s), got 1`).

## Multi-colour helpers

### `color_change(z, slot)`

Statement for `.bambu.3mf` export: from height `z` (model units) upward, print with filament
`slot` (1-based). Works in Bambu Studio, OrcaSlicer, PrusaSlicer and Cura alike. At export, every part that crosses that height is split there into stacked
pieces (`base`, `base_1`, ...), and each piece is assigned its filament. Because the change is
geometry, not a slicer setting, any slicer swaps colour at that layer.

Returns: nothing useful; write it as a statement.

```python
units("mm")
base, lid = lidbox(60, 40, 30)
base = base | color(0.71, 0.33, 0.16)
lid = lid | color(0.93, 0.9, 0.82)
color_change(26, 3)
```

```text
OK [10.44ms] parts=2 unit=mm
- base ok size=[60,40,30] at=[-30,-20,0] vol=15228.692
- lid ok size=[60,40,6] at=[36,-20,0] vol=6153.124
diff: +base (vol=15228.692); +lid (vol=6153.124)
```

Exported with `--out box.bambu.3mf`, the box becomes `base` on filament 1 and `base_1` (above
26 mm) on filament 3. The lid is only 6 mm tall as laid out for printing, so it is not split. The
export lists the slots on stderr:

```text
NOTE: bambu slots: 1=#B55429 (base) 2=#EDE6D1 (lid) 3=#D4A437 (color_change)
```

Gotchas:

- It only affects `.bambu.3mf` output. Other formats and the viewer ignore it.
- It applies to every exported part that crosses `z`, measured in the exported layout.
- `slot` starts at 1; `color_change(5, 0)` fails with `slot is 1-based`.
- If `slot` is higher than the number of colours in the scene, the export adds placeholder slots
  up to it, listed as `(color_change)`. You pick the real filament for each slot in your slicer.
- Slots are numbered in the order the script creates the parts: the first part's colour is
  slot 1. See
  [Control which colour goes to which filament](../how-to/print-and-share.md#control-which-colour-goes-to-which-filament).

### `layer_colors(changes, layer=, first_layer=)`

Statement for one-nozzle colour printing by height: the whole plate starts in the first colour and
the filament is swapped at each height. `changes` is a list of `(z, colour)`: a colour is a name
(`white black red green blue yellow orange purple pink magenta cyan teal navy brown beige gold
silver grey lime maroon`), `"#RRGGBB"`, or `(r, g, b)` in 0..1. A change at `z = 0` names the
colour from the bed.

Unlike `color_change`, the part is not split: the swaps are written into the `.bambu.3mf` the way
the slicers store their own layer-slider changes, so they show (and can be moved) on the slider.
Bambu Studio and OrcaSlicer get a filament change to slot 2, 3 ... (the AMS swaps it, or the
printer stops and asks for the spool); PrusaSlicer gets `M600` colour changes.

- Heights snap to layer boundaries: the first layer is 0 to 0.2 mm, then every `layer` mm (the
  parts' `| print(layer=)` when they agree, else 0.2). The note says where each colour starts,
  with the layer number, and the height you asked for when it moved.
- `z` is where the new colour starts (the bottom of its first layer).

Keywords: `changes` (positional; alias `colors`), `layer, first_layer` (mm).

```python
units("mm")
sign = plaque(90, 40, t=3) | union(text3d("HELLO", height=16, depth=4) | move(0, 0, 2.99))
layer_colors([(0, "white"), (3, "red"), (6.25, "black")])
```

```text
OK [16.47ms] parts=1 unit=mm
- sign ok size=[90,40,6.99] at=[-45,-20,0] vol=12510.511
diff: +sign (vol=12510.511)
query: layer_colors: white from the bed, red from z=3 (layer 16), black from z=6.2 (layer 32, asked 6.25); 0.2 mm layers, first 0.2; .bambu.3mf: Bambu/Orca filament changes (AMS, or the printer asks for the spool), PrusaSlicer M600
```

Sliced with `codesculpt slice sign.sculpt --slicer orca`:

```text
print 30m19s, 11.77 g: slot1 9.47 g PLA #FFFFFF, slot2 1.82 g PLA #DC1E1E, slot3 0.48 g PLA #000000, 2 colour changes (flush 0.13 g), 35 layers
```

Gotchas:

- It only affects `.bambu.3mf` output; the viewer and renders show the parts' own colour.
- All parts must have one colour (the swaps apply to the whole plate). Two part colours fail with
  `... give them one colour, or swap per part with color_change(z, slot)`. Do not combine it with
  `color_change()`.
- Two heights on the same layer fail with `space them at least one layer apart`.

### `group(path)`

Two forms:

- Pipe step: `part = ... | group("name")`.
- Statement: `group("name", ["a", "b"])`.

Parts that share a group become one multi-part object in `.bambu.3mf` (so colour inlays and raised
letters stay registered to their base), and one parent node in `.glb`. `arrange()` and `copies()`
move and copy a group as one object. Nested paths such as
`"shelf/box"` build a hierarchy in `.glb` and in `--scene` `.step` (nested sub-assemblies).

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

See [How to print and share](../how-to/print-and-share.md#what-is-and-is-not-in-the-file) for what the
`.bambu.3mf` project contains and how each slicer reads it.

## Print plates

### `arrange(parts=, printer="a1", bed=, gap=5, plate=1, rotate=true, tower=)`

Statement. Lays the scene's objects out on printer plates: packs them onto the bed, starts a new
plate when one is full, centres each plate's layout and stands every object on `z = 0`. The
`.bambu.3mf` export then writes one slicer plate per bed (see
[What is in the file](../how-to/print-and-share.md#what-is-and-is-not-in-the-file)).

- An object is what the slicer gets as one object: a part, all parts of one `group()` (they move
  together and keep their places relative to each other), an instance, or a copy from
  `copies()`.
- Each object keeps its orientation: the same face stays on the bed. It may turn 90 degrees about
  z when that packs better (`rotate=false` stops that). Use `| lay_flat()` first to choose the face.
- The footprint is the bounding box of the object seen from above, so round parts leave their
  corners empty.
- `printer=` takes a short name: `a1`, `a1_mini`, `a2l`, `p1s`, `p1p`, `x1c`, `x1e`, `h2d`,
  `h2d_dual`, `mk4s`, `core_one`, `xl`, `k1c`, `k2_plus`, `kobra_3_v2`, `voron_24_250`,
  `voron_24_300`, `voron_24_350` (`"A1 mini"` and `"Bambu Lab P1S"` work too). `bed=256` or
  `bed=(250, 210)` gives the printable width and depth instead. Without either, the bed of an
  earlier `arrange()` in the scene is kept; the first one uses the A1 (256 x 256 mm).
- `gap` is the space in millimetres between objects and from the bed edge.
- `parts=` (or the first argument) arranges only those parts or groups: a name, a part, or a list
  (`arrange(["box", lid], plate=2)`). Everything else stays where it is and keeps its space.
  `plate=N` fills plates from `N` on.
- Multi-colour scenes keep the back-left 60 x 60 mm corner of every plate free for the prime tower,
  where Bambu Studio and OrcaSlicer put it (`tower=false` uses the corner too, `tower=true` keeps
  it on single-colour scenes). A prime tower needs one layer height per plate, so in a
  multi-colour scene an object with its own `| print(layer=...)` gets plates of its own.
- Bed sizes and the gap are in millimetres whatever the script's `units()`.
- In the scene, plate `n` is centred on `x = (n - 1) * (bed width + 20 mm)`, `y = 0`: the plates
  sit side by side in the viewer and renders, as `load()` shows a multi-plate project.

Returns: the number of the last plate used. A `query:` line reports the layout: objects per
plate and the share of the bed their footprints cover.

```python
units("mm")
base = plaque(40, 40, t=3, border=1.5) | color(0.83, 0.64, 0.22) | group("tile")
dot = cyl(8, 1.2, z0=2.99) | color(0.8, 0.1, 0.1) | group("tile")
box1, lid = lidbox(70, 50, 30)
copies("tile", 12)
arrange()
```

```text
OK [15.13ms] parts=4 insts=22 unit=mm
- base ok size=[40,40,4] at=[32.5,-96.5,0] vol=5001.349
- box1 ok size=[70,50,30] at=[-117.5,-96.5,0] vol=19668.692
- dot ok size=[16,16,1.2] at=[44.5,-84.5,2.99] vol=239.727
- lid ok size=[70,50,6] at=[-42.5,-96.5,0] vol=8673.124
instances: 22 (2 protos: base_copies x11 [tile_2], dot_copies x11 [tile_2])
diff: +base (vol=5001.349); +box1 (vol=19668.692); +dot (vol=239.727); +lid (vol=8673.124)
query: arrange: 14 parts on 1 plate (a1 256x256): plate 1 14 parts 40%; back-left corner kept for the prime tower
```

Gotchas:

- Call it after the last part and `copies()`: it places what exists when it runs. Parts you add or
  move afterwards go on the plate they stand over, at the place they stand.
- An object larger than the bed gets a plate of its own, centred, and the line ends with
  `larger than the bed: 'shelf' 300x40 mm`.
- `--print` checks an arranged scene plate by plate: each plate must fit the bed and the AMS.
- `codesculpt slice --printer` with a different bed arranges the script again for that printer.

### `copies(part, n, gap=5)`

Statement. Prints `part` `n` times in all: the `n - 1` copies are added beside it in a grid,
ready for `arrange()`. `part` is a part, a part name or a group name; a grouped part copies its
whole group, and each copy is a group of its own (`tile_2`, `tile_3` ...).

- Copies are instances (one line in the report: `instances: 11 (1 proto: tile_copies x11)`),
  named after the part: `tile_2` ... `tile_12`. In `.bambu.3mf` each copy is its own object.
- They copy the part as it is now: geometry, colour and `| print()` settings. Change the part
  first, then call `copies()`.
- Calling `copies()` again replaces the earlier copies; `copies(tile, 1)` removes them.
  `del("tile_copies")` also removes them.
- `n` is at most 500. A part that already has a copy's name (`tile_2`) is an error.

```python
units("mm")
tile = plaque(40, 40, t=3) | color(0.9, 0.2, 0.2)
copies(tile, 8)
arrange(printer="a1_mini")
```

### `split_for_bed(part, printer="a1", pegs=true, clearance="slip", max_parts=, peg_d=5, gap=5, label=true)`

Statement for parts too big for the printer: cuts `part` with the fewest straight cuts (equal
pieces along x, y and z) so every piece fits the bed less `gap` at each edge and the printer's
height, drills matching dowel holes into both sides of every cut, numbers the pieces, and lays
them out on plates with `arrange()`. Pieces keep the part's orientation, so they print the way it
was drawn. The part is replaced by `<part>_1`, `<part>_2` ... and `<part>_pin` (with copies: one
pin per hole pair).

- `printer`: any `arrange()` printer (bed and height); or `bed=(w, d, h)` in mm.
- `pegs=false`: no holes or pins (glue the faces).
- `clearance`: per side between pin and hole, a `fit()` name or mm. The default `"slip"` (0.25 mm)
  is what measured A1 PLA prints need for a pin you can push in by hand; `"snug"` is tighter.
- Pins: `peg_d` mm round dowels with chamfered ends, printed standing, 1 mm shorter than the two
  holes. Two to four per cut face, where the face has at least 2 mm of material round the hole and
  away from other cuts; thinner faces get pins down to 3 mm (all pins one size), or none. Holes
  across a vertical cut are teardrops (point up) so they print without support. Glue the pins in.
- `label`: each piece's number is sunk 0.6 mm into one of its cut faces.
- `max_parts`: fail instead of cutting into more pieces.
- Returns the number of pieces.

```python
units("mm")
big = plaque(380, 300, t=12, r=20)
split_for_bed(big, printer="a1")
```

```text
OK [488.91ms] parts=5 insts=13 unit=mm
- big_1 ok size=[190,150,12] at=[181,-75,0] vol=339877.200
- big_2 ok size=[190,150,12] at=[457,-75,0] vol=339876.600
- big_3 ok size=[190,150,12] at=[-120,-75,0] vol=339876.381
- big_4 ok size=[190,150,12] at=[733,-75,0] vol=339876.368
- big_pin ok size=[5,5,11] at=[75,-75,0] vol=212.996
instances: 13 (1 proto: big_pin_copies x13)
diff: +big_1 (vol=339877.200); +big_2 (vol=339876.600); +big_3 (vol=339876.381); +big_4 (vol=339876.368); +big_pin (vol=212.996)
query: split_for_bed: 'big' 380x300x12 mm -> 4 pieces (2x2x1) big_1..big_4 for a1 256x256x256, 14 dowel pins d5x11 (part big_pin; holes 6 deep, 0.25/side clearance), numbered on a cut face; arrange: 18 parts on 4 plates (a1 256x256): plate 1 15 parts 44%, plate 2 1 part 43%, plate 3 1 part 43%, plate 4 1 part 43%
```

Gotchas:

- A part that already fits is left as it is (`nothing cut`).
- More than 64 pieces (or more than `max_parts`) fails: scale the part down or use a bigger printer.
- Faces less than about 10 mm thick get no pins (`faces too thin for pins`); glue them flat.
- The cuts are straight and even; cut by hand with `bisect()` when a seam must sit somewhere
  particular.

### `| print(layer=, infill=, walls=, top=, bottom=, ironing=, support=, brim=, pattern=)`

Per-object slicer settings, written into `.bambu.3mf` for that object only; everything you leave
out comes from the process preset in your slicer. The pipe form sets them on the part it is
assigned to; the statement `print(part_or_group, layer=0.12, ...)` sets them on a part, or on
every part of a group. Settings of the parts of one group are merged into their object.

| Setting | Meaning | Bambu Studio / OrcaSlicer key | PrusaSlicer key |
| --- | --- | --- | --- |
| `layer=0.12` | Layer height, mm (0.04 to 0.6) | `layer_height` | `layer_height` |
| `infill=15` | Sparse infill, percent | `sparse_infill_density` | `fill_density` |
| `pattern="gyroid"` | Infill pattern: `grid`, `gyroid`, `cubic`, `adaptivecubic`, `honeycomb`, `3dhoneycomb`, `line`, `triangles`, `concentric`, `lightning` | `sparse_infill_pattern` | `fill_pattern` |
| `walls=3` | Wall loops | `wall_loops` | `perimeters` |
| `top=5`, `bottom=4` | Top and bottom shell layers | `top_shell_layers`, `bottom_shell_layers` | `top_solid_layers`, `bottom_solid_layers` |
| `ironing=true` | Iron the top surfaces | `ironing_type` (`top` or `no ironing`) | `ironing` |
| `support=true` | Supports on or off | `enable_support` | `support_material` |
| `brim=5` | Outer brim width, mm; `0` = no brim | `brim_type`, `brim_width` | `brim_width` |

```python
units("mm")
box1, lid = lidbox(70, 50, 30)
lid = lid | print(layer=0.12, ironing=true)
box1 = box1 | print(infill=10, walls=2)
arrange()
```

Checked with OrcaSlicer 2.4: a `layer=0.12` object slices at 0.12 mm beside one at the preset's
0.2 mm, `ironing=true` adds an ironing pass to that object only, and `infill=60, walls=5, top=6` on
one of two equal 40 mm boxes raised the plate from 23.2 g to 39.2 g.

Gotchas:

- A plate with a prime tower must have one layer height: Bambu Studio and OrcaSlicer refuse
  `The prime tower requires that all objects have the same layer heights`. `arrange()` puts such
  objects on plates of their own.
- An unknown setting or a value out of range is an error that names it.
- Only `.bambu.3mf` carries the settings.

## Mesh repair

### `| repair(tol=, holes=true, max_hole=500, min_part=0)`

Pipe step for imported or hand-built meshes. In order, it:

1. welds vertices closer than `tol` (default: one millionth of the bounding-box diagonal),
2. drops degenerate and duplicated faces (both copies when they face opposite ways, which is a
   zero-thickness double wall),
3. orients every shell consistently and outward,
4. fills holes of up to `max_hole` boundary edges (planar ear clipping, with a fan as fallback)
   when `holes=true`,
5. drops loose shells whose volume is below `min_part` times the largest shell (0 keeps all).

It prints a `WARN: repair: ...` line saying what it changed.

Keywords: `tol, holes, max_hole, min_part`. No positional arguments.

Returns: the repaired mesh.

```python
units("mm")
fixed = polyhedron([(0,0,0),(10,0,0),(0,10,0),(0,0,10)], [(0,1,2),(0,1,3),(1,2,3)]) | repair()
```

```text
OK [0.25ms] parts=1 unit=mm
- fixed ok size=[10,10,10] at=[0,0,0] vol=166.667
diff: +fixed (vol=166.667)
WARN: repair: welded 0 verts, removed 0 bad faces, flipped 0 faces, filled 1 holes
```

Gotchas:

- `repair()` does not fix self-intersections. For those, use `| remesh()`.
- Holes larger than `max_hole` edges are left open and reported as `(N too large, left open)`.
- `min_part` is a share of the largest shell, not a volume: `min_part=0.01` drops shells smaller
  than 1% of the main body.

A step-by-step guide is in [How to print and share](../how-to/print-and-share.md#fix-a-broken-stl-with-repair).

## Edges

### `| fillet(edges, r)` and `| chamfer(edges, w)`

Names for `bevel` that models reach for first. `fillet` gives a rounded edge with the number of
segments picked from the radius (about one segment per 0.35 mm, at least 3); `chamfer` gives one
flat face. Pass `segs=` to choose the segment count yourself.

`edges` is a selector: `vertical`, `top_rim`, `bottom_rim`, `outer_rim`, `sharp` or `all`.

Without a selector, `fillet(r)` and `chamfer(w)` work on every edge, the way CadQuery does. For
`fillet(r)`: a box gets every edge rounded; a cylinder or an extruded outline (`star`, `plaque`,
`extrude2d`) gets its vertical edges and both rims rounded. A hollow part (`tray`, `pot`,
`lidbox`, a cut-out box, a tube) gets its top rim and bottom edge rounded.

On a thin wall `top_rim` rounds both edges of the wall (outside and inside), each up to half the
wall, so `tray(60, 40, 20) | fillet(top_rim, 1)` gives a full bullnose on the 2 mm wall. A larger
radius is clamped to that with a `WARN: ... clamped to 0.99 ...` line. Walls that lean (a pot's
lip, up to about 37 degrees) are followed. A rim also stops at 0.9 of the height to the next
ledge, such as the floor of a tray for `bottom_rim`.

`shape=` (default `0.5`, the round quarter circle) bends the profile: lower values pull it in
towards a straight chamfer, higher values push it out towards a square corner with flat ends (a
squircle, for a softer look on a box). It must lie strictly between 0 and 1. The shape is drawn
on `vertical`, `top_rim`, `bottom_rim` and `outer_rim` edges, the rims of hollow parts included;
other selectors keep the round profile and say so in a `WARN:` line, and so does `fillet(r)`
without a selector on a box. `bevel(edges, w, segs=, shape=)` takes the same keyword; `chamfer`
has no profile to shape.

```python
units("mm")
soft = box(30, 30, 10) | fillet(vertical, 5, segs=12, shape=0.3)
round = box(30, 30, 10) | fillet(vertical, 5, segs=12) | move(40, 0, 0)
squircle = box(30, 30, 10) | fillet(vertical, 5, segs=12, shape=0.8) | move(80, 0, 0)
lip = tray(60, 40, 15) | fillet(top_rim, 1, shape=0.7) | move(0, 50, 0)
```

```text
OK [8.90ms] parts=4 unit=mm
- lip ok size=[60,40,15] at=[-30,30,0] vol=9583.307
- round ok size=[30,30,10] at=[25,-15,-5] vol=8783.157
- soft ok size=[30,30,10] at=[-15,-15,-5] vol=8567.912
- squircle ok size=[30,30,10] at=[65,-15,-5] vol=8962.950
diff: +lip (vol=9583.307); +round (vol=8783.157); +soft (vol=8567.912); +squircle (vol=8962.950)
```

Keywords: `edges, r` (aliases `radius`, `w`, `width`), `segs` (alias `segments`), `shape`
(`fillet` only). Positional: `edges, r, segs`.

Returns: the modified mesh.

```python
units("mm")
a = box(20, 20, 10) | fillet(vertical, 2)
b = box(20, 20, 10) | chamfer(top_rim, 1.5) | move(30, 0, 0)
c = box(20, 20, 10) | fillet(2) | move(60, 0, 0)
d = box(20, 20, 10) | chamfer(1) | move(90, 0, 0)
coin = cyl(14, 3, z0=0, segs=96) | fillet(top_rim, 0.8) | move(0, 40, 0)
puck = cyl(10, 5, z0=0) | fillet(1) | move(40, 40, 0)
```

```text
OK [14.10ms] parts=6 unit=mm
- a ok size=[20,20,10] at=[-10,-10,-5] vol=3964.233
- b ok size=[20,20,10] at=[20,-10,-5] vol=3914.500
- c ok size=[20,20,10] at=[50,-10,-5] vol=3831.622
- coin ok size=[28,28,3] at=[-14,26,0] vol=1832.062
- d ok size=[20,20,10] at=[80,-10,-5] vol=3905.333
- puck ok size=[20,20,5] at=[30,30,0] vol=1530.126
diff: +a (vol=3964.233); +b (vol=3914.500); +c (vol=3831.622); +coin (vol=1832.062); +d (vol=3905.333); +puck (vol=1530.126)
```

Gotchas:

- Bevel takes up to 32 segments on `vertical`, `top_rim`, `bottom_rim` and `outer_rim`, and up
  to 8 on other selectors. A larger `segs=` is clamped with a warning such as
  `WARN: bevel: segs=12 clamped to 8 (supported range 1..=8)`; the part is still built. The
  automatic count of `fillet` is at most 8, so pass `segs=` for a smoother large rounding.
- On other shapes, where neither every edge nor the rims can be rounded, the part is left
  unchanged with a `WARN:` line that says what to use instead.
- A selector that finds no sharp edge, such as `fillet(vertical, 2)` on a `tray` whose corners
  are already rounded by `r`, leaves the part unchanged with a warning
  (`this part has no sharp vertical edges`). Make the corners rounder with the shape's own `r=`.
- `tray(60, 40, 20) | fillet(2)` warns twice: the top rim is clamped to 0.99 (half the wall) and
  the bottom edge to 1.8 (0.9 of the 2 mm floor).

## Smooth circles

### `chord_tol(d)`

A statement that sets how far the flat facets of a round part may sit inside its true circle, in
model units. Every `cyl`, `cone`, `sphere`, `torus`, `pipe` and `revolve` made after it gets as
many segments as that needs (for a circle of radius `r`, the gap in the middle of each side is
`r * (1 - cos(180 / segs))`), from the `segs=` you gave up to 1024. `chord_tol(0)` turns it off.
Without it, `segs=` is used as given, within each call's usual limit.

- The run measures every cylinder wall and bore of every part against the budget. The JSON
  observation lists them as `chord_features` (`part`, `kind` `"shaft"` or `"bore"`, `radius`,
  `target_tol`, `achieved_dev`, `met`).
- A part that misses it, such as one made before the `chord_tol()` line, gets a `WARN:` line, and
  a strict run (the CLI default) fails with `ERR` and exit code 3.
- A circle that needs more than 1024 segments is built with 1024 and a warning that gives the
  deviation it reaches.

```python
units("mm")
chord_tol(0.02)
disc = cyl(40, 4, z0=0)
plate = box(60, 60, 4, z0=0) | cut(cyl(4, 10)) | move(100, 0, 0)
```

```text
OK [1.86ms] parts=2 unit=mm
- disc ok size=[80,80,4] at=[-40,-40,0] vol=20092.966
- plate ok size=[60,60,4] at=[70,-30,0] vol=14200.228 g=1
diff: +disc (vol=20092.966); +plate (vol=14200.228)
```

With `--json`, the first entry of `chord_features` is
`{"part": "disc", "kind": "shaft", "radius": 40.0, "target_tol": 0.02, "achieved_dev": 0.0197..., "met": true}`.

## Surface texture

### `| displace(pattern_or_image, depth=0.5, map=cyl, where=sides, repeat=(12, 6), edge=, invert=false)`

Embosses a repeating pattern or a picture into the surface, without any UV work. The mesh is
split evenly (shared midpoints, so no cracks) until its edges are shorter than `edge`, then the
selected vertices move along their smoothed normal by `depth * brightness`. Only vertices move,
so a watertight solid stays watertight.

- Pattern: `"knurl"`, `"weave"`, `"ribs"`, `"dots"` or `"brick"` (built-in and seamless), or a
  picture file (`.png`, `.pgm`, `.ppm`). A name that contains a dot is treated as a file.
  Keyword forms: `pattern="weave"` or `image="tile.png"`.
- `depth`: height of the brightest part of the pattern. Negative values press the pattern in.
- `map`: how the pattern wraps. Write it bare (`map=xy`) or quoted (`map="xy"`).
  - `cyl` (default): around the Z axis, `u` = angle, `v` = height. For pots, cups, knobs.
  - `xy`: straight down over the footprint. For flat tops (coasters, plaques, lids).
  - `box`: each face uses the axis it faces most. For boxes.
- `where`: which faces move, bare or quoted. `sides` (faces steeper than about 45 degrees),
  `top`, `bottom` or `all`. The default is `top` with `map=xy` and `sides` otherwise. A vertex
  moves only when every face around it is selected, so rims and creases stay crisp.
- `repeat`: tiles across `(u, v)`. A single number repeats the same in both directions.
- `edge`: target edge length after refinement. By default the longest side divided by 150, or
  `0.75 * |depth|` if that is larger.
- `invert=true`: swap high and low.

Keywords: `image, pattern, depth, map, where, repeat, edge, invert`. Positional:
`pattern_or_image, depth`.

Returns: the textured mesh.

```python
units("mm")
knob = cyl(12, 15, z0=0) | displace("knurl", depth=0.6, repeat=(24, 6))
basket = pot(60, 70, belly=0.5, wall=2.4) | displace("weave", depth=0.8, repeat=(18, 8)) | move(80, 0, 0)
vase = pot(70, 50, neck=30) | displace("ribs", depth=0.7, repeat=(24, 1)) | move(160, 0, 0)
cup = cyl(20, 30, z0=0) | displace("dots", depth=0.5, repeat=(20, 8)) | move(0, 80, 0)
planter = cyl(25, 40, z0=0) | displace("brick", depth=0.6, repeat=(10, 8)) | move(80, 80, 0)
```

```text
OK [15669.88ms] parts=5 unit=mm
- basket ok size=[71.21,71.21,60] at=[44.39,-35.61,0] vol=36081.440
- cup ok size=[40.48,40.48,30] at=[-20.24,59.76,0] vol=38019.992
- knob ok size=[25.12,25.12,15] at=[-12.56,-12.56,0] vol=6965.406
- planter ok size=[51.18,51.18,40] at=[54.41,54.41,0] vol=80602.120
- vase ok size=[51.39,51.39,70] at=[134.3,-25.69,0] vol=22384.335
diff: +basket (vol=36081.440); +cup (vol=38019.992); +knob (vol=6965.406); +planter (vol=80602.120); +vase (vol=22384.335)
```

Flat tops, pressed-in patterns, box mapping and a picture:

```python
units("mm")
plate = box(30, 30, 3, z0=0) | displace("dots", depth=0.4, map=xy, repeat=(6, 6))
coaster = cyl(45, 4, z0=0, segs=96) | displace("dots", depth=0.6, map=xy, repeat=12) | move(0, -80, 0)
grooves = cyl(20, 30, z0=0) | displace("ribs", depth=-0.6, repeat=(24, 1)) | move(0, 60, 0)
cube = box(30, 30, 30, z0=0) | displace("brick", depth=0.6, map=box, repeat=(3, 3)) | move(60, 0, 0)
lid = box(30, 30, 5, z0=0) | displace("dots", depth=-0.5, map=xy, repeat=6) | move(120, 0, 0)
logo = cyl(20, 30, z0=0) | displace("badge.png", depth=0.8, repeat=(6, 2)) | move(60, 60, 0)
```

```text
OK [20421.15ms] parts=6 unit=mm
- coaster ok size=[90,90,4.6] at=[-45,-125,0] vol=26582.686
- cube ok size=[31.2,31.2,30] at=[44.4,-15.6,0] vol=28678.444
- grooves ok size=[40,40,30] at=[-20,40,0] vol=36367.664
- lid ok size=[30,30,5] at=[105,-15,0] vol=4363.915
- logo ok size=[40.25,41.59,30] at=[39.88,39.21,0] vol=38357.817
- plate ok size=[30,30,3.4] at=[-15,-15,0] vol=2808.868
diff: +coaster (vol=26582.686); +cube (vol=28678.444); +grooves (vol=36367.664); +lid (vol=4363.915); +logo (vol=38357.817); +plate (vol=2808.868)
```

Here `badge.png` is any grey picture (bright = raised). Notice that `plate` rises from 3 to
3.4 mm (the dots stand up from the top face), `grooves` keeps its 40 mm diameter (the ribs are
pressed in), and `cube` grows to 31.2 mm (the bricks stand out).

Gotchas:

- The texture never pushes a vertex below the part's original bottom, so the part keeps standing
  flat on the bed. A bottom texture therefore needs a negative `depth` (pressed in); with a
  positive depth it is clipped flat and nothing changes.
- Side textures stay under the original top, so rims stay level. A top texture (`map=xy`) may
  rise above it by up to `depth`.
- On a hollow pot, `map="cyl"` with `where="sides"` textures the outside only; the inner wall is
  left smooth.
- Textures fade out where the surface turns sharply (for example the neck of a pot) so
  neighbouring bumps cannot fold into each other.
- Refinement is limited by the face budget (`--max-faces`, default 200000). A large part may stop
  refining before it reaches `edge`, which makes the pattern coarser. Raise `--max-faces` or
  lower `repeat`.
- Some combinations fold the surface and are rejected under `--strict` as self-intersecting, for
  example `where=all` with `map=box` on a box. Texture the sides and the top in separate steps or
  parts instead, and keep `depth` small compared with the pattern size.
- Texturing takes noticeably longer than other steps because of the refinement: in our runs about
  2 seconds for a 40 mm cup and 3 seconds for a 30 mm flat top.

## Language additions

These make one parametric script cover several variants.

| Feature | Example | Notes |
| --- | --- | --- |
| Conditional expression | `W = 80 if SIZE == "large" else 60` | Lazy: only the chosen branch is built. Chains: `a if c1 else b if c2 else c`. `else` is required. |
| Comparisons | `<  >  <=  >=  ==  !=` | Work on numbers and strings; a bare `x`, `y` or `z` compares as its name (`ax == "z"`). Chains read as in Python: `0 <= i < n` is `0 <= i and i < n`. |
| Logic | `and`, `or`, `not` | `true` and `false` are literals. Short-circuit: in `x != 0 and 10 / x > 2` the right side is not evaluated when `x` is 0. |
| Comprehension filter | `[i for i in range(10) if i % 3 != 0]` | One or more `if cond` after a `for ... in ...` clause; an item is kept only when all are true, and the body is not built for the others. A conditional list to walk needs brackets: `for x in (a if c else b)`. |
| List join | `[10, 20] + [30]` | `+` on two lists makes one list. |
| String join | `"Size " + SIZE`, `"tile_" + i` | `+` with a string on either side joins strings and numbers, left to right: `"tile_" + 3` is `"tile_3"`, `1 + 2 + "x"` is `"3x"`. Put arithmetic in parentheses: `"tile_" + (i + 1)`. |
| Indexing | `xs[0]`, `xs[-1]`, `"abc"[0]` | Negative counts from the end. Out of range is an error. A string gives one character. |
| Slicing | `xs[1:]`, `xs[:-1]`, `xs[::2]`, `xs[::-1]` | As in Python: up to but not including the end bound; out-of-range bounds are clipped. Works on strings too. |
| List equality | `xs == [0, 0]` | `==` and `!=` compare lists item by item; `<` and `>` on lists are an error. |
| Function value | `uv(fn=(p, n) -> (p[0], p[2]))`, `vcolor(fn=shade)` | For `fn=` only: called once per face corner with its position and normal. See [Function values](language-and-formats.md#function-values). |
| Destructuring | `a, b = [x, y]` | The counts must match. Recipes that return pairs use this. |
| `len(xs)` | `len([1, 2, 3])`, `len("abc")` | Lists and strings. |
| `sum(xs)` | `sum([10, 20, 30])` | Lists of numbers. |
| String escapes | `"Line 1\nLine 2"` | `\n \t \\ \" \'`. Other backslashes are kept, so `"D:\art\logo.svg"` works. |

```python
units("mm")
W = 70
SIZE = "small"
BIG = W >= 60 and SIZE != "small"
H = 30 if BIG else 20
FITS = ["press", "slip"]
KIND = FITS[-1]
x, y = [W / 2, 0]
LAYOUT = [10, 20] + [30]
tag = plaque(W, 26, border=2 if not BIG else 3) | move(x, y, 0)
label = text3d("Size " + SIZE, height=6, depth=1) | move(x, y, 3.39)
box_w = sum(LAYOUT) + len(FITS)
base, lid = lidbox(box_w, 40, H, fit=KIND)
```

```text
OK [17.71ms] parts=4 unit=mm
- base ok size=[62,40,20] at=[-31,-20,0] vol=11798.118
- label ok size=[38.88,6.08,1] at=[15.76,-3.04,3.39] vol=80.837 g=2
- lid ok size=[62,40,6] at=[37,-20,0] vol=6345.124
- tag ok size=[70,26,3.4] at=[0,-13,0] vol=4709.995
diff: +base (vol=11798.118); +label (vol=80.837); +lid (vol=6345.124); +tag (vol=4709.995)
```

Gotchas:

- A list of meshes is not a part by itself. `tiles = [box(...) for i in range(4)]` creates no
  part (a `WARN` says so; `_tiles` is a quiet helper); pipe it (`[...] | flat()`) or wrap it
  (`union([...])`) to make one.
- `a if cond` without `else` is an error: `expected 'else' after 'if' condition`.
- There are no `if` blocks: `if x > 0:` is an error that points to `a if cond else b` and to filters.
- `a, b = [box(1,1,1)]` is an error: `2 names but the right side has 1 values`.

## Checks that catch silent mistakes

These used to produce a wrong part without a word. They are now errors that stop the script
(exit code 1) and say what to change.

| Mistake | Error |
| --- | --- |
| A pipe written as its own statement after parts exist, so its result would be thrown away: `plate \| cut(cyl(3, 10))` | `standalone mesh expression would be discarded because the scene already has parts; prefix the statement with 'plate = ' (e.g. 'plate = plate \| cut(...)'); fix: plate = plate \| cut(cyl(3, 10))` |
| `extrude()` by zero: `box(10, 10, 10) \| extrude(top, 0)` | `\| extrude(): extrude: distance must be non-zero (got 0)` |
| A torus whose tube is as thick as its ring: `torus(5, 5)` | `torus(): torus minor radius (r=5) must be less than the major radius (R=5)` |
| `shell()` with a wall thicker than the part at its narrowest point, such as the tip of a cone | `\| shell(): solidify thickness (0.28) turns the inner wall inside out where the part is thinner than the wall; reduce thickness` (or `... produces a self-intersecting shell; reduce thickness`) |

A statement that is only a value, such as `clearance(a, b)` or `section(part, z)`, is still a
query and is fine. A pipe as the first statement of an empty scene still creates a part, named
`result`.

The `shell()` example: `a = cone(0.16, 0.72, 1.90) | shell(0.28)` gives the inside-out message.
The same shape ten times bigger in millimetres, `cone(1.6, 7.2, 19) | shell(2.8)`, gives the
self-intersecting message. Either way, make the wall thinner or the narrow end wider.

## Related pages

- [Tutorial: Maker quickstart](../tutorials/maker-quickstart.md)
- [How to print and share (Bambu Studio, viewer, studio renders, repair)](../how-to/print-and-share.md)
- [Reference: CLI](cli.md)
- [Reference: Language, units, and formats](language-and-formats.md)
