# CodeSculpt Documentation

CodeSculpt (`v0.8.0`) is code-first 3D modelling for LLM agents and makers: model, view, render and print. A few lines of `CodeSculpt-Pipe` give a watertight model, a one-file 3D viewer, a studio render, GLB/STEP for other tools, and print-ready files with a multi-colour Bambu Studio / OrcaSlicer project. It is a headless, pure-Rust engine that runs through a native CLI (`codesculpt`), a zero-dependency universal npm WASM package (`codesculpt` for Node.js, Cloudflare Workers, Edge, and browsers), an MCP stdio server (native `codesculpt-mcp`, or `codesculpt-mcp` from the npm package), an opt-in HTTP microservice (`codesculpt-server`), and an offline Python sandbox kit (`sandbox/codesculpt.py`). Worked examples: the 58 scripts in [`examples/gallery`](../examples/gallery/) (28 models to view, 30 to print).

```mermaid
flowchart LR
  subgraph Callers
    A["AI Agent (MCP / CLI)"]
    B["JS / Edge / Browser App"]
    C["HTTP Client / Sandbox"]
  end
  subgraph Surfaces["Runtime Surfaces"]
    S1["codesculpt-cli / codesculpt-mcp"]
    S2["codesculpt (WASM / workerd / edge)"]
    S3["codesculpt-server (HTTP / scratch)"]
  end
  subgraph Core["Shared Pure-Rust Core"]
    L["codesculpt-lang (Pipe / DSL / GBNF)"]
    K["codesculpt-core (f64 PolyMesh + CoW + Invariants)"]
  end
  subgraph Outputs["Verified Artifacts"]
    O1["GLB / STEP / 3MF / STL / OBJ"]
    O2["4-View PNG / 3-View SVG"]
  end
  A --> S1
  A --> S2
  B --> S2
  C --> S3
  S1 --> L
  S2 --> L
  S3 --> L
  L --> K
  K --> O1
  K --> O2
```

## Choose a starting point

| If you want to... | Start here |
| --- | --- |
| Let a coding agent install and verify CodeSculpt for you | [Agent-driven setup runbook (`docs/agent-setup.md`)](agent-setup.md) |
| Build and verify your first 3D part from scratch | [Tutorial: Build your first watertight part](tutorials/first-part.md) |
| Make a name tag, a lidded box and a multi-colour print, then check and slice it | [Tutorial: Maker quickstart](tutorials/maker-quickstart.md) |
| Connect Claude Code, Cursor, Codex, ChatGPT VM, or a local LLM | [How to connect AI agents (MCP, CLI, GBNF, and Sandboxes)](how-to/connect-ai-agents.md) |
| Embed `codesculpt` in Node.js, Cloudflare Workers, Edge, or browsers | [How to embed codesculpt in JS, Edge, and Browsers](how-to/embed-wasm-js.md) |
| Deploy to AWS, Cloudflare, Docker, `boat.dev`, or air-gapped VMs | [How to deploy CodeSculpt (HTTP, Docker, Cloud, and Sandboxes)](how-to/deploy-http-server.md) |
| Host the MCP tools at one URL for claude.ai, ChatGPT and Cursor (remote MCP, Docker, Fly.io, Render, Railway, Cloudflare Containers) | [How to run CodeSculpt as a remote MCP server](how-to/remote-mcp.md) |
| Model in millimeters/inches or clean up existing meshes | [How to work with units and process existing meshes](how-to/units-and-mesh-processing.md) |
| Export a multi-colour project for Bambu Studio, OrcaSlicer, PrusaSlicer or Cura, check that a model will print (`eval --print`), slice it headless (`codesculpt slice`), share an offline 3D viewer, render a studio photo, or repair a broken STL | [How to print and share your models](how-to/print-and-share.md) |
| Let people change a model's sizes, text and options with `param()`: `--set`, MCP `params`, the playground, and an offline `.html` page with sliders and share links | [How to make a customizable model](how-to/make-a-customizable-model.md) |
| Look up CLI flags, exit codes, and native vs WASM parity | [Reference: CLI (native and npm codesculpt)](reference/cli.md) |
| Look up `CodeSculpt-Pipe`, `CodeSculpt-DSL`, spec topics, and formats | [Reference: Language, units, and formats](reference/language-and-formats.md) |
| Look up maker recipes, joints and fits, text, SVG and picture input, `lay_flat`, textures, repair, and the language additions | [Reference: Maker toolkit](reference/maker.md) |
| Look up MCP tool schemas, JS/TS/Edge API, and HTTP endpoints | [Reference: MCP, JS/TS, and HTTP APIs](reference/apis.md) |
| Understand why CodeSculpt uses polyhedral invariants and strict budgets | [Explanation: Why CodeSculpt exists](explanation/why-codesculpt.md) |
| Understand the 6-crate workspace and transactional kernel | [Explanation: Architecture](explanation/architecture.md) |

## Maker toolkit

CodeSculpt adds a maker toolkit on top of the Sculta kernel: print recipes (`pot`, `tray`,
`lidbox`, `plaque`, `star`), joints with measured FDM fits (`peg`, `dovetail`, `snap_hook`,
`magnet`, `fit()`), text with a built-in font or any `.ttf`, SVG and picture input (`outline`,
`heightmap`), surface textures (`displace`), mesh repair, and conditionals and lists in the
language. On the output side, `eval` takes several `--out` files at once and writes multi-colour
slicer projects (`.bambu.3mf`, one file for Bambu Studio, OrcaSlicer, PrusaSlicer and Cura),
offline HTML viewers (`.html`) and path-traced studio photos (`.studio.png`); `--terse` keeps the
report to one line per healthy part. `eval --print` adds a one-line printability check,
`| lay_flat()` puts a part on its best face, and `codesculpt slice` runs your slicer headless and
reports the print time and grams per colour.

- [Tutorial: Maker quickstart](tutorials/maker-quickstart.md): install, a name tag with a magnet pocket, a lidded box, a multi-colour export, a viewer page, a studio photo, and a final check and slice.
- [How to print and share your models](how-to/print-and-share.md): `.bambu.3mf` details for each slicer, the `--print` check and how to fix what it finds, `codesculpt slice`, several outputs in one run, the HTML viewer and its URL options, studio render settings, `--terse`, and `repair()`.
- [Reference: Maker toolkit](reference/maker.md): every maker call with its defaults, return value, a verified example and gotchas.
- Examples: [`examples/maker/nametag.sculpt`](../examples/maker/nametag.sculpt), [`examples/maker/shelf.sculpt`](../examples/maker/shelf.sculpt) and [`examples/maker/gear-stand.sculpt`](../examples/maker/gear-stand.sculpt) (helical gears, `hull()`, `chord_tol()`, `fillet(shape=)`, `vcolor(fn=)`).

## Agent entry points

These root files are packaged inside the `codesculpt` npm tarball and tuned for coding agents:

- [`docs/agent-setup.md`](agent-setup.md): Self-contained interactive setup runbook for coding agents (with truncation guard and per-step checks).
- [`SKILL.md`](../SKILL.md): Drop-in agent skill with five smoke-tested `CodeSculpt-Pipe` recipes.
- [`AGENTS.md`](../AGENTS.md): Compact agent workflow rules and CLI/MCP invocation guide.
- [`llms.txt`](../llms.txt): Self-contained machine-readable language cheat sheet and repository index.
- [`grammar/codesculpt_pipe.gbnf`](../grammar/codesculpt_pipe.gbnf): Formal GBNF grammar for constrained local-LLM decoding.

## Contributor docs and blueprints

- [`CONTRIBUTING.md`](../CONTRIBUTING.md): Hard budgets for binary size, MCP tokens, strict manifoldness, and opt-in crates.
- [`ROADMAP.md`](../ROADMAP.md): Project roadmap: what works today and what comes next.
- [`contribute/README.md`](../contribute/README.md): Design blueprints for planned opt-in addons (`codesculpt-print`, `codesculpt-ue`, craftsmanship, retopology feasibility).

## Archived benchmark and engineering reports

Historical phase reports and verification records remain at their original paths:

- [Extended Benchmark Report (12 models across 10 labs)](EXTENDED_BENCHMARK_REPORT.md)
- [Independent Automated Verification Report](VERIFICATION_REPORT.md)
- [Phase 1.1: Blender 5.3 Architecture Audit](PHASE1_ARCHITECTURE_AUDIT.md)
- [Phase 1.2: Headless Blender Baseline Report](PHASE1_BASELINE_REPORT.md)
- [Phase 2.4: Command Language Ablation](PHASE2_LANGUAGE_ABLATION.md)
- [Autoresearch Hill-Climb Log](AUTORESEARCH_HILLCLIMB.md)
