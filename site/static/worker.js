// The CodeSculpt engine in a Web Worker: the npm WebAssembly build (lib/edge.mjs + wasm/codesculpt.wasm,
// copied next to this site at build time), so long scripts never freeze the page.
// Messages in:  {id, type: "run", code, assets: [[name, Uint8Array], ...], params: {name: value}}
//               {id, type: "export", format: "glb"|"obj"|"stl"|"3mf"|"bambu.3mf"|"html"|"studio.png", file}
// Messages out: {id, type: "result", ok, text, ms, parts, insts, unit, glb, params}
//               {id, type: "file", bytes, customizer}  (customizer: the .html has the script's param() controls)
//               {id, type: "error", message}   and once {type: "ready", ms} when the engine is loaded.
import { loadCodeSculpt } from "../lib/edge.mjs";

const wasmUrl = new URL("../wasm/codesculpt.wasm", import.meta.url);
let modulePromise = null;
let session = null;
// the run behind `session`: a script with param()s and no files exports .html as a customizer page
let lastRun = { code: "", files: false, params: [] };

function compile() {
  const viaBytes = () => fetch(wasmUrl).then((r) => {
    if (!r.ok) throw new Error(`could not load the engine (${r.status} ${r.statusText})`);
    return r.arrayBuffer();
  }).then((b) => WebAssembly.compile(b));
  if (typeof WebAssembly.compileStreaming === "function") {
    return WebAssembly.compileStreaming(fetch(wasmUrl)).catch(viaBytes);
  }
  return viaBytes();
}

async function engine() {
  modulePromise ??= compile().catch((err) => { modulePromise = null; throw err; }); // retry on the next run
  const mod = await modulePromise;
  let e = await loadCodeSculpt(mod);
  if (e._trapped) e = await loadCodeSculpt(mod, { fresh: true });
  return e;
}

function dropSession() {
  if (session) {
    try { session.free(); } catch { /* a trapped engine is replaced on the next run */ }
    session = null;
  }
}

async function run({ code, assets, params }) {
  dropSession();
  const e = await engine();
  const s = e.createSession();
  try {
    for (const [name, bytes] of assets || []) s.insertAsset(name, bytes);
    const t0 = performance.now();
    const values = params && Object.keys(params).length ? params : undefined;
    const obs = s.eval(code, { strict: true, terse: true, params: values });
    const ms = performance.now() - t0;
    const names = Object.keys(obs.parts || {});
    const unit = (/unit=(\w+)/.exec(obs.text || "") || [])[1] || "m";
    const insts = +((/insts=(\d+)/.exec(obs.text || "") || [])[1] || 0); // inst() copies are not in obs.parts
    const shown = obs.ok && (names.length > 0 || insts > 0);
    let glb = null;
    if (shown) glb = s.exportSceneBytes("glb");
    session = shown ? s : null;
    if (!session) s.free();
    lastRun = { code, files: (assets || []).length > 0, params: obs.params || [] };
    const parts = {};
    for (const n of names) {
      const p = obs.parts[n];
      parts[n] = { tris: p.tris, watertight: p.watertight, volume: p.volume, min: p.bbox_min, max: p.bbox_max };
    }
    return { ok: !!obs.ok, text: obs.text || "", ms, parts, insts, unit, warnings: obs.warnings || [], glb, params: obs.params || [] };
  } catch (err) {
    try { s.free(); } catch { /* a trapped engine is evicted by edge.mjs and re-instantiated next run */ }
    return { ok: false, text: "ERR: " + (err && err.message ? err.message : String(err)), ms: 0, parts: {}, unit: "", warnings: [], glb: null, params: [] };
  }
}

let wasmBytes = null;
async function exportFile({ format, file }) {
  if (!session) throw new Error("run a script that makes at least one part first");
  if (format === "studio.png") return { bytes: session.exportStudioPngBytes({ scene: true, size: 720, spp: 16, view: "iso" }) };
  if (format === "html" && lastRun.params.length && !lastRun.files) {
    // the page carries the engine and the script, so its sliders run the model again offline
    wasmBytes ??= await fetch(wasmUrl).then((r) => {
      if (!r.ok) throw new Error(`could not load the engine (${r.status} ${r.statusText})`);
      return r.arrayBuffer();
    }).then((b) => new Uint8Array(b));
    const bytes = session.exportCustomizerHtml({ script: lastRun.code, engine: wasmBytes, scene: true, file: file || "model" });
    return { bytes, customizer: true };
  }
  return { bytes: session.exportSceneBytes(format) };
}

let queue = Promise.resolve();
self.onmessage = (ev) => {
  const msg = ev.data;
  queue = queue.then(async () => {
    try {
      if (msg.type === "run") {
        const r = await run(msg);
        const transfer = r.glb ? [r.glb.buffer] : [];
        self.postMessage({ id: msg.id, type: "result", ...r }, transfer);
      } else if (msg.type === "export") {
        const { bytes, customizer = false } = await exportFile(msg);
        self.postMessage({ id: msg.id, type: "file", bytes, customizer }, [bytes.buffer]);
      }
    } catch (err) {
      self.postMessage({ id: msg.id, type: "error", message: err && err.message ? err.message : String(err) });
    }
  });
};

// load the engine straight away so the first run is fast
const t0 = performance.now();
engine().then(
  () => self.postMessage({ type: "ready", ms: performance.now() - t0 }),
  (err) => self.postMessage({ type: "fatal", message: err && err.message ? err.message : String(err) }),
);
