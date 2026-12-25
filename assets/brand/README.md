# CodeSculpt brand kit

One set of colours, fonts and logos for the README banner, the HTML viewer (`--out x.html`,
`codesculpt view`) and the docs site. The idea: a maker's workbench. Filament colours on a
near-black print bed in dark mode, on warm paper in light mode, and a logo made of printed layers.

| File | What it is |
| --- | --- |
| [`tokens.css`](tokens.css) | All design tokens as CSS variables (`--cs-*`), light and dark, plus the `@font-face` rules |
| [`fonts/`](fonts/) | Space Grotesk, Inter, JetBrains Mono (WOFF2, Latin), licence in [`fonts/OFL.txt`](fonts/OFL.txt) |
| [`logo/`](logo/) | `mark.svg`, `icon.svg` (mark on a dark tile, for favicons and avatars), `wordmark-dark.svg` (for dark backgrounds), `wordmark-light.svg` (for light backgrounds) |
| [`banner.html`](banner.html) | Source of the README banners and the social card |
| [`banner.data.js`](banner.data.js) | The numbers, script, output lines and badges on the banner, written by `build.py` |
| [`renders/`](renders/) | The six banner parts as `.sculpt` scripts, and `checks.json` (their real check and slicer output) |
| [`build.py`](build.py) | Rebuilds checks, renders, data and the three PNGs |
| [`make_logo.py`](make_logo.py) | Draws the logo SVGs (text turned into paths, no font needed to show them) |
| [`make_viewer_fonts.py`](make_viewer_fonts.py) | Embeds font subsets in the viewer template |
| [`demo.html`](demo.html), [`make_demo.py`](make_demo.py), [`demo/`](demo/) | Source of the README demo GIF (`../demo.gif`), the launch MP4 and the Product Hunt stills |

## Colour

Filament palette: the same in both themes. Use it for fills, bars, dots and accents, not for body
text.

| Token | Hex | Filament | Use |
| --- | --- | --- | --- |
| `--cs-orange` | `#FF6A13` | PLA orange | Brand colour, primary actions, the logo (with gold) |
| `--cs-gold` | `#F2B630` | Silk gold | Second accent, logo gradient end |
| `--cs-teal` | `#12A8A2` | Teal PLA | Third accent, "code" highlights |
| `--cs-magenta` | `#E5197E` | Magenta PLA | Fourth accent, comparisons |
| `--cs-sky` | `#3D9DF2` | Sky PETG | Fifth accent |

Theme tokens: pick these for surfaces and text, never raw hex.

| Token | Light (paper) | Dark (print bed) | Use |
| --- | --- | --- | --- |
| `--cs-bg` | `#F6F1E7` | `#0E0F12` | Page |
| `--cs-bg-raised` | `#FFFCF6` | `#15171C` | Cards, panels |
| `--cs-bg-sunken` | `#EFE8DA` | `#0A0B0D` | Code blocks, terminals, wells |
| `--cs-bg-hover` | `#EDE4D3` | `#1E2129` | Hover rows, neutral badges |
| `--cs-line` / `--cs-line-strong` | `#E2D8C6` / `#CDBFA8` | `#262A33` / `#383D49` | Borders, dividers |
| `--cs-ink` | `#1A1814` | `#F5EFE6` | Text |
| `--cs-ink-2` | `#4A453C` | `#C3BCB0` | Secondary text |
| `--cs-ink-3` | `#756E61` | `#8E887D` | Captions, labels |
| `--cs-accent` | `#E85A0C` | `#FF6A13` | Orange fills (buttons, active toggles) |
| `--cs-accent-ink` | `#B84300` | `#FF8A47` | Orange text and links (4.5:1 or better on `--cs-bg`) |
| `--cs-on-accent` | `#FFFFFF` | `#170A02` | Text on an accent fill |
| `--cs-ok` / `--cs-warn` / `--cs-err` | `#17824A` / `#A86200` / `#C42B2B` | `#3CCB7F` / `#F2B630` / `#FF6B6B` | Check results; `-bg` variants for badge fills |
| `--cs-render-bg` | `#E0E0E1` | `#1A1B1E` | Behind a `.studio.png` (light studio, or `--bg dark`) |
| `--cs-viewer-bg`, `--cs-viewer-grid` | | | 3D viewport and its grid |
| `--cs-syn-*` | | | Code colours: `fn` calls, `str`, `num`, `pipe` (`\|` and `=`), `name`, `kw`, `com`, `prompt` |

Also: `--cs-shadow`, `--cs-glass` (frosted panels), `--cs-layer-lines` (a faint print-layer
texture for large backgrounds), `--cs-brand-gradient` (orange to gold, the logo's gradient).

Theme switching: the tokens follow `prefers-color-scheme`; `<html data-theme="dark">` or
`data-theme="light"` forces one. Pages that offer a toggle should set `data-theme`.

## Type

| Token | Family | Weights shipped | Use |
| --- | --- | --- | --- |
| `--cs-font-display` | Space Grotesk | 500, 700 | Headings, numbers in stat tiles, the wordmark |
| `--cs-font-body` | Inter | 400, 500, 600, 700 | Text and UI |
| `--cs-font-mono` | JetBrains Mono | 400, 500, 700 | Code, CLI output, file names, badges |

All three are SIL Open Font License 1.1 (Latin subsets from the `@fontsource` 5.1.0 packages); keep
`fonts/OFL.txt` next to them. Scale tokens `--cs-text-xs` (12px) to `--cs-text-3xl` (48px),
headings at `--cs-tracking-display` (-0.02em), small uppercase labels at `--cs-tracking-caps`.
Shipped pages never depend on system-only fonts: the viewer embeds subsets (Inter 400/600,
Space Grotesk 700, JetBrains Mono 500, about 35 KB of base64) and falls back to the system font
only for characters outside them.

## Logo

The mark is a "C" built from five printed layers: rounded extrusion lines stacked like an FDM
print, orange at the top fading to gold. Keep clear space of one layer height around it, do not
recolour the layers, and use `wordmark-dark.svg` on dark backgrounds and `wordmark-light.svg` on
light ones. `icon.svg` is the mark on a near-black tile for favicons and avatars. Regenerate with
`python3 assets/brand/make_logo.py` (needs `fonttools` and `brotli`).

## Using the tokens

```html
<link rel="stylesheet" href="assets/brand/tokens.css">
<style>
  body { background: var(--cs-bg); color: var(--cs-ink); font: 16px/1.5 var(--cs-font-body); }
  h1 { font-family: var(--cs-font-display); letter-spacing: var(--cs-tracking-display); }
  a { color: var(--cs-accent-ink); }
  pre { background: var(--cs-bg-sunken); border: 1px solid var(--cs-line); font-family: var(--cs-font-mono); }
  .card { background: var(--cs-bg-raised); border: 1px solid var(--cs-line); border-radius: var(--cs-radius-lg); box-shadow: var(--cs-shadow); }
</style>
```

`tokens.css` loads the fonts from `fonts/` next to it, so copy the folder as a whole. The viewer
template (`crates/codesculpt-core/src/viewer/template.html`) carries its own copy of the colour
tokens because it must stay one offline file; a unit test fails if that copy drifts from
`tokens.css`.

## Banner and social card

`assets/banner-dark.png` and `assets/banner-light.png` (2400 x 1350) and `assets/social-card.png`
(1280 x 640) are screenshots of `banner.html`. Every number and badge on them comes from a real run:

- the stat tiles and the token bars from the newest `bench/results/three_way_*.json` (maker
  benchmark: CodeSculpt vs Sculta 0.4.6 vs Blender) and `bench/results/csg_vs_sculta_*.json`
  (boolean timings);
- the script panel from `renders/nametag.sculpt` and the output of running the command shown;
- the six cards from `renders/*.sculpt`: path-traced with `--out x.studio.png` (and `--bg dark`),
  `eval --strict --print` for `WT ok` and `PRINT a1/pla ok`, and
  `codesculpt slice --slicer orca` for print time and grams (Bambu A1, 0.20 mm, PLA).

Rebuild everything (about 4 minutes; needs OrcaSlicer and Google Chrome):

```bash
cargo build --release
python3 assets/brand/build.py                 # checks, renders, data, PNGs
python3 assets/brand/build.py --skip-renders  # keep the renders
python3 assets/brand/build.py --only shots    # after editing banner.html
```

The renders (`renders/*.studio.png`) are build output and not committed. Open
`banner.html?theme=dark`, `?theme=light` or `?theme=dark&layout=card` to preview; add `&debug=1`
to list any box whose text overflows (read with Chrome's `--dump-dom`).

To use the social card as the repository's link preview: GitHub repository, Settings, General,
Social preview, Edit, upload `assets/social-card.png`.

## Demo GIF and launch video

One story: your AI agent designs the part over MCP, checks it, and hands you a sliced,
multi-colour print file. `assets/demo.gif` (960 x 540, 15 fps, 18.4 s, loops) sits under the README
banner; its loop starts at the end of the first scene, so its first frame shows the whole MCP turn.
The same story, a little slower, is an MP4 for X, Hacker News and Product Hunt (28.6 s, opening and
ending on the logo card) in three files: 1080p and 720p (H.264, no audio) and an X upload (1080p,
H.264 High 4.2, at most 12 Mbit/s, a silent AAC track). A short GIF (800 x 450, 13.6 s: the MCP turn
and the slice) suits the npm page and posts. Four Product Hunt stills (1270 x 760), a 240 x 240
thumbnail, and `SHOTLIST.md`, which lists every shot with the exact command or JSON-RPC message
behind it and its real output. All of it is built by [`make_demo.py`](make_demo.py), which shoots
[`demo.html`](demo.html) in headless Chrome one frame at a time.

1. **design, over MCP** ([`demo/tag.sculpt`](demo/tag.sculpt)): a chat request ("a two-colour key
   tag that says ADA, ready to print on my A1"), the tool call the agent makes (codesculpt-mcp's
   `eval` tool with the script as `code`, `scene: true`, `print: "a1"`, `out: ["tag.bambu.3mf"]`),
   the tool result, and the key tag's studio render turning.
2. **check** ([`demo/knob.sculpt`](demo/knob.sculpt), a knurled knob with a `fit("snug")` D-shaft
   hole): the script typed out, `codesculpt eval --terse --print knob.sculpt`, its output with the
   `PRINT a1/pla` printability line, the knob turning.
3. **slice**: `codesculpt slice tag.bambu.3mf --slicer orca --out tag.gcode.3mf` on the file the
   MCP call wrote in scene 1: its output (print time, grams per filament slot, colour changes), the
   G-code toolpaths drawn layer by layer from the sliced file, and the same numbers as tiles.
4. **end card**: the logo, the pitch, the benchmark numbers (the token, speed and size factors
   against Blender bpy with the measured pairs, for example 505 vs 7,158 script tokens, read from
   the newest `bench/results/three_way_*.json` with the banner's own code in `build.py`), the install line, the MCP setup line
   (`claude mcp add codesculpt -- codesculpt-mcp --terse`, as `install.sh` prints it) and the links.
   The install lines are the native ones (`install.sh`, Homebrew): they install `codesculpt-mcp`,
   and the npm build's MCP server and CLI have no print check or `slice` in 0.7.0.

Where the text on screen comes from:

- The tool call shows the arguments sent; the tool result is the text of the real `tools/call`
  reply. `make_demo.py` starts `codesculpt-mcp --terse` (the server the setup line adds) in a scratch
  folder and talks to it over stdio JSON-RPC 2.0 the way an MCP client does: `initialize`,
  `notifications/initialized`, `tools/list` (it stops if the `eval` tool lacks an argument the scene
  uses), `tools/call`. `isError` in the result header is the reply's own field.
- The check and slice output is the real output of the command shown, run in a scratch folder.
  The slice runs on the `.bambu.3mf` the median MCP run wrote; its slot colours and the parts on each
  slot are read from that file. Nothing is edited: part lines are cut at ` at=` (marked `…`), the
  scratch folder in the slicer's output path is shown as `…/`, and long lines wrap.
- The `OK [.. ms]` time depends on what else the machine is doing, so the checks run after the
  renders and first wait for a quiet machine: a 1-minute load average under 4 (`--max-load`), polled
  every 2 minutes for up to 2 hours (`--max-wait`), after which they measure anyway and say so. Each
  MCP session and each check command runs five times and the screen shows the whole output of the
  median run. Token counts are exact `o200k_base` counts of the script. Everything is saved in
  [`demo/checks.json`](demo/checks.json): the server and protocol versions, the tool list, the
  request (with the script as `<tag.sculpt>`), all five times, the load averages and the slice.
- The turning model is a studio render per frame (`--out x.studio.png`) of the same script with
  one turntable line per part appended: `part = part | move(-cx, -cy, 0) | rot(0, 0, a)`. The
  studio camera frames each render on its own, so `make_demo.py` works out, from the part's
  vertices and the camera rule in `studio.rs`, the scale and shift that hold the camera still.
  The renders use the dark studio backdrop (`--bg dark`), and `demo.html` fills the card around
  the photo with the same greys, so the model sits on the dark page with no light card.
- The Product Hunt stills: `1-hook.png` (the design scene, finished, with a high-sample still of the
  tag), `2-gallery.png` (renders from [`../gallery/`](../gallery/), line counts from
  `examples/gallery/gallery.json`; set `CODESCULPT_GALLERY_ROOT` to read both from another
  checkout), `3-multicolour.png` (the MCP call and result, the tag, its two filament slots with the
  sliced grams), `4-slice.png` (the slice scene, finished) and `thumbnail.png` (the mark).

Rebuild (renders take 10 to 20 minutes; needs node 22+, Google Chrome, OrcaSlicer, ffmpeg or the
`imageio-ffmpeg` package, and `tiktoken`). Use released binaries, so the video shows what people
install (`CODESCULPT_MCP_BIN` if `codesculpt-mcp` is not next to `codesculpt`):

```bash
CODESCULPT_BIN=/path/to/codesculpt python3 assets/brand/make_demo.py   # renders, checks, data, frames, GIF + MP4, stills
python3 assets/brand/make_demo.py --only frames   # one step: renders|checks|data|frames|encode|ph|shotlist
```

The videos, the Product Hunt stills and `SHOTLIST.md` go to `launch/` at the top of the repository
(`launch/codesculpt-demo*.mp4`, `launch/codesculpt-demo*.gif`, `launch/ph/`), the renders, frames, data and the files the runs wrote
(`work/files/`: the `.bambu.3mf` and the sliced `.gcode.3mf`) to `launch/work/`. The folder is
git-ignored (`CODESCULPT_DEMO_DIR` moves it); only `../demo.gif` and `demo/checks.json` are
committed. Preview a frame by opening `demo.html?data=<file URL of demo.data.js>&cut=mp4&t=6`.
