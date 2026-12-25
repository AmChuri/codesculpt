# How to make a customizable model

Use this guide to turn the numbers and words of a CodeSculpt script into settings that other
people can change: on the command line, through an AI agent, in the playground, or with sliders in
one offline `.html` page that you can send to anyone.

All commands use the native `codesculpt` binary. Scripts are in millimetres (`units("mm")`).

## Declare the settings with `param()`

`param()` takes a name and a default value and returns the value to use. Put it where the number
or text was:

```python
units("mm")
# a name tag with a magnet pocket
W = param("width", 70, min=40, max=140, step=1, label="Width (mm)", group="Size")
T = param("thick", 3, min=2, max=6, step=0.5, label="Thickness (mm)", group="Size")
NAME = param("name", "Hello", label="Name")
MAGNET = param("magnet", true, label="Magnet pocket")
EDGE = param("edge", "border", choices=["border", "plain"], label="Edge")
tag = plaque(W, 26, t=T, border=2 if EDGE == "border" else 0)
  | color(0.93, 0.9, 0.82) | group("tag")
tag = tag | cut(cyl(7.5 + fit("magnet"), 1.2, z0=-0.01)) if MAGNET else tag
name = text3d(NAME, height=10, depth=1.2) | move(0, 0, T - 0.01)
  | color(0.83, 0.64, 0.22) | group("tag")
```

The type of the default sets the control:

| Default | Control | Example |
| --- | --- | --- |
| A number with `min=` and `max=` | slider and number box | `param("width", 70, min=40, max=140, step=1)` |
| A number without a range | number box | `param("count", 3)` |
| A number or string with `choices=` | list | `param("edge", "border", choices=["border", "plain"])` |
| `true` or `false` | checkbox | `param("magnet", true)` |
| A string | text field | `param("name", "Hello")` |

`label=` is the text next to the control (the name when it is left out), and `group=` puts
controls under a heading. Names use letters, digits and `_`; they appear in commands and links, so
keep them short and clear.

Run the script as usual. The output ends with one line that lists the settings:

```bash
codesculpt eval --strict --terse --scene tag.sculpt
```

```text
...
params: width=70 [40..140], thick=3 [2..6], name="Hello", magnet=true, edge=border {border,plain}
```

## Change the settings from the command line

Give `--set NAME=VALUE` for each setting to change. The other settings keep their defaults:

```bash
codesculpt eval --strict --terse --scene --set width=90 --set name=BEN --out ben.bambu.3mf tag.sculpt
```

- A number outside `min..max` is clamped, and the output says so:
  `WARN: param width=200 clamped to 140 (range 40..140)`.
- A value that is not one of the choices gives the default and a `WARN`.
- A value that is not a number for a number setting (`--set width=wide`) is an error.
- A name the script does not have gives a `WARN` with the closest name, for example
  `param 'widht' is not in this script (did you mean 'width'?), so its value was ignored`.

`--json` lists the settings in a `params` array, with the value used, the default (when the value
differs from it) and the range, choices, label and group.

## Change the settings through an AI agent (MCP)

Both MCP servers (native `codesculpt-mcp` and the npm `codesculpt-mcp`) take the values in the
`params` argument of `eval`. They hold for that call only:

```json
{ "code": "...the script...", "scene": true, "params": { "width": 90, "name": "BEN" }, "out": ["ben.bambu.3mf"] }
```

An agent can read the settings and their ranges from the `params:` line of any result, so it can
make several sizes of one model without editing the script.

## Share a page with sliders

Write an `.html` file from a script that has `param()`, with the npm package:

```bash
npx codesculpt eval --strict --terse --scene --out tag.html tag.sculpt
```

The native `codesculpt` writes such pages only when built with `--features customizer`
(`cargo build --release -p codesculpt-cli --features customizer`); a default build writes the plain
viewer and a `NOTE:`.

The page is the usual 3D viewer with a **Customize** panel. Each change runs the script again
inside the page, so the model updates within a moment. The panel also has:

- **STL**, **3MF** and **Bambu** downloads of the model with the current values, named like
  `tag-width-90-name-BEN.stl`.
- **Copy link**: a link to the page with the current values in it, such as
  `tag.html#p.width=90&p.name=BEN`. It works wherever the page is: a file on a USB stick, an
  e-mail attachment or a web server.
- **Reset**: back to the values the page opened with.

The page carries the CodeSculpt engine (WebAssembly), so it needs no server and sends nothing
anywhere. This makes the page about 1.7 MB. A script without `param()` gets the plain viewer page
(a few hundred KB), exactly as before.

A script that reads files (`load()`, `outline()`, `heightmap()`, `trace()`, a `.ttf` font, a
picture in `displace()`) cannot run again in the page, because the page does not carry those files.
The native CLI prints a `NOTE:` when you write such a page. Keep the settings of such a model to the
command line or MCP.

## Use the playground

Paste the script into the [playground](https://amchuri.github.io/codesculpt/playground.html). It
shows the same controls over the 3D view. **Share** makes a link that carries the script and the
values you set, and the `.html` download is a customizer page like the one above. The
**Customizable** examples in the picker (key holder, box with lid, pen cup, screw tray) and the
knurled knob show the controls.

## Tips

- Give every number setting a `min` and `max` that still make a good print. Try both ends:
  `--set width=40` and `--set width=140`, with `--print`.
- Work out the other sizes from the settings instead of making a setting for each one, for
  example `r = W / 10`.
- Keep text settings short, and check long text at the largest font size.
