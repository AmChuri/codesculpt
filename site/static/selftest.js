// Playground self-test: every example through the same worker the playground uses, every export,
// share links, the error/fix path, the highlighter and one viewer draw. Results go into the page
// (table + <html data-selftest="pass|fail" data-results="...">) so a headless browser can read them.
import { Engine, assetMap } from "./engine.js";
import { Viewer, parseGLB } from "./viewer.js";
import { highlight } from "./highlight.js";
import { encodeScript, decodeHash } from "./share.js";

const DATA = JSON.parse(document.getElementById("examples").textContent);
const assets = assetMap(DATA.assets);
// as in the playground: an example's own files (logo.svg, flower.png) go only with a script that names them
const scriptAssets = (code) => new Map([...assets].filter(([name]) => code.includes(name)));
const rows = document.getElementById("st-rows");
const results = [];

function record(name, status, details) {
  results.push({ name, status, details });
  const tr = document.createElement("tr");
  tr.innerHTML = `<td></td><td class="${status}">${status.toUpperCase()}</td><td></td>`;
  tr.children[0].textContent = name;
  tr.children[2].textContent = details;
  rows.append(tr);
}
async function check(name, fn) {
  const t0 = performance.now();
  try {
    const d = await fn();
    record(name, "pass", `${d || ""} (${(performance.now() - t0).toFixed(0)} ms)`.trim());
  } catch (err) {
    record(name, "fail", err && err.message ? err.message : String(err));
  }
}
function assert(c, msg) { if (!c) throw new Error(msg); }
const ascii = (b, n) => String.fromCharCode(...b.subarray(0, n));

const engine = new Engine();
const RUN_BUDGET_MS = 2000; // an example should feel instant in the playground
let lastGlb = null;

await check("engine loads (worker + WASM)", async () => {
  const r = await engine.ready;
  return `ready in ${r.ms.toFixed(0)} ms`;
});

await check("example files go only with their example", async () => {
  const used = [];
  for (const ex of DATA.examples) {
    const got = [...scriptAssets(ex.code).keys()].sort().join();
    assert(got === [...ex.assets].sort().join(), `${ex.id} gets [${got}], expected [${ex.assets.join()}]`);
    for (const n of ex.assets) used.push(`${n} -> ${ex.id}`);
  }
  for (const [name, bytes] of assets) {
    assert(used.some((u) => u.startsWith(name + " ")), `${name} is not used by any example`);
    if (name.endsWith(".png")) assert(ascii(bytes, 4) === "\x89PNG", `${name} is not a PNG`);
  }
  return used.join(", ");
});

const times = [];

for (const ex of DATA.examples) {
  await check(`run ${ex.id}`, async () => {
    const r = await engine.run(ex.code, scriptAssets(ex.code));
    assert(r.ok, r.text);
    times.push([ex.id, r.ms]);
    const n = Object.keys(r.parts).length;
    assert(n > 0, "no parts");
    assert(Object.values(r.parts).every((p) => p.watertight), "a part is not watertight");
    assert(r.glb && ascii(r.glb, 4) === "glTF", "GLB magic");
    const parts = parseGLB(r.glb.buffer.slice(r.glb.byteOffset, r.glb.byteOffset + r.glb.byteLength));
    const tris = parts.reduce((s, p) => s + p.prims.reduce((t, q) => t + q.idx.length / 3, 0), 0);
    assert(tris > 0, "GLB has no triangles");
    lastGlb = r.glb;
    return `${r.text.split("\n")[0]} · ${n} parts · ${tris} tris in GLB · ${r.ms.toFixed(0)} ms`;
  });
  await check(`exports ${ex.id}`, async () => {
    const sizes = [];
    for (const f of ["glb", "obj", "stl", "3mf", "bambu.3mf", "html"]) {
      const b = await engine.export(f);
      assert(b && b.length > 100, `${f} is empty`);
      if (f === "glb") assert(ascii(b, 4) === "glTF", "glb magic");
      if (f === "obj") assert(/^o \S+$/m.test(new TextDecoder().decode(b.subarray(0, 4000))), "obj has no object");
      if (f === "stl") { const n = new DataView(b.buffer, b.byteOffset).getUint32(80, true); assert(84 + 50 * n === b.length, "binary STL size"); }
      if (f.endsWith("3mf")) assert(ascii(b, 2) === "PK", `${f} is not a zip`);
      if (f === "html") assert(/<html/i.test(new TextDecoder().decode(b.subarray(0, 400))), "html page");
      sizes.push(`${f} ${(b.length / 1024).toFixed(0)} KB`);
    }
    return sizes.join(", ");
  });
  await check(`share link ${ex.id}`, async () => {
    const frag = await encodeScript(ex.code);
    const back = await decodeHash("#" + frag);
    assert(back.code === ex.code, "round trip changed the script");
    return `${frag.slice(0, 2)} ${frag.length} chars for ${ex.code.length} bytes`;
  });
  await check(`highlight ${ex.id}`, async () => {
    const div = document.createElement("div");
    div.innerHTML = highlight(ex.code);
    assert(div.textContent === ex.code, "highlighted text differs from the script");
    return `${div.querySelectorAll("span").length} spans`;
  });
}

await check("error shows a verified fix", async () => {
  const r = await engine.run('units("mm")\na = bx(10)', assets);
  assert(!r.ok, "expected an error");
  assert(/line 2/.test(r.text) && /fix: a = box\(10\)/.test(r.text), r.text);
  return r.text.slice(0, 90);
});
await check("missing asset is a clear error", async () => {
  const r = await engine.run('units("mm")\nx = outline("nope.svg", 0, 1)', new Map());
  assert(!r.ok && /nope\.svg/.test(r.text), r.text);
  return r.text.slice(0, 90);
});
await check("engine recovers after an error", async () => {
  const r = await engine.run(DATA.examples[0].code, assets);
  assert(r.ok, r.text);
  return r.text.split("\n")[0];
});
await check(`every example runs in under ${RUN_BUDGET_MS / 1000} s`, async () => {
  assert(times.length === DATA.examples.length, `${DATA.examples.length - times.length} examples did not run`);
  const slow = [...times].sort((a, b) => b[1] - a[1]);
  const over = slow.filter(([, ms]) => ms > RUN_BUDGET_MS);
  assert(!over.length, `over budget: ${over.map(([id, ms]) => `${id} ${ms.toFixed(0)} ms`).join(", ")}`);
  return `slowest: ${slow.slice(0, 3).map(([id, ms]) => `${id} ${ms.toFixed(0)} ms`).join(", ")}; all ${times.length}: ${times.reduce((s, t) => s + t[1], 0).toFixed(0)} ms`;
});
await check("example share links (#ex=<id>)", async () => {
  for (const ex of DATA.examples) {
    assert(/^[a-z0-9-]+$/.test(ex.id), `id '${ex.id}' is not link-safe`);
    const h = await decodeHash(`#ex=${ex.id}`);
    assert(h.example === ex.id, JSON.stringify(h));
  }
  assert(new Set(DATA.examples.map((e) => e.id)).size === DATA.examples.length, "duplicate example ids");
  return `${DATA.examples.length} ids`;
});

// the gallery page runs every gallery model in this worker for its 3D view and downloads
const GALLERY = JSON.parse(document.getElementById("gallery-data")?.textContent || '{"models":[]}').models;
for (const m of GALLERY) {
  await check(`gallery ${m.id}`, async () => {
    const r = await engine.run(m.code);
    assert(r.ok, r.text);
    const parts = Object.values(r.parts);
    assert(parts.length + (r.insts || 0) > 0, "no parts or instances");
    assert(parts.every((p) => p.watertight), "a part is not watertight");
    assert(r.glb && ascii(r.glb, 4) === "glTF", "no GLB for the 3D view");
    const f = m.kind === "print" ? "stl" : "glb";
    const b = await engine.export(f);
    assert(b && b.length > 100, `${f} is empty`);
    return `${m.kind} · ${parts.length} parts${r.insts ? ` + ${r.insts} instances` : ""} · ${f} ${(b.length / 1024).toFixed(0)} KB · ${r.ms.toFixed(0)} ms`;
  });
}

const canvas = document.getElementById("st-gl");
const viewer = new Viewer(canvas);
if (!viewer.ok) {
  record("viewer draws (WebGL2)", "info", "WebGL2 is not available in this browser; skipped");
} else {
  await check("viewer draws (WebGL2)", async () => {
    const info = viewer.setGLB(lastGlb.buffer.slice(lastGlb.byteOffset, lastGlb.byteOffset + lastGlb.byteLength));
    viewer.draw();
    const gl = viewer.gl, px = new Uint8Array(4 * 64 * 64);
    gl.readPixels((canvas.width >> 1) - 32, (canvas.height >> 1) - 32, 64, 64, gl.RGBA, gl.UNSIGNED_BYTE, px);
    let drawn = 0;
    for (let i = 3; i < px.length; i += 4) if (px[i] > 0) drawn++;
    assert(drawn > 200, `only ${drawn} pixels drawn in the centre`);
    return `${info.parts} parts, ${info.tris} tris, ${drawn}/4096 centre pixels`;
  });
}

const failed = results.filter((r) => r.status === "fail").length;
const passed = results.filter((r) => r.status === "pass").length;
const sum = document.getElementById("st-summary");
sum.textContent = failed ? `FAIL: ${failed} of ${passed + failed} checks failed` : `PASS: all ${passed} checks passed`;
sum.className = "st-summary " + (failed ? "fail" : "pass");
document.documentElement.dataset.results = JSON.stringify(results);
document.documentElement.dataset.selftest = failed ? "fail" : "pass";
