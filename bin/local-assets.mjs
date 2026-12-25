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

import { readdir, readFile, stat } from "node:fs/promises";
import { resolve } from "node:path";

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
  // data readers; heightfield([[...]]) with a list reads no file
  ["load_csv", { kw: ["path", "file"], pos: true }],
  ["load_json", { kw: ["path", "file"], pos: true }],
  ["heightfield", { kw: ["source", "path", "file"], pos: true }],
  // a name without a dot is a built-in pattern ("knurl", "weave"), not a file
  ["displace", { kw: ["image", "pattern"], pos: true, file: (p) => p.includes(".") }],
  // font="pixel" is the built-in block font
  ["text3d", { kw: ["font"], pos: false, file: (p) => p !== "pixel" }],
  // world("white") is a preset; only a Radiance .hdr map is a file
  ["world", { kw: ["hdri"], pos: true, file: (p) => /\.(hdr|pic)$/i.test(p) }],
  // mat(map=, rough_map=, bump_map=, normal_map=): each one given is a file (`all`)
  ["mat", { kw: ["map", "rough_map", "bump_map", "normal_map"], pos: false, all: true }],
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
    let picked = rule.kw.map((k) => kw.get(k));
    if (!rule.all) {
      let arg = picked.find((v) => v !== undefined);
      if (arg === undefined && rule.pos) arg = first;
      picked = [arg];
    }
    for (const arg of picked) {
      if (arg?.length !== 1 || arg[0].str === undefined) continue;
      const path = arg[0].str;
      // .blend needs a local Blender, which the WASM engine refuses before reading anything
      if (!path.trim() || /\.blend$/i.test(path) || (rule.file && !rule.file(path))) continue;
      if (!found.has(path)) found.set(path, call);
    }
  }
  return found;
}

/** The `maps="..."` texture sets of a script's `mat()` calls (quoted strings only). */
export function findAssetSets(src) {
  const toks = tokens(String(src));
  const sets = [];
  for (let i = 0; i + 1 < toks.length; i++) {
    if (toks[i].id !== "mat" || toks[i + 1].op !== "(") continue;
    for (const a of callArgs(toks, i + 1)) {
      if (a.length === 3 && a[0].id === "maps" && a[1].op === "=" && a[2].str !== undefined) {
        const s = a[2].str.trim();
        if (s && !sets.includes(s)) sets.push(s);
      }
    }
  }
  return sets;
}

/**
 * The asset keys of a `maps=` set: the JPEG/PNG files in the pattern's folder (resolved from
 * `baseDir`) that the engine's `texture::find_set` would pick, each as the folder exactly as
 * written plus the file name. Plain files only (no symlinks); at most 20,000 folder entries.
 */
export async function expandAssetSet(pattern, baseDir) {
  const cut = Math.max(pattern.lastIndexOf("/"), pattern.lastIndexOf("\\"));
  const dir = pattern.slice(0, cut + 1);
  const file = pattern.slice(cut + 1).toLowerCase();
  const star = file.indexOf("*");
  const [pre, suf] = star >= 0 ? [file.slice(0, star), file.slice(star + 1)] : [file, ""];
  let entries;
  try {
    entries = await readdir(resolve(baseDir, dir || "."), { withFileTypes: true });
  } catch {
    return [];
  }
  const keys = [];
  for (const e of entries.slice(0, 20000)) {
    if (!e.isFile()) continue;
    const low = e.name.toLowerCase();
    const ext = /\.(jpe?g|png)$/.exec(low);
    if (!ext) continue;
    const stem = suf.includes(".") ? low : low.slice(0, low.length - ext[0].length);
    if (!stem.startsWith(pre) || !stem.endsWith(suf) || stem.length < pre.length + suf.length) continue;
    const mid = stem.slice(pre.length, stem.length - suf.length);
    // "oak" matches oak.jpg and oak_rough.jpg, not oaktree.jpg
    if (star < 0 && /[a-z0-9]$/.test(pre) && /^[a-z0-9]/.test(mid)) continue;
    keys.push(dir + e.name);
  }
  return keys.sort();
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

/**
 * The buffer files a `.gltf` (its JSON `bytes`) reads, as the engine looks them up: each relative
 * `uri`, percent-decoded, with `/` separators and no leading `./` (core `formats::gltf::buffer_path`).
 * `data:` URIs are inside the JSON already; a uri the engine refuses (empty, a scheme or drive, an
 * absolute path, `..`) is left out, and the engine says why when it reads the file.
 */
export function gltfBufferPaths(bytes) {
  let json;
  try {
    json = JSON.parse(Buffer.from(bytes).toString("utf-8"));
  } catch {
    return [];
  }
  const out = [];
  for (const b of Array.isArray(json?.buffers) ? json.buffers : []) {
    const uri = b?.uri;
    if (typeof uri !== "string" || !uri || uri.startsWith("data:")) continue;
    if (uri.includes("://") || uri.split(/[/\\]/)[0].includes(":")) continue;
    let path;
    try {
      path = decodeURIComponent(uri).replace(/\\/g, "/");
    } catch {
      continue;
    }
    if (path.startsWith("/") || path.includes("\0") || path.split("/").includes("..")) continue;
    path = path.replace(/^(?:\.\/)+/, "");
    if (path && !out.includes(path)) out.push(path);
  }
  return out;
}

/** The asset key of buffer `rel` next to the `.gltf` keyed `key` (core `formats::gltf::sibling_key`). */
export function gltfSiblingKey(key, rel) {
  const cut = Math.max(key.lastIndexOf("/"), key.lastIndexOf("\\"));
  return cut >= 0 ? `${key.slice(0, cut)}/${rel}` : rel;
}
