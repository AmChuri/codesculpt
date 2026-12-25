// Customizer: controls for the script's param() values. The CodeSculpt engine (WebAssembly,
// embedded below, packed with deflate-raw) runs the script again in this page when a value
// changes; nothing leaves the page. Links carry the values in the hash: #p.width=80&p.name=BEN
// (only values that differ from the ones this file opened with).
(() => {
  "use strict";
  const CFG = JSON.parse(document.getElementById("cs-custom").textContent);
  const PARAMS = CFG.params;
  const enc = new TextEncoder(), dec = new TextDecoder();
  const el = (tag, props = {}, kids = []) => { const e = Object.assign(document.createElement(tag), props); e.append(...kids); return e; };
  const kind = (p) => (p.choices && p.choices.length ? "choice" : typeof p.value === "boolean" ? "bool" : typeof p.value === "number" ? "num" : "text");
  const scriptDefault = (p) => (p.default !== undefined ? p.default : p.value);
  const base = Object.fromEntries(PARAMS.map((p) => [p.name, p.value])); // the values this file opened with
  const values = { ...base };
  let viewer = true;
  try { st.model; } catch { viewer = false; } // the 3D view could not start (no WebGL2): downloads still work

  // ------------------------------------------------------------------ share links
  function read(p, s) {
    const d = base[p.name];
    if (typeof d === "number") { const n = Number(s); return s.trim() !== "" && Number.isFinite(n) ? n : d; }
    if (typeof d === "boolean") return s === "1" || s === "true";
    return String(s);
  }
  function readHash() {
    const h = new URLSearchParams(location.hash.slice(1));
    let changed = false;
    for (const p of PARAMS) {
      const v = h.has("p." + p.name) ? read(p, h.get("p." + p.name)) : base[p.name];
      if (v !== values[p.name]) { values[p.name] = v; changed = true; }
    }
    return changed;
  }
  function hashText() {
    const h = new URLSearchParams(location.hash.slice(1));
    for (const p of PARAMS) {
      const k = "p." + p.name, v = values[p.name];
      if (v === base[p.name]) h.delete(k); else h.set(k, typeof v === "boolean" ? (v ? "1" : "0") : String(v));
    }
    return h.toString();
  }
  function writeHash() {
    const s = hashText();
    history.replaceState(null, "", s ? "#" + s : location.pathname + location.search);
  }

  // ------------------------------------------------------------------ controls
  const controls = new Map(); // name -> function that shows the current value
  function field(p) {
    const id = "czp-" + p.name, label = p.label || p.name, k = kind(p);
    const set = (v) => { values[p.name] = v; writeHash(); schedule(k === "text" ? 350 : 90); };
    if (k === "bool") {
      const cb = el("input", { type: "checkbox", id, checked: values[p.name] });
      cb.onchange = () => set(cb.checked);
      controls.set(p.name, () => { cb.checked = values[p.name]; });
      return el("div", { className: "czf czb" }, [el("label", { htmlFor: id }, [cb, label])]);
    }
    const head = el("div", { className: "czl" }, [el("label", { htmlFor: id, textContent: label, title: p.name })]);
    const box = el("div", { className: "czf" }, [head]);
    if (k === "choice") {
      const sel = el("select", { id });
      for (const c of p.choices) sel.append(new Option(String(c), String(c)));
      sel.onchange = () => set(typeof p.value === "number" ? Number(sel.value) : sel.value);
      controls.set(p.name, () => { sel.value = String(values[p.name]); });
      box.append(sel);
    } else if (k === "text") {
      const t = el("input", { type: "text", id, spellcheck: false, autocomplete: "off" });
      t.oninput = () => set(t.value);
      controls.set(p.name, () => { if (t.value !== values[p.name]) t.value = values[p.name]; });
      box.append(t);
    } else {
      const num = el("input", { type: "number", id, step: p.step ?? "any" });
      if (p.min != null) num.min = p.min;
      if (p.max != null) num.max = p.max;
      head.append(num);
      let range = null;
      if (p.min != null && p.max != null) {
        range = el("input", { type: "range", min: p.min, max: p.max, step: p.step ?? ((p.max - p.min) / 200 || "any") });
        range.setAttribute("aria-label", label);
        range.oninput = () => { num.value = range.value; set(Number(range.value)); };
        box.append(range);
      }
      num.oninput = () => { const n = Number(num.value); if (num.value !== "" && Number.isFinite(n)) { if (range) range.value = n; set(n); } };
      controls.set(p.name, () => { if (Number(num.value) !== values[p.name] || num.value === "") num.value = values[p.name]; if (range) range.value = values[p.name]; });
    }
    return box;
  }
  const form = el("div");
  const groups = new Map();
  for (const p of PARAMS) {
    const g = p.group || "";
    if (!groups.has(g)) { const box = el("div", { className: "czg" }); if (g) box.append(el("h3", { textContent: g })); groups.set(g, box); form.append(box); }
    groups.get(g).append(field(p));
  }
  const stateOut = el("output", { id: "czState", textContent: "" });
  const msg = el("div", { id: "czMsg", role: "status" });
  const btn = (text, title, fn) => { const b = el("button", { type: "button", textContent: text, title }); b.onclick = fn; return b; };
  const sec = el("div", { className: "sec", id: "cz" }, [
    el("h2", {}, ["Customize", stateOut]),
    form,
    el("div", { className: "czbtns" }, [
      btn("Reset", "Back to the values this file opened with", () => { Object.assign(values, base); showValues(); writeHash(); schedule(0); }),
      btn("Copy link", "Copy a link to this page with these values", copyLink),
    ]),
    el("div", { className: "czdl" }, [
      btn("STL", "Download an STL (millimetres) with these values", () => download("stl")),
      btn("3MF", "Download a 3MF with these values", () => download("3mf")),
      btn("Bambu", "Download a Bambu Studio / OrcaSlicer project (.bambu.3mf) with these values", () => download("bambu.3mf")),
    ]),
    msg,
  ]);
  const head = document.querySelector("#side .head");
  head.after(sec);
  function showValues() { for (const f of controls.values()) f(); }
  function setState(text, busy = false) { stateOut.textContent = text; stateOut.classList.toggle("busy", busy); }
  function say(text, bad = false) { msg.textContent = text; msg.classList.toggle("bad", bad); }

  // ------------------------------------------------------------------ engine
  let enginePromise = null;
  function engine() {
    enginePromise ??= (async () => {
      if (typeof WebAssembly !== "object") throw new Error("this browser has no WebAssembly");
      if (typeof DecompressionStream !== "function") throw new Error("this browser cannot unpack the engine (it needs DecompressionStream: Chrome 80+, Firefox 113+, Safari 16.4+)");
      const packed = b64(document.getElementById("cs-engine").textContent.trim());
      const bytes = await new Response(new Blob([packed]).stream().pipeThrough(new DecompressionStream("deflate-raw"))).arrayBuffer();
      const { instance } = await WebAssembly.instantiate(bytes, {});
      const e = instance.exports;
      if (typeof e.codesculpt_session_set_params !== "function") throw new Error("the engine in this file is older than its page: make the file again with a current codesculpt");
      return e;
    })();
    enginePromise.catch(() => { enginePromise = null; });
    return enginePromise;
  }
  function call(e, fn) {
    // run fn, then read the engine's result buffer (an Error for an engine error)
    fn();
    const p = e.codesculpt_result_ptr(), n = e.codesculpt_result_len();
    const out = new Uint8Array(e.memory.buffer, p, n).slice();
    if (e.codesculpt_result_is_err()) throw new Error(dec.decode(out));
    return out;
  }
  function withBytes(e, bytes, fn) {
    const p = e.codesculpt_alloc(bytes.length);
    new Uint8Array(e.memory.buffer, p, bytes.length).set(bytes);
    try { return fn(p, bytes.length); } finally { e.codesculpt_dealloc(p, bytes.length); }
  }
  const withText = (e, s, fn) => withBytes(e, enc.encode(s), fn);

  let session = 0, sessionValues = null, eng = null, lastObs = null;
  /** Run the script with `want`; the session is kept for downloads. */
  async function evaluate(want) {
    const e = await engine();
    if (e !== eng) { eng = e; session = 0; }
    if (session) e.codesculpt_session_free(session);
    session = 0; sessionValues = null;
    const id = e.codesculpt_session_new();
    try {
      call(e, () => withText(e, JSON.stringify(want), (p, n) => e.codesculpt_session_set_params(id, p, n)));
      const t0 = performance.now();
      const obs = JSON.parse(dec.decode(call(e, () => withText(e, CFG.script, (cp, cn) => CFG.unit
        ? withText(e, CFG.unit, (up, un) => e.codesculpt_session_eval_with_unit(id, cp, cn, 0, 1, up, un))
        : e.codesculpt_session_eval(id, cp, cn, 0, 1)))));
      const ms = performance.now() - t0;
      const glb = CFG.scene ? call(e, () => e.codesculpt_session_export_scene(id))
        : call(e, () => withText(e, "glb", (p, n) => e.codesculpt_session_export(id, p, n, 0, 0, 0)));
      session = id; sessionValues = { ...want };
      return { obs, glb, ms };
    } catch (err) {
      e.codesculpt_session_free(id);
      throw err;
    }
  }

  // ------------------------------------------------------------------ showing a new model
  const sig3 = (v) => { if (!isFinite(v) || v === 0) return "0"; const d = Math.min(6, Math.max(0, 2 - Math.floor(Math.log10(Math.abs(v))))); return v.toFixed(d); };
  function badgesFor(obs, parts) {
    const names = CFG.scene ? Object.keys(obs.parts || {}) : parts.map((p) => p.name).filter((n) => obs.parts && obs.parts[n]);
    const invs = names.map((n) => obs.parts[n]);
    if (!invs.length) return [];
    const open = invs.filter((i) => !(i.watertight && i.consistent_winding && i.non_manifold_edges === 0)).length;
    const vol = invs.reduce((s, i) => s + Math.abs(i.volume), 0), unit = MODELS[0].unit || "mm";
    return [open ? { t: `${open} open part${open === 1 ? "" : "s"}`, ok: false } : { t: "watertight", ok: true },
      { t: unit === "mm" ? `${sig3(vol / 1000)} cm³` : `${sig3(vol)} ${unit}³`, ok: null }];
  }
  // GL buffers of the model on screen, freed when the next one replaces it
  let tracked = null, refit = false;
  if (viewer) {
    const makeBuf = buf;
    buf = function (...a) { const b = makeBuf(...a); if (tracked) tracked.push(b); return b; };
  }
  function show(r) {
    const m = MODELS[0], old = m.parts || [], oldBufs = m.czBufs || [], oldGrid = viewer ? gridVao : null;
    const parts = parseGLB(r.glb.buffer.slice(r.glb.byteOffset, r.glb.byteOffset + r.glb.byteLength));
    const vis = new Map(old.map((p) => [p.name, p.visible]));
    for (const p of parts) if (vis.has(p.name)) p.visible = vis.get(p.name);
    m.parts = parts; m.badges = badgesFor(r.obs, parts);
    if (!viewer || st.model !== 0) return;
    const cam = [st.yaw, st.pitch, st.dist, st.target];
    tracked = [];
    try { load(0); } finally { m.czBufs = tracked; tracked = null; }
    if (refit) refit = false; // opened from a link: frame the model it asks for
    else [st.yaw, st.pitch, st.dist, st.target] = cam;
    for (const p of old) for (const pr of p.prims) { if (pr.vao) gl.deleteVertexArray(pr.vao); if (pr.lvao) gl.deleteVertexArray(pr.lvao); }
    for (const b of oldBufs) gl.deleteBuffer(b);
    if (oldGrid && oldGrid !== gridVao) gl.deleteVertexArray(oldGrid);
  }

  // ------------------------------------------------------------------ runs
  let timer = 0, busy = null, tried = null;
  const same = (a, b) => !!a && !!b && PARAMS.every((p) => a[p.name] === b[p.name]);
  function schedule(ms = 90) { clearTimeout(timer); timer = setTimeout(update, ms); }
  async function runOnce(want) {
    setState("updating…", true);
    try {
      const r = await evaluate(want);
      lastObs = r.obs;
      show(r);
      setState(`${r.ms < 10 ? r.ms.toFixed(1) : Math.round(r.ms)} ms`);
      const warn = (r.obs.warnings || []).join("\n");
      say(r.obs.ok ? warn : "Not a clean solid with these values:\n" + warn, !r.obs.ok);
    } catch (err) {
      setState("error");
      say(String(err && err.message ? err.message : err).replace(/^ERR: /, ""), true);
    }
  }
  /** Run the script until the model matches the controls (values that change meanwhile run next). */
  function update() {
    clearTimeout(timer); timer = 0;
    busy ??= (async () => {
      await null; // so `busy` is set before the loop can finish and clear it
      try { while (!same(tried, values)) { tried = { ...values }; await runOnce(tried); } } finally { busy = null; }
    })();
    return busy;
  }
  /** Wait until the engine has run the values shown in the controls. */
  async function settle() {
    await update();
    if (!same(sessionValues, values)) throw new Error(msg.textContent || "the script did not run");
  }

  // ------------------------------------------------------------------ downloads, links
  function fileName(ext) {
    const bits = PARAMS.filter((p) => values[p.name] !== scriptDefault(p)).map((p) => `${p.name}-${values[p.name]}`);
    const stem = [CFG.file || "model", ...bits].join("-").replace(/[^A-Za-z0-9_.-]+/g, "_").slice(0, 80);
    return `${stem}.${ext}`;
  }
  async function download(ext) {
    try {
      setState("preparing…", true);
      await settle();
      const e = await engine();
      const bytes = CFG.scene ? call(e, () => withText(e, ext, (p, n) => e.codesculpt_session_export_scene_format(session, p, n)))
        : call(e, () => withText(e, ext, (p, n) => e.codesculpt_session_export(session, p, n, 0, 0, 0)));
      const a = el("a", { href: URL.createObjectURL(new Blob([bytes], { type: ext === "stl" ? "model/stl" : "model/3mf" })), download: fileName(ext) });
      document.body.append(a); a.click(); a.remove();
      setTimeout(() => URL.revokeObjectURL(a.href), 4000);
      setState("saved");
    } catch (err) {
      setState("error");
      say("Download failed: " + (err && err.message ? err.message : err), true);
    }
  }
  async function copyLink() {
    writeHash();
    try {
      if (!navigator.clipboard) throw new Error("no clipboard");
      await navigator.clipboard.writeText(location.href);
      say("Link copied. It opens this file with these values.");
    } catch {
      say("The link is in the address bar: copy it from there.");
    }
  }

  // ------------------------------------------------------------------ start
  window.addEventListener("hashchange", () => { if (readHash()) { showValues(); schedule(0); } });
  const fromLink = readHash();
  showValues();
  if (fromLink) { refit = true; schedule(0); }
  else setTimeout(() => engine().then(() => setState("ready"), (err) => { setState("off"); say(String(err.message || err), true); }), 400);
  // for scripts and tests: the controls' values, the link text and the last run's observation
  window.codesculptCustomizer = { values, base, hashText, update, settle, observation: () => lastObs };
})();
