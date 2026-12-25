#!/usr/bin/env node
/**
 * codesculpt CLI — cross-platform pure-WASM headless 3D polyhedral modeling engine.
 * Supports: eval, lint, render, draw, inspect, convert, spec, mcp, version, --help
 */

import { existsSync, readFileSync, realpathSync } from "node:fs";
import { readFile, writeFile } from "node:fs/promises";
import { basename, dirname, extname, isAbsolute, resolve } from "node:path";
import { loadCodeSculpt } from "../lib/index.mjs";
import { writeBlendFromGlbBytes } from "./blend-bridge.mjs";
import { checkOverwrite } from "./overwrite-guard.mjs";
import {
  expandAssetSet,
  explainAssetError,
  findAssetSets,
  findLocalAssets,
  gltfBufferPaths,
  gltfSiblingKey,
  readAssetFile,
  readFailure,
} from "./local-assets.mjs";

const VERSION = JSON.parse(
  readFileSync(new URL("../package.json", import.meta.url), "utf-8")
).version;

const INSPECT_USAGE = "codesculpt inspect [--unit m|cm|mm|um|in|ft] [--yup|--no-yup] [--json] [--full] FILE.(glb|gltf|3mf|obj|stl|ply|off)";
const CONVERT_USAGE =
  "codesculpt convert IN.(glb|gltf|3mf|obj|stl|ply|off) OUT.(glb|obj|stl|3mf|bambu.3mf|step|ply|off|amf|x3d|dae|usda|usdz|html) [--from mm|cm|m|um|in|ft] [--to UNIT] [--scene] [--yup|--no-yup] [--force]";

function printHelp() {
  process.stdout.write(
    `codesculpt ${VERSION} (WASM) — pure-Rust headless 3D polyhedral modeling engine for AI agents\n\n` +
      `USAGE:\n` +
      `  codesculpt eval [--scene] [--set NAME=VALUE]... [--out FILE]... [--render PNG] [--view VIEW] [--size 512] [--draw SVG|PDF] [--unit UNIT] [--strict|--no-strict] [--terse] [--spp N] [--critique] [--raw-box] [--pivot origin|center|base] [--smooth DEG] [--json] [--dialect pipe|compact] [file|-]\n` +
      `  codesculpt lint [--unit UNIT] [--strict|--no-strict] [--raw-box] [--json] [--dialect pipe|compact] [file|-]\n` +
      `  codesculpt render [--scene] [--size 512] [--view quad|front|back|right|left|top|iso|camera] --out preview.png [file|-]\n` +
      `  codesculpt draw [--scene] --out blueprint.svg|.pdf [file|-]\n` +
      `  ${INSPECT_USAGE}\n` +
      `  ${CONVERT_USAGE}\n` +
      `  codesculpt spec [--dialect pipe|compact] [--topic maker|deform|curves|uv|remesh|scene] [--gbnf]\n` +
      `  codesculpt mcp\n` +
      `  codesculpt version | --version | -V\n\n` +
      `KEY OPTIONS:\n` +
      `  --scene               Export/render/draw ALL named parts together\n` +
      `                        (default without --scene exports ONLY the last-modified part)\n` +
      `  --set NAME=VALUE      Value for the script's param("NAME", ...); repeat for several. With params,\n` +
      `                        --out x.html writes a customizer page (sliders, live updates, downloads)\n` +
      `  --out, -o FILE        Export (.glb, .obj, .stl, .3mf, .step, .html, .bambu.3mf, .studio.png, .blend,\n` +
      `                        .ply, .off, .amf, .x3d, .dae, .usda, .usdz);\n` +
      `                        repeat for several files: --out a.3mf --out a.html --out a.studio.png\n` +
      `  --render PNG          Render preview PNG (*.studio.png = path-traced still; --scene for full assembly)\n` +
      `  --spp N               Samples per pixel for *.studio.png (default 64; WASM renders on one core)\n` +
      `  --terse               Token-lean observation: healthy parts print one short line\n` +
      `  --view VIEW           Preview angle: quad|front|back|right|left|top|iso|camera (default: the script camera(), else quad)\n` +
      `  --size PX             Preview PNG size in pixels (default: 512)\n` +
      `  --draw SVG|PDF        Emit 3-view orthographic blueprint SVG, or an A4 PDF of it (combine with --scene for full assembly)\n` +
      `  --unit, -u UNIT       Model unit: m|cm|mm|um|in|ft (default: m)\n` +
      `  --strict/--no-strict  Enforce watertight manifold geometry (default: --strict)\n` +
      `  --critique            Run deterministic craftsmanship lint & assembly contact checks\n` +
      `  --json                Emit machine-readable JSON observation to stdout\n\n` +
      `EXAMPLES:\n` +
      `  codesculpt eval --scene --out scene.glb --render preview.png scene.sculpt\n` +
      `  codesculpt inspect --unit mm part.stl\n` +
      `  codesculpt convert part.stl part.usdz --to m\n` +
      `  codesculpt spec --topic deform   # also: curves, uv, remesh, scene\n\n` +
      `EXIT CODES:\n` +
      `  0  Success\n` +
      `  1  Script, I/O, or export error\n` +
      `  2  Invalid CLI usage or flag\n` +
      `  3  Strict manifold/invariant check failed\n`
  );
}

class UsageError extends Error {}

/** Export format from a path: `a.bambu.3mf` -> `bambu.3mf`, `a.studio.png` -> `studio.png`, else the extension. */
function outFormat(p) {
  const low = p.toLowerCase();
  if (low.endsWith(".bambu.3mf")) return "bambu.3mf";
  if (low.endsWith(".studio.png")) return "studio.png";
  return extname(p).replace(/^\./, "").toLowerCase();
}

function setOnce(current, flag, value) {
  if (current !== null) usageErr(`${flag} given more than once`);
  return value;
}

function usageErr(msg) {
  throw new UsageError(msg);
}

function requireVal(args, i, flag, hint) {
  const value = args[i + 1];
  if (value === undefined || /^(?:--|-[A-Za-z]$)/.test(value)) {
    usageErr(`${flag} requires ${hint}`);
  }
  return value;
}

/** The same folder on disk (symlinks resolved), or the same path when either is missing. */
function sameDir(a, b) {
  try {
    return realpathSync.native(a) === realpathSync.native(b);
  } catch {
    return resolve(a) === resolve(b);
  }
}

/**
 * Hand the files the script names (load, trace, outline, heightmap, displace, text3d font=)
 * to the WASM engine, which never reads the disk itself. Relative paths in a script file start
 * from the script's folder, then (for older scripts) the current directory, as in the native
 * CLI; stdin scripts use the current directory. Returns the files it could not read.
 */
async function preloadScriptAssets(session, src, inFile) {
  const unread = new Map();
  const scriptDir = inFile && inFile !== "-" ? dirname(inFile) : ".";
  const dirs = sameDir(scriptDir, ".") ? ["."] : [scriptDir, "."];
  let fromCwd = false;
  for (const key of findLocalAssets(src).keys()) {
    const tryDirs = isAbsolute(key) ? ["."] : dirs;
    let firstErr = null;
    for (const [i, dir] of tryDirs.entries()) {
      try {
        const bytes = await readAssetFile(resolve(dir, key));
        session.insertAsset(key, bytes);
        await insertGltfBuffers(session, key, bytes, dir, unread);
        fromCwd ||= i > 0;
        firstErr = null;
        break;
      } catch (err) {
        firstErr ??= err;
      }
    }
    if (firstErr) {
      const where = isAbsolute(key) ? "" : dirs.map((d) => `'${resolve(d)}'`).join(" or ");
      unread.set(key, readFailure(firstErr, where));
    }
  }
  // mat(maps="oak"): every file of the set, from the first folder that has any
  for (const pattern of findAssetSets(src)) {
    for (const [i, dir] of (isAbsolute(pattern) ? ["."] : dirs).entries()) {
      const keys = await expandAssetSet(pattern, dir);
      if (keys.length === 0) continue;
      for (const key of keys) {
        try {
          session.insertAsset(key, await readAssetFile(resolve(dir, key)));
        } catch (err) {
          unread.set(key, readFailure(err, `'${resolve(dir)}'`));
        }
      }
      fromCwd ||= i > 0;
      break;
    }
  }
  if (fromCwd) {
    process.stderr.write(
      `NOTE: asset paths were resolved from the current directory; relative paths in a script now resolve from the script's folder ('${scriptDir}')\n`
    );
  }
  return unread;
}

/**
 * The buffer files of the `.gltf` attached as `key` (read from `dir`, the folder `key` is relative
 * to), attached next to it as the engine looks them up. Files it cannot read go in `unread` when
 * given, else throw.
 */
async function insertGltfBuffers(session, key, bytes, dir, unread = null) {
  if (!/\.gltf$/i.test(key)) return;
  for (const rel of gltfBufferPaths(bytes)) {
    const sib = gltfSiblingKey(key, rel);
    try {
      session.insertAsset(sib, await readAssetFile(resolve(dir, sib)));
    } catch (err) {
      const why = readFailure(err, `'${resolve(dir)}'`);
      if (!unread) throw new Error(`cannot read glTF buffer '${rel}': ${why}`);
      unread.set(sib, why);
    }
  }
}

/**
 * `codesculpt inspect`: a mesh file's invariants and features, as the native CLI prints them.
 * The file is read here (at most MAX_ASSET_BYTES) and handed to the WASM engine by its file name.
 */
async function runInspect(args) {
  if (args.some((a) => a === "--help" || a === "-h")) {
    process.stdout.write(`USAGE:\n  ${INSPECT_USAGE}\n\nRun 'codesculpt --help' for every subcommand.\n`);
    return;
  }
  let unit = "m";
  let asJson = false;
  let full = false;
  let yup = null;
  let file = null;
  for (let i = 0; i < args.length; i++) {
    const a = args[i];
    if (a === "--unit" || a === "-u") {
      unit = requireVal(args, i++, a, "value (m|cm|mm|um|in|ft)");
    } else if (a === "--json") {
      asJson = true;
    } else if (a === "--full") {
      full = true;
    } else if (a === "--yup") {
      yup = true;
    } else if (a === "--no-yup") {
      yup = false;
    } else if (a.startsWith("-")) {
      usageErr(`unknown flag '${a}' for 'codesculpt inspect'. Run 'codesculpt inspect --help'.`);
    } else if (file === null) {
      file = a;
    } else {
      usageErr(`unexpected extra argument '${a}' for 'codesculpt inspect'`);
    }
  }
  if (file === null) usageErr("'codesculpt inspect' requires a mesh file (.glb, .gltf, .3mf, .obj, .stl, .ply, .off)");

  const engine = await loadCodeSculpt();
  const session = engine.createSession();
  try {
    try {
      session.setUnit(unit);
    } catch (err) {
      usageErr(err instanceof Error ? err.message : String(err));
    }
    let report;
    try {
      let bytes;
      try {
        bytes = await readAssetFile(file);
      } catch (err) {
        // the size and not-a-file errors already name the path
        const why = readFailure(err, "");
        throw new Error(why.includes(file) ? why : `cannot read '${file}': ${why}`);
      }
      const key = basename(file);
      session.insertAsset(key, bytes);
      await insertGltfBuffers(session, key, bytes, dirname(file));
      report = session.inspectAsset(key, { yup, full });
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      if (asJson) process.stdout.write(JSON.stringify({ ok: false, error: msg }) + "\n");
      else process.stderr.write(`ERR: ${msg}\n`);
      process.exitCode = 1;
      return;
    }
    process.stdout.write((asJson ? JSON.stringify(report) : report.text) + "\n");
  } finally {
    session.free();
  }
}

const CONVERT_OUTPUTS = ".glb, .obj, .stl, .3mf, .bambu.3mf, .step, .ply, .off, .amf, .x3d, .dae, .usda, .usdz, .html";

/** The format `convert` writes to `path` (core `convert::output_format`), or a usage error. */
function convertFormat(path) {
  if (path.toLowerCase().endsWith(".bambu.3mf")) return "bambu.3mf";
  const ext = extname(path).replace(/^\./, "").toLowerCase();
  if (["glb", "obj", "stl", "3mf", "step", "stp", "html", "ply", "off", "amf", "x3d", "dae", "usda", "usdz"].includes(ext)) return ext;
  if (!ext) return { err: `convert: '${path}' has no extension; the output format comes from it (${CONVERT_OUTPUTS})` };
  return { err: `convert: cannot write '.${ext}' (supported: ${CONVERT_OUTPUTS}); render pictures with \`codesculpt render\`` };
}

/** A unit name as core `Unit::parse` reads it, or a usage error. */
function convertUnit(name) {
  const units = {
    m: ["m", "meter", "meters", "metre", "metres"],
    mm: ["mm", "millimeter", "millimeters", "millimetre", "millimetres"],
    cm: ["cm", "centimeter", "centimeters", "centimetre", "centimetres"],
    um: ["um", "micron", "microns", "micrometer", "micrometers", "micrometre", "micrometres"],
    in: ["in", "inch", "inches"],
    ft: ["ft", "foot", "feet"],
  };
  const low = name.trim().toLowerCase();
  const hit = Object.keys(units).find((u) => units[u].includes(low));
  return hit ?? { err: `unknown unit '${low}' (valid: m, cm, mm, um, in, ft)` };
}

/**
 * `codesculpt convert IN OUT`: read a mesh file and write it in the format of OUT's extension,
 * as the native CLI does. An existing OUT is kept unless `--force`; an existing `.3mf` that
 * CodeSculpt did not write (or a slicer saved since) is never replaced, `--force` or not.
 */
async function runConvert(args) {
  if (args.some((a) => a === "--help" || a === "-h")) {
    process.stdout.write(`USAGE:\n  ${CONVERT_USAGE}\n\nRun 'codesculpt --help' for every subcommand.\n`);
    return;
  }
  const convertErr = (msg) => usageErr(`${msg}. Usage: ${CONVERT_USAGE}`);
  let from = "mm";
  let to = null;
  let scene = false;
  let yup = null;
  let force = false;
  const files = [];
  for (let i = 0; i < args.length; i++) {
    const a = args[i];
    if (a === "--from" || a === "--to") {
      const v = args[i + 1];
      if (v === undefined || v.startsWith("--")) convertErr(`${a} requires a unit (mm, cm, m, um, in, ft)`);
      const unit = convertUnit(v);
      if (unit.err) convertErr(unit.err);
      if (a === "--from") from = unit;
      else to = unit;
      i++;
    } else if (a === "--scene") {
      scene = true;
    } else if (a === "--yup") {
      yup = true;
    } else if (a === "--no-yup") {
      yup = false;
    } else if (a === "--force" || a === "-f") {
      force = true;
    } else if (a.startsWith("-") && a !== "-") {
      convertErr(`unknown flag '${a}' for \`codesculpt convert\``);
    } else {
      files.push(a);
    }
  }
  if (files.length !== 2) convertErr("`codesculpt convert` takes an input file and an output file");
  const [input, output] = files;
  const format = convertFormat(output);
  if (format.err) convertErr(format.err);
  if (/\.(stl|3mf|ply|off|blend)$/i.test(input) && yup !== null) {
    const kind = { stl: "STL", "3mf": "3MF", ply: "PLY", off: "OFF", blend: ".blend" }[extname(input).slice(1).toLowerCase()];
    process.stderr.write(
      `WARN: --yup/--no-yup has no effect on ${kind} files, which are read as written (Z-up); it applies to .glb, .gltf and .obj\n`
    );
  }
  await checkOverwrite(output);
  if (!force && existsSync(output)) throw new Error(`'${output}' exists; pass --force to replace it`);

  const engine = await loadCodeSculpt();
  const session = engine.createSession();
  try {
    let bytes;
    try {
      bytes = await readAssetFile(input);
    } catch (err) {
      const why = readFailure(err, "");
      throw new Error(why.includes(input) ? why : `cannot read '${input}': ${why}`);
    }
    const key = basename(input);
    session.insertAsset(key, bytes);
    await insertGltfBuffers(session, key, bytes, dirname(input));
    const result = session.convertAsset(key, output, { from, to, scene, yup, input });
    await writeFile(output, result.bytes);
    process.stdout.write(result.report.text + "\n");
  } finally {
    session.free();
  }
}

async function readStdin() {
  const chunks = [];
  for await (const chunk of process.stdin) {
    chunks.push(typeof chunk === "string" ? Buffer.from(chunk) : chunk);
  }
  return Buffer.concat(chunks).toString("utf-8");
}

async function main() {
  const args = process.argv.slice(2);
  if (args.length === 0 || args[0] === "-h" || args[0] === "--help" || args[0] === "help") {
    printHelp();
    return;
  }

  const cmd = args[0];
  if (cmd === "version" || cmd === "--version" || cmd === "-V") {
    process.stdout.write(`codesculpt ${VERSION}\n`);
    return;
  }

  if (cmd === "mcp") {
    await import("./codesculpt-mcp.mjs");
    return;
  }

  if (cmd === "inspect") {
    await runInspect(args.slice(1));
    return;
  }

  if (cmd === "convert") {
    await runConvert(args.slice(1));
    return;
  }

  const engine = await loadCodeSculpt();

  if (cmd === "spec") {
    let dialect = "pipe";
    let gbnf = false;
    let topic = null;
    for (let i = 1; i < args.length; i++) {
      const a = args[i];
      if (a === "--dialect" || a === "-d") {
        dialect = requireVal(args, i++, a, "value (pipe|compact)");
      } else if (a === "--topic" || a === "-t") {
        topic = requireVal(args, i++, a, "value (maker|deform|curves|uv|remesh|scene)");
      } else if (a === "--gbnf") {
        gbnf = true;
      } else if (a.startsWith("-")) {
        usageErr(`unknown flag '${a}' for 'codesculpt spec'. Run 'codesculpt --help'.`);
      } else if (topic === null) {
        topic = a;
      } else {
        usageErr(`unexpected argument '${a}' for 'codesculpt spec'. Run 'codesculpt --help'.`);
      }
    }
    try {
      const out = topic !== null ? engine.specTopic(topic) : engine.spec({ dialect, gbnf });
      process.stdout.write(out + "\n");
      return;
    } catch (err) {
      usageErr(err instanceof Error ? err.message : String(err));
    }
  }

  if (cmd !== "eval" && cmd !== "lint" && cmd !== "render" && cmd !== "draw") {
    usageErr(`unknown subcommand '${cmd}'. Run 'codesculpt --help'.`);
  }

  const isLintCmd = cmd === "lint";
  let dialect = "pipe";
  let unit = null;
  let strict = true;
  let critique = isLintCmd;
  let includeRawBox = false;
  let asJson = false;
  let exportScene = false;
  let pivot = null;
  let smoothDeg = null;
  const outPaths = [];
  const setValues = Object.create(null);
  let terse = false;
  let spp = 0;
  let renderPath = null;
  let drawPath = null;
  let renderSize = 512;
  let renderView = "quad";
  let inFile = null;
  let noFs = false;
  let optionsEnded = false;

  for (let i = 1; i < args.length; i++) {
    const a = args[i];
    if (!optionsEnded && a === "--") {
      optionsEnded = true;
      continue;
    }
    if (optionsEnded) {
      if (inFile !== null) usageErr(`unexpected extra input file '${a}' (only one script file is accepted)`);
      inFile = a;
      continue;
    }
    if (a === "--dialect" || a === "-d") {
      dialect = requireVal(args, i++, a, "value (pipe|compact)");
    } else if (a === "--unit" || a === "-u") {
      unit = requireVal(args, i++, a, "value (m|cm|mm|um|in|ft)");
    } else if (a === "--out" || a === "-o") {
      const p = requireVal(args, i++, a, "output path");
      if (cmd === "render") renderPath = setOnce(renderPath, a, p);
      else if (cmd === "draw") drawPath = setOnce(drawPath, a, p);
      else {
        // eval: one --out per file (a.3mf, a.html, a.studio.png ...); the same path twice is an error
        if (outPaths.includes(p)) usageErr(`--out '${p}' given more than once`);
        outPaths.push(p);
      }
    } else if (a === "--set") {
      // as native: the value stays text; the script's param() decides how it is read
      const raw = requireVal(args, i++, a, "NAME=VALUE (e.g. --set width=80)");
      const eq = raw.indexOf("=");
      const name = raw.slice(0, Math.max(eq, 0)).trim();
      if (eq < 0) usageErr(`--set: expected NAME=VALUE, got '${raw}'`);
      if (!/^[A-Za-z_]\w{0,63}$/.test(name)) usageErr(`--set: '${name}' is not a parameter name (letters, digits and _, starting with a letter)`);
      if (name in setValues) usageErr(`--set ${name} given more than once`);
      setValues[name] = raw.slice(eq + 1);
    } else if (a === "--render") {
      renderPath = setOnce(renderPath, a, requireVal(args, i++, a, "PNG path"));
    } else if (a === "--draw") {
      drawPath = setOnce(drawPath, a, requireVal(args, i++, a, "SVG or PDF path"));
    } else if (a === "--size") {
      const raw = requireVal(args, i++, a, "positive pixel integer");
      const parsed = Number.parseInt(raw, 10);
      if (!Number.isFinite(parsed) || parsed <= 0 || parsed > 0xffffffff || String(parsed) !== raw.trim()) {
        usageErr(`invalid --size '${raw}': expected positive integer up to 4294967295`);
      }
      renderSize = parsed;
    } else if (a === "--view") {
      renderView = requireVal(args, i++, a, "value (quad|front|back|right|left|top|iso|camera)");
    } else if (a === "--strict") {
      strict = true;
    } else if (a === "--no-strict") {
      strict = false;
    } else if (a === "--terse") {
      terse = true;
    } else if (a === "--no-fs") {
      // As native: files the script names are not read (they must come as request assets).
      noFs = true;
    } else if (a === "--spp") {
      const raw = requireVal(args, i++, a, "samples per pixel (positive integer)");
      spp = Number.parseInt(raw, 10);
      if (!Number.isFinite(spp) || spp <= 0 || String(spp) !== raw.trim()) {
        usageErr(`invalid --spp '${raw}': expected positive integer`);
      }
    } else if (a === "--critique") {
      critique = true;
    } else if (a === "--raw-box") {
      includeRawBox = true;
    } else if (a === "--json") {
      asJson = true;
    } else if (a === "--scene") {
      exportScene = true;
    } else if (a === "--pivot") {
      pivot = requireVal(args, i++, a, "value (origin|center|base)").trim().toLowerCase();
      if (!["origin", "world", "center", "centre", "base", "bottom"].includes(pivot)) {
        usageErr(`unknown pivot '${pivot}' (expected origin, center, base)`);
      }
    } else if (a === "--smooth") {
      const raw = requireVal(args, i++, a, "angle in degrees (e.g. 35; 0 = flat)");
      smoothDeg = Number(raw);
      if (raw.trim() === "" || !Number.isFinite(smoothDeg) || smoothDeg < 0) {
        usageErr(`--smooth requires an angle in degrees (e.g. 35; 0 = flat), got '${raw}'`);
      }
    } else if (a.startsWith("-") && a !== "-") {
      usageErr(`unknown flag '${a}'. Run 'codesculpt --help'.`);
    } else if (inFile !== null) {
      usageErr(`unexpected extra input file '${a}' (only one script file is accepted)`);
    } else {
      inFile = a;
    }
  }

  const params = Object.keys(setValues).length > 0 ? setValues : undefined;
  if (params && /^(compact|dsl|codesculpt-dsl|b)$/i.test(dialect.trim())) {
    usageErr("--set needs a CodeSculpt-Pipe script: the compact dialect has no param()");
  }
  if (cmd === "render" && !renderPath) {
    usageErr("'codesculpt render' requires '--out preview.png'");
  }
  if (cmd === "draw" && !drawPath) {
    usageErr("'codesculpt draw' requires '--out blueprint.svg' (or .pdf)");
  }
  // The render path always gets PNG bytes and the draw path SVG (or PDF for a .pdf path), whatever else the file is called.
  const requireExt = (flag, p, ext, also = "") => {
    if (extname(p).toLowerCase() !== `.${ext}`) usageErr(`${flag} expects a .${ext} path${also} (got '${p}')`);
  };
  if (renderPath) requireExt(cmd === "render" ? "--out" : "--render", renderPath, "png");
  const drawPdf = drawPath !== null && extname(drawPath).toLowerCase() === ".pdf";
  if (drawPath && !drawPdf) requireExt(cmd === "draw" ? "--out" : "--draw", drawPath, "svg", " (or .pdf for an A4 page)");

  let session;
  let unreadAssets = null;
  try {
    const src = !inFile || inFile === "-" ? await readStdin() : await readFile(inFile, "utf-8");
    session = engine.createSession();
    if (terse) session.setTerse(true);
    if (unit !== null) {
      try {
        session.setUnit(unit);
      } catch (err) {
        usageErr(err instanceof Error ? err.message : String(err));
      }
    }
    // --pivot / --smooth set scene export defaults; `pivot(...)` / `smooth(...)` in the script override them.
    const exportDefaults = [];
    if (pivot !== null) exportDefaults.push(`pivot("${pivot}")`);
    if (smoothDeg !== null) exportDefaults.push(smoothDeg > 0 ? `smooth(${Math.min(smoothDeg, 180)})` : "flat()");
    if (exportDefaults.length > 0) session.eval(exportDefaults.join("\n") + "\n", { dialect: "pipe", strict });
    if (!noFs) unreadAssets = await preloadScriptAssets(session, src, inFile);
    const obs = session.eval(src, { dialect, strict, params });

    const partCount = Object.keys(obs.parts ?? {}).length;
    const instMatch = /\binsts=(\d+)/.exec(obs.text ?? "");
    const totalObjs = partCount + (instMatch ? Number.parseInt(instMatch[1], 10) : 0);
    const wroteAny = Boolean(outPaths.length > 0 || renderPath || drawPath);
    // A scene of only instances exports all of them, so nothing is left out.
    if (!exportScene && wroteAny && partCount > 0 && totalObjs > 1) {
      const note = `scene has ${totalObjs} objects, but exported/rendered only the last part because --scene was not set. Pass --scene to export/render all ${totalObjs} objects together.`;
      process.stderr.write(`NOTE: ${note}\n`);
      // A caller that reads only the JSON on stdout must see it too.
      if (asJson) (obs.warnings ??= []).push(note);
    }
    if (exportScene && wroteAny) {
      const helpers = session.syncStatus().consumed_helpers;
      if (Array.isArray(helpers) && helpers.length > 0) {
        process.stderr.write(
          `NOTE: --scene includes ${helpers.length} consumed helper part(s) [${helpers.join(", ")}]; prefix helpers with '_' or call del() to omit them from multi-part exports.\n`
        );
      }
    }

    const studio = (scene) =>
      session.exportStudioPngBytes({
        scene,
        size: renderSize === 512 ? 0 : renderSize,
        // "" = the script camera() when there is one, else iso; a named angle wins
        view: renderView === "quad" || renderView === "camera" ? "" : renderView,
        spp,
      });
    // A plain .png (from --out or --render) is the preview at --size / --view (upstream #518).
    // the library's "quad" default already shows the script camera() when there is one
    const previewView = renderView === "camera" ? "quad" : renderView;
    const preview = () => exportScene
      ? session.exportScenePngBytes(renderSize, previewView)
      : session.exportBytes("png", { size: renderSize, view: previewView });
    // Never overwrite a slicer-saved .3mf: check every target before writing any.
    for (const outPath of outPaths) await checkOverwrite(outPath);
    for (const outPath of outPaths) {
      const ext = outFormat(outPath);
      if (ext === "studio.png") {
        await writeFile(outPath, studio(exportScene));
      } else if (ext === "html" && obs.params?.length > 0) {
        // a script with param(): the viewer plus a customizer that runs it again (this package's engine inside)
        const wasm = await readFile(new URL("../wasm/codesculpt.wasm", import.meta.url));
        const file = inFile && inFile !== "-" ? basename(inFile, extname(inFile)) : "model";
        await writeFile(outPath, session.exportCustomizerHtml({ script: src, engine: wasm, scene: exportScene, unit, file }));
      } else if (ext === "png") {
        await writeFile(outPath, preview());
      } else if (exportScene) {
        if (ext === "blend") {
          await writeBlendFromGlbBytes(session.exportSceneBytes("glb"), outPath);
        } else {
          await writeFile(outPath, session.exportSceneBytes(ext));
        }
      } else if (ext === "blend") {
        await writeBlendFromGlbBytes(session.exportBytes("glb"), outPath);
      } else {
        await writeFile(outPath, session.exportBytes(ext));
      }
    }
    if (renderPath) {
      const pngBytes = outFormat(renderPath) === "studio.png" ? studio(exportScene) : preview();
      await writeFile(renderPath, pngBytes);
    }
    if (drawPath) {
      const fmt = drawPdf ? "pdf" : "svg";
      const data = exportScene ? (drawPdf ? session.exportSceneBytes("pdf") : session.exportSceneSvg()) : session.exportBytes(fmt);
      await writeFile(drawPath, data);
    }

    const lintRep = critique ? session.lint({ includeRawBox }) : null;
    if (isLintCmd) {
      if (asJson) {
        process.stdout.write(JSON.stringify(lintRep) + "\n");
      } else {
        process.stdout.write((lintRep.text ?? "") + "\n");
      }
    } else if (asJson) {
      const payload = lintRep ? { ...obs, lint: lintRep } : obs;
      process.stdout.write(JSON.stringify(payload) + "\n");
    } else {
      process.stdout.write(obs.text + "\n");
      for (const { severity, code, part, message } of lintRep?.findings ?? []) {
        process.stdout.write(`lint[${severity.toUpperCase()}|${code}]: ${part}: ${message}\n`);
      }
    }
    if (strict && !obs.ok) {
      process.exitCode = 3;
    }
  } catch (err) {
    if (err instanceof UsageError) throw err;
    const raw = err instanceof Error ? err.message : String(err);
    const msg = unreadAssets ? explainAssetError(raw, unreadAssets) : raw;
    if (asJson) {
      process.stdout.write(JSON.stringify({ ok: false, error: msg }) + "\n");
    } else {
      process.stderr.write(`ERR: ${msg}\n`);
    }
    process.exitCode = session && strict && msg.includes("invariant violation on '") ? 3 : 1;
  } finally {
    session?.free();
  }
}

main().catch((err) => {
  process.stderr.write(`ERR: ${err instanceof Error ? err.message : String(err)}\n`);
  // Let Node finish closing the redirected streams, including on Windows.
  process.exitCode = err instanceof UsageError ? 2 : 1;
});
