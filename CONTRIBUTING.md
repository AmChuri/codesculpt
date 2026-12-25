# Contributing to CodeSculpt

Contributions are very welcome! Check [`ROADMAP.md`](ROADMAP.md) or the blueprints in [`contribute/`](contribute/README.md) to see what's planned.

*(If you're an AI agent, see [`AGENTS.md`](AGENTS.md) and [`SKILL.md`](SKILL.md).)*

## Build & Test

```bash
cargo test                # core unit, integration & fuzz-invariant tests
cargo build --release     # native CLI + MCP binaries
npm run build:wasm && npm test   # WASM bundle + npm smoke tests
```

Optional crates (excluded from `default-members`): `cargo build --release -p codesculpt-server`.

## Repo Layout

- `crates/codesculpt-core` — mesh kernel, booleans, ops, UVs, spatial queries, preview renderer, import/export
- `crates/codesculpt-lang` — `CodeSculpt-Pipe` DSL, parser, evaluator, GBNF grammar
- `crates/codesculpt-cli` / `codesculpt-mcp` / `codesculpt-wasm` — CLI, stdio MCP server, and `codesculpt` WASM package
- `crates/codesculpt-server` — opt-in headless HTTP worker
- `contribute/` — blueprints and notes for upcoming features and addons

## Four Rules to Keep in Mind

1. **Keep core small:** Core `codesculpt` is 4-5.5 MB native per platform / 2.4 MB WASM (pure Rust, minimal deps); new features should not grow it without a reason.
2. **Keep MCP compact:** Core `codesculpt-mcp`'s four tool definitions are about **1,430 `o200k` tokens** (about 940 of them the language spec in `eval`'s description); new text there needs a reason, and niche operators go in `inspect(topic)` specs.
3. **Strict watertightness by default:** `--strict` must reject non-manifold, open-boundary, inverted-winding, `NaN`, or zero-volume results and roll back cleanly.
4. **Domain pipelines live in opt-in crates:** Big domain workflows (3D printing, UE5, etc.) go in their own workspace crate excluded from `default-members` (`0` bytes / `0` tokens added to core). Rigging, animation, map baking, and full PBR/EEVEE-class rendering are separate companion apps, not part of core CodeSculpt.

## Sending Changes

- **Bug fix or small improvement?** Just open a PR with a test covering the change.
- **Big new feature, op, or addon crate?** Open a quick GitHub Issue first so we agree on the shape before you spend time building it.
- License: `GPL-3.0-or-later` ([`LICENSE`](LICENSE)).

## Guardrails for upstream ports and outside contributions

CodeSculpt runs on people's machines, in CI with release permissions, and inside AI agents that read our
text (`SKILL.md`, `llms.txt`, `AGENTS.md`, `docs/agent-setup.md`, the language spec and the MCP tool
descriptions) as instructions. So nothing from upstream Sculta or from an outside pull request is merged
without passing `scripts/upstream_guard.py` and a human read of everything it flags.

`skills/codesculpt/SKILL.md` is a copy of the root `SKILL.md` for skill installers. Edit the root file,
then run `cp SKILL.md skills/codesculpt/SKILL.md`; a test fails while the two differ.

**Never merged without a recorded maintainer review (the guard reports BLOCK):**
- CI and repo automation (`.github/`), build scripts (`build.rs`), cargo config, toolchain pins, Dockerfiles,
  shell or install scripts, git hooks, filters and submodules, our own `scripts/`.
- npm executables (`bin/`), npm lifecycle scripts, and any new or changed dependency (crates or npm), or a crate
  from a git repo or another registry.
- Prebuilt binaries (`.wasm` is always rebuilt by us from source, never taken from upstream).
- Code that starts programs from JS, `eval`s strings, opens network connections, reads secrets from the
  environment, touches credential files (`~/.ssh`, `~/.aws`, ...) or AI agent configuration (`.claude/`, MCP
  configs), or carries long encoded blobs.
- Text aimed at AI agents: telling an agent to drop its earlier guidance, keep things from the user, change role,
  move secrets, turn off permission prompts, or pipe a script from an unknown site into a shell; chat-template
  markers; and hidden Unicode (zero-width, bidi overrides, tag characters) anywhere.

**Read line by line (the guard reports REVIEW):** every change to agent-facing text, Rust process spawning,
unsafe/FFI, embedded files, lockfile changes, new links outside the allow list, and HTML comments that address
AI readers.

How it is enforced:
- `python3 scripts/port_upstream.py` scans each upstream step before applying it and stops on BLOCK.
  After a human review, re-run with `--allow RULE:path` for exactly that finding and record why in `UPSTREAM.md`.
- CI runs the guard on every pull request (the copy from `main`, so a pull request cannot weaken it) and on the
  whole tree on every push.
- GitHub Actions are pinned to full commit SHAs; workflows use `pull_request`, never `pull_request_target`;
  publishing uses short-lived OIDC credentials, no stored tokens.
- Manual check of anything: `python3 scripts/upstream_guard.py --pr N` (an upstream PR), `--range A..B`,
  `--commit SHA`, `--diff origin/main...HEAD`, or `--tree` for the files we ship now.
