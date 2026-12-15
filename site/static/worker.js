// The CodeSculpt engine in a Web Worker: the npm WebAssembly build (lib/edge.mjs + wasm/codesculpt.wasm,
// copied next to this site at build time), so long scripts never freeze the page.
// Messages in:  {id, type: "run", code, assets: [[name, Uint8Array], ...]}
//               {id, type: "export", format: "glb"|"obj"|"stl"|"3mf"|"bambu.3mf"|"html"|"studio.png"}
// Messages out: {id, type: "result", ok, text, ms, parts, insts, unit, glb}  {id, type: "file", bytes}
//               {id, type: "error", message}   and once {type: "ready", ms} when the engine is loaded.
import { loadCodeSculpt } from "../lib/edge.mjs";

const wasmUrl = new URL("../wasm/codesculpt.wasm", import.meta.url);
let modulePromise = null;
let session = null;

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

async function run({ code, assets }) {
  dropSession();
  const e = await engine();
  const s = e.createSession();
  try {
    for (const [name, bytes] of assets || []) s.insertAsset(name, bytes);
    const t0 = performance.now();
    const obs = s.eval(code, { strict: true, terse: true });
    const ms = performance.now() - t0;
    const names = Object.keys(obs.parts || {});
    const unit = (/unit=(\w+)/.exec(obs.text || "") || [])[1] || "m";
    const insts = +((/insts=(\d+)/.exec(obs.text || "") || [])[1] || 0); // inst() copies are not in obs.parts
    const shown = obs.ok && (names.length > 0 || insts > 0);
    let glb = null;
    if (shown) glb = s.exportSceneBytes("glb");
    session = shown ? s : null;
    if (!session) s.free();
    const parts = {};
    for (const n of names) {
      const p = obs.parts[n];
      parts[n] = { tris: p.tris, watertight: p.watertight, volume: p.volume, min: p.bbox_min, max: p.bbox_max };
    }
    return { ok: !!obs.ok, text: obs.text || "", ms, parts, insts, unit, warnings: obs.warnings || [], glb };
  } catch (err) {
    try { s.free(); } catch { /* a trapped engine is evicted by edge.mjs and re-instantiated next run */ }
    return { ok: false, text: "ERR: " + (err && err.message ? err.message : String(err)), ms: 0, parts: {}, unit: "", warnings: [], glb: null };
  }
}

function exportFile({ format }) {
  if (!session) throw new Error("run a script that makes at least one part first");
  if (format === "studio.png") return session.exportStudioPngBytes({ scene: true, size: 720, spp: 16, view: "iso" });
  return session.exportSceneBytes(format);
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
        const bytes = exportFile(msg);
        self.postMessage({ id: msg.id, type: "file", bytes }, [bytes.buffer]);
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
