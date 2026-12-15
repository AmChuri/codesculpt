// Gallery: kind and category filters, search, a detail panel per model (script, stats, a live 3D view) and
// downloads made in the browser by the WebAssembly engine (static/worker.js), like the playground.
// The cards are plain links (#m=<id>) built by site/build.py, so the page works without this script.
import { highlight, esc } from "./highlight.js";
import { encodeScript } from "./share.js";

const $ = (id) => document.getElementById(id);
const DATA = JSON.parse($("gallery-data").textContent);
const MODELS = new Map(DATA.models.map((m) => [m.id, m]));
const cards = [...document.querySelectorAll(".gl-card")];
const chips = [...document.querySelectorAll(".gl-chip")];
const kindBtns = [...document.querySelectorAll(".gl-kind button")];
const state = { kind: "all", cat: "", q: "" };

// ------------------------------------------------------------------ filters
function apply(push = true) {
  const words = state.q.toLowerCase().split(/\s+/).filter(Boolean);
  let n = 0;
  for (const c of cards) {
    const show = (state.kind === "all" || c.dataset.kind === state.kind) && (!state.cat || c.dataset.cat === state.cat)
      && words.every((w) => c.dataset.q.includes(w));
    c.hidden = !show;
    if (show) n++;
  }
  for (const b of kindBtns) b.setAttribute("aria-checked", String(b.dataset.kind === state.kind));
  for (const ch of chips) {
    ch.hidden = !!ch.dataset.kind && state.kind !== "all" && ch.dataset.kind !== state.kind;
    ch.setAttribute("aria-pressed", String(ch.dataset.cat === state.cat));
  }
  $("count").textContent = n === cards.length ? `${n} models` : `${n} of ${cards.length} models`;
  $("empty").hidden = n > 0;
  if (push && !dialog.open) writeHash();
}
function writeHash(model) {
  const p = new URLSearchParams();
  if (model) p.set("m", model);
  else {
    if (state.kind !== "all") p.set("k", state.kind);
    if (state.cat) p.set("c", state.cat);
  }
  const h = p.toString();
  history.replaceState(null, "", h ? "#" + h : location.pathname + location.search);
}
kindBtns.forEach((b) => b.addEventListener("click", () => {
  state.kind = b.dataset.kind;
  const cat = chips.find((c) => c.dataset.cat === state.cat);
  if (cat && cat.dataset.kind && state.kind !== "all" && cat.dataset.kind !== state.kind) state.cat = "";
  apply();
}));
document.querySelector(".gl-kind").addEventListener("keydown", (e) => {
  const i = kindBtns.findIndex((b) => b.dataset.kind === state.kind);
  const j = e.key === "ArrowRight" ? i + 1 : e.key === "ArrowLeft" ? i - 1 : null;
  if (j === null) return;
  e.preventDefault();
  const b = kindBtns[(j + kindBtns.length) % kindBtns.length];
  b.focus(); b.click();
});
chips.forEach((c) => c.addEventListener("click", () => {
  state.cat = c.dataset.cat;
  if (state.cat && c.dataset.kind && state.kind !== "all" && state.kind !== c.dataset.kind) state.kind = c.dataset.kind;
  apply();
}));
let qTimer = 0;
$("q").addEventListener("input", () => { clearTimeout(qTimer); qTimer = setTimeout(() => { state.q = $("q").value; apply(false); }, 80); });
$("reset").addEventListener("click", () => { state.kind = "all"; state.cat = ""; state.q = ""; $("q").value = ""; apply(); });

// ------------------------------------------------------------------ detail panel
const dialog = $("detail");
const KIND = { print: "3D printing", model: "3D modelling" };
const FORMATS = {
  print: [["stl", "STL", "one mesh, millimetres", true], ["3mf", "3MF", "one object per part"],
    ["bambu.3mf", ".bambu.3mf", "Bambu Studio, OrcaSlicer, PrusaSlicer project"], ["sculpt", ".sculpt", "the script"]],
  model: [["glb", "GLB", "glTF with materials: Blender, three.js, engines", true], ["obj", "OBJ", "one group per part"],
    ["stl", "STL", "one mesh, millimetres"], ["html", "HTML viewer", "offline 3D viewer page"], ["sculpt", ".sculpt", "the script"]],
};
const MIME = { stl: "model/stl", "3mf": "model/3mf", "bambu.3mf": "model/3mf", glb: "model/gltf-binary", obj: "model/obj",
  html: "text/html", sculpt: "text/plain" };
let current = null, lastFocus = null;

const fmtNum = (n) => n.toLocaleString("en-US");
function stats(m) {
  const rows = [];
  if (m.kind === "print") {
    const s = m.slice;
    rows.push(["Print", `${esc(s.time)} · ${s.grams.toFixed(1)} g PLA · ${s.layers} layers`]);
    rows.push(["Check", m.print_ok ? `<span class="ok">${esc(m.print)}</span>` : esc(m.print)]);
    rows.push(["Sliced", esc(`${s.slicer === "orca" ? "OrcaSlicer" : s.slicer}, ${s.printer}, ${s.process}`)]);
  }
  rows.push(["Size", `${m.size.map((v) => v.toFixed(0)).join(" × ")} mm`]);
  rows.push(["Mesh", `${m.parts} part${m.parts === 1 ? "" : "s"}${m.insts ? ` + ${m.insts} instances` : ""} · ${fmtNum(m.tris)} triangles, watertight`]);
  rows.push(["Script", `${m.lines} lines · ≈${Math.round(new TextEncoder().encode(m.code).length / 4)} tokens`]);
  return rows.map(([k, v]) => `<dt>${k}</dt><dd>${v}</dd>`).join("");
}
function theme() { return document.documentElement.dataset.theme === "dark" ? "dark" : "light"; }

async function openModel(id, fromHash = false) {
  const m = MODELS.get(id);
  if (!m) return;
  current = m;
  $("d-cat").textContent = `${KIND[m.kind]} · ${m.catLabel}`;
  $("d-title").textContent = m.title;
  const img = $("d-img");
  img.dataset.light = m.light; img.dataset.dark = m.dark;
  img.src = theme() === "dark" ? m.dark : m.light;
  img.alt = `${m.title}, rendered by codesculpt`;
  $("d-desc").textContent = m.description;
  $("d-stats").innerHTML = stats(m);
  $("d-note").hidden = !m.print_note;
  $("d-note").textContent = m.print_note ? `Print note: ${m.print_note}` : "";
  $("d-file").textContent = `${m.id}.sculpt`;
  $("d-meta").textContent = `${m.lines} lines`;
  $("d-code").innerHTML = highlight(m.code.replace(/\n$/, ""));
  $("d-src").href = `${DATA.gh}/blob/main/${m.script}`;
  const play = $("d-play");
  play.href = m.pick ? `playground.html#ex=${m.id}` : "playground.html";
  if (!m.pick) encodeScript(m.code).then((frag) => { if (current === m) play.href = `playground.html#${frag}`; });
  $("d-status").textContent = ""; $("d-status").className = "gl-dl-status";
  $("d-dl").innerHTML = FORMATS[m.kind].map(([f, label, hint, primary]) =>
    `<button type="button" data-fmt="${f}"${primary ? ' class="primary"' : ""}><b>${esc(label)}</b><span>${esc(hint)}</span></button>`).join("");
  show3d(false);
  if (!dialog.open) { lastFocus = document.activeElement; dialog.showModal(); }
  $("d-close").focus();
  if (!fromHash) writeHash(id);
}
function closeModel() {
  if (dialog.open) dialog.close();
}
dialog.addEventListener("close", () => {
  current = null;
  show3d(false);
  writeHash();
  const card = lastFocus && lastFocus.closest ? lastFocus.closest(".gl-card") : null;
  if (card) card.focus();
});
$("d-close").addEventListener("click", closeModel);
dialog.addEventListener("click", (e) => { if (e.target === dialog) closeModel(); }); // backdrop
document.addEventListener("cs-theme", () => {
  const img = $("d-img");
  if (img.dataset.light) img.src = theme() === "dark" ? img.dataset.dark : img.dataset.light;
});
cards.forEach((c) => c.addEventListener("click", (e) => {
  if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
  e.preventDefault();
  openModel(c.dataset.id);
}));
$("d-copy").addEventListener("click", async () => {
  if (!current) return;
  try { await (window.csCopy ? window.csCopy(current.code) : navigator.clipboard.writeText(current.code)); toast("Script copied"); }
  catch { toast("Copy failed: select the script and copy it"); }
});

// ------------------------------------------------------------------ engine: 3D view and downloads
let engine = null, ranId = null, lastRun = null, running = null;
async function getEngine() {
  if (!engine) {
    const { Engine } = await import("./engine.js");
    engine = new Engine();
  }
  return engine;
}
/** Run the current model's script once (the worker keeps the last good run for exports). */
async function runCurrent(m) {
  if (ranId === m.id) return lastRun;
  if (running && running.id === m.id) return running.p;
  const p = (async () => {
    const e = await getEngine();
    ranId = null;
    const r = await e.run(m.code);
    if (!r.ok) throw new Error(r.text.split("\n")[0]);
    ranId = m.id; lastRun = r;
    return r;
  })();
  running = { id: m.id, p };
  try { return await p; } finally { if (running && running.p === p) running = null; }
}
function save(blob, name) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob); a.download = name;
  document.body.append(a); a.click(); a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 4000);
}
$("d-dl").addEventListener("click", async (e) => {
  const b = e.target.closest("[data-fmt]");
  if (!b || !current) return;
  const m = current, fmt = b.dataset.fmt, st = $("d-status");
  if (fmt === "sculpt") { save(new Blob([m.code], { type: MIME.sculpt }), `${m.id}.sculpt`); return; }
  b.disabled = true; st.className = "gl-dl-status";
  st.textContent = ranId === m.id ? `Exporting ${fmt}…` : "Running the script in your browser…";
  try {
    const t0 = performance.now();
    await runCurrent(m);
    st.textContent = `Exporting ${fmt}…`;
    const bytes = await engine.export(fmt);
    save(new Blob([bytes], { type: MIME[fmt] }), `${m.id}.${fmt}`);
    if (current === m) st.textContent = `${m.id}.${fmt}: ${(bytes.length / 1024).toFixed(0)} KB, made in ${((performance.now() - t0) / 1000).toFixed(1)} s`;
  } catch (err) {
    if (current === m) { st.textContent = "Download failed: " + err.message; st.className = "gl-dl-status err"; }
  } finally { b.disabled = false; }
});

// a live 3D view in place of the render (the playground's WebGL viewer)
let viewer = null;
const view3d = document.createElement("button");
view3d.type = "button"; view3d.className = "btn tiny gl-3d"; view3d.textContent = "View in 3D";
view3d.setAttribute("aria-pressed", "false");
$("d-img").parentElement.append(view3d);
function show3d(on) {
  const box = $("d-img").parentElement;
  box.classList.toggle("live", on);
  view3d.setAttribute("aria-pressed", String(on));
  view3d.textContent = on ? "Show render" : "View in 3D";
  if (!on && viewer) viewer.clear();
}
view3d.addEventListener("click", async () => {
  const m = current;
  if (!m) return;
  if (view3d.getAttribute("aria-pressed") === "true") { show3d(false); return; }
  view3d.disabled = true; view3d.textContent = "Loading…";
  try {
    const { Viewer } = await import("./viewer.js");
    const box = $("d-img").parentElement;
    let canvas = box.querySelector("canvas");
    if (!canvas) {
      canvas = document.createElement("canvas");
      canvas.setAttribute("aria-label", `3D view of ${m.title}. Drag to orbit, wheel or pinch to zoom.`);
      box.prepend(canvas);
      viewer = new Viewer(canvas);
    }
    if (!viewer.ok) throw new Error("WebGL2 is not available in this browser");
    const r = await runCurrent(m);
    if (current !== m) return;
    viewer.setGLB(r.glb.buffer.slice(r.glb.byteOffset, r.glb.byteOffset + r.glb.byteLength));
    show3d(true);
  } catch (err) {
    toast("3D view failed: " + err.message);
    show3d(false);
  } finally { view3d.disabled = false; }
});

// ------------------------------------------------------------------ toast, start
let toastTimer = 0;
function toast(text, ms = 3200) {
  const t = $("toast");
  t.textContent = text; t.hidden = false;
  clearTimeout(toastTimer); toastTimer = setTimeout(() => { t.hidden = true; }, ms);
}
function fromHash() {
  const p = new URLSearchParams(location.hash.replace(/^#/, ""));
  if (p.has("k") && ["print", "model"].includes(p.get("k"))) state.kind = p.get("k");
  if (p.has("c") && chips.some((c) => c.dataset.cat === p.get("c"))) state.cat = p.get("c");
  apply(false);
  if (p.has("m") && MODELS.has(p.get("m"))) openModel(p.get("m"), true);
  else if (dialog.open) dialog.close();
}
window.addEventListener("hashchange", fromHash);
document.documentElement.dataset.gallery = "ready";
fromHash();
