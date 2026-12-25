# Set up CodeSculpt for the person you work with

You are a coding agent with a shell, and the person is in this chat. CodeSculpt is code-first 3D modelling for LLM agents and makers: model, view, render and print. It has strict watertightness checks, maker recipes for 3D printing, a minimal 4-tool MCP server, zero-GPU previews, Bambu Studio projects, HTML viewers and studio stills. Follow these steps in order, and run each **Check** before moving on.

**Check you have all of it.** This file has six numbered steps, and its last line is `End of setup file.` If you see fewer steps or no such line, you were given a summary or a truncated copy. Do not start. Fetch the exact file with `curl -fsSL https://raw.githubusercontent.com/AmChuri/codesculpt/main/docs/agent-setup.md` and read all of it.

## Rules for you

- Never modify shell profiles (`~/.zshrc`, `~/.bashrc`, `~/.profile`) or agent/IDE config files (`~/.claude.json`, `~/.cursor/mcp.json`, `~/.codex/config.toml`, etc.) without asking the person first and showing the exact change.
- Never silently install system toolchains (Homebrew, Node.js, Rust/Cargo). Check what is already installed first and ask before installing anything.
- Do not rely on `cd` persisting between shell calls; pass explicit paths or chain commands inside a single shell invocation.
- Never pass `--no-strict` or work around a failed invariant check to make a smoke test pass. On an error, stop that step and show the person the exact command output.
- Write smoke-test artifacts into `/tmp/codesculpt-setup-check` rather than polluting the person's project directory, and clean them up when asked.
- If a step waits on the person (for example, restarting their MCP client), complete any independent steps first and list what is waiting in your final summary.

---

## 1. Ask the person, all at once

Ask these four questions together (some chat UIs cap multi-question prompts at four):

1. **Install mode:** Zero-install npm WASM (`npx -y codesculpt`, works immediately with Node 18+), Homebrew (`brew install AmChuri/codesculpt/codesculpt`, macOS/Linux, builds the native `codesculpt` and `codesculpt-mcp`), or a native Rust build from source? npm and the native builds both read the files a script names (`load("x.stl")`) and run `codesculpt inspect`; `slice`, `eval --print`, `view` and `from-blender` are native only.
2. **Integration:** MCP server (`codesculpt-mcp`), shell CLI (`codesculpt`), or both?
3. **Client configuration** (if using MCP or Agent Skills): Which client should be configured — Claude Code, Cursor, Codex, Antigravity, or print the config snippet only without editing files?
4. **Default model unit:** `mm` (recommended for 3D printing and mechanical CAD) or `m` (default for glTF / web / game engines)?

---

## 2. Check what is already installed

Run a non-mutating check for existing CodeSculpt binaries and runtimes:

```sh
command -v codesculpt && codesculpt --version || true
command -v codesculpt-mcp || true
command -v brew && brew --version | head -n 1 || true
command -v node && node -v || true
command -v cargo && cargo --version || true
```

**Check:**
- If `codesculpt` is already installed, report its version and path and ask whether to keep it or rebuild.
- For **npm WASM**, confirm Node.js is `v18.0.0` or newer. If Node is missing or too old, tell the person and ask before installing or switching to the native Rust build.
- For **Homebrew**, confirm `brew` is installed (the formula builds from source and pulls in Rust as a build dependency). If Homebrew is missing, offer the npm WASM or source path instead of installing it.
- For **native Rust from source**, confirm `cargo` and `git` are installed. If Cargo is missing, offer the npm WASM path or ask before installing Rust (`rustup`).

---

## 3. Install or build CodeSculpt

### Path A — Zero-install npm WASM (`codesculpt`)

No global install is required. Verify that `npx` can resolve and run `codesculpt`:

```sh
npx -y codesculpt --version
```

**Check:** Prints `codesculpt <version>` (for example `codesculpt 0.7.0`).

If the person wants a persistent local CLI without `npx` startup overhead, ask before running `npm install -g codesculpt`.

### Path B — Native binaries: install script or Homebrew (`codesculpt` + `codesculpt-mcp`)

macOS or Linux. Ask before running one of these. The install script needs no package manager: it downloads the
release build for this machine, checks its SHA-256 and installs both programs to `~/.local/bin` (it says so if that
folder is not on `PATH`; ask before adding it to the person's shell profile):

```sh
curl -fsSL https://raw.githubusercontent.com/AmChuri/codesculpt/main/install.sh | sh
```

Or, if the person uses Homebrew (it needs current Xcode Command Line Tools on macOS):

```sh
brew install AmChuri/codesculpt/codesculpt
```

**Check:** `codesculpt --version` prints `codesculpt <version>`, and `command -v codesculpt-mcp` prints a path. Use `codesculpt` for `<CODESCULPT_CMD>` and the `codesculpt-mcp` path as the MCP command in later steps.

### Path C — Native Rust build from source (`codesculpt` + `codesculpt-mcp`)

Ask the person where to clone the repo (suggest `~/src/codesculpt`). If that directory already exists, ask before touching or updating it.

```sh
git clone https://github.com/AmChuri/codesculpt.git ~/src/codesculpt
cd ~/src/codesculpt && cargo build --release
```

Record the absolute paths to both binaries (`~/src/codesculpt/target/release/codesculpt` and `~/src/codesculpt/target/release/codesculpt-mcp`) and use those full paths in all later steps unless the person asks to symlink them onto `PATH`.

**Check:**

```sh
~/src/codesculpt/target/release/codesculpt --version
~/src/codesculpt/target/release/codesculpt spec | head -n 3
```

Prints `codesculpt <version>` and the `CodeSculpt-Pipe` header.

---

## 4. Wire up the MCP server (if requested)

CodeSculpt's MCP server exposes **4 tools** (`eval`, `inspect`, `tx`, `export`) in about 1,480 `o200k` tokens, most of it the language spec.

Choose the command matching Step 3:
- **Path A (npm WASM):** command `"npx"`, args `["-y", "-p", "codesculpt", "codesculpt-mcp"]`
- **Path B or C (native binary):** command `"/absolute/path/to/codesculpt-mcp"`, args `["--terse"]`
- **Hosted server (nothing installed):** if the person runs or was given a CodeSculpt server URL (`codesculpt-mcp --http`, see [docs/how-to/remote-mcp.md](https://github.com/AmChuri/codesculpt/blob/main/docs/how-to/remote-mcp.md)), connect by URL instead of a command: `"url": "https://<host>/mcp"` in the JSON config, or `claude mcp add --transport http codesculpt https://<host>/mcp`. A private server also needs `--header "Authorization: Bearer <token>"` (or the `https://<host>/mcp/<token>` URL); ask the person for the token rather than guessing it. Exported files then come back as download links instead of files on this machine.

`--terse` (or env `CODESCULPT_TERSE=1`) makes the native server answer with one short line per healthy part, which saves tokens on every `eval`. Parts with problems keep the full diagnostic line.

The snippets below show the npm command; for Path B or C put the native command and args in their place. Before editing any config file, show the exact snippet to the person and wait for approval:

- **Generic MCP JSON** (Cursor `.cursor/mcp.json` or `~/.cursor/mcp.json`, Antigravity, Windsurf, Claude Desktop):
  ```json
  {
    "mcpServers": {
      "codesculpt": {
        "command": "npx",
        "args": ["-y", "-p", "codesculpt", "codesculpt-mcp"]
      }
    }
  }
  ```
- **Claude Code CLI** (ask before running):
  ```sh
  claude mcp add codesculpt -- npx -y -p codesculpt codesculpt-mcp
  # native (Path B or C):
  claude mcp add codesculpt -- /absolute/path/to/codesculpt-mcp --terse
  ```
- **Codex (`~/.codex/config.toml`)** (ask before editing):
  ```toml
  [mcp_servers.codesculpt]
  command = "npx"
  args = ["-y", "-p", "codesculpt", "codesculpt-mcp"]
  ```

**Check:** Probe the MCP stdio server directly without touching the person's IDE (replace `npx -y -p codesculpt codesculpt-mcp` with the native `codesculpt-mcp` path for Path B or C):

```sh
printf '%s\n%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}' \
  | npx -y -p codesculpt codesculpt-mcp
```

Confirm the second JSON line lists all 4 tools: `eval`, `inspect`, `tx`, and `export`. Tell the person if their MCP client needs a reload/restart to pick up the new server.

---

## 5. Install the Agent Skill (`SKILL.md`, optional)

CodeSculpt ships a compact Agent Skill ([`SKILL.md`](https://raw.githubusercontent.com/AmChuri/codesculpt/main/SKILL.md)) with verified recipes and token-efficient modeling rules. Ask the person whether they want it installed:

- **Project-local:** `.agents/skills/codesculpt/SKILL.md`
- **User-global:** `~/.agents/skills/codesculpt/SKILL.md` (requires explicit approval since it is outside the workspace)

Install with:

```sh
mkdir -p .agents/skills/codesculpt
curl -fsSL https://raw.githubusercontent.com/AmChuri/codesculpt/main/SKILL.md -o .agents/skills/codesculpt/SKILL.md
```

(On Path C, you may copy `~/src/codesculpt/SKILL.md` instead of curling.)

**Check:** `head -n 5 .agents/skills/codesculpt/SKILL.md` shows `name: codesculpt`.

---

## 6. Run a verified end-to-end smoke test

Run a strict flanged-plate build, cross-section query, geometric feature compilation, GLB export, 4-view studio PNG render, and SVG blueprint into `/tmp/codesculpt-setup-check`.

Substitute `<CODESCULPT_CMD>` with `npx -y codesculpt` (Path A), `codesculpt` (Path B) or `~/src/codesculpt/target/release/codesculpt` (Path C). Use `units("mm")` if the person picked millimeters in Step 1 (scaling dimensions by 10x or keeping meters as below):

```sh
mkdir -p /tmp/codesculpt-setup-check
<CODESCULPT_CMD> eval --strict \
  --out /tmp/codesculpt-setup-check/flange.glb \
  --render /tmp/codesculpt-setup-check/flange.png \
  --draw /tmp/codesculpt-setup-check/flange.svg <<'EOF'
flange = box(4, 2, 0.4)
  | mat("steel", color=(0.55, 0.68, 0.85), metallic=0.9, roughness=0.25)
  | cut(cyl(0.5, 1))
  | cut(cyl(0.25, 1), at=[(-1.4,-0.5,0), (-1.4,0.5,0), (1.4,-0.5,0), (1.4,0.5,0)])
section(flange, 0.0)
features(flange)
EOF
```

If on Path B or C (native CLI), also verify direct mesh feature inspection on the exported `.glb`:

```sh
<CODESCULPT_CMD> inspect /tmp/codesculpt-setup-check/flange.glb
```

If the person makes things to 3D print, also run the maker check (one eval, several outputs, one line per part; needs CodeSculpt 0.5.0 or newer):

```sh
<CODESCULPT_CMD> eval --strict --terse --scene \
  --out /tmp/codesculpt-setup-check/tag.bambu.3mf \
  --out /tmp/codesculpt-setup-check/tag.html <<'EOF'
units("mm")
tag = plaque(60, 20, t=3, border=2)
name = text3d("OK", height=8, depth=1) | move(0, 0, 2.99) | color(0.83, 0.64, 0.22)
EOF
```

It should print `OK`, one `- name ok ...` and one `- tag ok ...` line, and write both files. `tag.html` opens in any browser.

**Check:**
1. Exit code is `0` and stdout contains `WT=ok`, `NM=0`, `B=0`, `g=5`, `loops=6`, `planes(6):`, and `cylinders(5):`.
2. `ls -lh /tmp/codesculpt-setup-check/flange.{glb,png,svg}` shows three non-empty files (plus `tag.bambu.3mf` and `tag.html` if you ran the maker check).
3. Report to the person: installed mode/version, configured MCP/Skill paths, smoke-test verification results, and any remaining action waiting on them (such as reloading their IDE). Offer to delete `/tmp/codesculpt-setup-check` once they have inspected the preview.

End of setup file.
