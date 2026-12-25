# MCP, JS/TS/Edge, and HTTP API reference

Exact interface contracts verified against `AmChuri/codesculpt` `v0.8.0` (`crates/codesculpt-mcp/src/main.rs`, `bin/codesculpt-mcp.mjs`, `lib/edge.mjs`, `lib/workerd.mjs`, `lib/index.mjs`, `lib/index.d.ts`, and `crates/codesculpt-server/src/main.rs`).

## MCP stdio JSON-RPC 2.0 API

- **Executables**: native `codesculpt-mcp` (`crates/codesculpt-mcp`) or npm WASM `codesculpt-mcp` / `codesculpt mcp` (`bin/codesculpt-mcp.mjs`).
- **Transport**: newline-delimited JSON-RPC 2.0 over stdin/stdout.
- **Frame limit** (native server): a single request line larger than 16 MiB is rejected with JSON-RPC error `-32600`; the rest of the line is drained and the session stays usable.
- **Protocol version**: `"2024-11-05"`.
- **Server identity**: `{ "name": "codesculpt-mcp", "version": "0.8.0" }`.
- **Supported methods**: `initialize`, `ping`, `tools/list`, `tools/call`, `prompts/list`, `prompts/get`, `resources/list`, `resources/read` (see [Prompts and resources](#mcp-prompts-and-resources)).
- **Token cost**: the four tool definitions are about 1,480 `o200k` tokens: 1,484 for the native `codesculpt-mcp` and 1,444 for the npm server, which has no `print` argument (compact JSON of the `tools/list` result, counted with tiktoken `o200k_base` on 2026-12-25). 972 of them are the `CodeSculpt-Pipe` spec that `eval`'s description embeds (`codesculpt spec`); topic specs load on demand through `inspect({ topic })`.
- **File-access roots (opt-in)**: start either server with `--root DIR` (repeatable) or `CODESCULPT_MCP_ROOT=DIR[:DIR]` to confine `eval.out`, `export.path`/`paths`, and `load()`/`import()` files to those folders. Symlinks (including dangling links) are resolved and `..` is collapsed before the check; a request with any path outside the roots is refused whole, before anything is written. A relative path resolves against the server's working folder; a server started outside every root (as MCP clients often start it) works in the first root, so `out: ["b.glb"]` writes `<root>/b.glb`. Without a root the servers keep their unrestricted behaviour. The native `codesculpt-mcp`, `codesculpt-print --mcp` and `codesculpt-cad --mcp` exit 2 when a root is blank, a `--root` has no folder, or a root is not an existing folder. Recommended whenever an agent can be steered by untrusted content.
- **Same roots for `codesculpt-print --mcp` and `codesculpt-cad --mcp`**: both accept the same `--root DIR` / `CODESCULPT_MCP_ROOT` and apply it to every file a tool reads or writes: `input` files, `out` and `heatmap_out`, and `load()`/`import()` inside scripts. Any argument after `--mcp` other than `--root` is a usage error (exit 2), so a typo cannot start an unrestricted server.

### MCP tools

| Tool | Arguments | Defaults / behavior |
| --- | --- | --- |
| `eval` | `{ code: string, strict?: boolean, strict_expect?: boolean, out?: string[], params?: object, part?: string, scene?: boolean, size?: integer, view?: "quad" \| "front" \| "back" \| "right" \| "left" \| "top" \| "iso", print?: string \| true }` | `strict` defaults to `true`. Executes `CodeSculpt-Pipe` transactionally with auto-rollback on error or strict invariant failure. Scalar variables persist across calls (and roll back with `tx`); `_`-prefixed mesh vars stay local. Embeds `SPEC_PIPE` in the tool description. `out` exports or renders the listed paths in the same call (`.png` also returns inline). `scene: true` includes all named parts; `size` and `view` apply to fused previews. `params` gives values for the script's `param()`s for this call, e.g. `{"width": 80, "name": "BEN"}` (see [Parameters](language-and-formats.md#parameters-param)); with params, an `.html` in `out` is a customizer page. `print` (native `codesculpt-mcp` only) appends one print-check line for the whole plate: `"a1"`, `"p1s/petg"`, or `true` for the default `a1/pla`, giving `PRINT a1/pla: ok` or `PRINT a1/pla: 2 issues: ...`; an unknown name gives `PRINT: unknown printer 'nope' (...)`. See [Check that a model will print](../how-to/print-and-share.md#check-that-a-model-will-print---print). `strict_expect: true` (native `codesculpt-mcp` only; default `false`) makes a failed [`expect()`](language-and-formats.md#requirements-expect) check an error that rolls the call back; without it the failures are `EXPECT FAIL line N: ...` lines in the result. |
| `inspect` | `{ topic?: "maker" \| "deform" \| "curves" \| "uv" \| "normals" \| "remesh" \| "scene", part?: string, lint?: boolean }` | With no `topic`, `part`, or `lint`, returns compact scene state, invariants, and tags. `part` returns that part's compiled features. `lint: true` runs Layer A craftsmanship checks and the pairwise contact graph. With `topic`, returns the domain specification for that topic. |
| `tx` | `{ action: "checkpoint" \| "rollback" \| "undo" \| "reset", tag?: string }` | `tag` defaults to `"default"`. Mutates or restores O(1) `Arc<PolyMesh>` scene snapshots (including scalar variables and `Scene.unit`). |
| `export` | `{ path?: string, paths?: string[], part?: string, scene?: boolean, size?: integer, view?: "quad" \| "front" \| "back" \| "right" \| "left" \| "top" \| "iso" }` | Writes `.glb`, `.step`, `.3mf`, `.bambu.3mf` (multi-colour project for Bambu Studio, OrcaSlicer, PrusaSlicer and Cura), `.html` viewer, `.studio.png`, `.stl`, `.obj`, `.ply`, `.off`, `.amf`, `.x3d`, `.dae`, `.usda`, `.usdz`, `.svg`, `.blend` (via local Blender bridge), or `.png` (`size` defaults to `512`). Provide `path` and/or a non-empty `paths` array; omitting both returns `ERR: missing 'path' or non-empty 'paths'`. Named `view` selects the PNG camera. When `scene: true`, exports or renders all named parts together. |

Both servers reject unknown arguments and incorrect types before executing the tool. For example, `"scene": "true"` returns `ERR: 'scene' must be a boolean, got "true"`. Omit optional settings or pass `null` to use their defaults. For exports, choose either a named `part` or `scene: true`. A failed argument check leaves the scene and output files unchanged.

### MCP prompts and resources

Both servers, and the hosted one, also offer prompts and resources. They are not tools, so `tools/list` and its token cost stay the same; a client shows them only when the user picks one.

| Prompt | Arguments (all optional) | What it asks for |
| --- | --- | --- |
| `print-part` | `part` (what to make), `printer` (default `a1`) | A part in millimetres standing on z = 0, its requirements as `expect()` lines (size, wall, on the bed, `printable=`), evaluated until `WT=ok NM=0` and `EXPECT n/n ok`, then a `.bambu.3mf` and a `.png` preview. |
| `fit-parts` | `parts`, `fit` (`press`, `snug`, `slip` (default), `loose`) | Parts that fit together after printing: the joint recipes or `fit()` clearances, `expect(a, fits=b, clearance=...)` checked assembled, then laid flat and exported together. |
| `review-model` | `part` (default every part) | `inspect(lint=true)`, a quad and an iso picture, and a look for wrong proportions, floating pieces or missing holes before the final export. |

`prompts/get` with another name, an argument the prompt does not have, or a non-string value is error `-32602`.

Resources: `codesculpt://spec` is the `CodeSculpt-Pipe` spec (the text of `codesculpt spec`), and `codesculpt://spec/<topic>` is one topic of `inspect({ topic })`: `maker`, `deform`, `curves`, `uv`, `remesh`, `scene`, `expect`, `params`, `anim` (`mimeType` `text/plain`). These are compiled into the server: `resources/read` serves only those URIs and answers every other one, a `file://` URI or a path included, with error `-32002`, so a resource never reads a file, inside a `--root` or not.

## MCP over HTTP (`codesculpt-mcp --http`)

- **Transport**: MCP Streamable HTTP on `/mcp` (`POST` JSON-RPC, answered as JSON or, for clients that accept only `text/event-stream`, one SSE event; `GET` 405; `DELETE` ends the session). Sessions via the `Mcp-Session-Id` header.
- **Protocol versions**: `2025-11-25`, `2025-06-18`, `2025-03-26`, `2024-11-05` (an unknown requested version is answered with the newest).
- **Prompts and resources**: the same as stdio (above). A download link is not a resource: `resources/read` refuses it like any other URI; fetch it with `GET`.
- **Tools**: the four tools above, same descriptions and handlers, plus `upload { name, data? }`. Paths are file names; files come back as download links (`GET /dl/<id>/<name>`, 15 min), small ones also as embedded resources, PNG previews inline. `load()` reads only uploaded files and the built-in `flower.png` and `mandala.svg`.
- **Limits**: body 16 MiB, 30 s per call (then the session's scene is reset), 500,000 faces per session, 64 sessions with a 30 min idle TTL and LRU eviction, 600 requests per minute per IP, optional bearer token. All configurable; see [How to run CodeSculpt as a remote MCP server](../how-to/remote-mcp.md).

## JavaScript / TypeScript / Edge WASM API (`codesculpt`)

Zero runtime dependencies and zero top-level `node:*` imports.

### Package entry points (`package.json` `exports`)

| Import / Condition | Target | Behavior |
| --- | --- | --- |
| `"codesculpt"` (`workerd`) | `lib/workerd.mjs` | Zero-boilerplate Cloudflare Workers entry; statically imports `../wasm/codesculpt.wasm`. |
| `"codesculpt"` (`edge-light`, `fastly`, `browser`) or `"codesculpt/edge"` | `lib/edge.mjs` | Pure Web-standard loader (zero `node:*` references); accepts `WebAssembly.Module`, `Response`, `Uint8Array`, or URL. |
| `"codesculpt"` (`node`, `default`) | `lib/index.mjs` | Universal entry with lazy local-file loader for Node.js (`>=18`), Bun, and Deno. |
| `"codesculpt/codesculpt.wasm"` / `"codesculpt/wasm"` | `wasm/codesculpt.wasm` | Prebuilt `wasm32-unknown-unknown` module (`lib/wasm.d.ts` typed as `WebAssembly.Module`). |

### Top-level functions

| Function | Signature | Return type |
| --- | --- | --- |
| `loadCodeSculpt` | `loadCodeSculpt(wasmSource?: WasmSource, opts?: LoadCodeSculptOptions)` | `Promise<CodeSculptEngine>` |
| `evalPipe` | `evalPipe(code: string, opts?: EvalOptions)` | `Promise<CodeSculptObservation>` |
| `exportMesh` | `exportMesh(code: string, format?: "glb" \| "step" \| "stp" \| "3mf" \| "stl" \| "obj" \| "svg" \| "png" \| "html" \| "htm" \| "bambu.3mf" \| "studio.png", opts?: ExportOptions)` | `Promise<Uint8Array>` |
| `renderPng` | `renderPng(code: string, size?: number, opts?: ExportOptions)` | `Promise<Uint8Array>` |
| `drawSvg` | `drawSvg(code: string, opts?: ExportOptions)` | `Promise<string>` |
| `getSpec` | `getSpec(opts?: SpecOptions)` | `Promise<string>` |
| `getSpecTopic` | `getSpecTopic(topic: string, opts?: TopicOptions)` | `Promise<string>` |

### Exported TypeScript types (`lib/index.d.ts`)

- `WasmSource`: `WebAssembly.Module | WebAssembly.Instance | CodeSculptEngine | ArrayBuffer | ArrayBufferView | Response | URL | string` (or a `Promise` resolving to any of those).
- `LoadCodeSculptOptions`: `{ fresh?: boolean }` (`fresh: true` creates a new `WebAssembly.Instance` instead of reusing the cached engine).
- `SessionEvalOptions`: `{ dialect?: CodeSculptDialect; strict?: boolean; unit?: CodeSculptUnit | string; terse?: boolean }` (`strict` defaults to `true`, `dialect` defaults to `"pipe"`; `terse: true` gives one short line per healthy part, like `--terse`, and stays on for the session).
- `EvalOptions extends SessionEvalOptions`: adds `{ wasm?: WasmSource }`.
- `ExportOptions extends EvalOptions`: adds `{ part?: string; scene?: boolean; size?: number; view?: CodeSculptView | string; spp?: number }` (`scene: true` exports all named parts; `size` is the PNG size, default `512`, or the `.studio.png` width, default `900`; `spp` is samples per pixel for `.studio.png`, default `64`).
- `StudioPngOptions`: `{ part?: string; scene?: boolean; size?: number; view?: CodeSculptView | string; spp?: number }`.
- `EngineSpecOptions`: `{ dialect?: CodeSculptDialect; gbnf?: boolean }`; `SpecOptions extends EngineSpecOptions` adds `{ wasm?: WasmSource }`.
- `TopicOptions`: `{ wasm?: WasmSource }`.
- `CodeSculptObservation`: `{ ok: boolean; elapsed_ms: number; parts: Record<string, CodeSculptInvariants>; diff: string; warnings: string[]; text: string }`.
- `CodeSculptInvariants`: `{ verts, edges, faces, tris, watertight, non_manifold_edges, boundary_edges, euler, genus, consistent_winding, degenerate_faces, nan_verts, components, signed_volume, volume, surface_area, bbox_min, bbox_max, size, tags }`.

### `CodeSculptEngine`, `CodeSculptSession`, and isolate trap recovery

- `engine.spec(opts?: EngineSpecOptions): string`: returns the compiled language specification or GBNF grammar.
- `engine.specTopic(topic: string): string`: returns the domain specification for `"maker"` / `"recipes"`, `"deform"`, `"curves"`, `"uv"` / `"normals"`, `"remesh"`, or `"scene"`.
- `engine.createSession(): CodeSculptSession`: allocates a stateful WASM scene session.
- `session.setUnit(unit: CodeSculptUnit | string): string`: sets the session model unit (`m|cm|mm|um|in|ft`).
- `session.setTerse(on?: boolean): string`: token-lean observations, like CLI `--terse`.
- `session.eval(code, { params })` and `session.setParams(values): string`: values for the script's `param()`s (`{ width: 80, name: "BEN" }`), like CLI `--set`. `eval`'s `params` hold for that call; `setParams` holds until changed (`{}` clears). The observation's `params` lists them.
- `session.exportCustomizerHtml({ script, engine, scene = true, unit, file = "model" }): Uint8Array`: after an eval that declared params, a customizer page for `script`; `engine` is the `codesculpt.wasm` bytes the page carries, `file` names its downloads.
- `session.insertAsset(name: string, bytes: Uint8Array): string`: attaches a file by name (WASM has no filesystem): meshes for `load("name")` (`.glb`, `.obj`, `.stl`, `.3mf`), SVGs for `outline()`, pictures for `heightmap()` and `trace()`, fonts for `text3d(font=)`.
- `session.eval(code: string, opts?: SessionEvalOptions): CodeSculptObservation`: evaluates code against the persistent scene.
- `session.inspect(): CodeSculptObservation`: returns the current scene observation without mutating state.
- `session.inspectPart(part: string): string`: one part's invariants, tags and sync status.
- `session.syncStatus(): CodeSculptSyncStatus`: revision and render/export staleness.
- `session.lint(opts?: { includeRawBox?: boolean }): CodeSculptLintReport`: Layer A craftsmanship lint and the assembly contact graph.
- `session.tx(action: "checkpoint" | "rollback" | "undo" | "reset", tag?: string): string`: manages O(1) scene snapshots.
- `session.exportBytes(format, opts?: { part?: string; size?: number; view?: string; spp?: number }): Uint8Array`: exports a single part or visual render in any `exportMesh` format.
- `session.exportSceneBytes(format?, opts?: { size?: number; view?: string; spp?: number }): Uint8Array`: exports all named parts together (`.glb` by default, a multi-node scene graph; also `.obj`, `.3mf`, `.stl`, `.step`, `.ply`, `.off`, `.amf`, `.x3d`, `.dae`, `.usda`, `.usdz`, `.svg`, `.png`, `.html`, `.bambu.3mf`, `.studio.png`).
- `session.exportStudioPngBytes(opts?: StudioPngOptions): Uint8Array`: path-traced `.studio.png` of a part or the whole scene (one core in WASM, so slower than native).
- `session.exportScenePngBytes(size?, view?)`, `session.exportViewPngBytes(opts?)`: PNG previews of the whole scene or of one part; `session.markRendered()` records that the current revision was rendered.
- `session.exportSceneSvg(): string`: 1200 x 900 dimensioned SVG blueprint of all named parts.
- `session.invariants(part?: string): CodeSculptInvariants`: returns structured invariants for the specified or last-modified part.
- `session.features(part?: string): CodeSculptFeaturesResult`: compiled, cached CAD facts (planes, bores/bosses, symmetry, wall thickness).
- `session.inspectAsset(name: string, opts?: { yup?: boolean | null; full?: boolean }): CodeSculptFileInspection`: the report of `codesculpt inspect --json` for a mesh file attached with `insertAsset` (`.glb`, `.gltf` with its buffer files attached under its folder, `.3mf`, `.obj`, `.stl`, `.ply`, `.off`), read in the session unit.
- `session.convertAsset(key: string, output: string, opts?: { from?: string; to?: string | null; scene?: boolean; yup?: boolean | null; input?: string }): { report: CodeSculptConvertReport; bytes: Uint8Array }`: `codesculpt convert` for a mesh file attached with `insertAsset`, in a new, empty session: `bytes` is the file in the format of `output`'s extension, `report` has `text`, `unit`, `parts`, `notes` and `format`. `from` (default `"mm"`) is the unit of a file without one, `to` (default `from`) the output unit, `scene` keeps every part.
- `session.free(): void`: releases the WASM-allocated session handle.
- **Trap recovery:** If any WASM call throws `WebAssembly.RuntimeError` (e.g. out-of-memory), `CodeSculptEngine` automatically evicts itself from internal caches so subsequent calls instantiate a clean `WebAssembly.Instance`.

## `codesculpt-server` HTTP/1.1 API (opt-in crate)

Binary built with `cargo build --profile static-release -p codesculpt-server` (excluded from `default-members`).

### Configuration

| CLI flag | Environment variable | Default | Constraints |
| --- | --- | --- | --- |
| `--bind`, `-b` | `CODESCULPT_BIND` | `127.0.0.1:8080` (`Dockerfile` sets `0.0.0.0:8080`) | TCP `host:port` bind address. |
| `--workers`, `-w` | `CODESCULPT_WORKERS` | `available_parallelism().clamp(1, 8)` | Clamped to `1..=64`. |

### Routes

| Method and path | Request | Response |
| --- | --- | --- |
| `GET /health` | None | `200 OK` JSON: `{"status":"ok","version":"0.8.0","workers":N}` |
| `GET /spec` | Optional query `gbnf=1`, `dialect=compact`, or `topic=<name>` | `200 OK` `text/plain; charset=utf-8` |
| `POST /v1/eval` | JSON `{ code, strict?, dialect?, format?, size?, part?, unit?, assets? }` | `format="json"` (default) returns JSON (`ok`, `elapsed_ms`, `text`, `parts`, `diff`, `warnings`); `format="text"` returns `text/plain`; `glb`, `obj`, `stl`, `3mf`, `step`/`stp`, `png`, `svg` return binary + `X-CodeSculpt-*` headers. |
| `POST /v1/process` | JSON `{ asset_base64, input_format?, output_format?, size?, yup?, scale?, center_z0?, decimate?, target_faces?, unit? }` | `scale` accepts a uniform number or `[sx, sy, sz]`; `target_faces` works with or without `decimate`. Returns binary mesh/render (`output_format` defaults to `"glb"`) + `X-CodeSculpt-*` headers. |

### Binary response headers

- `X-CodeSculpt-Exec-Ms`: execution duration in milliseconds.
- `X-CodeSculpt-Watertight`: `true` or `false`.
- `X-CodeSculpt-NonManifold`: integer count of non-manifold edges.
- `X-CodeSculpt-Verts`: integer vertex count.
- `X-CodeSculpt-Faces`: integer face count.

### Hardcoded limits and error status codes

| Limit / guard | Value in `crates/codesculpt-server/src/main.rs` | HTTP status on violation |
| --- | --- | --- |
| Host filesystem access | `scene.allow_fs_import = false` (assets via base64 only) | `422 Unprocessable Entity` |
| Max statements per request | `scene.max_statements = 1_024` | `422 Unprocessable Entity` |
| Max request body size | `MAX_BODY_BYTES = 16 MiB` (`16 * 1024 * 1024`) | `413 Payload Too Large` |
| Max header line / header count | `16 KiB` per line, `128` lines, `64` unique headers | `431 Request Header Fields Too Large` |
| Chunked request bodies | Rejected (`Content-Length` required) | `501 Not Implemented` |
| Worker queue capacity | `workers * 8` bounded `sync_channel` | `503 Service Unavailable` |
| Socket read/write timeouts | `15` seconds each | Connection closed |
| Worker panic recovery | `std::panic::catch_unwind` | `500 Internal Server Error` |
