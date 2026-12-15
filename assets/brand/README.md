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
