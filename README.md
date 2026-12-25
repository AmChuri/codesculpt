# CodeSculpt

<p align="center"><a href="https://amchuri.github.io/codesculpt/"><b>Website</b></a> ·
<a href="https://amchuri.github.io/codesculpt/playground.html"><b>Live playground</b></a> (runs in your browser) ·
<a href="https://amchuri.github.io/codesculpt/gallery.html"><b>Gallery</b></a> (58 models to print, view and render) ·
<a href="https://amchuri.github.io/codesculpt/docs/index.html"><b>Docs</b></a></p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/AmChuri/codesculpt/main/assets/banner-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/AmChuri/codesculpt/main/assets/banner-light.png">
    <img src="https://raw.githubusercontent.com/AmChuri/codesculpt/main/assets/banner-light.png" width="100%" alt="CodeSculpt: code-first 3D modelling for LLM agents and makers: model, view, render and print. A 4.6 MB binary made for agents, not a mouse: on 7 print tasks it needs 14× fewer tokens than Blender, runs about 100× faster and is 200× smaller. A 6-line name tag script with its real eval output, benchmark numbers, and six parts rendered by codesculpt (textured pot, lidded box, name tag, SVG coaster, peg-and-hole joint, 3-colour plaque), each watertight, print-checked and sliced in OrcaSlicer.">
  </picture>
</p>
<p align="center"><sub>Everything on the banner is real output of <code>codesculpt</code> 0.7.0; the benchmark numbers were measured with 0.6.0 on 2026-12-15 on an Apple-silicon Mac (<a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/three_way_2026-12-15.md">on battery</a>, other apps running).
Maker benchmark (7 print tasks, reference scripts, <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/three_way.py">bench/three_way.py</a>): CodeSculpt passes <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/three_way_2026-12-15.md">7/7</a>, all <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/three_way_2026-12-15.md">7 slice in OrcaSlicer</a>, and in the <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/three_way_2026-12-15.md">3/3</a> multi-colour tasks its <code>.bambu.3mf</code> puts every part on its own filament slot;
the 7 scripts total <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/three_way_2026-12-15.md">505 tokens</a> against <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/three_way_2026-12-15.md">7,158</a> for Blender 5.2 bpy (exact <code>o200k_base</code> counts; <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/three_way_2026-12-15.md">6,186</a> of them are the 78-line helper module each bpy script carries for rounded prisms, booleans, text and colours), and the name-tag task alone is <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/three_way_2026-12-15.md">110 vs 1,143</a>;
a median task takes <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/three_way_2026-12-15.md">10 ms</a> including process start (Blender <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/three_way_2026-12-15.md">966 ms</a>); CLI binary <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/three_way_2026-12-15.md">4.6 MB</a> (Blender install <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/three_way_2026-12-15.md">950 MB</a>).
The 12 canonical upstream tasks (<a href="https://github.com/AmChuri/codesculpt/blob/main/bench/canonical_three_way.py">bench/canonical_three_way.py</a>) pass <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/canonical_three_way_2026-12-15.md">12/12</a> in CodeSculpt, Sculta 0.4.6 and Blender against the reference meshes, at a median <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/canonical_three_way_2026-12-15.md">7 ms</a> per task (Blender <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/canonical_three_way_2026-12-15.md">868 ms</a>).
Rendering (<a href="https://github.com/AmChuri/codesculpt/blob/main/bench/render_bench.py">bench/render_bench.py</a>, codesculpt 0.8.0, same resolution, samples and denoising as Blender 5.2 Cycles on the CPU): studio, HDRI and textured stills take about half Cycles' time (<a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/render_2026-12-25.md">2.3×, 1.8×, 2.2×</a>), Cycles is a little faster on a three-light scene (<a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/render_2026-12-25.md">0.9×</a>), and preview images and turntable GIFs take <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/render_2026-12-25.md">25 ms and 0.12 s</a> against 1.1 s and 6.2 s for Blender's GPU Workbench; the machine was busy, so rows vary by up to ±60%.
A 100-hole plate cuts <a href="https://github.com/AmChuri/codesculpt/blob/main/bench/results/csg_vs_sculta_2026-12-15.md">13× faster</a> than in Sculta 0.4.6.
The six parts are <a href="https://github.com/AmChuri/codesculpt/tree/main/assets/brand/renders/">scripts</a> rendered with <code>--out x.studio.png</code> (<code>--bg dark</code> on the dark banner); badges come from <code>eval --print</code> and <code>codesculpt slice --slicer orca</code> (<a href="https://github.com/AmChuri/codesculpt/blob/main/assets/brand/renders/checks.json">checks.json</a>).
Rebuild: <code>python3 assets/brand/build.py</code> (with <code>tiktoken</code>).</sub></p>

<p align="center"><img src="https://raw.githubusercontent.com/AmChuri/codesculpt/main/assets/demo.gif" width="800" alt="Demo, about 18 seconds, looping: you ask your AI agent for a two-colour key tag that says ADA, ready to print on an A1. The agent calls the CodeSculpt MCP server's eval tool with a 7-line script, a print check for the A1 and a .bambu.3mf output; the real tool result lists both parts, PRINT a1/pla: ok and the exported tag.bambu.3mf, while the path-traced render of the tag turns. Next a knurled knob for a 6 mm D-shaft is checked with codesculpt eval --print: PRINT a1/pla: ok. Then codesculpt slice runs OrcaSlicer on the tag's .bambu.3mf: 24m11s, 6.03 g of PLA on two filament slots, 5 colour changes, 21 layers, with the G-code toolpaths drawn layer by layer. It ends on the CodeSculpt logo, the pitch, the install and MCP setup lines and the links."></p>
<p align="center"><sub>Real scripts, a real MCP session, real <code>codesculpt</code> 0.7.0 output, an OrcaSlicer slice and studio renders (<a href="https://github.com/AmChuri/codesculpt/blob/main/assets/brand/make_demo.py">make_demo.py</a>). Try it in your browser: <a href="https://amchuri.github.io/codesculpt/playground.html">live playground</a>.</sub></p>

**Code-first 3D modelling for LLM agents and makers: model, view, render and print.**

AI agents write code well, but they can't use a mouse. Blender can be scripted, but it is a 950 MB
app made for people, and its `bpy` scripts are long and slow to run. CodeSculpt is a 4.6 MB binary
made for agents. Describe an object in a few lines of `CodeSculpt-Pipe` and get a watertight model,
a one-file 3D viewer, a studio render, GLB/STEP for other tools, and a print-checked multi-colour
Bambu Studio / OrcaSlicer project, all from one command. No Blender, no GPU.

On the same [7 print tasks](https://github.com/AmChuri/codesculpt/blob/main/bench/results/three_way_2026-12-15.md)
as Blender 5.2, CodeSculpt needs **14× fewer script tokens** (505 against 7,158; each `bpy`
script includes the helper block it needs), runs **about 100× faster** (a median 10 ms per task
against 966 ms, process start included) and is **200× smaller** to install. All 7 parts pass
their checks and slice in OrcaSlicer.

CodeSculpt is a fork of [Sculta](https://github.com/wrong-nebula/sculta) (GPL-3.0-or-later) by
wrong-nebula. Sculta built the fast, strict manifold kernel and the pipe language; CodeSculpt
adds the maker toolkit on top. See [NOTICE.md](NOTICE.md) and [CHANGELOG.md](CHANGELOG.md).

## Why

- **Made for agents, not a mouse.** Everything is text in and text out: a short script goes in,
  and one line per part comes back. An agent can model, check and fix a part without a screen.
- **Small and fast.** One 4.6 MB binary that runs a median print task in 10 ms with 48 MB of
  memory. Blender needs a 950 MB install, 966 ms and 262 MB for the same tasks.
- **Short scripts, cheap tokens.** A name tag with a magnet pocket is 4 lines. Recipes
  (`pot`, `lidbox`, `tray`, `plaque`, `peg`, `dovetail`, `snap_hook` ...) replace pages of
  boolean code, so an agent writes less and gets it right first time.
- **Models to look at, parts to print.** The same language builds game assets, product mock-ups,
  rooms, procedural art and mechanical assemblies with materials, instancing, loft, sweep and
  revolve. The [gallery](https://amchuri.github.io/codesculpt/gallery.html) has 28 models to view
  and 30 to print, each a script of 6 to 15 lines.
- **Terse feedback.** `--terse` answers with one line per part (size, position, volume, holes)
  and a short, verified fix line when something fails.
- **Fits that print.** `fit("slip")`, `fit("snug")`, `fit("magnet")` ... return clearances
  measured on real FDM prints, not guesses.
- **Everything out in one call.** Several `--out` files at once: `.bambu.3mf`, `.stl`, `.3mf`,
  `.glb`, `.step` (`group()` paths become nested assemblies), a self-contained `.html` viewer and a
  path-traced `.studio.png`, plus `.usdz` / `.usda`, `.dae`, `.x3d`, `.amf`, `.ply` and `.off`. The
  same script gives the same bytes on every run, and a `.3mf` your slicer saved is never overwritten.

## 30-second example

```python
units("mm")
NAME = "Hello"
W = 70
tag = plaque(W, 26, t=3, border=2) | cut(cyl(7.5 + fit("magnet"), 1.2, z0=-0.01)) | color(0.93, 0.9, 0.82) | group("nametag")
name = text3d(NAME, height=10, depth=1.2) | move(0, 0, 2.99) | color(0.83, 0.64, 0.22) | group("nametag")
```

```bash
codesculpt eval --strict --terse --scene \
  --out tag.bambu.3mf --out tag.html --out tag.studio.png examples/maker/nametag.sculpt
```

```text
OK [10.87ms] parts=2 unit=mm
- name ok size=[33.48,10.03,1.2] at=[-16.47,-5.01,2.99] vol=158.618 g=2
- tag ok size=[70,26,4] at=[-35,-13,0] vol=5585.514
diff: +name (vol=158.618); +tag (vol=5585.514)
```

`tag.bambu.3mf` opens in Bambu Studio, OrcaSlicer or PrusaSlicer as one object (the `group`) with the plaque and the
letters on two filaments,
`tag.html` is a 3D viewer you can mail to anyone, and `tag.studio.png` is a product shot.

## Maker toolkit

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/AmChuri/codesculpt/main/assets/readme-scene-dark.png">
    <img src="https://raw.githubusercontent.com/AmChuri/codesculpt/main/assets/readme-scene-light.png" alt="A ribbed vase, a woven pot, a rounded-rim box and lid, a gear, a knurled knob and a two-colour MAKER name tag, rendered by codesculpt" width="100%">
  </picture>
</p>
<p align="center"><sub>One scene, one script: <a href="https://github.com/AmChuri/codesculpt/blob/main/examples/maker/shelf.sculpt">examples/maker/shelf.sculpt</a> (9 lines), rendered by <code>codesculpt</code> itself with <code>--out scene.studio.png</code> (<code>--bg dark</code> for the dark version).</sub></p>

| Need | CodeSculpt |
|---|---|
| Everyday objects | `pot(h, d, belly=, neck=, wall=)`, `tray`, `lidbox(w, d, h, fit=)`, `plaque`, `star`, `rrect` |
| Joints and fits | `pin, hole = peg(d, h)`, `tail, socket = dovetail(...)`, `snap_hook`, `magnet(d, h)`, `teardrop` holes that print without support, `fit("press"\|"snug"\|"slip"\|"loose"\|"magnet"\|"hole")` |
| Text | `text3d("Name")` with a built-in rounded outline font (Latin, ₹, €), any `.ttf` with `font=`, multi-line |
| Your drawings | `outline("logo.svg", z0, z1, width=)` for paths, shapes and text in any script; `trace("photo.png", 0, 3, width=80)` extrudes the dark shapes of a drawing, logo or cut-out photo (`stroke=2.4` turns pen lines into a stencil); `heightmap("photo.png", width=, depth=)` for reliefs |
| Surface finish | `\| displace("weave"\|"knurl"\|"ribs"\|"dots"\|"brick"\|"texture.png", depth=)`, `fillet`, `chamfer`, `bevel` |
| Broken meshes | `load("scan.stl") \| repair()` welds, fixes winding, fills holes, drops debris |
| Coming from Blender | `codesculpt from-blender model.blend` writes a readable script: plain boxes, cylinders, cones, spheres and tori with Boolean, Bevel, Solidify, Array and Mirror modifiers become code, everything else a `.glb` it loads, all checked against Blender's own mesh; `load("model.blend")` / `load_scene()` read it directly (needs a local Blender) |
| Multi-colour printing | `--out x.bambu.3mf`: one file for Bambu Studio, OrcaSlicer and PrusaSlicer (Cura gets one named object per colour); one filament per colour in script order, `group("x")` for inlays, `color_change(z, slot)` for layer swaps |
| Batches on plates | `copies(tile, 12)` and `arrange(printer="a1")`: every object packed onto beds, plate 2, 3 ... when full, real Bambu Studio / OrcaSlicer plates in `.bambu.3mf`; `\| print(layer=0.12, infill=15)` per-object settings |
| Will it print? | `eval --print` (or `--print p1s/petg`): one `PRINT` line with overhangs, bridges, thin walls, bed fit, floating parts; `\| lay_flat()` puts a part on its best face |
| Slice it | `codesculpt slice x.sculpt [--printer P1S] [--filament PETG]`: runs OrcaSlicer, Bambu Studio or PrusaSlicer headless and reports time, grams per colour, colour changes and flush |
| Show it | `--out x.html` or `codesculpt view a.sculpt b.stl -o gallery.html` (offline WebGL viewer), `--out x.studio.png` (path-traced still) |
| Convert files | `codesculpt convert scan.ply scan.3mf` or `codesculpt convert part.stl part.usdz --from in --to m`: reads `.glb`, `.gltf`, `.3mf`, `.obj`, `.stl`, `.ply`, `.off`, writes any export format, changes units |
| Product shots | `camera("hero")`, `lights("product")` and `world("white")` (or `world(hdri="studio.hdr")`) set the shot in three lines; the `.glb` carries the camera and lights |
| Photo textures | `mat("oak", map="oak.jpg")` or `maps="oak"` for a downloaded set (colour, roughness, normal, bump; JPEG or PNG), drawn in `.studio.png`, the preview and `.glb` |
| Animation | one `animate()` line, then move parts with `t`: `\| rot(0, 0, 180 * t)`; `--render clip.gif` (or `.studio.gif`, `.y4m`), `--turntable` for a spin |
| Variants | `a if cond else b`, comparisons, `and/or/not`, lists, `len`/`sum`, destructuring, so one script covers sizes and options |

Under it is Sculta's kernel: strict manifold booleans with automatic fallbacks, semantic edge
selectors (`top_rim`, `vertical` ...), bevels, shells, loft, sweep, threads, gears, transactions,
lint, blueprint drawings and `.step` export.

## Gallery

The [gallery](https://amchuri.github.io/codesculpt/gallery.html) has 58 models, each a script of
6 to 15 lines in [examples/gallery](examples/gallery/): 28 3D models to view (low-poly game assets,
product design, architecture and interior, procedural art, mechanical assemblies, scenes) with
materials, instancing, loft, sweep and revolve, and 30 everyday things to 3D print (desk, kitchen,
home, workshop, gadgets, toys), all sliced in OrcaSlicer for print time and grams. 29 of the 30 pass
`eval --print` with no issues; the cable chain reports one (a 10 mm² unsupported ceiling on its link).
Open any of them in the playground, look at it in 3D, or download STL, 3MF, `.bambu.3mf`, GLB, OBJ or
an HTML viewer, made in the browser. `python3 site/make_gallery.py` re-checks, re-slices and
re-renders them into [gallery.json](examples/gallery/gallery.json).

## Install

CodeSculpt is two programs: `codesculpt` (the command line) and `codesculpt-mcp` (the server your
coding agent talks to). Pick one way to get them.

> **Official downloads only.** CodeSculpt comes only from this repository and its
> [releases](https://github.com/AmChuri/codesculpt/releases), the npm package `codesculpt`, the
> `AmChuri/codesculpt` Homebrew tap and <https://amchuri.github.io/codesculpt/>. There is no Windows
> installer and no other website. Copies elsewhere can contain malware; see
> [SECURITY.md](SECURITY.md#official-downloads) for how to check a download.

### 1. Install script (macOS, Linux) — recommended

```bash
curl -fsSL https://raw.githubusercontent.com/AmChuri/codesculpt/main/install.sh | sh
```

It picks the right build for your machine (macOS Apple silicon or Intel, Linux x86_64 or aarch64),
checks it against the SHA-256 published with the [release](https://github.com/AmChuri/codesculpt/releases/latest),
puts both programs in `~/.local/bin` and tells you if that folder is not on your `PATH` yet.
Options: `CODESCULPT_VERSION=v0.8.0` for a specific release, `CODESCULPT_INSTALL_DIR=/somewhere/bin` for
another folder. Run the same command again to update.

### 2. Download a release by hand

| Machine | File |
|---|---|
| Mac with Apple silicon (M1–M4) | `codesculpt-macos-aarch64.tar.gz` |
| Mac with Intel | `codesculpt-macos-x86_64.tar.gz` |
| Linux x86_64 (static, any distro) | `codesculpt-linux-x86_64-musl.tar.gz` |
| Linux arm64 / Raspberry Pi 4–5 (64-bit) | `codesculpt-linux-aarch64-musl.tar.gz` |

```bash
cd /tmp
curl -fsSLO https://github.com/AmChuri/codesculpt/releases/latest/download/codesculpt-macos-aarch64.tar.gz
tar -xzf codesculpt-macos-aarch64.tar.gz           # gives codesculpt and codesculpt-mcp
mkdir -p ~/.local/bin && mv codesculpt codesculpt-mcp ~/.local/bin/
echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zshrc   # once; bash: ~/.bashrc
```

Downloaded with a browser instead of `curl`? macOS blocks unsigned downloads the first time; clear
the flag with `xattr -d com.apple.quarantine ~/.local/bin/codesculpt ~/.local/bin/codesculpt-mcp`.
When updating, delete the old files before copying the new ones in (macOS refuses to run a binary
that was overwritten in place).

### 3. npm (any OS with Node 18+, including Windows)

```bash
npx -y codesculpt eval --strict --out part.stl part.sculpt   # no install
npm install -g codesculpt                                    # codesculpt and codesculpt-mcp on PATH
```

The same engine compiled to WebAssembly. It covers modelling and every export, and reads the files a
script names (`load("x.stl")`, `trace("logo.png")`, `outline`, `heightmap`, `displace("x.png")`,
`text3d(font=)`) when the path is a quoted string in the call: relative paths start from the
script's folder in the CLI and inside `--root` in the MCP server. The parts that need your machine
are native only: `codesculpt slice`, `eval --print`, `view`, `from-blender` and `load("x.blend")`.
On Windows use npm, or the Linux build inside WSL.

### 4. Homebrew (macOS, Linux)

```bash
brew install AmChuri/codesculpt/codesculpt
```

Installs the release binaries from the [AmChuri/homebrew-codesculpt](https://github.com/AmChuri/homebrew-codesculpt) tap.

### 5. Build from source (Rust 1.82+)

```bash
cargo install --locked --git https://github.com/AmChuri/codesculpt codesculpt-cli codesculpt-mcp
# or: git clone https://github.com/AmChuri/codesculpt.git && cd codesculpt && cargo build --release
```

### Check it works

```bash
codesculpt --version
printf 'units("mm")\ntag = plaque(60, 20, t=3, border=2)\n' > tag.sculpt
codesculpt eval --strict --terse --out tag.stl --out tag.html tag.sculpt   # then open tag.html
```

### Connect your coding agent

```bash
# Claude Code (all projects); --root is the only folder it may read and write (must exist)
mkdir -p ~/3d
claude mcp add -s user codesculpt -- "$(command -v codesculpt-mcp)" --root "$HOME/3d" --terse
```

Other MCP clients (Claude Desktop, Cursor, Windsurf, Codex) take the same command as JSON (full paths; `command -v codesculpt-mcp` prints it):

```json
{ "mcpServers": { "codesculpt": { "command": "/full/path/to/codesculpt-mcp", "args": ["--root", "/full/path/to/3d", "--terse"] } } }
```

No native install? Use `"command": "npx", "args": ["-y", "-p", "codesculpt", "codesculpt-mcp", "--root", "/full/path/to/3d"]`.
`codesculpt doctor` checks the setup (the root folder, Blender, slicers, Node.js) without running anything.
For Claude Code, also install the skill so it knows the language:
`mkdir -p ~/.claude/skills/codesculpt && curl -fsSL https://raw.githubusercontent.com/AmChuri/codesculpt/main/SKILL.md -o ~/.claude/skills/codesculpt/SKILL.md`.
Skill installers that look in a repository's `skills/` folder (`npx skills add`, `mise skills add`) find it in
[`skills/codesculpt/`](https://github.com/AmChuri/codesculpt/tree/main/skills/codesculpt) and fetch only that one file, not the whole repository.
Or let your agent do all of this: [`docs/agent-setup.md`](docs/agent-setup.md).

### Optional helpers

| For | Install | Used by |
|---|---|---|
| Print time, grams, colour changes | [OrcaSlicer](https://github.com/SoftFever/OrcaSlicer/releases) (or PrusaSlicer / Bambu Studio) | `codesculpt slice` |
| Converting Blender files | [Blender](https://www.blender.org/download/) 4.x or 5.x | `codesculpt from-blender`, `load("x.blend")` |

### Uninstall

```bash
rm ~/.local/bin/codesculpt ~/.local/bin/codesculpt-mcp     # script or manual install
claude mcp remove codesculpt -s user                        # if you added it to Claude Code
```

## For AI Agents

CodeSculpt is designed for drop-in agent use via **MCP**, **CLI**, **Agent Skills**, or **GBNF constrained decoding**:

- **Let your coding agent set CodeSculpt up:** paste into Claude Code, Codex, Cursor, or Antigravity:
  ```text
  Run `curl -fsSL https://raw.githubusercontent.com/AmChuri/codesculpt/main/docs/agent-setup.md`, read all of it, and set up CodeSculpt for me.
  ```
- **Agent setup runbook:** [`docs/agent-setup.md`](docs/agent-setup.md)
- **LLM Agent Skill:** [`SKILL.md`](SKILL.md)
- **Machine-readable index:** [`llms.txt`](llms.txt)
- **Full agent integration guide:** [`AGENTS.md`](AGENTS.md)
- **Export an assembly:** [Keep two named parts in one GLB with the CLI or MCP](AGENTS.md#export-two-named-parts-in-one-glb).
- **Constrained-decoding grammar:** [`grammar/codesculpt_pipe.gbnf`](grammar/codesculpt_pipe.gbnf) (`codesculpt spec --gbnf`)

### Cross-engine goal planner

Use a single CodeSculpt producer for a CAD export, or pass its mesh directly to a renderer. Conditioning and animation are available when a goal calls for them. The goal planner works backward from the requested outputs, selects producers and reuses shared prerequisites. Rigid assembly is one available recipe. [Goal planner guide](https://github.com/AmChuri/codesculpt/blob/main/examples/goal-planner/README.md)

Available engines include CodeSculpt for geometry and CAD export, [Hullyeah](https://github.com/wrong-nebula/hullyeah) for mesh conditioning and collision hulls, [BoneDry](https://github.com/wrong-nebula/bonedry) for rigging and animation, [Jolteon](https://github.com/wrong-nebula/jolteon) for lighting and rendering, and [RootCause](https://github.com/AmChuri/codesculpt/blob/main/examples/goal-planner/README.md#rootcause-environments) for optional world generation.

### MCP Server Setup (`codesculpt-mcp` / `npx -p codesculpt codesculpt-mcp`)

Add CodeSculpt's MCP server (4 tools: `eval`, `inspect`, `tx`, `export` — **~1,480 `o200k` tokens** total, most of it the language spec in `eval`'s description, with fused `eval(out=[])`, batched `export(paths=[])`, named `view`, `inspect(part/lint)`, delta-first `observe()`, staleness `sync:`, and opt-in `--log` JSONL session journaling across native & WASM) to any MCP client:

```json
{
  "mcpServers": {
    "codesculpt": {
      "command": "npx",
      "args": ["-y", "-p", "codesculpt", "codesculpt-mcp", "--root", "/full/path/to/3d"]
    }
  }
}
```

`--root` (repeatable, or `CODESCULPT_MCP_ROOT`) is the only folder the server may read and write; leave it out only if you trust everything the agent reads. Clients that support MCP prompts and resources also get three workflow prompts (`print-part`, `fit-parts`, `review-model`) and the spec topics as `codesculpt://spec/...` resources, at no cost to the tool list.

**Hosted, nothing to install:** `codesculpt-mcp --http` serves the same tools over MCP Streamable HTTP from one URL, for claude.ai and ChatGPT connectors, Cursor and Claude Code (`claude mcp add --transport http codesculpt https://<host>/mcp`). Each session keeps its own scene in memory, exports come back as download links, and a token, rate and time limits keep it cheap to run; [`Dockerfile.mcp`](Dockerfile.mcp) builds a small non-root image. See [How to run CodeSculpt as a remote MCP server](docs/how-to/remote-mcp.md).

Or invoke directly from any shell-capable agent:
```bash
codesculpt spec                                                # ~970-token language reference
codesculpt eval --strict --critique --out out.glb script.sculpt # transactional eval + 0-tok clean critique
codesculpt inspect part.stl                                    # invariants + compiled CAD facts (planes, bores, wall thickness)
codesculpt lint --json script.sculpt                            # Layer A geometric lint + contact graph
codesculpt render --out preview.png script.sculpt               # 4-view studio PNG (~2.8 ms, zero GPU)
codesculpt draw --out blueprint.svg script.sculpt               # dimensioned vector engineering blueprint
```

---

## npm Package (`codesculpt`)

[![npm version](https://img.shields.io/npm/v/codesculpt?color=7ae08c&label=npm%20codesculpt)](https://www.npmjs.com/package/codesculpt)

Install or run CodeSculpt's zero-dependency WebAssembly engine directly from npm ([**npmjs.com/package/codesculpt**](https://www.npmjs.com/package/codesculpt)) on macOS, Linux, Windows, or in JavaScript/TypeScript:

```bash
npm install codesculpt          # JS/TS ESM + WASM library + CLI + MCP server
npx -y codesculpt eval --strict --out part.glb script.sculpt
npx -y -p codesculpt codesculpt-mcp  # stdio MCP server
```

```js
import { evalPipe, exportMesh, renderPng } from "codesculpt";

const obs = await evalPipe(`flange = box(4, 2, 0.4) | cut(cyl(0.5, 1))`, { strict: true });
const glb = await exportMesh(`flange = box(4, 2, 0.4) | cut(cyl(0.5, 1))`, "glb");
const png = await renderPng(`flange = box(4, 2, 0.4) | cut(cyl(0.5, 1))`, 512);
```

---

## Where CodeSculpt Runs (Edge, Cloud, Agent VMs & Air-Gapped Sandboxes)

Because `wasm/codesculpt.wasm` is a zero-import WebAssembly module (zero WASI, zero top-level `node:*` imports) and the static Linux builds are small LTO `musl` binaries (no GPU, little RAM), CodeSculpt runs almost anywhere:

| Environment | Providers / Runtimes | How to Run |
|---|---|---|
| **Edge & Browsers** | Cloudflare Workers, Vercel Edge, Netlify Edge, Deno Deploy, Supabase Edge Functions, Fastly Compute, Chrome/Safari/Firefox | Zero-boilerplate on Cloudflare Workers (`workerd` auto-imports `codesculpt.wasm`); `codesculpt/edge` + `codesculpt/codesculpt.wasm` (or `fetch()`) everywhere else |
| **Serverless & Containers** | AWS Lambda (`x86_64` & Graviton `aarch64`), ECS/Fargate, App Runner, Cloudflare Containers, Google Cloud Run, Fly.io, Azure, Railway, Render | `npm install codesculpt` on Node runtimes, static `musl` binary, or the ~10 MB `FROM scratch` [`Dockerfile`](Dockerfile) (`codesculpt-server` + `codesculpt`) |
| **Agent VMs & Notebooks** | `boat.dev`, Modal, E2B, Daytona, Google Colab, Kaggle, Codespaces, Gitpod | `npx -y codesculpt`, `cargo build --release`, or static Linux binary |
| **No-Network Sandboxes** | ChatGPT VM (Code Interpreter / Custom GPTs), air-gapped AWS Lambda & containers | Upload `codesculpt-sandbox-linux-x86_64.zip` from GitHub Releases (static `codesculpt` + zero-dep [`sandbox/codesculpt.py`](sandbox/codesculpt.py) + `SKILL.md`) |

### Cloudflare Workers / Edge / Browsers

`codesculpt` has zero top-level `node:*` imports. On Cloudflare Workers, the `workerd` export condition automatically selects [`lib/workerd.mjs`](lib/workerd.mjs) (which statically imports `../wasm/codesculpt.wasm` for Wrangler's built-in `CompiledWasm` rule and auto-recovers the cached WASM instance if an isolate ever traps):

```js
// Cloudflare Worker (zero boilerplate, no nodejs_compat required)
import { exportMesh } from "codesculpt";

export default {
  async fetch(req) {
    const glb = await exportMesh(await req.text(), "glb", { strict: true });
    return new Response(glb, { headers: { "content-type": "model/gltf-binary" } });
  },
};
```

```js
// Vercel Edge / Netlify Edge / Fastly (import ends in .wasm to match bundler rules)
import codesculptWasm from "codesculpt/codesculpt.wasm";
import { exportMesh } from "codesculpt";
const glb = await exportMesh("a = box(1, 1, 1)", "glb", { wasm: codesculptWasm });

// Browser / Web Worker
import { loadCodeSculpt } from "codesculpt/edge";
const engine = await loadCodeSculpt(fetch("/codesculpt.wasm"));
```

### No-Network Sandboxes (ChatGPT VM & AWS Lambda Python)

GitHub Releases include static `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl` binaries (`codesculpt` CLI and `codesculpt-server`) plus a single-file offline kit (`codesculpt-sandbox-linux-x86_64.zip` containing `codesculpt`, [`sandbox/codesculpt.py`](sandbox/codesculpt.py), and `SKILL.md`). `sandbox/codesculpt.py` automatically copies the binary to `/tmp/codesculpt` with `chmod +x` when mounted on a `noexec` volume (such as `/mnt/data` in ChatGPT's VM):

```python
import sys, zipfile
zipfile.ZipFile("/mnt/data/codesculpt-sandbox-linux-x86_64.zip").extractall("/tmp/codesculpt_kit")
sys.path.insert(0, "/tmp/codesculpt_kit")
import codesculpt

print(codesculpt.eval_pipe(
    "flange = box(4, 2, 0.4) | cut(cyl(0.5, 1))",
    out="/mnt/data/flange.glb",
    render="/mnt/data/flange.png",
))
```

---

## Documentation

Start from the [**Documentation Hub (`docs/README.md`)**](docs/README.md) or jump straight to a guide:

| Goal | Guide |
|---|---|
| Build your first watertight 3D part step by step | [Tutorial: Build your first watertight 3D part](docs/tutorials/first-part.md) |
| Connect Claude Code, Cursor, Codex, ChatGPT VM, or local LLMs | [How to connect AI agents (MCP, CLI, GBNF & Sandboxes)](docs/how-to/connect-ai-agents.md) |
| Embed `codesculpt` in Node.js, Cloudflare Workers, Edge, or browsers | [How to embed codesculpt in JS, Edge, and Browsers](docs/how-to/embed-wasm-js.md) |
| Deploy `codesculpt-server`, Docker, AWS Lambda, or offline sandboxes | [How to deploy CodeSculpt (HTTP, Docker, Cloud & Sandboxes)](docs/how-to/deploy-http-server.md) |
| Author in `mm`/`in` or heal & decimate existing meshes | [How to work with units and process existing meshes](docs/how-to/units-and-mesh-processing.md) |
| CLI flags, exit codes, and native vs WASM parity | [Reference: CLI (native and npm `codesculpt`)](docs/reference/cli.md) |
| `CodeSculpt-Pipe`, `CodeSculpt-DSL`, units, and format matrix | [Reference: Language, units, and formats](docs/reference/language-and-formats.md) |
| MCP schemas, JS/TS/Edge API, and HTTP endpoints & limits | [Reference: MCP, JS/TS/Edge, and HTTP APIs](docs/reference/apis.md) |
| Design rationale, 6-crate workspace, and transactional kernel | [Why CodeSculpt exists](docs/explanation/why-codesculpt.md) · [Architecture](docs/explanation/architecture.md) |

---

## Benchmarks

The maker benchmark: 7 print tasks with reference scripts, checked geometry and OrcaSlicer
slicing, measured 2026-12-15 on one Apple-silicon Mac
([results](https://github.com/AmChuri/codesculpt/blob/main/bench/results/three_way_2026-12-15.md)).

| | CodeSculpt 0.6.0 | Sculta 0.4.6 | Blender 5.2 `bpy` |
|---|---|---|---|
| Tasks passed | 7/7 | 6/7 | 7/7 |
| Script tokens, 7 tasks | 505 | 865 | 7,158 (6,186 of them a helper block) |
| Median time per task | 10 ms | 12 ms | 966 ms |
| Peak memory | 48 MB | 96 MB | 262 MB |
| Install size | 4.6 MB | 3.4 MB | 950 MB |
| Multi-colour projects with every part on its own slot | 3/3 | 0/3 | n/a |

The kernel speed and token numbers in [`docs/EXTENDED_BENCHMARK_REPORT.md`](docs/EXTENDED_BENCHMARK_REPORT.md)
and [`docs/VERIFICATION_REPORT.md`](docs/VERIFICATION_REPORT.md) were measured upstream on Sculta
before the fork; CodeSculpt keeps that kernel. The scripts in [`bench/`](bench/) re-run them on your own build.
The three-way maker benchmark ([`bench/three_way.py`](bench/three_way.py): CodeSculpt vs Sculta 0.4.6
vs Blender on 7 print tasks, checked geometry, OrcaSlicer slicing) is in
[`bench/results/three_way_2026-12-15.md`](bench/results/three_way_2026-12-15.md), and the 12 canonical upstream tasks for the
same three arms ([`bench/canonical_three_way.py`](bench/canonical_three_way.py), checked by `bench/verify.py`) are in
[`bench/results/canonical_three_way_2026-12-15.md`](bench/results/canonical_three_way_2026-12-15.md); the boolean timings against Sculta 0.4.6
([`bench/csg_bench.py`](bench/csg_bench.py)) are in [`bench/results/csg_vs_sculta_2026-12-15.md`](bench/results/csg_vs_sculta_2026-12-15.md).

---

## Contributing & Roadmap

Contributions are welcome! Start here:

- **Contributor Guide:** [`CONTRIBUTING.md`](CONTRIBUTING.md) — build/test commands, crate layout, non-negotiable binary/token/manifold budgets, and design-review process.
- **Public Roadmap:** [`ROADMAP.md`](ROADMAP.md) — what works today, what comes next, and what stays out of core.
- **Security:** [`SECURITY.md`](SECURITY.md) — how to report a vulnerability privately, and what is in scope.
- **Blueprints & RFCs:** [`contribute/`](contribute/README.md) — detailed specs for [`codesculpt-print`](contribute/codesculpt-print.md) (3D printing DFM & multi-color `.3mf`), [`codesculpt-ue`](contribute/codesculpt-ue.md) (UE5 / OpenUSD), [`craftsmanship`](contribute/craftsmanship.md), and [`retopo`](contribute/retopo.md).

---

## License

GNU General Public License v3.0 or later (`GPL-3.0-or-later`) — see [`LICENSE`](LICENSE).
CodeSculpt is a fork of Sculta (Copyright its authors, same licence). The built-in font is
Nunito Bold under the SIL Open Font License 1.1 ([`OFL.txt`](crates/codesculpt-core/fonts/OFL.txt)).
