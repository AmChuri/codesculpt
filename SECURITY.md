# Security policy

## Official downloads

CodeSculpt is free and open source. It is published only here:

| What | Where |
|---|---|
| Source code | <https://github.com/AmChuri/codesculpt> |
| Release binaries and their SHA-256 files | <https://github.com/AmChuri/codesculpt/releases> |
| Install script | `https://raw.githubusercontent.com/AmChuri/codesculpt/main/install.sh` |
| npm package | [`codesculpt`](https://www.npmjs.com/package/codesculpt) (exactly that name) |
| Homebrew tap | [`AmChuri/codesculpt`](https://github.com/AmChuri/homebrew-codesculpt) (`brew install AmChuri/codesculpt/codesculpt`) |
| Website, docs and playground | <https://amchuri.github.io/codesculpt/> |

Anything else that uses the CodeSculpt or Sculta name is not ours. In particular:

- There is no Windows `.exe`, `.msi` or installer. On Windows, CodeSculpt runs through npm or WSL.
- There is no other website or domain, no paid version, and no browser extension.
- We never ask you to turn off antivirus, run a downloaded program as administrator, or paste a
  command from a chat message, video or advert.

Copies on other sites can contain malware. Upstream Sculta has had a report of a look-alike site
offering a "Sculta" download that ran a crypto-miner
([wrong-nebula/sculta#821](https://github.com/wrong-nebula/sculta/issues/821)). If you find a site
or package that pretends to be CodeSculpt, report it through the
[Security tab](https://github.com/AmChuri/codesculpt/security) as below.

### Check a download

Each release file has a `.sha256` next to it. The install script checks it for you; to check a file
you downloaded by hand, keep both files in one folder and run:

```bash
shasum -a 256 -c codesculpt-macos-aarch64.tar.gz.sha256   # macOS
sha256sum -c codesculpt-linux-x86_64-musl.tar.gz.sha256   # Linux
```

It must print `OK`. Anything else means the file is not the one we published: delete it.

## Report a vulnerability privately

Use GitHub's private vulnerability reporting: open the repository's
[Security tab](https://github.com/AmChuri/codesculpt/security) and choose **Report a vulnerability**
(or go straight to <https://github.com/AmChuri/codesculpt/security/advisories/new>). The report is
seen only by the maintainers. Please do not put the details in a public issue, pull request or
discussion.

A useful report has:

- the version (`codesculpt --version`), your platform, and how you installed it (release binary,
  install script, Homebrew, npm, or a source build);
- the smallest script, file or MCP/HTTP request that shows the problem, and the exact command;
- what happens, and what you expected instead.

If the **Report a vulnerability** button is missing, open an ordinary issue that asks for a private
way to report, without any details of the problem.

Fixes ship in a new release.

## Supported versions

Only the latest [release](https://github.com/AmChuri/codesculpt/releases/latest) gets security
fixes. The npm package `codesculpt` and the Homebrew formula follow the same releases. If you run an
older version, update before reporting.

## Scope

In scope:

- **The `codesculpt` CLI**: anything a script or an input file can do beyond what the docs say,
  such as reading or writing files outside `--allow-import-dir` or with `--no-fs`, or overwriting a
  slicer-saved `.3mf` without `CODESCULPT_OVERWRITE_SLICER_3MF=1`.
- **MCP `--root` confinement**: `codesculpt-mcp` (native and npm), `codesculpt-print --mcp` and
  `codesculpt-cad --mcp` started with `--root DIR` or `CODESCULPT_MCP_ROOT` must not read or write
  outside those folders, through tool arguments, `load()` in a script, symlinks or `..`.
- **The hosted MCP server** (`codesculpt-mcp --http`): reading or writing the server's own files,
  reaching another session's scene, uploads or downloads, getting past its token, origin, size,
  time, face, session or rate limits, or stopping it with a small request.
- **`codesculpt-server`**: reading host files, getting past its request, size and statement limits,
  or stopping it with a small request.
- **The WASM module and the npm package** (`wasm/codesculpt.wasm`, `lib/`, `bin/`): escaping the
  WebAssembly sandbox, or the Node wrappers touching files or running programs they should not.
- **File importers**: crafted `.glb`, `.obj`, `.stl`, `.3mf`, `.svg`, PNG/PGM, TrueType and `.step`
  (`codesculpt-cad`) files that crash, hang, or use memory beyond the documented import limits
  ([Language, units, and formats](docs/reference/language-and-formats.md#export-and-import-formats)),
  and `.blend` files that run code when read through `load()` or `from-blender` (Blender is started
  with `--factory-startup --disable-autoexec`).
- **Release artefacts**: the install script, the published SHA-256 checksums, and the npm package
  provenance.

Out of scope: bugs in Blender or in a slicer that `codesculpt` starts on your machine, a script
that is slow but stays within the documented run limits, and problems that need an attacker who
can already change your files or environment. Upstream Sculta problems that also affect CodeSculpt
are in scope here.

## Supply chain

Code from upstream Sculta and from outside pull requests is scanned with
[`scripts/upstream_guard.py`](scripts/upstream_guard.py) before it is merged, and every BLOCK finding
needs a recorded human review. The rules (CI and build files, dependencies, prebuilt binaries, and
text aimed at AI agents) are in
[CONTRIBUTING.md](CONTRIBUTING.md#guardrails-for-upstream-ports-and-outside-contributions).
