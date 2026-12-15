// Playground self-test: every example through the same worker the playground uses, every export,
// share links, the error/fix path, the highlighter and one viewer draw. Results go into the page
// (table + <html data-selftest="pass|fail" data-results="...">) so a headless browser can read them.
import { Engine } from "./engine.js";
import { Viewer, parseGLB } from "./viewer.js";
import { highlight } from "./highlight.js";
import { encodeScript, decodeHash } from "./share.js";

const DATA = JSON.parse(document.getElementById("examples").textContent);
const enc = new TextEncoder();
const assets = new Map(Object.entries(DATA.assets).map(([n, t]) => [n, enc.encode(t)]));
// as in the playground: an example's own files (logo.svg) go only with a script that names them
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
let lastGlb = null;

await check("engine loads (worker + WASM)", async () => {
  const r = await engine.ready;
  return `ready in ${r.ms.toFixed(0)} ms`;
});

await check("example files go only with their example", async () => {
  const using = DATA.examples.filter((ex) => scriptAssets(ex.code).size > 0).map((ex) => ex.id);
  assert(using.join() === "coaster" && scriptAssets(DATA.examples.find((e) => e.id === "coaster").code).has("logo.svg"), `files attached to: ${using.join() || "none"}`);
  return `${[...assets.keys()].join(", ")} -> ${using.join()}`;
});

for (const ex of DATA.examples) {
  await check(`run ${ex.id}`, async () => {
    const r = await engine.run(ex.code, scriptAssets(ex.code));
    assert(r.ok, r.text);
    const n = Object.keys(r.parts).length;
    assert(n > 0, "no parts");
    assert(Object.values(r.parts).every((p) => p.watertight), "a part is not watertight");
    assert(r.glb && ascii(r.glb, 4) === "glTF", "GLB magic");
    const parts = parseGLB(r.glb.buffer.slice(r.glb.byteOffset, r.glb.byteOffset + r.glb.byteLength));
    const tris = parts.reduce((s, p) => s + p.prims.reduce((t, q) => t + q.idx.length / 3, 0), 0);
    assert(tris > 0, "GLB has no triangles");
    lastGlb = r.glb;
    return `${r.text.split("\n")[0]} · ${n} parts · ${tris} tris in GLB`;
  });
  await check(`exports ${ex.id}`, async () => {
    const sizes = [];
    for (const f of ["glb", "stl", "3mf", "bambu.3mf", "html"]) {
      const b = await engine.export(f);
      assert(b && b.length > 100, `${f} is empty`);
      if (f === "glb") assert(ascii(b, 4) === "glTF", "glb magic");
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
await check("example share link (#ex=)", async () => {
  const h = await decodeHash("#ex=pot");
  assert(h.example === "pot", JSON.stringify(h));
  return "ok";
});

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
