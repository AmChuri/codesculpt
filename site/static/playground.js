// CodeSculpt playground: editor, live runs in a WebAssembly worker, 3D view, downloads, share links.
// Everything stays in the browser: no server, no tracking. The draft and the Live switch are kept in
// localStorage when the browser allows it.
import { Engine, assetMap } from "./engine.js";
import { Viewer } from "./viewer.js";
import { highlight, esc } from "./highlight.js";
import { encodeScript, encodeParams, decodeHash } from "./share.js";

const $ = (id) => document.getElementById(id);
const DATA = JSON.parse($("examples").textContent);
const EXAMPLES = new Map(DATA.examples.map((e) => [e.id, e]));
const enc = new TextEncoder();
// files that come with an example (logo.svg for the SVG coaster, flower.png for the relief):
// attached only to a script that names them, so the other examples do not show them
const BUILTIN = assetMap(DATA.assets);
const userFiles = new Map();
function scriptAssets(code) {
  const m = new Map([...BUILTIN].filter(([name]) => code.includes(name)));
  for (const [name, bytes] of userFiles) m.set(name, bytes);
  return m;
}
const MIME = { stl: "model/stl", "3mf": "model/3mf", "bambu.3mf": "model/3mf", glb: "model/gltf-binary", obj: "model/obj", html: "text/html",
  "studio.png": "image/png", sculpt: "text/plain" };
const DRAFT_KEY = "cs-playground-draft", LIVE_KEY = "cs-playground-live";

const src = $("src"), hl = $("hl"), gutter = $("gutter"), out = $("out");
const store = {
  get(k) { try { return localStorage.getItem(k); } catch { return null; } },
  set(k, v) { try { if (v == null) localStorage.removeItem(k); else localStorage.setItem(k, v); } catch { /* blocked */ } },
};

const isMac = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
$("runkey").textContent = isMac ? "⌘↵" : "Ctrl↵";
$("run").title = `Run (${isMac ? "Cmd" : "Ctrl"}+Enter)`;

const engine = new Engine();
const viewer = new Viewer($("gl"));
if (!viewer.ok) $("busy").textContent = "WebGL2 is not available in this browser. Scripts still run and downloads work.";

const state = { id: null, file: "model.sculpt", errLine: 0, lastOk: false, lastRunKey: null, inflight: null, again: false,
  againKeep: true, timer: 0, fromHash: false, firstResult: true,
  values: {}, params: [], paramSig: "" }; // values: what the controls set for the script's param()s

// ------------------------------------------------------------------ editor
function renderEditor() {
  const code = src.value;
  hl.innerHTML = highlight(code, state.errLine) + "\n ";
  const n = code.split("\n").length;
  let g = "";
  for (let i = 1; i <= n; i++) g += i === state.errLine ? `<span class="err">${i}</span>` : `<span>${i}</span>`;
  gutter.innerHTML = g;
  $("meta").textContent = `${n} line${n > 1 ? "s" : ""} · ≈${Math.round(enc.encode(code).length / 4)} tokens`;
  syncScroll();
}
function syncScroll() {
  const pre = hl.parentElement;
  pre.scrollTop = src.scrollTop; pre.scrollLeft = src.scrollLeft;
  gutter.style.transform = `translateY(${-src.scrollTop}px)`;
}
src.addEventListener("scroll", syncScroll);

function insertText(text) {
  // execCommand keeps the browser's undo history; setRangeText is the fallback
  if (!document.execCommand || !document.execCommand("insertText", false, text)) {
    src.setRangeText(text, src.selectionStart, src.selectionEnd, "end");
    src.dispatchEvent(new Event("input"));
  }
}
function lineStart(pos) { return src.value.lastIndexOf("\n", pos - 1) + 1; }

src.addEventListener("keydown", (e) => {
  const mod = e.ctrlKey || e.metaKey;
  if (mod && e.key === "Enter") { e.preventDefault(); runNow(); return; }
  if (mod && (e.key === "s" || e.key === "S")) { e.preventDefault(); download("sculpt"); return; }
  if (e.key === "Escape") { src.blur(); return; }
  if (e.key === "Tab" && !mod && !e.altKey) {
    e.preventDefault();
    const s = src.selectionStart, t = src.selectionEnd, v = src.value;
    if (s === t && !e.shiftKey) { insertText("  "); return; }
    const a = lineStart(s), b = t > s && v[t - 1] === "\n" ? t - 1 : t;
    const block = v.slice(a, b);
    const next = e.shiftKey ? block.replace(/^ {1,2}/gm, "") : block.replace(/^/gm, "  ");
    src.setSelectionRange(a, b); insertText(next);
    src.setSelectionRange(a, a + next.length);
    return;
  }
  if (e.key === "Enter" && !mod && !e.shiftKey && !e.altKey && !e.isComposing) {
    const s = src.selectionStart, ind = /^[ \t]*/.exec(src.value.slice(lineStart(s), s))[0];
    if (ind) { e.preventDefault(); insertText("\n" + ind); }
  }
});
src.addEventListener("input", () => {
  if (state.fromHash) { state.fromHash = false; history.replaceState(null, "", location.pathname + location.search); }
  renderEditor();
  saveDraft();
  if ($("live").checked) { clearTimeout(state.timer); state.timer = setTimeout(() => run(true), 380); }
});
document.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key === "Enter" && e.target !== src) { e.preventDefault(); runNow(); }
});

// ------------------------------------------------------------------ examples, drafts, share links
function fillExamples() {
  const sel = $("example");
  // one <optgroup> per group, in the order the examples come in
  const groups = new Map();
  for (const ex of DATA.examples) {
    const name = ex.group || "Examples";
    if (!groups.has(name)) {
      const g = document.createElement("optgroup");
      g.label = name;
      groups.set(name, g);
      sel.append(g);
    }
    groups.get(name).append(new Option(ex.label, ex.id));
  }
  sel.append(new Option("Your script", "custom"));
  sel.addEventListener("change", () => {
    const id = sel.value;
    if (id === "custom") return;
    if (isEdited() && !confirm("Replace your script with the example?")) { sel.value = state.id; return; }
    load(exampleState(id), false);
    history.replaceState(null, "", `#ex=${id}`);
  });
}
function exampleState(id) { const ex = EXAMPLES.get(id); return { id, file: ex.file, code: ex.code }; }
function isEdited() {
  const ex = EXAMPLES.get(state.id);
  return src.value.trim() !== "" && (!ex || ex.code !== src.value);
}
function saveDraft() { store.set(DRAFT_KEY, isEdited() ? src.value : null); }

function load(s, keepView) {
  state.id = s.id; state.file = s.file;
  state.values = { ...(s.values || {}) };
  $("example").value = s.id;
  $("fname").textContent = s.file;
  src.value = s.code;
  state.errLine = 0;
  renderEditor();
  src.scrollTop = 0; src.scrollLeft = 0; syncScroll();
  run(keepView);
}

async function fromHash() {
  try {
    const h = await decodeHash(location.hash);
    if (h.code != null) { state.fromHash = true; return { id: "custom", file: "shared.sculpt", code: h.code, values: h.params }; }
    if (h.example && EXAMPLES.has(h.example)) return { ...exampleState(h.example), values: h.params };
  } catch (err) {
    toast("Could not open this share link: " + err.message);
  }
  return null;
}
window.addEventListener("hashchange", async () => { const s = await fromHash(); if (s) load(s, false); });

$("share").addEventListener("click", async () => {
  const frag = await encodeScript(src.value) + encodeParams(paramValues(src.value));
  history.replaceState(null, "", "#" + frag);
  state.fromHash = true;
  const url = location.href;
  const note = url.length > 8000 ? " (long link: some chat apps cut links this long)" : "";
  try {
    if (!navigator.clipboard || !window.isSecureContext) throw new Error("no clipboard");
    await navigator.clipboard.writeText(url);
    toast(`Link copied, ${url.length.toLocaleString("en-US")} characters${note}`);
  } catch {
    toast("The link is in the address bar: copy it from there" + note);
  }
});

// ------------------------------------------------------------------ running
function setStatus(text, cls = "") { const s = $("status"); s.textContent = text; s.className = "meta " + cls; }

function runNow() { clearTimeout(state.timer); run(true); }

async function run(keepView) {
  if (state.inflight) { state.again = true; state.againKeep = keepView; return state.inflight; }
  const job = (async () => {
    const code = src.value, values = paramValues(code), key = runKey();
    renderAssets();
    const slow = setTimeout(() => setStatus("Running…", "busy"), 150);
    let r;
    try {
      r = await engine.run(code, scriptAssets(code), values);
    } catch (err) {
      r = { ok: false, text: "ERR: " + err.message, parts: {}, ms: 0 };
    }
    clearTimeout(slow);
    state.lastRunKey = key;
    show(r, keepView);
  })();
  state.inflight = job;
  try { await job; } finally { state.inflight = null; }
  if (state.again) { state.again = false; return run(state.againKeep !== false); }
}

/** The script and the param values a run uses: a download waits until the last run had these. */
function runKey() { return src.value + "\n\0" + JSON.stringify(paramValues(src.value)); }

/** Wait until the last run matches the editor (downloads must match what is on screen). */
async function settle() {
  for (let i = 0; i < 4 && (state.inflight || state.lastRunKey !== runKey()); i++) {
    if (state.inflight) await state.inflight; else { clearTimeout(state.timer); await run(true); }
  }
}

function parseFixes(text) {
  const fixes = [], m1 = /^ERR: line (\d+):/.exec(text);
  let m;
  const re = /fix line (\d+): (.+?)(?=; fix line \d+:|; next:|; hint:|$)/g;
  while ((m = re.exec(text))) fixes.push({ line: +m[1], text: m[2] });
  if (!fixes.length && m1) {
    const f = /; fix: (.+?)(?=; next:|; hint:|$)/.exec(text);
    if (f) fixes.push({ line: +m1[1], text: f[1] });
  }
  return fixes;
}

function formatOutput(text) {
  return text.split("\n").map((l) => {
    let m = /^(OK|ERR|WARN|NOTE|FAIL)\b(.*)$/.exec(l);
    if (m) {
      const cls = m[1] === "OK" ? "ok" : m[1] === "ERR" || m[1] === "FAIL" ? "err" : "warn";
      let rest = esc(m[2]);
      if (cls === "err") rest = rest.replace(/; (fix|fix line \d+|next|hint): /g, (s) => `<br><span class="t-p">${s.slice(2)}</span>`);
      return `<span class="t-${cls}">${m[1]}</span>${rest}`;
    }
    m = /^- (\S+) (ok|\S+)\b(.*)$/.exec(l);
    if (m) return `- <span class="t-name">${esc(m[1])}</span> <span class="t-${m[2] === "ok" ? "ok" : "err"}">${esc(m[2])}</span>${esc(m[3])}`;
    return esc(l);
  }).join("\n");
}

const fmt = (x) => String(Number(x.toFixed(Math.abs(x) >= 100 ? 0 : 2)));

function show(r, keepView) {
  const first = state.firstResult;
  state.firstResult = false;
  $("busy").hidden = viewer.ok;
  out.innerHTML = formatOutput(r.text || "");
  state.errLine = 0;
  const names = Object.keys(r.parts || {});
  if (!r.ok) {
    const m = /line (\d+)/.exec(r.text || "");
    state.errLine = m ? +m[1] : 0;
    state.lastOk = false;
    setStatus("Error", "err");
    $("main").classList.add("stale");
    if (!viewer.parts || !viewer.parts.length) $("info").innerHTML = `<span class="pill bad">No model yet: fix the error shown under Output</span>`;
    const fixes = parseFixes(r.text || "");
    if (fixes.length) {
      const b = document.createElement("button");
      b.type = "button"; b.className = "btn tiny fixbtn";
      b.textContent = fixes.length > 1 ? `Apply ${fixes.length} fixes` : `Apply fix to line ${fixes[0].line}`;
      b.addEventListener("click", () => applyFixes(fixes));
      out.append("\n", b);
    }
  } else {
    state.lastOk = names.length > 0 || r.insts > 0;
    $("main").classList.remove("stale");
    setStatus(`OK · ${r.ms.toFixed(1)} ms in WebAssembly`, "ok");
    renderParams(r.params || []);
    if (r.glb) {
      const glb = r.glb.buffer.slice(r.glb.byteOffset, r.glb.byteOffset + r.glb.byteLength);
      const v = viewer.setGLB(glb, { keepView: keepView && !first });
      info(r, v.tris);
    } else {
      viewer.clear();
      $("info").innerHTML = `<span class="pill">No parts yet: give a shape a name, for example <code>box = box(10, 10, 10)</code></span>`;
    }
  }
  $("dlbtn").classList.toggle("off", !state.lastOk);
  renderEditor();
}

function info(r, tris) {
  const names = Object.keys(r.parts);
  let lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity], open = 0;
  for (const n of names) {
    const p = r.parts[n];
    for (let k = 0; k < 3; k++) { lo[k] = Math.min(lo[k], p.min[k]); hi[k] = Math.max(hi[k], p.max[k]); }
    if (!p.watertight) open++;
  }
  const pills = [];
  if (names.length) pills.push(`${hi.map((h, k) => fmt(h - lo[k])).join(" × ")} ${esc(r.unit)}`, `${names.length} part${names.length > 1 ? "s" : ""}`);
  if (r.insts) pills.push(`${r.insts} instance${r.insts > 1 ? "s" : ""}`);
  pills.push(`${Math.round(tris).toLocaleString("en-US")} tris`);
  $("info").innerHTML = pills.map((t) => `<span class="pill">${t}</span>`).join("") +
    (open ? `<span class="pill bad">${open} open part${open > 1 ? "s" : ""}</span>` : `<span class="pill ok">watertight</span>`);
}

function applyFixes(fixes) {
  src.focus();
  for (const f of [...fixes].sort((a, b) => b.line - a.line)) {
    const lines = src.value.split("\n");
    if (f.line < 1 || f.line > lines.length) continue;
    let a = 0;
    for (let i = 0; i < f.line - 1; i++) a += lines[i].length + 1;
    const indent = /^\s*/.exec(lines[f.line - 1])[0];
    src.setSelectionRange(a, a + lines[f.line - 1].length);
    insertText(f.text.startsWith(" ") ? f.text : indent + f.text);
  }
  runNow();
}

// ------------------------------------------------------------------ customizer: a control per param()
const pbox = $("params"), pbody = $("paramsBody"), preset = $("paramsReset");
const pcontrols = new Map(); // name -> function(value) that shows it
const pkind = (p) => (p.choices && p.choices.length ? "choice" : typeof p.value === "boolean" ? "bool" : typeof p.value === "number" ? "num" : "text");

/** The values set for params the script still declares (an edit that drops a param drops its value). */
function paramValues(code) {
  const out = {};
  for (const [k, v] of Object.entries(state.values)) {
    if (new RegExp(`\\bparam\\(\\s*(?:name\\s*=\\s*)?"${k}"`).test(code)) out[k] = v;
  }
  return out;
}
/** `-width-80-name-BEN` for downloads made with values other than the script's. */
function paramSuffix() {
  const s = state.params.filter((p) => p.default !== undefined).map((p) => `-${p.name}-${p.value}`).join("");
  return s.replace(/[^A-Za-z0-9._-]+/g, "_").slice(0, 80);
}
function setParam(p, v, delay) {
  state.values[p.name] = v;
  preset.disabled = false;
  paramsChanged();
  clearTimeout(state.timer);
  state.timer = setTimeout(() => run(true), delay);
}
function paramsChanged() {
  // a link that opened this page no longer describes it: an example link keeps its id and gets the new values
  const h = new URLSearchParams(location.hash.slice(1));
  if (h.has("ex") && !isEdited()) history.replaceState(null, "", `#ex=${h.get("ex")}${encodeParams(paramValues(src.value))}`);
  else if (state.fromHash) { state.fromHash = false; history.replaceState(null, "", location.pathname + location.search); }
}
function paramField(p) {
  const id = "pgp-" + p.name, label = p.label || p.name, k = pkind(p);
  const wrap = document.createElement("div");
  wrap.className = "pgp-f"; wrap.dataset.param = p.name;
  if (k === "bool") {
    const lab = document.createElement("label"), cb = document.createElement("input");
    lab.className = "pgp-b"; cb.type = "checkbox"; cb.id = id;
    cb.addEventListener("change", () => setParam(p, cb.checked, 0));
    lab.append(cb, label); wrap.append(lab);
    pcontrols.set(p.name, (v) => { cb.checked = v; });
    return wrap;
  }
  const head = document.createElement("div"), lab = document.createElement("label");
  head.className = "pgp-l"; lab.htmlFor = id; lab.textContent = label; lab.title = p.name;
  head.append(lab); wrap.append(head);
  if (k === "choice") {
    const sel = document.createElement("select");
    sel.id = id;
    for (const c of p.choices) sel.append(new Option(String(c), String(c)));
    sel.addEventListener("change", () => setParam(p, typeof p.value === "number" ? Number(sel.value) : sel.value, 0));
    wrap.append(sel);
    pcontrols.set(p.name, (v) => { sel.value = String(v); });
  } else if (k === "text") {
    const t = document.createElement("input");
    Object.assign(t, { type: "text", id, spellcheck: false, autocomplete: "off" });
    t.addEventListener("input", () => setParam(p, t.value, 350));
    wrap.append(t);
    pcontrols.set(p.name, (v) => { if (document.activeElement !== t) t.value = v; });
  } else {
    const num = document.createElement("input");
    Object.assign(num, { type: "number", id, step: p.step ?? "any" });
    if (p.min != null) num.min = p.min;
    if (p.max != null) num.max = p.max;
    head.append(num);
    let range = null;
    if (p.min != null && p.max != null) {
      range = document.createElement("input");
      Object.assign(range, { type: "range", min: p.min, max: p.max, step: p.step ?? ((p.max - p.min) / 200 || "any") });
      range.setAttribute("aria-label", label);
      range.addEventListener("input", () => { num.value = range.value; setParam(p, Number(range.value), 60); });
      wrap.append(range);
    }
    num.addEventListener("input", () => {
      const n = Number(num.value);
      if (num.value !== "" && Number.isFinite(n)) { if (range) range.value = n; setParam(p, n, 300); }
    });
    num.addEventListener("blur", showParams); // a clamped value shows once the box is left
    pcontrols.set(p.name, (v) => {
      if (document.activeElement !== num) num.value = v;
      if (range && document.activeElement !== range) range.value = v;
    });
  }
  return wrap;
}
function showParams() { for (const p of state.params) pcontrols.get(p.name)?.(p.value); }
function renderParams(params) {
  state.params = params;
  pbox.hidden = !params.length;
  if (!params.length) { pbody.replaceChildren(); pcontrols.clear(); state.paramSig = ""; return; }
  const sig = JSON.stringify(params.map((p) => [p.name, pkind(p), p.min, p.max, p.step, p.choices, p.label, p.group]));
  if (sig !== state.paramSig) {
    state.paramSig = sig;
    pbody.replaceChildren(); pcontrols.clear();
    const groups = new Map();
    for (const p of params) {
      const g = p.group || "";
      if (!groups.has(g)) {
        const box = document.createElement("div");
        box.className = "pgp-g";
        if (g) { const h = document.createElement("h3"); h.textContent = g; box.append(h); }
        groups.set(g, box); pbody.append(box);
      }
      groups.get(g).append(paramField(p));
    }
  }
  showParams();
  preset.disabled = !Object.keys(paramValues(src.value)).length;
}
preset.addEventListener("click", (e) => {
  e.preventDefault(); // a button in <summary>: do not fold the panel
  state.values = {};
  paramsChanged();
  runNow();
});

// ------------------------------------------------------------------ files
function renderAssets() {
  const box = $("assets");
  box.replaceChildren();
  for (const [name, bytes] of scriptAssets(src.value)) {
    const chip = document.createElement("span");
    chip.className = "fchip";
    const kb = bytes.length < 1024 ? `${bytes.length} B` : `${(bytes.length / 1024).toFixed(bytes.length < 10240 ? 1 : 0)} KB`;
    chip.innerHTML = `<code>${esc(name)}</code><small>${kb}${BUILTIN.has(name) && !userFiles.has(name) ? " · example" : ""}</small>`;
    if (userFiles.has(name)) {
      const x = document.createElement("button");
      x.type = "button"; x.textContent = "×"; x.setAttribute("aria-label", `Remove ${name}`);
      x.addEventListener("click", () => {
        userFiles.delete(name);
        renderAssets(); runNow();
      });
      chip.append(x);
    }
    box.append(chip);
  }
}
$("attach").addEventListener("change", async (e) => {
  for (const f of e.target.files) {
    if (f.size > 25e6) { toast(`${f.name} is over 25 MB`); continue; }
    userFiles.set(f.name, new Uint8Array(await f.arrayBuffer()));
  }
  e.target.value = "";
  renderAssets();
  toast("Attached: use the file name in outline(), heightmap(), load() or text3d(font=)");
  runNow();
});

// ------------------------------------------------------------------ downloads
function save(blob, name) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob); a.download = name;
  document.body.append(a); a.click(); a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 4000);
}
async function download(fmt) {
  closeMenu();
  const base = state.file.replace(/\.sculpt$/, "") || "model";
  if (fmt === "sculpt") { save(new Blob([src.value], { type: MIME.sculpt }), `${base}.sculpt`); return; }
  await settle();
  if (!state.lastOk) { toast("Fix the script first: there is no part to export"); return; }
  if (fmt === "studio.png") toast("Path-tracing the studio photo in your browser. This takes a few seconds…", 9000);
  try {
    const { bytes, customizer } = await engine.exportFile(fmt, base);
    save(new Blob([bytes], { type: MIME[fmt] }), `${base}${paramSuffix()}.${fmt}`);
    if (fmt === "studio.png") toast("Studio photo saved");
    if (fmt === "html" && state.params.length) {
      toast(customizer ? "Saved a customizer page: its controls run the model again offline"
        : "Saved the viewer without controls: the script reads files that a page cannot carry");
    }
  } catch (err) {
    toast("Export failed: " + err.message);
  }
}
const menu = $("dlmenu"), dlbtn = $("dlbtn");
function closeMenu() { menu.hidden = true; dlbtn.setAttribute("aria-expanded", "false"); }
dlbtn.addEventListener("click", () => {
  const open = menu.hidden;
  menu.hidden = !open; dlbtn.setAttribute("aria-expanded", String(open));
  if (open) menu.querySelector("button").focus();
});
menu.addEventListener("click", (e) => { const b = e.target.closest("[data-fmt]"); if (b) download(b.dataset.fmt); });
menu.addEventListener("keydown", (e) => {
  const items = [...menu.querySelectorAll("button")], i = items.indexOf(document.activeElement);
  if (e.key === "ArrowDown") { e.preventDefault(); items[(i + 1) % items.length].focus(); }
  else if (e.key === "ArrowUp") { e.preventDefault(); items[(i - 1 + items.length) % items.length].focus(); }
  else if (e.key === "Escape") { closeMenu(); dlbtn.focus(); }
});
document.addEventListener("click", (e) => { if (!menu.hidden && !e.target.closest(".pg-dl")) closeMenu(); });

// ------------------------------------------------------------------ view controls, toast
document.querySelectorAll("[data-view]").forEach((b) => b.addEventListener("click", () => viewer.setView(b.dataset.view)));
$("fit").addEventListener("click", () => viewer.fit());
const shadeBtns = [...document.querySelectorAll("[data-shade]")];
for (const b of shadeBtns) {
  b.addEventListener("click", () => {
    const wire = b.dataset.shade === "wire";
    for (const o of shadeBtns) { const on = o === b; o.setAttribute("aria-pressed", String(on)); o.classList.toggle("on", on); }
    viewer.setWireframe(wire);
  });
}
for (const [id, fn] of [["edges", (on) => viewer.setEdges(on)], ["grid", (on) => viewer.setGrid(on)]]) {
  const b = $(id);
  b.addEventListener("click", () => { const on = b.getAttribute("aria-pressed") !== "true"; b.setAttribute("aria-pressed", String(on)); b.classList.toggle("on", on); fn(on); });
}
let toastTimer = 0;
function toast(text, ms = 3200) {
  const t = $("toast");
  t.textContent = text; t.hidden = false;
  clearTimeout(toastTimer); toastTimer = setTimeout(() => { t.hidden = true; }, ms);
}

$("run").addEventListener("click", runNow);
const live = $("live");
live.checked = store.get(LIVE_KEY) !== "0";
live.addEventListener("change", () => { store.set(LIVE_KEY, live.checked ? null : "0"); if (live.checked) runNow(); });

engine.ready.then((m) => { document.documentElement.dataset.engine = "ready"; document.documentElement.dataset.engineMs = Math.round(m.ms); },
  (err) => { $("busy").textContent = "The engine could not start: " + err.message; setStatus("Engine failed", "err"); });

// ------------------------------------------------------------------ start
fillExamples();
renderAssets();
(async () => {
  let s = await fromHash();
  if (!s) {
    const draft = store.get(DRAFT_KEY);
    s = draft ? { id: "custom", file: "draft.sculpt", code: draft } : exampleState("nametag");
  }
  load(s, false);
})();
