// Playground self-test: every example through the same worker the playground uses, every export,
// share links, the error/fix path, the highlighter and one viewer draw. Results go into the page
// (table + <html data-selftest="pass|fail" data-results="...">) so a headless browser can read them.
import { Engine, assetMap } from "./engine.js";
import { Viewer, parseGLB } from "./viewer.js";
import { highlight } from "./highlight.js";
import { encodeScript, encodeParams, decodeHash } from "./share.js";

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
// the Compare page loads in a frame while the other checks run (its checks are at the end)
const frame = document.getElementById("st-compare");
if (frame) frame.src = "compare.html";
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
const examplesWithParams = []; // examples whose script declares param()s

for (const ex of DATA.examples) {
  await check(`run ${ex.id}`, async () => {
    const r = await engine.run(ex.code, scriptAssets(ex.code));
    assert(r.ok, r.text);
    times.push([ex.id, r.ms]);
    if (r.params && r.params.length) examplesWithParams.push(`${ex.id} (${r.params.map((p) => p.name).join(", ")})`);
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

// ---------------------------------------------------------------- Compare page and the "For agents" links
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(fn, ms, what) {
  const t0 = performance.now();
  for (;;) {
    let v = null;
    try { v = fn(); } catch { /* frame not ready yet */ }
    if (v) return v;
    if (performance.now() - t0 > ms) throw new Error(`timed out after ${ms / 1000} s waiting for ${what}`);
    await sleep(100);
  }
}
const FD = () => frame.contentDocument;
const FR = () => FD().documentElement.dataset;
function centrePixels(viewer) {
  viewer.draw();
  const gl = viewer.gl, c = viewer.canvas, px = new Uint8Array(4 * 64 * 64);
  gl.readPixels((c.width >> 1) - 32, (c.height >> 1) - 32, 64, 64, gl.RGBA, gl.UNSIGNED_BYTE, px);
  let n = 0;
  for (let i = 3; i < px.length; i += 4) if (px[i] > 0) n++;
  return n;
}
let CD = null;

await check("compare data loads (compare.data.json)", async () => {
  const r = await fetch("compare.data.json");
  assert(r.ok, `HTTP ${r.status}`);
  const d = await r.json();
  const maker = d.tasks.filter((t) => t.suite === "maker"), canon = d.tasks.filter((t) => t.suite === "canonical");
  assert(maker.length === 7, `${maker.length} maker tasks, expected 7`);
  assert(canon.length === 12, `${canon.length} canonical tasks, expected 12`);
  for (const t of d.tasks) for (const a of ["codesculpt", "sculta", "blender"]) {
    const x = t.arms[a];
    assert(x && x.code && x.tokens > 0 && x.lines > 0 && x.ms > 0, `${t.id}/${a}: missing script or numbers`);
  }
  assert(d.headline.length >= 8 && d.headline.every((m) => m.src && m.json && Object.keys(m.values).length >= 2), "headline metrics");
  assert(d.plates.length >= 9 && d.plates.every((p) => /^PRINT \S+: /.test(p.print)), "print-check plates");
  assert(d.profiles.checks.length >= 4, "profile checks");
  assert(d.slice.ok && d.slice.grams > 0 && d.slice.slots.length === 2, "sliced plate");
  for (const p of [...d.plates, d.profiles]) for (const bg of ["light", "dark"]) {
    const f = "static/compare/" + p.renders[bg].split("/").pop();
    const ri = await fetch(f);
    assert(ri.ok && (await ri.arrayBuffer()).byteLength > 200, `${f} missing`);
  }
  return `${d.tasks.length} tasks, ${d.headline.length} metrics, ${d.plates.length} plates + ${d.profiles.checks.length} profiles, sliced ${d.slice.time} ${d.slice.grams} g`;
});

await check("compare page loads and draws its first task", async () => {
  await until(() => FR().compare === "ready", 20000, "compare.js");
  CD = JSON.parse(FD().getElementById("compare-data").textContent);
  const first = CD.tasks[0].id;
  const v = await until(() => FR().viewTask, 30000, "the first model");
  assert(v === first, `view shows ${v}, expected ${first}`);
  const { viewer } = frame.contentWindow.csCompare;
  assert(viewer.ok, "no WebGL2 in the frame");
  const n = centrePixels(viewer);
  assert(n > 200, `only ${n} pixels drawn in the centre`);
  const cards = FD().querySelectorAll("#arms .arm");
  assert(cards.length === 3, `${cards.length} tool cards`);
  return `${first}: ${n}/4096 centre pixels, ${cards.length} tool cards`;
});

await check("compare task picker switches tasks and suites", async () => {
  const pick = async (id) => {
    const b = FD().querySelector(`.tchip[data-task="${id}"]`);
    assert(b, `no chip for ${id}`);
    if (b.hidden) FD().querySelector(`[data-suite="${b.dataset.suite}"]:not(.tchip)`).click();
    b.click();
    assert(FR().taskShown === id, `picker shows ${FR().taskShown}`);
    assert(b.getAttribute("aria-pressed") === "true", "chip not pressed");
    const t = CD.tasks.find((x) => x.id === id);
    const code = FD().querySelector('#arms .arm[data-arm="codesculpt"] .acode > pre').textContent;
    assert(code.trim() === t.arms.codesculpt.code.trim(), `${id}: CodeSculpt card shows another script`);
    assert(FD().getElementById("task-title").textContent === t.title, "title");
    await until(() => FR().viewTask === id, 30000, `the ${id} model`);
    return t;
  };
  await pick("svg_coaster");
  const n1 = centrePixels(frame.contentWindow.csCompare.viewer);
  FD().querySelector('[data-suite="canonical"]:not(.tchip)').click();
  const canon = CD.tasks.find((t) => t.suite === "canonical").id;
  await until(() => FR().viewTask === canon, 30000, "the first canonical model");
  const visible = [...FD().querySelectorAll(".tchip")].filter((b) => !b.hidden).length;
  assert(visible === 12, `${visible} canonical chips visible`);
  await pick("chess_pawn");
  const n2 = centrePixels(frame.contentWindow.csCompare.viewer);
  assert(n1 > 200 && n2 > 200, `drawn pixels ${n1}, ${n2}`);
  return `svg_coaster ${n1} px, canonical suite ${visible} chips, chess_pawn ${n2} px`;
});

await check("compare view: wireframe, .glb download, playground link", async () => {
  const W = frame.contentWindow.csCompare;
  await (async () => {
    const b = FD().querySelector('#arms').ownerDocument.querySelector('.tchip[data-task="repair_stl"]');
    FD().querySelector('[data-suite="maker"]:not(.tchip)').click();
    b.click();
    await until(() => FR().viewTask === "repair_stl", 30000, "the repair_stl model (needs broken.stl)");
  })();
  FD().querySelector('#cview [data-shade="wire"]').click();
  assert(W.viewer.wire, "wireframe did not switch on");
  const nw = centrePixels(W.viewer);
  FD().querySelector('#cview [data-shade="smooth"]').click();
  assert(!W.viewer.wire, "smooth did not switch back");
  assert(nw > 100, `wireframe drew ${nw} pixels`);
  const glb = await W.engine.export("glb");
  assert(glb && ascii(glb, 4) === "glTF", "the .glb is not glTF");
  const href = FD().getElementById("copen").getAttribute("href");
  assert(href.startsWith("playground.html#"), href);
  const back = await decodeHash(href.slice(href.indexOf("#")));
  const want = CD.tasks.find((t) => t.id === "repair_stl").arms.codesculpt.code.replaceAll("{ASSETS}/", "");
  assert(back.code === want, "the playground link carries another script");
  const ex = DATA.examples.find((e) => back.code.includes("broken.stl") && e.assets.includes("broken.stl"));
  assert(ex, "the playground has no broken.stl for this script");
  return `wireframe ${nw} px, glb ${(glb.length / 1024).toFixed(0)} KB, link ${href.length} chars`;
});

await check("every CodeSculpt script of the comparison runs in WebAssembly", async () => {
  const files = assetMap(CD.assets);
  const bad = [];
  for (const t of CD.tasks) {
    const code = t.arms.codesculpt.code.replaceAll("{ASSETS}/", "");
    const r = await engine.run(code, new Map([...files].filter(([n]) => code.includes(n))));
    const parts = Object.values(r.parts || {});
    if (!r.ok || !parts.length || !parts.every((p) => p.watertight)) bad.push(`${t.id}: ${(r.text || "").split("\n")[0]}`);
  }
  assert(!bad.length, bad.join("; "));
  return `${CD.tasks.length} scripts, all watertight`;
});

await check("For-agents links resolve (landing page, playground)", async () => {
  let n = 0;
  for (const page of ["index.html", "playground.html"]) {
    const base = new URL(page, location.href);
    const doc = new DOMParser().parseFromString(await (await fetch(base)).text(), "text/html");
    const strip = doc.querySelector("[data-agents]");
    assert(strip, `${page}: no For agents strip`);
    const links = [...strip.querySelectorAll("a[href]")];
    assert(links.length >= 5, `${page}: ${links.length} links`);
    for (const a of links) {
      const u = new URL(a.getAttribute("href"), base);
      const r = await fetch(u);
      assert(r.ok, `${page}: ${u.pathname} HTTP ${r.status}`);
      const text = await r.text();
      assert(text.length > 200, `${u.pathname} is empty`);
      if (u.hash) {
        const id = decodeURIComponent(u.hash.slice(1));
        assert(new DOMParser().parseFromString(text, "text/html").getElementById(id), `${u.pathname}${u.hash}: no such heading`);
      }
      n++;
    }
    const prompt = strip.querySelector("[data-copy-prompt]")?.getAttribute("data-copy-prompt") || "";
    assert(/claude mcp add/.test(prompt) && /SKILL\.md/.test(prompt) && /install/i.test(prompt), `${page}: setup prompt incomplete`);
  }
  for (const page of ["index.html", "gallery.html", "playground.html", "docs/index.html", "compare.html"]) {
    const doc = new DOMParser().parseFromString(await (await fetch(page)).text(), "text/html");
    assert(doc.querySelector('nav.nav a[href$="compare.html"]'), `${page}: no Compare link in the nav`);
  }
  return `${n} links, setup prompt ok, Compare in the nav of 5 pages`;
});

// ---------------------------------------------------------------- customizer: scripts with param()
const PCODE = 'units("mm")\nw = param("w", 20, min=10, max=40, label="Width")\nstyle = param("style", "box", choices=["box", "round"])\n' +
  'b = box(w, 10, 2) if style == "box" else cyl(w / 2, 2)';
const sizeX = (r) => r.parts.b.max[0] - r.parts.b.min[0];
await check("customizer: param() values, clamping, one run only", async () => {
  let r = await engine.run(PCODE);
  assert(r.ok && r.params.length === 2, r.text);
  assert(r.params[0].value === 20 && r.params[0].min === 10 && r.params[0].label === "Width", JSON.stringify(r.params[0]));
  assert(r.text.endsWith("params: w=20 [10..40], style=box {box,round}"), r.text);
  r = await engine.run(PCODE, new Map(), { w: "30", style: "round" });
  assert(r.ok && r.params[0].value === 30 && r.params[1].value === "round", JSON.stringify(r.params));
  assert(Math.abs(sizeX(r) - 30) < 0.01, `round part ${sizeX(r)} wide`);
  r = await engine.run(PCODE, new Map(), { w: 99 });
  assert(r.ok && r.params[0].value === 40 && /param w=99 clamped to 40/.test(r.text), r.text);
  r = await engine.run(PCODE, new Map(), { w: "wide" });
  assert(!r.ok && /"wide" is not a number/.test(r.text), r.text);
  r = await engine.run(PCODE);
  assert(r.params[0].value === 20 && Math.abs(sizeX(r) - 20) < 0.01, "values hold for one run only");
  return r.text.split("\n").pop();
});
await check("customizer: share link carries the script and the values", async () => {
  const frag = await encodeScript(PCODE) + encodeParams({ w: 31.5, style: "round", name: "BEN & co", on: false });
  const back = await decodeHash("#" + frag);
  assert(back.code === PCODE, "the script changed");
  const want = { w: "31.5", style: "round", name: "BEN & co", on: "0" };
  assert(JSON.stringify(back.params) === JSON.stringify(want), JSON.stringify(back.params));
  const ex = await decodeHash("#ex=key-holder&p.text=HOME");
  assert(ex.example === "key-holder" && ex.params.text === "HOME", JSON.stringify(ex));
  assert(!("params" in await decodeHash("#ex=key-holder")), "no values, no params");
  const r = await engine.run(back.code, new Map(), back.params);
  assert(r.ok && Math.abs(sizeX(r) - 31.5) < 0.01, r.text);
  return `${frag.length} chars`;
});
await check("customizer: examples with param()", async () => {
  assert(examplesWithParams.length >= 5, examplesWithParams.join("; "));
  return examplesWithParams.join("; ");
});
await check("customizer: .html download is a page whose own engine runs the model again", async () => {
  const r0 = await engine.run(PCODE, new Map(), { w: 25 });
  assert(r0.ok, r0.text);
  const r = await engine.exportFile("html", "plate");
  assert(r.customizer, "a plain viewer page");
  const html = new TextDecoder().decode(r.bytes);
  assert(html.includes('id="cs-custom"') && html.includes('id="cs-engine"') && html.includes('"file":"plate"'), "no controls or engine");
  const plain = await engine.run('units("mm")\nb = box(10, 10, 10)');
  assert(plain.ok, plain.text);
  const r2 = await engine.exportFile("html", "cube");
  assert(!r2.customizer && !new TextDecoder().decode(r2.bytes).includes("cs-engine"), "a script without params got a customizer");
  const f = document.getElementById("st-custom");
  f.src = URL.createObjectURL(new Blob([r.bytes], { type: "text/html" }));
  const cz = await until(() => f.contentWindow.codesculptCustomizer, 20000, "the customizer page");
  const d = f.contentDocument;
  assert(d.getElementById("czp-w") && d.querySelector("#cz input[type=range]") && d.getElementById("czp-style"), "controls");
  assert(cz.values.w === 25 && cz.base.w === 25, JSON.stringify(cz.values));
  const t0 = performance.now();
  cz.values.w = 35; cz.values.style = "round";
  await cz.settle();
  const obs = cz.observation();
  assert(obs && obs.ok, d.getElementById("czMsg").textContent);
  const bb = obs.parts.b;
  assert(Math.abs(bb.bbox_max[0] - bb.bbox_min[0] - 35) < 0.01, `part ${bb.bbox_max[0] - bb.bbox_min[0]} wide`);
  assert(cz.hashText() === "p.w=35&p.style=round", cz.hashText());
  return `${(r.bytes.length / 1048576).toFixed(2)} MB page, re-run (engine start + eval) ${(performance.now() - t0).toFixed(0)} ms`;
});
await check("customizer: playground shows controls and re-runs on a change", async () => {
  const f = document.getElementById("st-pg");
  f.src = "playground.html#ex=key-holder&p.text=HOME";
  const D = () => f.contentDocument;
  await until(() => !D().getElementById("params").hidden && D().getElementById("pgp-text"), 30000, "the playground controls");
  const text = D().getElementById("pgp-text"), out = () => D().getElementById("out").textContent;
  assert(text.value === "HOME", `text field shows '${text.value}'`);
  assert(/params: pegs=4 \[2\.\.8\], text="HOME"/.test(out()), out());
  const range = D().querySelector('[data-param="pegs"] input[type=range]');
  assert(range, "no slider for pegs");
  range.value = "6";
  range.dispatchEvent(new f.contentWindow.Event("input", { bubbles: true }));
  await until(() => /params: pegs=6 /.test(out()), 30000, "the run with 6 pegs");
  assert(D().getElementById("pgp-pegs").value === "6", "number box follows the slider");
  assert(f.contentWindow.location.hash === "#ex=key-holder&p.text=HOME&p.pegs=6", f.contentWindow.location.hash);
  D().getElementById("paramsReset").click();
  await until(() => /params: pegs=4 \[2\.\.8\], text="KEYS"/.test(out()), 30000, "the reset run");
  return out().split("\n").pop();
});

const failed = results.filter((r) => r.status === "fail").length;
const passed = results.filter((r) => r.status === "pass").length;
const sum = document.getElementById("st-summary");
sum.textContent = failed ? `FAIL: ${failed} of ${passed + failed} checks failed` : `PASS: all ${passed} checks passed`;
sum.className = "st-summary " + (failed ? "fail" : "pass");
document.documentElement.dataset.results = JSON.stringify(results);
document.documentElement.dataset.selftest = failed ? "fail" : "pass";
