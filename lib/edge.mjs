/**
 * codesculpt/edge — Zero-dependency, pure Web-standard WebAssembly API for CodeSculpt.
 *
 * Works in Cloudflare Workers, Vercel Edge, Netlify Edge, Fastly Compute,
 * Deno Deploy, Supabase Edge Functions, browsers, Web Workers, Bun, and Node.js.
 * Contains zero Node.js built-in imports.
 */

const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8");

let defaultEnginePromise = null;
let defaultFileLoader = null;
let defaultWasmModule = null;
const moduleEngineCache = new WeakMap();

/** @internal Registered by lib/index.mjs for Node.js/Bun/Deno local file loading. */
export function _setDefaultFileLoader(fn) {
  defaultFileLoader = fn;
}

/** @internal Registered by lib/workerd.mjs for zero-boilerplate Cloudflare Workers. */
export function _setDefaultWasmModule(mod) {
  defaultWasmModule = mod;
}

function evictEngine(engine) {
  if (engine._evict) {
    engine._evict();
  }
}

function parseDialectCode(dialect) {
  const norm = String(dialect ?? "pipe").trim().toLowerCase();
  if (norm === "pipe" || norm === "codesculpt-pipe" || norm === "a" || norm === "default") {
    return 0;
  }
  if (norm === "compact" || norm === "dsl" || norm === "codesculpt-dsl" || norm === "b") {
    return 1;
  }
  throw new Error(`unknown dialect '${dialect}' (use 'pipe' or 'compact')`);
}

// Preview sizes cross a u32 WASM boundary. Preserve zero as the default sentinel.
function previewSize(size) {
  if (!Number.isInteger(size) || size < 0 || size > 0xffffffff) {
    throw new RangeError("CodeSculpt preview size must be a non-negative 32-bit integer");
  }
  return size;
}

function nowMs() {
  return typeof performance !== "undefined" && typeof performance.now === "function"
    ? performance.now()
    : Date.now();
}

/** Normalize an export format: `.STL` -> `stl`, `x.bambu.3mf` -> `bambu.3mf`, `x.studio.png` -> `studio.png`. */
function normalizeFormat(format, fallback = "glb") {
  const f = String(format ?? fallback).trim().replace(/^\./, "").toLowerCase();
  if (f === "bambu.3mf" || f.endsWith(".bambu.3mf")) return "bambu.3mf";
  if (f === "studio.png" || f.endsWith(".studio.png")) return "studio.png";
  return f;
}

export class CodeSculptEngine {
  constructor(instance, onTrap = null) {
    this.exports = instance.exports;
    this.memory = instance.exports.memory;
    if (!(this.memory instanceof WebAssembly.Memory)) {
      throw new TypeError("WASM instance is missing CodeSculpt engine export 'memory'");
    }
    if (typeof this.exports.codesculpt_session_new !== "function") {
      throw new TypeError("WASM instance is missing CodeSculpt engine export 'codesculpt_session_new'");
    }
    this._evict = onTrap;
    this._trapped = false;
  }

  _run(fn) {
    try {
      return fn();
    } catch (err) {
      // Rust wasm32-unknown-unknown aborts on trap/OOM, which can leave RefCell
      // state poisoned. Mark trapped and evict this cached instance so the next request recovers cleanly.
      if (typeof WebAssembly !== "undefined" && err instanceof WebAssembly.RuntimeError) {
        this._trapped = true;
        evictEngine(this);
      }
      throw err;
    }
  }

  _withUtf8(str, fn) {
    return this._withBytes(encoder.encode(str ?? ""), fn);
  }

  _withBytes(bytes, fn) {
    return this._run(() => {
      const buf = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes ?? 0);
      const ptr = this.exports.codesculpt_alloc(buf.length) >>> 0;
      try {
        if (buf.length > 0) {
          new Uint8Array(this.memory.buffer, ptr, buf.length).set(buf);
        }
        return fn(ptr, buf.length);
      } catch (err) {
        if (typeof WebAssembly !== "undefined" && err instanceof WebAssembly.RuntimeError) {
          this._trapped = true;
        }
        throw err;
      } finally {
        if (!this._trapped) {
          this.exports.codesculpt_dealloc(ptr, buf.length);
        }
      }
    });
  }

  _readResultBytes() {
    return this._run(() => {
      const ptr = this.exports.codesculpt_result_ptr() >>> 0;
      const len = this.exports.codesculpt_result_len() >>> 0;
      const isErr = this.exports.codesculpt_result_is_err() !== 0;
      const copy = new Uint8Array(this.memory.buffer, ptr, len).slice();
      if (isErr) {
        throw new Error(decoder.decode(copy));
      }
      return copy;
    });
  }

  _readResultString() {
    return decoder.decode(this._readResultBytes());
  }

  /** Return the compact language reference or formal GBNF grammar. */
  spec({ dialect = "pipe", gbnf = false } = {}) {
    return this._run(() => {
      const d = parseDialectCode(dialect);
      this.exports.codesculpt_spec(d, gbnf ? 1 : 0);
      return this._readResultString();
    });
  }

  /** Return progressive on-demand domain spec (`maker|deform|curves|uv|remesh|scene`). */
  specTopic(topic) {
    return this._withUtf8(topic, (ptr, len) => {
      this.exports.codesculpt_spec_topic(ptr, len);
      return this._readResultString();
    });
  }

  /** Create a stateful transactional 3D modeling session. */
  createSession() {
    const id = this._run(() => this.exports.codesculpt_session_new());
    return new CodeSculptSession(this, id);
  }
}

export class CodeSculptSession {
  constructor(engine, id) {
    this._engine = engine;
    this._id = id;
    this._freed = false;
  }

  _checkOpen() {
    if (this._freed) {
      throw new Error("CodeSculptSession has been freed");
    }
  }

  /** Set the session model unit (`m`, `cm`, `mm`, `um`, `in`, `ft`). */
  setUnit(unit) {
    this._checkOpen();
    return this._engine._withUtf8(String(unit), (up, ul) => {
      this._engine.exports.codesculpt_session_set_unit(this._id, up, ul);
      return this._engine._readResultString();
    });
  }

  /** Token-lean observations: healthy parts print one short line (like CLI `--terse`). */
  setTerse(on = true) {
    this._checkOpen();
    if (typeof this._engine.exports.codesculpt_session_set_terse !== "function") {
      throw new Error("terse observations require an updated CodeSculpt WASM binary");
    }
    this._engine._run(() => this._engine.exports.codesculpt_session_set_terse(this._id, on ? 1 : 0));
    return this._engine._readResultString();
  }

  /**
   * Attach an in-memory asset so scripts can reference it by name inside WASM (no filesystem):
   * meshes for `load("name")` (`.glb`, `.obj`, `.stl`) and files read by `outline("x.svg")`,
   * heightmaps and `text3d(font="x.ttf")`.
   */
  insertAsset(name, bytes) {
    this._checkOpen();
    return this._engine._withUtf8(String(name), (np, nl) =>
      this._engine._withBytes(bytes, (dp, dl) => {
        this._engine.exports.codesculpt_session_insert_asset(this._id, np, nl, dp, dl);
        return this._engine._readResultString();
      })
    );
  }

  /** Values for the script's `param()`s in every following eval until changed (`{}` clears them). */
  setParams(values = {}) {
    this._checkOpen();
    if (typeof this._engine.exports.codesculpt_session_set_params !== "function") {
      throw new Error("param() values require an updated CodeSculpt WASM binary");
    }
    return this._engine._withUtf8(JSON.stringify(values ?? {}), (ptr, len) => {
      this._engine.exports.codesculpt_session_set_params(this._id, ptr, len);
      return this._engine._readResultString();
    });
  }

  /** Evaluate CodeSculpt-Pipe (or compact) code transactionally; returns parsed Observation. */
  eval(code, { dialect = "pipe", strict = true, unit, terse, params } = {}) {
    this._checkOpen();
    const d = parseDialectCode(dialect);
    if (terse != null) this.setTerse(terse);
    // `params` hold for this eval only (like CLI `--set`); setParams() keeps values for later evals
    if (params != null) this.setParams(params);
    const t0 = nowMs();
    let text;
    try {
      this._engine._withUtf8(code, (ptr, len) => {
        if (unit == null) {
          this._engine.exports.codesculpt_session_eval(this._id, ptr, len, d, strict ? 1 : 0);
        } else {
          this._engine._withUtf8(String(unit), (up, ul) =>
            this._engine.exports.codesculpt_session_eval_with_unit(this._id, ptr, len, d, strict ? 1 : 0, up, ul)
          );
        }
      });
      text = this._engine._readResultString();
    } finally {
      if (params != null && !this._engine._trapped) this.setParams({});
    }
    const obs = JSON.parse(text);
    const ms = nowMs() - t0;
    obs.elapsed_ms = Number(ms.toFixed(2));
    if (typeof obs.text === "string") {
      obs.text = obs.text.replace("[0.00ms]", `[${ms.toFixed(2)}ms]`);
    }
    return obs;
  }

  /** Inspect current scene state without mutating it. */
  inspect() {
    this._checkOpen();
    this._engine._run(() => this._engine.exports.codesculpt_session_inspect(this._id));
    return JSON.parse(this._engine._readResultString());
  }

  /** Inspect a single named part's invariants, tags, and sync status. */
  inspectPart(part) {
    this._checkOpen();
    return this._engine._withUtf8(String(part || ""), (pp, pl) => {
      this._engine.exports.codesculpt_session_inspect_part(this._id, pp, pl);
      return this._engine._readResultString();
    });
  }

  /** Return `{ rev, stale_render, stale_export, text }` sync freshness status. */
  syncStatus() {
    this._checkOpen();
    this._engine._run(() => this._engine.exports.codesculpt_session_sync_status(this._id));
    return JSON.parse(this._engine._readResultString());
  }

  /** Run deterministic Layer A craftsmanship lint & pairwise assembly contact graph. */
  lint({ includeRawBox = false } = {}) {
    this._checkOpen();
    this._engine._run(() =>
      this._engine.exports.codesculpt_session_lint(this._id, includeRawBox ? 1 : 0)
    );
    return JSON.parse(this._engine._readResultString());
  }

  /** Copy-on-write state control: checkpoint | rollback | undo | reset. */
  tx(action, tag = "") {
    this._checkOpen();
    return this._engine._withUtf8(action, (ap, al) =>
      this._engine._withUtf8(tag ?? "", (tp, tl) => {
        this._engine.exports.codesculpt_session_tx(this._id, ap, al, tp, tl);
        return this._engine._readResultString();
      })
    );
  }

  /**
   * Path-traced studio still (`.studio.png`) of one part or the whole scene (`scene: true`).
   * `size` = width in px (height 7/9 of it; default 900), `view` = `iso|front|back|left|right|top`,
   * `spp` = samples per pixel (default 64). Single-threaded under WASM, so keep size/spp modest.
   */
  exportStudioPngBytes({ part = "", scene = false, size = 0, view = "", spp = 0 } = {}) {
    this._checkOpen();
    if (typeof this._engine.exports.codesculpt_session_export_studio_png !== "function") {
      throw new Error("'.studio.png' export requires an updated CodeSculpt WASM binary");
    }
    return this._engine._withUtf8(part || "", (pp, pl) =>
      // "" = the script's camera() when it has one, else iso; a named view wins over the camera
      this._engine._withUtf8(String(view ?? ""), (vp, vl) => {
        this._engine.exports.codesculpt_session_export_studio_png(
          this._id, pp, pl, scene ? 1 : 0, size >>> 0, vp, vl, spp >>> 0
        );
        return this._engine._readResultBytes();
      })
    );
  }

  /**
   * Animation: `code` runs once per frame with `t` (seconds), `frame`, `frames`, `fps` set; put
   * `animate()` (48 frames at 24 fps), `animate(frames=, fps=, seconds=, turntable=true)` in it.
   * `format` = `gif` (default) | `y4m` | `studio.gif` | `studio.y4m`; `frames`/`fps`/`turntable`
   * override the code. Empty `code` turns the current scene (a turntable). Frame 0 stays in the
   * session. Returns `{ text, bytes }`: frame 0's summary plus one `ANIM:` line, and the file.
   * Single-threaded under WASM, so keep size, frames and spp modest.
   */
  animate(code = "", { format = "gif", scene = false, size = 0, view = "", spp = 0, frames = 0, fps = 0, turntable = false, strict = true } = {}) {
    this._checkOpen();
    if (typeof this._engine.exports.codesculpt_session_animate !== "function") {
      throw new Error("animation requires an updated CodeSculpt WASM binary");
    }
    const raw = this._engine._withUtf8(String(code ?? ""), (cp, cl) =>
      this._engine._withUtf8(String(format ?? "gif"), (fp, fl) =>
        this._engine._withUtf8(String(view ?? ""), (vp, vl) => {
          this._engine.exports.codesculpt_session_animate(
            this._id, cp, cl, fp, fl, scene ? 1 : 0, size >>> 0, vp, vl, spp >>> 0,
            frames >>> 0, Math.round((fps || 0) * 1000) >>> 0, turntable ? 1 : 0, strict ? 1 : 0
          );
          return this._engine._readResultBytes();
        })
      )
    );
    const n = new DataView(raw.buffer, raw.byteOffset, raw.byteLength).getUint32(0, true);
    return { text: decoder.decode(raw.subarray(4, 4 + n)), bytes: raw.slice(4 + n) };
  }

  /**
   * Export bytes for .glb, .step, .3mf, .stl, .obj, .ply, .off, .amf, .x3d, .dae, .usda, .usdz,
   * .svg, .html (self-contained viewer), .bambu.3mf (Bambu Studio project), .studio.png
   * (path-traced still) or .png (quad|front|back|right|left|top|iso).
   */
  exportBytes(format, { part = "", size = 512, view = "quad", spp = 0 } = {}) {
    this._checkOpen();
    const normFmt = normalizeFormat(format, "");
    const normView = String(view ?? "quad").trim();
    if (normFmt === "studio.png") {
      // 512 is the quad-preview default; the studio renderer keeps its own 900px default then.
      return this.exportStudioPngBytes({ part, size: size === 512 ? 0 : size, view: normView, spp });
    }
    const sizeArg = normFmt === "png" ? previewSize(size) : 0;
    if (
      normFmt === "png" &&
      normView.toLowerCase() !== "quad" &&
      typeof this._engine.exports.codesculpt_session_export_png_view === "function"
    ) {
      if (typeof this._engine.exports.codesculpt_session_export_view_png === "function") {
        return this.exportViewPngBytes({ part, size, view: normView });
      }
      return this._engine._withUtf8(part || "", (pp, pl) =>
        this._engine._withUtf8(normView, (vp, vl) => {
          this._engine.exports.codesculpt_session_export_png_view(this._id, pp, pl, vp, vl, sizeArg);
          return this._engine._readResultBytes();
        })
      );
    }
    return this._engine._withUtf8(normFmt, (ep, el) =>
      this._engine._withUtf8(part || "", (pp, pl) => {
        this._engine.exports.codesculpt_session_export(this._id, ep, el, pp, pl, sizeArg);
        return this._engine._readResultBytes();
      })
    );
  }

  /**
   * Export all named scene parts as bytes (`.glb` default; also `.obj`, `.3mf`, `.stl`, `.step`,
   * `.ply`, `.off`, `.amf`, `.x3d`, `.dae`, `.usda`, `.usdz`, `.svg`, `.png`, `.html`, `.bambu.3mf`,
   * `.studio.png`). `opts` applies to `.studio.png`.
   */
  exportSceneBytes(format = "glb", { size = 0, view = "", spp = 0 } = {}) {
    this._checkOpen();
    const ext = normalizeFormat(format);
    if (ext === "studio.png") {
      return this.exportStudioPngBytes({ scene: true, size, view, spp });
    }
    if (ext === "glb" || !this._engine.exports.codesculpt_session_export_scene_format) {
      if (ext !== "glb") {
        throw new Error(`multi-part scene export for '.${ext}' requires updated WASM binary`);
      }
      this._engine._run(() => this._engine.exports.codesculpt_session_export_scene(this._id));
      return this._engine._readResultBytes();
    }
    return this._engine._withUtf8(ext, (ep, el) => {
      this._engine.exports.codesculpt_session_export_scene_format(this._id, ep, el);
      return this._engine._readResultBytes();
    });
  }

  /**
   * A customizer page (`.html`) for the last eval, which must have declared `param()`s: the viewer plus
   * a control per param that runs `script` again in the browser with `engine` (the `codesculpt.wasm`
   * bytes, carried inside the page). `scene` (default true) shows every part, `file` names downloads.
   */
  exportCustomizerHtml({ script, engine, scene = true, unit, file = "model" } = {}) {
    this._checkOpen();
    if (typeof this._engine.exports.codesculpt_session_export_customizer !== "function") {
      throw new Error("customizer pages require an updated CodeSculpt WASM binary");
    }
    const opts = JSON.stringify({ script: String(script ?? ""), scene: !!scene, unit: unit ?? null, file: String(file) });
    return this._engine._withUtf8(opts, (op, ol) =>
      this._engine._withBytes(engine, (ep, el) => {
        this._engine.exports.codesculpt_session_export_customizer(this._id, op, ol, ep, el);
        return this._engine._readResultBytes();
      })
    );
  }

  /** Render a studio PNG preview (`quad|front|back|right|left|top|iso`) of all named scene parts combined. */
  exportScenePngBytes(size = 512, view = "quad") {
    this._checkOpen();
    const sizeArg = previewSize(size);
    const normView = String(view ?? "quad").trim();
    if (
      normView.toLowerCase() !== "quad" &&
      typeof this._engine.exports.codesculpt_session_export_scene_png_view === "function"
    ) {
      if (typeof this._engine.exports.codesculpt_session_export_view_png === "function") {
        return this.exportViewPngBytes({ scene: true, size, view: normView });
      }
      return this._engine._withUtf8(normView, (vp, vl) => {
        this._engine.exports.codesculpt_session_export_scene_png_view(this._id, vp, vl, sizeArg);
        return this._engine._readResultBytes();
      });
    }
    this._engine._run(() =>
      this._engine.exports.codesculpt_session_export_scene_png(this._id, sizeArg)
    );
    return this._engine._readResultBytes();
  }

  /** Render a named view (`quad|front|back|right|left|top|iso`) PNG for a part or the full scene. */
  exportViewPngBytes({ part = "", size = 512, view = "quad", scene = false, markRendered = true } = {}) {
    this._checkOpen();
    const sizeArg = previewSize(size);
    if (!markRendered) {
      if (scene && typeof this._engine.exports.codesculpt_session_export_scene_png_view === "function") {
        return this._engine._withUtf8(view || "quad", (vp, vl) => {
          this._engine.exports.codesculpt_session_export_scene_png_view(this._id, vp, vl, sizeArg);
          return this._engine._readResultBytes();
        });
      }
      if (!scene && typeof this._engine.exports.codesculpt_session_export_png_view === "function") {
        return this._engine._withUtf8(part || "", (pp, pl) =>
          this._engine._withUtf8(view || "quad", (vp, vl) => {
            this._engine.exports.codesculpt_session_export_png_view(this._id, pp, pl, vp, vl, sizeArg);
            return this._engine._readResultBytes();
          })
        );
      }
    }
    return this._engine._withUtf8(part || "", (pp, pl) =>
      this._engine._withUtf8(view || "quad", (vp, vl) => {
        this._engine.exports.codesculpt_session_export_view_png(
          this._id,
          pp,
          pl,
          sizeArg,
          vp,
          vl,
          scene ? 1 : 0
        );
        return this._engine._readResultBytes();
      })
    );
  }

  /** Whether the loaded WASM module supports deferred render-freshness tracking. */
  canMarkRendered() {
    return typeof this._engine.exports.codesculpt_session_mark_rendered === "function";
  }

  /** Record that the current scene revision has been visually rendered (e.g. after writing a PNG). */
  markRendered() {
    this._checkOpen();
    if (typeof this._engine.exports.codesculpt_session_mark_rendered === "function") {
      this._engine._run(() => this._engine.exports.codesculpt_session_mark_rendered(this._id));
      this._engine._readResultString();
    }
  }

  /** Render a 1200x900 engineering SVG blueprint of all named scene parts combined. */
  exportSceneSvg() {
    this._checkOpen();
    this._engine._run(() => this._engine.exports.codesculpt_session_export_scene_svg(this._id));
    return this._engine._readResultString();
  }

  /** Compute MeshInvariants JSON for the current or named part. */
  invariants(part = "") {
    this._checkOpen();
    this._engine._withUtf8(part || "", (pp, pl) => {
      this._engine.exports.codesculpt_session_invariants(this._id, pp, pl);
    });
    return JSON.parse(this._engine._readResultString());
  }

  /** Compile (lazily cached) geometric facts (planes, bores/bosses, symmetry, wall thickness) for a part. */
  features(part = "") {
    this._checkOpen();
    this._engine._withUtf8(part || "", (pp, pl) => {
      this._engine.exports.codesculpt_session_features(this._id, pp, pl);
    });
    return JSON.parse(this._engine._readResultString());
  }

  /**
   * Inspect a mesh file attached with `insertAsset(name, bytes)` (`.glb`, `.gltf` with its buffer
   * files attached next to it, `.3mf`, `.obj`, `.stl`, `.ply`, `.off`),
   * read in the session unit, as native `codesculpt inspect --json` reports it:
   * `{ ok, elapsed_ms, part, unit, invariants, features, text, plates?, parts? }`.
   * `yup` (true/false) overrides the GLB axis guess; `full` searches planes and cylinders on any mesh size.
   */
  inspectAsset(name, { yup = null, full = false } = {}) {
    this._checkOpen();
    if (typeof this._engine.exports.codesculpt_session_inspect_asset !== "function") {
      throw new Error("inspecting a mesh file requires an updated CodeSculpt WASM binary");
    }
    const yupCode = yup == null ? 0 : yup ? 1 : 2;
    const t0 = nowMs();
    this._engine._withUtf8(String(name), (kp, kl) => {
      this._engine.exports.codesculpt_session_inspect_asset(this._id, kp, kl, yupCode, full ? 1 : 0);
    });
    const report = JSON.parse(this._engine._readResultString());
    const ms = nowMs() - t0;
    report.elapsed_ms = Number(ms.toFixed(2));
    if (typeof report.text === "string") {
      report.text = report.text.replace("[0.00ms]", `[${ms.toFixed(2)}ms]`);
    }
    return report;
  }

  /**
   * `codesculpt convert` for a mesh file attached with `insertAsset(key, bytes)`: read it into this
   * new, empty session and return `{ report, bytes }`, the bytes in the format of `output`'s
   * extension (`.glb .obj .stl .3mf .bambu.3mf .step .ply .off .amf .x3d .dae .usda .usdz .html`).
   * `from` is the unit of files without one (default mm), `to` the output unit (default `from`),
   * `scene` keeps every part (else one merged part), `input` is the name the report shows.
   */
  convertAsset(key, output, { from = "mm", to = null, scene = false, yup = null, input = null } = {}) {
    this._checkOpen();
    if (typeof this._engine.exports.codesculpt_session_convert_load !== "function") {
      throw new Error("converting a mesh file requires an updated CodeSculpt WASM binary");
    }
    const args = JSON.stringify({ key: String(key), output: String(output), input: input ?? String(key), from, to, scene: !!scene, yup });
    const report = this._engine._withUtf8(args, (ap, al) => {
      this._engine.exports.codesculpt_session_convert_load(this._id, ap, al);
      return JSON.parse(this._engine._readResultString());
    });
    const bytes = this._engine._withUtf8(report.format, (fp, fl) => {
      this._engine.exports.codesculpt_session_convert_bytes(this._id, fp, fl, scene ? 1 : 0);
      return this._engine._readResultBytes();
    });
    return { report, bytes };
  }

  /** Free session memory in the WASM heap. */
  free() {
    if (!this._freed) {
      this._freed = true;
      if (!this._engine._trapped) {
        this._engine._run(() => this._engine.exports.codesculpt_session_free(this._id));
      }
    }
  }
}

function isWebUrl(source) {
  if (source instanceof URL) {
    return source.protocol !== "file:";
  }
  if (typeof source === "string") {
    return /^(?:https?|blob|data):/i.test(source);
  }
  return false;
}

async function instantiateFromResponse(res) {
  if (!res.ok) {
    throw new Error(`Failed to fetch CodeSculpt WASM (${res.status} ${res.statusText})`);
  }
  // Some runtimes accept only this exact header for streaming compilation.
  const contentType = res.headers.get("content-type");
  if (
    typeof WebAssembly.instantiateStreaming === "function" &&
    contentType === "application/wasm"
  ) {
    const { instance } = await WebAssembly.instantiateStreaming(res, {});
    return new CodeSculptEngine(instance);
  }
  const bytes = await res.arrayBuffer();
  const { instance } = await WebAssembly.instantiate(bytes, {});
  return new CodeSculptEngine(instance);
}

async function instantiateSource(rawSource) {
  const source = await rawSource;

  if (source instanceof CodeSculptEngine) {
    return source;
  }
  if (source instanceof WebAssembly.Instance) {
    return new CodeSculptEngine(source);
  }
  if (source instanceof WebAssembly.Module) {
    // Pre-compiled WebAssembly.Module path (Cloudflare Workers, Vercel Edge, Fastly, etc.)
    const instance = await WebAssembly.instantiate(source, {});
    return new CodeSculptEngine(instance);
  }
  if (source instanceof ArrayBuffer || ArrayBuffer.isView(source)) {
    const { instance } = await WebAssembly.instantiate(source, {});
    return new CodeSculptEngine(instance);
  }
  if (typeof Response !== "undefined" && source instanceof Response) {
    return instantiateFromResponse(source);
  }

  // String / URL / omitted default
  if (source != null) {
    if (!isWebUrl(source) && defaultFileLoader) {
      const bytes = await defaultFileLoader(source);
      if (bytes) {
        const { instance } = await WebAssembly.instantiate(bytes, {});
        return new CodeSculptEngine(instance);
      }
    }
    if (typeof fetch === "function") {
      return instantiateFromResponse(await fetch(source));
    }
    throw new Error(
      `Cannot load CodeSculpt WASM from "${source}" in this runtime. Pass a WebAssembly.Module, Uint8Array, ArrayBuffer, or Response.`
    );
  }

  // Default source (no argument passed)
  if (defaultFileLoader) {
    const bytes = await defaultFileLoader(undefined);
    if (bytes) {
      const { instance } = await WebAssembly.instantiate(bytes, {});
      return new CodeSculptEngine(instance);
    }
  }
  if (typeof fetch === "function") {
    try {
      const defaultUrl = new URL("../wasm/codesculpt.wasm", import.meta.url);
      return await instantiateFromResponse(await fetch(defaultUrl));
    } catch (err) {
      throw new Error(
        `CodeSculpt WASM could not be auto-loaded in this runtime (${err instanceof Error ? err.message : String(err)}). ` +
          `Pass a pre-compiled WebAssembly.Module (e.g. \`import wasm from "codesculpt/wasm"; await loadCodeSculpt(wasm)\`), Uint8Array, Response, or URL.`
      );
    }
  }
  throw new Error(
    `CodeSculpt WASM could not be auto-loaded in this runtime. ` +
      `Pass a WebAssembly.Module (e.g. \`import wasm from "codesculpt/wasm"; await loadCodeSculpt(wasm)\`), Uint8Array, ArrayBuffer, or Response.`
  );
}

/**
 * Load and instantiate the CodeSculpt WASM engine (cached by default).
 *
 * Accepts a pre-compiled `WebAssembly.Module` (Cloudflare Workers / Edge),
 * `WebAssembly.Instance`, `Uint8Array` / `ArrayBuffer`, `Response` (or `fetch()` Promise),
 * `URL` / path string, or omitted to auto-load bundled `wasm/codesculpt.wasm`.
 */
export async function loadCodeSculpt(wasmSource, { fresh = false } = {}) {
  if (!fresh && wasmSource == null && defaultEnginePromise) {
    return defaultEnginePromise;
  }

  let effectiveSource = wasmSource ?? defaultWasmModule;
  if (effectiveSource != null && typeof effectiveSource.then === "function") {
    effectiveSource = await effectiveSource;
  }

  if (!fresh) {
    if (wasmSource == null && defaultEnginePromise) {
      return defaultEnginePromise;
    }
    if (effectiveSource instanceof WebAssembly.Module) {
      const cached = moduleEngineCache.get(effectiveSource);
      if (cached) return cached;
    }
  }

  let loader;
  const evict = () => {
    if (defaultEnginePromise === loader) defaultEnginePromise = null;
    if (
      effectiveSource instanceof WebAssembly.Module &&
      moduleEngineCache.get(effectiveSource) === loader
    ) {
      moduleEngineCache.delete(effectiveSource);
    }
  };

  loader = instantiateSource(effectiveSource).then((engine) => {
    if (!fresh && !(effectiveSource instanceof CodeSculptEngine)) {
      engine._evict = evict;
    }
    return engine;
  });

  if (!fresh) {
    if (effectiveSource instanceof WebAssembly.Module) {
      moduleEngineCache.set(effectiveSource, loader);
      if (wasmSource == null && !defaultEnginePromise) {
        defaultEnginePromise = loader;
      }
    } else if (wasmSource == null) {
      defaultEnginePromise = loader;
    }
    loader.catch(evict);
  }

  return loader;
}

async function acquireHealthyEngine(wasmSource) {
  let engine = await loadCodeSculpt(wasmSource);
  if (engine._trapped) {
    engine = await loadCodeSculpt(wasmSource, { fresh: true });
  }
  return engine;
}

/** One-shot helper: evaluate CodeSculpt-Pipe script and return Observation. */
export async function evalPipe(code, opts = {}) {
  const engine = await acquireHealthyEngine(opts.wasm);
  const s = engine.createSession();
  try {
    return s.eval(code, opts);
  } finally {
    s.free();
  }
}

/** One-shot helper: evaluate script and export bytes (.glb/.step/.3mf/.stl/.obj/.svg/.png/.html/.bambu.3mf/.studio.png). */
export async function exportMesh(code, format = "glb", opts = {}) {
  const engine = await acquireHealthyEngine(opts.wasm);
  const s = engine.createSession();
  try {
    s.eval(code, opts);
    if (opts.scene) {
      const ext = normalizeFormat(format);
      if (ext === "png") return s.exportScenePngBytes(opts.size ?? 512, opts.view ?? "quad");
      if (ext === "svg") return encoder.encode(s.exportSceneSvg());
      return s.exportSceneBytes(ext, opts);
    }
    return s.exportBytes(format, opts);
  } finally {
    s.free();
  }
}

/** One-shot helper: evaluate script and render a 4-view studio PNG (Uint8Array). */
export async function renderPng(code, size = 512, opts = {}) {
  return exportMesh(code, "png", { ...opts, size });
}

/** One-shot helper: evaluate script and render a 1200x900 engineering SVG blueprint string. */
export async function drawSvg(code, opts = {}) {
  const bytes = await exportMesh(code, "svg", opts);
  return decoder.decode(bytes);
}

/** Return the compact language reference or formal GBNF grammar. */
export async function getSpec(opts = {}) {
  const engine = await loadCodeSculpt(opts.wasm);
  return engine.spec(opts);
}

/** Return progressive on-demand domain spec (`maker|deform|curves|uv|remesh|scene`). */
export async function getSpecTopic(topic, opts = {}) {
  const engine = await loadCodeSculpt(opts.wasm);
  return engine.specTopic(topic);
}
