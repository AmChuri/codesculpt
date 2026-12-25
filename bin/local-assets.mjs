/**
 * Local files a CodeSculpt-Pipe script names, for the npm CLI and MCP server.
 *
 * The WASM engine never opens a file itself: `load("x.stl")`, `trace("logo.png")` and the
 * other file-reading calls look the path up in the session's request assets, keyed by the
 * exact string in the script. `findLocalAssets` lists those strings; the caller reads each
 * file from its own base folder, inside its own limits, and hands the bytes over with
 * `session.insertAsset(path, bytes)`.
 *
 * Only a path written as a quoted string in the call is found (`trace("logo.png", 0, 2)`,
 * `text3d("Hi", font="f.ttf")`); a path built at run time (a variable, a def argument) is not.
 */

import { readFile, stat } from "node:fs/promises";

/**
 * Every call that reads a file (crates/codesculpt-lang/src/pipeline.rs, `load_asset_bytes`
 * and `load_asset_mesh` callers): the keyword arguments that name the file, in the engine's
 * order of preference, then the first positional argument when `pos` is set.
 */
const FILE_CALLS = new Map([
  ["load", { kw: ["path", "file"], pos: true }],
  ["import", { kw: ["path", "file"], pos: true }],
  ["load_scene", { kw: ["path"], pos: true }],
  ["load_solid", { kw: ["path"], pos: true }],
  ["trace", { kw: ["path", "file"], pos: true }],
  ["outline", { kw: ["path", "file"], pos: true }],
  ["heightmap", { kw: ["path", "file"], pos: true }],
  // a name without a dot is a built-in pattern ("knurl", "weave"), not a file
  ["displace", { kw: ["image", "pattern"], pos: true, file: (p) => p.includes(".") }],
  // font="pixel" is the built-in block font
  ["text3d", { kw: ["font"], pos: false, file: (p) => p !== "pixel" }],
  // world("white") is a preset; only a Radiance .hdr map is a file
  ["world", { kw: ["hdri"], pos: true, file: (p) => /\.(hdr|pic)$/i.test(p) }],
]);

/** The largest file handed to the engine (the 3MF importer's own limit; WASM holds it in memory). */
export const MAX_ASSET_BYTES = 256 * 1024 * 1024;

/**
 * Tokens of a script, as far as finding calls needs: identifiers, strings (with the
 * engine's escapes), numbers and single punctuation. Comments are `#` anywhere and `//`
 * at the start of a line, as in the engine's tokenizer.
 */
function tokens(src) {
  const out = [];
  let i = 0;
  let lineStart = true;
  while (i < src.length) {
    const c = src[i];
    if (c === "\n") {
      lineStart = true;
      i++;
    } else if (c === " " || c === "\t" || c === "\r") {
      i++;
    } else if (c === "\\" && src[i + 1] === "\n") {
      i += 2;
    } else if (c === "#" || (lineStart && c === "/" && src[i + 1] === "/")) {
      while (i < src.length && src[i] !== "\n") i++;
    } else {
      lineStart = false;
      if (c === '"' || c === "'") {
        let s = "";
        i++;
        while (i < src.length && src[i] !== c) {
          // escapes: \n \t \\ \" \' (other backslashes are kept, e.g. Windows paths)
          const next = src[i + 1];
          if (src[i] === "\\" && next !== undefined && "nt\\\"'".includes(next)) {
            s += next === "n" ? "\n" : next === "t" ? "\t" : next;
            i += 2;
          } else {
            s += src[i++];
          }
        }
        if (i >= src.length) break; // unterminated: the engine reports it
        i++;
        out.push({ str: s });
      } else if (/[A-Za-z_]/.test(c)) {
        let j = i + 1;
        while (j < src.length && /\w/.test(src[j])) j++;
        out.push({ id: src.slice(i, j) });
        i = j;
      } else if (/[\d.]/.test(c)) {
        let j = i + 1;
        while (j < src.length && /[\d.eE]/.test(src[j])) j++;
        out.push({ num: src.slice(i, j) });
        i = j;
      } else if ("=!<>".includes(c) && src[i + 1] === "=") {
        out.push({ op: c + "=" });
        i += 2;
      } else {
        out.push({ op: c });
        i++;
      }
    }
  }
  return out;
}

/** The top-level arguments of the call whose `(` is at `toks[open]`, each a list of tokens. */
function callArgs(toks, open) {
  const args = [];
  let cur = [];
  let depth = 0;
  for (let j = open; j < toks.length; j++) {
    const op = toks[j].op;
    if (op === "(" || op === "[") {
      if (++depth === 1) continue;
    } else if (op === ")" || op === "]") {
      if (--depth === 0) {
        args.push(cur);
        break;
      }
    } else if (op === "," && depth === 1) {
      args.push(cur);
      cur = [];
      continue;
    }
    cur.push(toks[j]);
  }
  return args;
}

/**
 * The files a script names: a Map from the path exactly as written (the asset key the
 * engine looks up) to the name of the first call that reads it.
 */
export function findLocalAssets(src) {
  const toks = tokens(String(src));
  const found = new Map();
  for (let i = 0; i + 1 < toks.length; i++) {
    const call = toks[i].id;
    const rule = call !== undefined && FILE_CALLS.get(call);
    if (!rule || toks[i + 1].op !== "(") continue;
    const kw = new Map();
    let first;
    for (const a of callArgs(toks, i + 1)) {
      if (a.length >= 2 && a[0].id !== undefined && a[1].op === "=") {
        if (!kw.has(a[0].id)) kw.set(a[0].id, a.slice(2));
      } else if (first === undefined) {
        first = a;
      }
    }
    let arg = rule.kw.map((k) => kw.get(k)).find((v) => v !== undefined);
    if (arg === undefined && rule.pos) arg = first;
    if (arg?.length !== 1 || arg[0].str === undefined) continue;
    const path = arg[0].str;
    // .blend needs a local Blender, which the WASM engine refuses before reading anything
    if (!path.trim() || /\.blend$/i.test(path) || (rule.file && !rule.file(path))) continue;
    if (!found.has(path)) found.set(path, call);
  }
  return found;
}

/** Bytes of a regular file no larger than `MAX_ASSET_BYTES`. */
export async function readAssetFile(path) {
  const info = await stat(path);
  if (!info.isFile()) throw new Error(`'${path}' is not a file`);
  if (info.size > MAX_ASSET_BYTES) {
    throw new Error(`'${path}' is larger than ${MAX_ASSET_BYTES / (1024 * 1024)} MiB`);
  }
  return readFile(path);
}

const SANDBOX_MSG = /filesystem import disabled in sandboxed mode; upload '(.*?)' in request assets/g;

/**
 * The engine's "upload '...' in request assets" error, said the npm way: why a file the
 * script names could not be read (`unread`: path -> reason), or that only quoted paths are.
 */
export function explainAssetError(msg, unread) {
  return msg.replace(SANDBOX_MSG, (all, key) =>
    unread.has(key)
      ? `cannot read '${key}': ${unread.get(key)}`
      : `cannot read '${key}': the npm build reads a file only when the call names it as a quoted path, e.g. trace("logo.png", 0, 2)`
  );
}

/** Short reason a file could not be read. */
export function readFailure(err, where) {
  if (err?.code === "ENOENT" || err?.code === "ENOTDIR") return `no such file${where ? ` in ${where}` : ""}`;
  return err instanceof Error ? err.message : String(err);
}
