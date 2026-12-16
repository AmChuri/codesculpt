// Compare page: the task picker (three tools' scripts and numbers side by side), a live 3D view of the
// CodeSculpt script run by the same WebAssembly worker as the playground, and the linear/log switch of
// the headline bars. Everything else on the page is plain HTML from site/build.py.
import { Engine, assetMap } from "./engine.js";
import { Viewer } from "./viewer.js";
import { highlight, esc } from "./highlight.js";
import { encodeScript } from "./share.js";

const $ = (id) => document.getElementById(id);
const D = JSON.parse($("compare-data").textContent);
const TASKS = new Map(D.tasks.map((t) => [t.id, t]));
const FILES = assetMap(D.assets);
const ARMS = [["codesculpt", "orange"], ["sculta", "teal"], ["blender", "magenta"]];
const root = document.documentElement;

// ------------------------------------------------------------------ Python colouring (the bpy scripts)
const PY = /(#.*$)|("""[^]*?(?:"""|$)|'''[^]*?(?:'''|$)|[rbf]?"(?:[^"\\]|\\.)*"?|[rbf]?'(?:[^'\\]|\\.)*'?)|(\b\d+(?:\.\d+)?(?:e[-+]?\d+)?\b)|([A-Za-z_]\w*)(?=\s*\()|([A-Za-z_]\w*)/g;
const PYKW = new Set(["import", "from", "def", "return", "for", "in", "if", "else", "elif", "and", "or", "not", "True", "False",
  "None", "with", "as", "lambda", "while", "is", "pass", "break", "continue"]);
function hlPy(code) {
  return code.split("\n").map((line) => {
    let out = "", last = 0, m;
    PY.lastIndex = 0;
    while ((m = PY.exec(line))) {
      if (m[0] === "") { PY.lastIndex++; continue; }
      out += esc(line.slice(last, m.index));
      const cls = m[1] ? "com" : m[2] ? "str" : m[3] ? "num" : m[4] ? "fn" : PYKW.has(m[5]) ? "kw" : "name-py";
      out += `<span class="t-${cls}">${esc(m[0])}</span>`;
      last = PY.lastIndex;
    }
    return out + esc(line.slice(last));
  }).join("\n");
}

// ------------------------------------------------------------------ task cards
const fmtMs = (v) => (v == null ? "n/a" : v < 100 ? `${v.toFixed(1)} ms` : `${Math.round(v).toLocaleString("en-US")} ms`);
const num = (v) => (v == null ? "n/a" : Number(v).toLocaleString("en-US"));

function stat(k, v, href, extra = "") {
  // the small print under a value (runs, helper size) links to the same source as the value
  const sub = extra ? extra.replace(/^<small>/, `<a class="sub" href="${href}" rel="noopener"><small>`).replace(/<\/small>$/, "</small></a>") : "";
  return `<li><span class="k">${k}</span><a class="v" href="${href}" rel="noopener">${esc(v)}</a>${sub}</li>`;
}

function armCard(task, arm, color) {
  const r = task.arms[arm];
  const maker = task.suite === "maker";
  const src = maker ? D.src.maker : D.src.canonical;
  const py = maker ? D.src.maker_py : D.src.canonical_py;
  const helper = D.helpers[maker ? "maker" : "canonical"];
  const pass = r.passed ? `<span class="badge ok">PASS${r.checks ? " " + esc(r.checks) : ""}</span>`
    : `<span class="badge fail">FAIL${r.checks ? " " + esc(r.checks) : ""}</span>`;
  const stats = [];
  const tok = r.helper && r.helper_tokens ? `<small>${num(r.helper_tokens)} in the helper</small>` : "";
  stats.push(stat("tokens", num(r.tokens), src, tok));
  const lines = r.helper ? `<small>+ ${helper.lines}-line helper</small>` : "";
  stats.push(stat("lines", String(r.lines), py, lines));
  const runs = (r.runs_ms || []).length ? `<small>runs ${r.runs_ms.map((x) => x.toFixed(1)).join(" · ")}</small>` : "";
  stats.push(stat("median time", fmtMs(r.ms), src, runs));
  if (r.slice) stats.push(stat("sliced", r.slice.ok ? `${r.slice.time} · ${r.slice.grams.toFixed(2)} g` : "failed", src));
  else stats.push(`<li><span class="k">sliced</span><span class="v dim">not in this suite</span></li>`);
  if (r.colour) {
    const c = r.colour;
    const v = c.ok == null ? "n/a" : c.ok ? `own slots, ${c.changes} changes` : `all on slot ${Math.max(...Object.values(c.part_slot || { a: 1 }))}`;
    stats.push(stat("colour slots", v, src, c.ok == null ? `<small>${esc(c.note || "")}</small>` : ""));
  }
  if (r.iou != null) stats.push(stat("IoU", r.iou.toFixed(3), src));
  const fails = (r.failed || []).length ? `<p class="afail">${(r.failed || []).map(esc).join("; ")}</p>` : "";
  const code = arm === "blender" ? hlPy(r.code.replace(/\n+$/, "")) : highlight(r.code.replace(/\n+$/, ""));
  const help = r.helper
    ? `<details class="helper"><summary><span class="t-com"># shared helper module: ${helper.lines} lines${r.helper_tokens ? `, ${num(r.helper_tokens)} tokens` : ""} (collapsed)</span></summary><pre><code>${hlPy(helper.code.replace(/\n+$/, ""))}</code></pre></details>`
    : "";
  const ver = D.versions[arm];
  return `<article class="panel arm c-${color}" data-arm="${arm}">
    <header><h4>${esc(ver)}</h4>${pass}</header>
    <ul class="astats">${stats.join("")}</ul>${fails}
    <div class="acode">${help}<pre><code>${code}</code></pre></div></article>`;
}

// ------------------------------------------------------------------ live view
const engine = new Engine();
const viewer = new Viewer($("cgl"));
const state = { task: null, seq: 0, ran: null, shownAt: 0 };
window.csCompare = { engine, viewer, state }; // for selftest.html

function runCode(task) { return task.arms.codesculpt.code.replaceAll("{ASSETS}/", ""); }
function filesFor(code) { return new Map([...FILES].filter(([name]) => code.includes(name))); }

async function showModel(task) {
  const seq = ++state.seq;
  const code = runCode(task);
  $("cstat").textContent = "Running the CodeSculpt script in your browser…";
  $("copen").href = "playground.html#" + await encodeScript(code);
  let r;
  try {
    r = await engine.run(code, filesFor(code));
  } catch (err) {
    r = { ok: false, text: "ERR: " + err.message };
  }
  if (seq !== state.seq) return;
  if (!r.ok || !r.glb) {
    $("cstat").textContent = (r.text || "no result").split("\n")[0];
    root.dataset.viewTask = "error:" + task.id;
    return;
  }
  const glb = r.glb.buffer.slice(r.glb.byteOffset, r.glb.byteOffset + r.glb.byteLength);
  const v = viewer.setGLB(glb);
  const parts = Object.values(r.parts);
  const wt = parts.every((p) => p.watertight);
  $("cstat").innerHTML = `<b>${esc((r.text.split("\n")[0] || "").replace(/^OK \[[^\]]*\]\s*/, "OK "))}</b> · ${r.ms.toFixed(1)} ms in your browser · `
    + `${Math.round(v.tris).toLocaleString("en-US")} tris · <span class="${wt ? "ok" : "bad"}">${wt ? "watertight" : "open part"}</span>`;
  state.ran = task.id;
  root.dataset.viewTask = task.id;
}

function glance(task) {
  const src = task.suite === "maker" ? D.src.maker : D.src.canonical;
  const group = (title, key, fmt) => {
    const vals = ARMS.map(([a]) => task.arms[a][key]);
    const mx = Math.max(...vals.filter((v) => v != null), 1e-9);
    return `<div><h4>${title}</h4>` + ARMS.map(([a, c], i) => {
      const v = vals[i];
      const w = v == null ? 0 : Math.max(100 * v / mx, 0.6);
      return `<div class="mbar c-${c}"><span class="who">${esc(D.versions[a])}</span><span class="track"><span class="fill" style="width:${w.toFixed(2)}%"></span></span>`
        + `<a class="num" href="${src}" rel="noopener">${esc(fmt(v))}</a></div>`;
    }).join("") + "</div>";
  };
  $("glance").innerHTML = group("Script tokens (to scale)", "tokens", num) + group("Median time (to scale)", "ms", fmtMs);
}

function select(id, { push = true } = {}) {
  const task = TASKS.get(id);
  if (!task) return;
  state.task = task;
  for (const b of document.querySelectorAll(".tchip")) b.setAttribute("aria-pressed", String(b.dataset.task === id));
  setSuite(task.suite, false);
  $("task-title").textContent = task.title;
  const n = task.suite === "maker" ? "maker task" : `canonical task (${task.category})`;
  $("task-sub").innerHTML = task.suite === "maker"
    ? `A ${n} in millimetres. Each tool's own script; the checks and the slicer are the same for all three.`
    : `A ${n} from upstream Sculta, in metres. CodeSculpt and Sculta run the same Pipe script, unchanged; Blender's script built the reference mesh.`;
  $("task-prompt").textContent = task.prompt;
  glance(task);
  $("arms").innerHTML = ARMS.map(([a, c]) => armCard(task, a, c)).join("");
  if (push) history.replaceState(null, "", `#task=${id}`);
  root.dataset.taskShown = id;
  showModel(task);
}

function setSuite(suite, pick = true) {
  for (const b of document.querySelectorAll("[data-suite]:not(.tchip)")) b.setAttribute("aria-pressed", String(b.dataset.suite === suite));
  for (const b of document.querySelectorAll(".tchip")) b.hidden = b.dataset.suite !== suite;
  $("suite-note").textContent = suite === "maker"
    ? "Seven print tasks with reference scripts for every tool, checked geometry, OrcaSlicer and multi-colour checks."
    : "The twelve tasks Sculta was benchmarked on: booleans, assemblies, revolves. Same script in CodeSculpt and Sculta.";
  if (pick && (!state.task || state.task.suite !== suite)) select(D.tasks.find((t) => t.suite === suite).id);
}

document.querySelectorAll("[data-suite]:not(.tchip)").forEach((b) => b.addEventListener("click", () => setSuite(b.dataset.suite)));
document.querySelectorAll(".tchip").forEach((b) => b.addEventListener("click", () => select(b.dataset.task)));

// view controls
const shade = [...document.querySelectorAll("#cview [data-shade]")];
for (const b of shade) {
  b.addEventListener("click", () => {
    for (const o of shade) o.setAttribute("aria-pressed", String(o === b));
    viewer.setWireframe(b.dataset.shade === "wire");
  });
}
$("cfit").addEventListener("click", () => viewer.fit());
if (!viewer.ok) $("cstat").textContent = "WebGL2 is not available in this browser: the scripts and numbers still show.";

let toastTimer = 0;
function toast(text, ms = 3200) {
  const t = $("toast");
  t.textContent = text; t.hidden = false;
  clearTimeout(toastTimer); toastTimer = setTimeout(() => { t.hidden = true; }, ms);
}

$("cglb").addEventListener("click", async () => {
  const task = state.task;
  if (!task) return;
  if (state.ran !== task.id) await showModel(task);
  if (state.ran !== task.id) { toast("The script did not run, so there is no model to save"); return; }
  try {
    const bytes = await engine.export("glb");
    const a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([bytes], { type: "model/gltf-binary" }));
    a.download = `${task.id}.glb`;
    document.body.append(a); a.click(); a.remove();
    setTimeout(() => URL.revokeObjectURL(a.href), 4000);
  } catch (err) {
    toast("Export failed: " + err.message);
  }
});

// ------------------------------------------------------------------ bar scale
const scaleBtns = [...document.querySelectorAll("[data-scale]")];
for (const b of scaleBtns) {
  b.addEventListener("click", () => {
    for (const o of scaleBtns) o.setAttribute("aria-pressed", String(o === b));
    $("metrics").classList.toggle("log", b.dataset.scale === "log");
  });
}

// ------------------------------------------------------------------ start
engine.ready.then(() => { root.dataset.engine = "ready"; }, (err) => { $("cstat").textContent = "The engine could not start: " + err.message; });
const fromHash = /^#task=([\w-]+)$/.exec(location.hash);
select(fromHash && TASKS.has(fromHash[1]) ? fromHash[1] : D.tasks[0].id, { push: false });
root.dataset.compare = "ready";
