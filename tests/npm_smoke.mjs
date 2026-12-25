import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, writeFileSync, readFileSync, statSync, rmSync, symlinkSync, truncateSync } from "node:fs";
import { tmpdir } from "node:os";
import { deflateSync } from "node:zlib";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { loadCodeSculpt, evalPipe, exportMesh, renderPng, drawSvg, getSpec, getSpecTopic } from "../lib/index.mjs";
import { findLocalAssets, MAX_ASSET_BYTES } from "../bin/local-assets.mjs";
import {
  loadCodeSculpt as loadEdgeCodeSculpt,
  evalPipe as evalEdgePipe,
  exportMesh as exportEdgeMesh,
  renderPng as renderEdgePng,
  drawSvg as drawEdgeSvg,
  getSpec as getEdgeSpec,
  getSpecTopic as getEdgeSpecTopic,
} from "../lib/edge.mjs";

const __dirname = dirname(fileURLToPath(import.meta.url));
const ROOT = join(__dirname, "..");
const tmp = mkdtempSync(join(tmpdir(), "codesculpt-npm-test-"));

function sceneNodeNames(path) {
  const glb = readFileSync(path);
  const doc = JSON.parse(glb.toString("utf8", 20, 20 + glb.readUInt32LE(12)));
  return doc.scenes[doc.scene].nodes.map((index) => doc.nodes[index].name).sort();
}

const CRC_TABLE = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});

/** A grayscale PNG of w x h pixels, brightness px(x, y) in 0..255. */
function grayPng(w, h, px) {
  const crc32 = (b) => {
    let c = 0xffffffff;
    for (const x of b) c = CRC_TABLE[(c ^ x) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type, "latin1"), data]);
    const head = Buffer.alloc(4);
    head.writeUInt32BE(data.length);
    const tail = Buffer.alloc(4);
    tail.writeUInt32BE(crc32(body));
    return Buffer.concat([head, body, tail]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8; // 8-bit grayscale
  const raw = Buffer.alloc((w + 1) * h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) raw[y * (w + 1) + 1 + x] = px(x, y);
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(raw)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

/** A one-glyph TrueType font: 'H' is a 400 x 700 box on a 1000-unit em. */
function boxFontTtf() {
  const u16 = (...v) => {
    const b = Buffer.alloc(2 * v.length);
    v.forEach((x, i) => b.writeUInt16BE(x & 0xffff, 2 * i));
    return b;
  };
  const head = Buffer.alloc(54);
  head.writeUInt32BE(0x00010000, 0);
  head.writeUInt32BE(0x5f0f3cf5, 12);
  head.writeUInt16BE(1000, 18); // unitsPerEm; indexToLocFormat (50) = 0, short loca
  const hhea = Buffer.alloc(36);
  hhea.writeUInt32BE(0x00010000, 0);
  hhea.writeUInt16BE(2, 34); // numberOfHMetrics
  // glyph 1: one contour of 4 on-curve points, clockwise, coordinates as 16-bit deltas
  const glyph = Buffer.concat([u16(1, 100, 0, 500, 700, 3, 0), Buffer.from([1, 1, 1, 1]), u16(100, 0, 400, 0), u16(0, 700, 0, -700)]);
  // cmap format 4: 'H' (72) -> glyph 1, then the 0xFFFF end segment
  const cmap = Buffer.concat([u16(0, 1, 3, 1, 0, 12), u16(4, 32, 0, 4, 4, 1, 0, 72, 0xffff, 0, 72, 0xffff, 1 - 72, 1, 0, 0)]);
  const tables = [
    ["cmap", cmap],
    ["glyf", glyph],
    ["head", head],
    ["hhea", hhea],
    ["hmtx", u16(500, 0, 600, 0)],
    ["loca", u16(0, 0, glyph.length / 2)],
    ["maxp", u16(0, 0x5000, 2)],
  ];
  const records = [];
  const bodies = [];
  let offset = 12 + 16 * tables.length;
  for (const [tag, data] of tables) {
    const rec = Buffer.alloc(16);
    rec.write(tag, 0, "latin1");
    rec.writeUInt32BE(offset, 8);
    rec.writeUInt32BE(data.length, 12);
    records.push(rec);
    const body = Buffer.concat([data, Buffer.alloc((4 - (data.length % 4)) % 4)]);
    bodies.push(body);
    offset += body.length;
  }
  return Buffer.concat([u16(1, 0, tables.length, 0, 0, 0), ...records, ...bodies]);
}

/** Files for the scripts that read local files: a picture, an SVG, a font and an STL. */
function writeAssetFixtures(dir) {
  mkdirSync(dir, { recursive: true });
  // a dark 16 x 16 square in the middle of a white 32 x 32 picture
  writeFileSync(join(dir, "blob.png"), grayPng(32, 32, (x, y) => (x >= 8 && x < 24 && y >= 8 && y < 24 ? 0 : 255)));
  writeFileSync(join(dir, "shape.svg"), '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect x="1" y="1" width="8" height="8"/></svg>');
  writeFileSync(join(dir, "box.ttf"), boxFontTtf());
  writeFileSync(join(dir, "rows.csv"), "w,d\n12,4\n");
  writeFileSync(join(dir, "cfg.json"), '{"lid": {"d": 6}}');
  writeFileSync(join(dir, "dem.asc"), "ncols 3\nnrows 2\nxllcorner 0\nyllcorner 0\ncellsize 5\nNODATA_value -9999\n1 2 3\n4 5 -9999\n");
  const tri = (a, b, c) => `facet normal 0 0 0\nouter loop\nvertex ${a}\nvertex ${b}\nvertex ${c}\nendloop\nendfacet\n`;
  writeFileSync(
    join(dir, "tet.stl"),
    "solid tet\n" + tri("0 0 0", "0 1 0", "1 0 0") + tri("0 0 0", "1 0 0", "0 0 1") + tri("0 0 0", "0 0 1", "0 1 0") + tri("1 0 0", "0 1 0", "0 0 1") + "endsolid tet\n"
  );
}

/** A script that reads every fixture of writeAssetFixtures by a relative path. */
const ASSET_SCRIPT = [
  'units("mm")',
  't = trace("blob.png", 0, 2, width=20)',
  'o = outline(file="shape.svg", z0=0, z1=1) | move(30, 0, 0)',
  'h = heightmap("blob.png", width=20, depth=1) | move(60, 0, 0)',
  'f = text3d("H", height=10, depth=1, font="box.ttf") | move(90, 0, 0)',
  "l = load('tet.stl') | scale(10) | move(120, 0, 0)",
  'd = cyl(5, 10) | displace("blob.png", depth=0.3)',
  'c = box(load_csv("rows.csv", header=true)[0][0], load_json("cfg.json", key="lid.d"), 1) | move(150, 0, 0)',
  'g = heightfield("dem.asc", z_scale=2) | move(180, 0, 0)',
  "",
].join("\n");

/** Each part of ASSET_SCRIPT came from its file: sizes from the fixtures. */
function checkAssetParts(parts, where) {
  const size = (p) => parts[p]?.size?.map((v) => Math.round(v * 100) / 100);
  assert.deepEqual(size("t"), [20, 20, 2], `${where}: trace("blob.png")`);
  assert.deepEqual(size("o"), [8, 8, 1], `${where}: outline("shape.svg")`);
  assert.deepEqual(size("h").slice(0, 2), [20, 20], `${where}: heightmap("blob.png")`);
  assert.deepEqual(size("f"), [5.71, 10, 1], `${where}: text3d(font="box.ttf")`);
  assert.deepEqual(size("l"), [10, 10, 10], `${where}: load("tet.stl")`);
  assert.ok(parts.d?.tags?.displaced > 0, `${where}: displace("blob.png")`);
  assert.deepEqual(size("c"), [12, 6, 1], `${where}: load_csv("rows.csv") and load_json("cfg.json")`);
  // 5 x 2 x z_scale = 10 high over a floor a hair under the lowest (NODATA = 0) cell
  assert.deepEqual(size("g").slice(0, 2), [10, 5], `${where}: heightfield("dem.asc")`);
  assert.ok(Math.abs(parts.g.size[2] - 10) <= 0.011, `${where}: heightfield("dem.asc") height ${parts.g.size[2]}`);
}

try {
  await import("./wasm_loader_retry.mjs");

  // 1. JS / WASM ESM Library API
  const specPipe = await getSpec();
  assert.ok(specPipe.includes("CodeSculpt-Pipe"), "specPipe contains CodeSculpt-Pipe");
  const gbnf = await getSpec({ gbnf: true });
  assert.ok(/root\s+::=/.test(gbnf), "gbnf contains root rule");
  const deformTopic = await getSpecTopic("deform");
  assert.ok(deformTopic.includes("solidify"), "specTopic(deform) includes solidify");

  const flangeCode = `
flange = box(4, 2, 0.4)
  | mat("brushed_steel", color=(0.55, 0.68, 0.85), metallic=0.9, roughness=0.25)
  | cut(cyl(0.5, 1.0))
  | cut(cyl(0.25, 1.0), at=[(-1.4,-0.5,0), (-1.4,0.5,0), (1.4,-0.5,0), (1.4,0.5,0)])
section(flange, 0.0)
`;
  const obs = await evalPipe(flangeCode, { strict: true });
  assert.equal(obs.ok, true);
  assert.ok(obs.text.includes("WT=ok") && obs.text.includes("NM=0"), obs.text);

  for (const fmt of ["glb", "step", "3mf", "stl", "obj"]) {
    const bytes = await exportMesh(flangeCode, fmt, { strict: true });
    assert.ok(bytes instanceof Uint8Array && bytes.length > 100, `export ${fmt} non-empty`);
  }
  const weldedPlate = "p=box(2,2,0.4) | subsurf(4,crease=true) | cut(cyl(0.3,1,segs=32))";
  const welded = await evalPipe(weldedPlate, { strict: true });
  const weldedInv = welded.parts.p;
  assert.equal(welded.ok, true, welded.text);
  assert.equal(weldedInv.watertight, true);
  assert.equal(weldedInv.non_manifold_edges, 0);
  assert.equal(weldedInv.non_manifold_verts, 0);
  assert.equal(weldedInv.boundary_edges, 0);
  assert.equal(weldedInv.genus, 1);
  assert.ok(weldedInv.volume > 0, welded.text);
  assert.deepEqual(
    await exportMesh(weldedPlate, "glb", { strict: true }),
    await exportMesh(weldedPlate, "glb", { strict: true }),
    "welded boolean exports must remain deterministic"
  );
  const nativeWeldCli = join(ROOT, "target", "release", process.platform === "win32" ? "codesculpt.exe" : "codesculpt");
  if (existsSync(nativeWeldCli)) {
    const native = JSON.parse(execFileSync(nativeWeldCli, ["eval", "--strict", "--json"], {
      input: weldedPlate, encoding: "utf8",
    }));
    assert.equal(native.ok, true);
    for (const key of ["verts", "faces", "genus", "watertight", "non_manifold_edges", "non_manifold_verts", "boundary_edges"]) {
      assert.equal(weldedInv[key], native.parts.p[key], `native/WASM welded plate ${key}`);
    }
    assert.ok(Math.abs(weldedInv.volume - native.parts.p.volume) < 1e-9);
  }

  // 2D sketches: booleans with holes, fillet2d, a revolve and a smooth seam; the same in WASM and native
  const sketchCode = [
    'units("mm")',
    "plate = extrude2d(rect2d(60, 40) | fillet2d(6) | cut2d(circle2d(5), at=[(20, 10), (-20, 10)]), 0, 5)",
    "ring = revolve(rect2d(4, 10, at=(12, 5)) | fillet2d(1) | cut2d(circle2d(1, at=(12, 5))), segs=48)",
    "post = box(20, 20, 10) | smooth_add(cyl(3, 12, at=(0, 0, 8)), 1.5)",
  ].join("\n");
  const sketched = await evalPipe(sketchCode, { strict: true });
  assert.equal(sketched.ok, true, sketched.text);
  assert.equal(sketched.parts.plate.genus, 2);
  for (const name of ["plate", "ring", "post"]) {
    assert.equal(sketched.parts[name].watertight, true, `${name}: ${sketched.text}`);
    assert.equal(sketched.parts[name].non_manifold_edges, 0, `${name}: ${sketched.text}`);
  }
  await assert.rejects(evalPipe("a = extrude2d(poly2d([(0,0),(10,10),(10,0),(0,10)]), 0, 1)"), /crosses itself at \(5, 5\).*topic sketch/s);
  if (existsSync(nativeWeldCli)) {
    const native = JSON.parse(execFileSync(nativeWeldCli, ["eval", "--strict", "--json", "--scene"], {
      input: sketchCode, encoding: "utf8",
    }));
    assert.equal(native.ok, true);
    for (const name of ["plate", "ring", "post"]) {
      for (const key of ["verts", "faces", "genus", "watertight", "non_manifold_edges"]) {
        assert.equal(sketched.parts[name][key], native.parts[name][key], `native/WASM sketch ${name} ${key}`);
      }
      assert.ok(Math.abs(sketched.parts[name].volume - native.parts[name].volume) < 1e-6, `native/WASM sketch ${name} volume`);
    }
  }

  const png = await renderPng(flangeCode, 256, { strict: true });
  assert.equal(png[0], 0x89);
  assert.equal(png[1], 0x50); // PNG signature
  const svg = await drawSvg(flangeCode, { strict: true });
  assert.ok(svg.includes("<svg") && svg.includes("CODESCULPT"), "valid SVG blueprint");

  // Stateful session + tx checkpoint/rollback
  const engine = await loadCodeSculpt();
  const scaleSession = engine.createSession();
  try {
    scaleSession.eval("base = box(1,1,1)");
    const before = Buffer.from(scaleSession.exportSceneBytes("glb"));
    const place = scale => `_p = box(1,1,1)\ninst(_p, at=[(2*k,0,0) for k in range(3)], scale=${scale})`;
    assert.throws(() => scaleSession.eval(place("[0.5,0.7,0.9]")), /ambiguous/);
    assert.ok(before.equals(scaleSession.exportSceneBytes("glb")));
    assert.ok(scaleSession.eval(place("[(1,2,3)]")).ok);
  } finally {
    scaleSession.free();
  }

  // param(): values for one eval (like CLI --set), the params list, a customizer page
  const paramSession = engine.createSession();
  try {
    const code = 'units("mm")\nw = param("w", 20, min=10, max=40, label="Width")\nb = box(w, 10, 2)';
    const plain = paramSession.eval(code);
    assert.deepEqual(plain.params, [{ name: "w", value: 20, min: 10, max: 40, label: "Width" }]);
    assert.ok(plain.text.endsWith("params: w=20 [10..40]"), plain.text);
    const wide = paramSession.eval(code, { params: { w: 30 } });
    assert.deepEqual(wide.parts.b.size, [30, 10, 2]);
    assert.equal(wide.params[0].default, 20);
    const held = paramSession.eval(code, { params: { w: 99 } });
    assert.ok(held.warnings.some((w) => w.includes("param w=99 clamped to 40")), held.text);
    assert.deepEqual(paramSession.eval(code).parts.b.size, [20, 10, 2], "params hold for one eval");
    paramSession.setParams({ w: "12" });
    assert.deepEqual(paramSession.eval(code).parts.b.size, [12, 10, 2], "setParams() holds until changed");
    assert.throws(() => paramSession.eval(code, { params: { w: "wide" } }), /"wide" is not a number/);
    paramSession.setParams({});
    assert.ok(paramSession.eval(code).ok);
    const page = new TextDecoder().decode(paramSession.exportCustomizerHtml({
      script: code, engine: readFileSync(join(ROOT, "wasm", "codesculpt.wasm")), scene: false, file: "plate",
    }));
    assert.ok(page.includes('id="cs-custom"') && page.includes('id="cs-engine"') && page.includes('"file":"plate"'));
    assert.throws(() => paramSession.exportCustomizerHtml({ script: code, engine: new Uint8Array([1, 2, 3]) }), /codesculpt\.wasm/);
  } finally {
    paramSession.free();
  }

  const materialSession = engine.createSession();
  try {
    materialSession.eval('a = box(1,1,1) | mat("wood", color=(1,0,0))');
    const conflict = materialSession.eval('b = box(1,1,1,at=(2,0,0)) | mat("wood")', { strict: true });
    assert.equal(conflict.warnings.filter(w => w.includes('mat("wood")')).length, 1);
    const fixed = materialSession.eval('b = b | mat("wood", color=(1,0,0))');
    assert.ok(!fixed.warnings.some(w => w.includes('mat("wood")')));
  } finally {
    materialSession.free();
  }

  const preview = engine.createSession();
  try {
    preview.eval("p = box(1,2,3)");
    preview.exportBytes("png", { size: 64 });
    for (const scene of [false, true]) {
      preview.eval("p = p | move(1,0,0)");
      assert.equal(preview.syncStatus().stale_render, true);
      preview.exportViewPngBytes({ scene, view: "iso", size: 64, markRendered: false });
      assert.equal(preview.syncStatus().stale_render, true, "deferred preview waits for the write");
      if (scene) preview.exportScenePngBytes(64, "iso");
      else preview.exportBytes("png", { size: 64, view: "iso" });
      assert.equal(preview.syncStatus().stale_render, false, "named preview refreshes the render");
    }
  } finally {
    preview.free();
  }

  const s = engine.createSession();
  s.eval("a = box(2, 2, 2)", { strict: true });
  assert.ok(s.tx("checkpoint", "v1").includes("OK checkpoint"));
  s.eval("b = cyl(0.5, 4)", { strict: true });
  assert.ok(s.inspect().text.includes("parts=2"));
  for (const [options, name] of [[{}, "b"], [{ part: "a" }, "a"]]) {
    const bytes = Buffer.from(s.exportBytes("glb", options));
    const gltf = JSON.parse(bytes.toString("utf8", 20, 20 + bytes.readUInt32LE(12)));
    assert.equal(gltf.nodes[0].name, name, "GLB node uses the exported part name");
    assert.equal(gltf.meshes[0].name, name, "GLB mesh uses the exported part name");
  }
  assert.throws(() => s.exportSceneBytes("blend"), (error) => {
    const [message, supported] = error.message.split("(supported: ");
    assert.match(message, /unsupported scene export extension '\.blend'/);
    assert.equal(supported, ".glb, .obj, .stl, .3mf, .step, .stp, .png, .svg, .pdf, .html, .ply, .off, .amf, .x3d, .dae, .usda, .usdz)");
    return true;
  });
  assert.ok(s.tx("rollback", "v1").includes("parts=1"));
  const glbMaxX = () => {
    const glb = Buffer.from(s.exportBytes("glb"));
    const doc = JSON.parse(glb.toString("utf8", 20, 20 + glb.readUInt32LE(12)));
    return doc.accessors[doc.meshes[0].primitives[0].attributes.POSITION].max[0];
  };
  const beforeSize = glbMaxX();
  const beforeUnitChange = s.syncStatus();
  assert.throws(() => s.eval("invalid(", { unit: "mm" }));
  assert.deepEqual(s.syncStatus(), beforeUnitChange);
  s.setUnit("mm");
  assert.equal(s.syncStatus().stale_export, true);
  const unitRevision = s.syncStatus().rev;
  s.setUnit("millimeters");
  assert.equal(s.syncStatus().rev, unitRevision);
  assert.ok(Math.abs(glbMaxX() / beforeSize - 0.001) < 1e-9);
  s.tx("undo");
  assert.equal(glbMaxX(), beforeSize);
  assert.doesNotMatch(s.inspect().text, /unit=mm/);
  s.eval("section(a,0)", { unit: "mm" });
  assert.match(s.inspect().text, /unit=mm/);
  s.tx("undo");
  assert.doesNotMatch(s.inspect().text, /unit=mm/);
  s.free();

  // 0.5.0 maker features through WASM: built-in text3d font, maker recipes, .html / .bambu.3mf / .studio.png
  const makerCode = `
plate = plaque(60, 30, t=2.4, r=3) | color(1, 1, 1)
label = text3d("Hi 5", height=8, depth=1.2) | move(0, 0, 2.4) | color(1, 0, 0)
`;
  const makerOpts = { strict: true, unit: "mm" };
  const makerObs = await evalPipe(makerCode, makerOpts);
  assert.equal(makerObs.ok, true, makerObs.text);
  assert.equal(makerObs.parts.label.watertight, true, makerObs.text);
  assert.ok(makerObs.parts.label.genus === 0 && makerObs.parts.label.volume > 10, makerObs.text);
  const isZip = (b) => b[0] === 0x50 && b[1] === 0x4b; // "PK"
  const zipNames = (b) => Buffer.from(b).toString("latin1").match(/(?:3D|Metadata)\/[\w./]+/g) ?? [];
  const bambuScene = await exportMesh(makerCode, "bambu.3mf", { ...makerOpts, scene: true });
  assert.ok(isZip(bambuScene), "scene .bambu.3mf is a zip");
  assert.ok(zipNames(bambuScene).includes("Metadata/model_settings.config"), "Bambu project metadata present");
  const bambuPart = await exportMesh(makerCode, ".bambu.3mf", { ...makerOpts, part: "plate" });
  assert.ok(isZip(bambuPart) && bambuPart.length < bambuScene.length, "single-part .bambu.3mf");
  const plain3mf = await exportMesh(makerCode, "3mf", makerOpts);
  assert.ok(!zipNames(plain3mf).includes("Metadata/model_settings.config"), "plain .3mf stays a plain 3MF");
  for (const scene of [false, true]) {
    const html = Buffer.from(await exportMesh(makerCode, "html", { ...makerOpts, scene })).toString("utf8");
    assert.match(html, /^<!doctype html>/i, "html viewer page");
    assert.ok(html.length > 2000 && html.includes("CodeSculpt"), "html viewer embeds the model");
  }
  const pngSize = (b) => [Buffer.from(b).readUInt32BE(16), Buffer.from(b).readUInt32BE(20)];
  const studioPart = await exportMesh(makerCode, "studio.png", { ...makerOpts, size: 90, spp: 2 });
  assert.equal(studioPart[0], 0x89, "studio.png is a PNG");
  assert.deepEqual(pngSize(studioPart), [90, 70], "studio size = width, height 7/9");
  const studioScene = await exportMesh(makerCode, "x.studio.png", { ...makerOpts, scene: true, size: 90, spp: 2, view: "top" });
  assert.deepEqual(pngSize(studioScene), [90, 70]);
  assert.ok(!Buffer.from(studioScene).equals(Buffer.from(studioPart)), "scene studio render differs from part render");
  const ms = engine.createSession();
  ms.eval(makerCode, makerOpts);
  assert.match(ms.syncStatus().text, /render=none/);
  assert.deepEqual(pngSize(ms.exportStudioPngBytes({ scene: true, size: 60, spp: 1 })), [60, 46]);
  assert.match(ms.syncStatus().text, /render=r\d+/, "studio render marks the scene rendered");
  assert.ok(isZip(ms.exportSceneBytes("bambu.3mf")));
  assert.match(ms.syncStatus().text, /export=r\d+/, "bambu export marks the scene exported");
  assert.throws(() => ms.exportStudioPngBytes({ part: "nope", size: 40, spp: 1 }), /nope/);
  // animation through WASM: a turntable of the session scene, and code run once per frame
  const spin = ms.animate("", { size: 128, frames: 6 });
  assert.equal(Buffer.from(spin.bytes.subarray(0, 6)).toString(), "GIF89a");
  assert.match(spin.text, /^ANIM: 6 frames @ 24 fps \(0\.25 s, turntable\) -> clip\.gif \d+ KB$/, spin.text);
  const clip = ms.animate("animate(frames=4)\nslide = box(10, 10, 10) | move(5 * frame, 0, 0)", { size: 128, format: "y4m" });
  assert.match(clip.text, /\nANIM: 4 frames @ 24 fps \(0\.17 s\) -> clip\.y4m/, clip.text);
  assert.equal(Buffer.from(clip.bytes.subarray(0, 10)).toString(), "YUV4MPEG2 ");
  assert.equal(clip.bytes.length, "YUV4MPEG2 W128 H128 F24:1 Ip A1:1 C420jpeg\n".length + 4 * (6 + 128 * 128 * 3 / 2));
  assert.match(ms.eval("probe = box(1, 1, 1, at=(frames, 0, 0))").text, /\[0\.50,-0\.50/, "later evals are stills (frames = 1)");
  // terse observations (CLI --terse parity) stay terse across tx reset
  ms.setTerse(true);
  const terseText = ms.eval("t = box(10, 10, 10)", { strict: true }).text;
  assert.doesNotMatch(terseText, /tags:/, terseText);
  ms.tx("reset");
  assert.doesNotMatch(ms.eval("t = box(10, 10, 10)", { strict: true }).text, /tags:/);
  ms.setTerse(false);
  assert.match(ms.eval("t = box(10, 10, 10)", { strict: true }).text, /tags:/);
  // file-based assets: clear error without a filesystem (no trap), and work once attached in memory
  for (const code of [
    'o = outline("logo.svg", 0, 2)',
    'h = heightmap("photo.png", width=20)',
    't = text3d("A", height=8, depth=1, font="Some.ttf")',
    'k = box(10, 10, 10) | displace("tex.png", depth=0.5)',
    'r = trace("drawing.png", 0, 2, width=20)',
  ]) {
    assert.throws(() => ms.eval(code, makerOpts), /filesystem import disabled|upload/, code);
    assert.ok(ms.inspect().text, "engine still healthy after asset error");
  }
  ms.insertAsset("logo.svg", new TextEncoder().encode('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10"><rect x="0" y="0" width="20" height="10"/></svg>'));
  const svgObs = ms.eval('o = outline("logo.svg", 0, 2, width=20)', makerOpts);
  assert.equal(svgObs.ok, true, svgObs.text);
  assert.ok(Math.abs(svgObs.parts.o.size[0] - 20) < 0.01, svgObs.text);
  // trace() an uploaded picture: a 24 x 24 grey PGM with a dark 16 x 16 square and a light 4 x 4 hole
  const pgm = new Uint8Array(24 * 24).map((_, i) => {
    const [x, y] = [i % 24, Math.floor(i / 24)];
    const inSquare = x >= 4 && x < 20 && y >= 4 && y < 20;
    const inHole = x >= 10 && x < 14 && y >= 10 && y < 14;
    return inSquare && !inHole ? 20 : 235;
  });
  ms.insertAsset("drawing.pgm", new Uint8Array([...new TextEncoder().encode("P5 24 24 255\n"), ...pgm]));
  const traceObs = ms.eval('r = trace("drawing.pgm", 0, 2, width=20)', makerOpts);
  assert.equal(traceObs.ok, true, traceObs.text);
  assert.ok(Math.abs(traceObs.parts.r.size[0] - 20) < 0.01, traceObs.text);
  assert.match(traceObs.text, /query: trace\("drawing\.pgm"\): 24x24 px/, traceObs.text);
  assert.match(traceObs.text, /g=1/, traceObs.text);
  ms.free();
  // JavaScript numbers must not wrap or truncate as they cross the WASM u32 boundary.
  const previewSession = engine.createSession();
  try {
    previewSession.eval("part = box(1,1,1)");
    assert.throws(() => previewSession.exportBytes("png", { size: 0x1_0000_0080 }), /32-bit integer/);
    assert.throws(() => previewSession.exportScenePngBytes(128.5), /32-bit integer/);
    assert.throws(() => previewSession.exportViewPngBytes({ size: -1, view: "iso" }), /32-bit integer/);
    const png = Buffer.from(previewSession.exportScenePngBytes(128));
    assert.equal(png.readUInt32BE(16), 128);
  } finally {
    previewSession.free();
  }
  console.log("PASS 1/5: JS/WASM ESM API (GLB/STEP/3MF/STL/OBJ/PNG/SVG/HTML/.bambu.3mf/.studio.png + text3d/maker + stateful tx)");

  // 1b. Cloudflare Workers / Edge / Browser compatibility (zero node:* imports + WebAssembly.Module + Response + trap recovery)
  const edgeSrc = readFileSync(join(ROOT, "lib", "edge.mjs"), "utf-8");
  const workerdSrc = readFileSync(join(ROOT, "lib", "workerd.mjs"), "utf-8");
  const indexSrc = readFileSync(join(ROOT, "lib", "index.mjs"), "utf-8");
  assert.ok(!edgeSrc.includes("node:"), "lib/edge.mjs must contain zero node:* references");
  assert.ok(!workerdSrc.includes("node:"), "lib/workerd.mjs must contain zero node:* references");
  assert.ok(
    workerdSrc.includes("../wasm/codesculpt.wasm"),
    "lib/workerd.mjs must statically import ../wasm/codesculpt.wasm (ending in .wasm for Wrangler)"
  );
  assert.ok(
    !/^\s*import\s+.*["']node:/m.test(indexSrc),
    "lib/index.mjs must have zero top-level node:* imports"
  );

  const wasmBytes = readFileSync(join(ROOT, "wasm", "codesculpt.wasm"));
  const wasmModule = new WebAssembly.Module(wasmBytes);
  const edgeEngine1 = await loadEdgeCodeSculpt(wasmModule);
  const edgeEngine2 = await loadEdgeCodeSculpt(wasmModule);
  assert.equal(edgeEngine1, edgeEngine2, "WebAssembly.Module engine is cached");
  const edgeFresh = await loadEdgeCodeSculpt(wasmModule, { fresh: true });
  assert.notEqual(edgeFresh, edgeEngine1, "{ fresh: true } allocates a distinct WASM instance");

  const edgeObs = await evalEdgePipe(flangeCode, { wasm: wasmModule, strict: true });
  assert.equal(edgeObs.ok, true);
  assert.ok(edgeObs.text.includes("WT=ok") && edgeObs.text.includes("NM=0"), edgeObs.text);

  // Unsigned wasm32 pointers (> 2 GiB return as negative i32 in JS) must be decoded with >>> 0 (#816).
  {
    const { CodeSculptEngine } = await import("../lib/edge.mjs");
    const highPtr = 0x8000_0010 | 0; // -2147483632 signed, 2147483664 unsigned
    let deallocPtr = null;
    const fakeInstance = {
      exports: {
        memory: new WebAssembly.Memory({ initial: 1 }),
        codesculpt_boolean_nudge_policy_version: () => 2,
        codesculpt_session_new: () => 1,
        codesculpt_alloc: () => highPtr,
        codesculpt_dealloc: (p) => { deallocPtr = p; },
        codesculpt_result_ptr: () => highPtr,
        codesculpt_result_len: () => 0,
        codesculpt_result_is_err: () => 0,
      },
    };
    const fakeEngine = new CodeSculptEngine(fakeInstance);
    let seenPtr = null;
    fakeEngine._withBytes(new Uint8Array(0), (p) => { seenPtr = p; });
    assert.equal(seenPtr, 0x8000_0010, "_withBytes must pass unsigned ptr > 2 GiB");
    assert.equal(deallocPtr, 0x8000_0010, "_withBytes must dealloc unsigned ptr > 2 GiB");
    // With signed i32, V8 reports "Start offset -2147483632 ..."; with >>> 0 it sees unsigned +2147483664.
    assert.throws(
      () => fakeEngine._readResultBytes(),
      (err) => err instanceof RangeError && !err.message.includes("-")
    );
    fakeInstance.exports.codesculpt_result_ptr = () => 0;
    fakeInstance.exports.codesculpt_result_len = () => (0x8000_0004 | 0);
    assert.throws(
      () => fakeEngine._readResultBytes(),
      (err) => err instanceof RangeError && err.message.includes("2147483652") && !err.message.includes("-")
    );
  }
  const edgeGlb = await exportEdgeMesh(flangeCode, "glb", { wasm: wasmModule, strict: true });
  assert.ok(edgeGlb instanceof Uint8Array && edgeGlb.length > 500, "edge GLB non-empty");
  const edgePng = await renderEdgePng(flangeCode, 128, { wasm: wasmModule, strict: true });
  assert.equal(edgePng[0], 0x89);
  assert.equal(edgePng[1], 0x50);
  const edgeSvg = await drawEdgeSvg(flangeCode, { wasm: wasmModule, strict: true });
  assert.ok(edgeSvg.includes("<svg"));
  assert.ok((await getEdgeSpec({ wasm: wasmModule })).includes("CodeSculpt-Pipe"));
  assert.ok((await getEdgeSpecTopic("deform", { wasm: wasmModule })).includes("solidify"));

  const es = edgeEngine1.createSession();
  es.eval("a = box(1,1,1, z0=0)\nb = cyl(0.3, 2, z0=1)", { strict: true });
  const cleanLint = es.lint();
  assert.equal(cleanLint.clean, true, `expected clean lint, got ${JSON.stringify(cleanLint)}`);
  assert.equal(cleanLint.contacts.length, 1);
  assert.equal(cleanLint.contacts[0].kind, "FlushContact");
  es.eval("clash = box(1,1,1, at=(0.2,0,0.5))", { strict: true });
  const badLint = es.lint();
  assert.equal(badLint.clean, false);
  assert.ok(badLint.findings.some((f) => f.code === "PART_INTERSECTION"), JSON.stringify(badLint));
  const sceneGlb = es.exportSceneBytes();
  assert.ok(sceneGlb instanceof Uint8Array && sceneGlb.length > 200, "edge exportSceneBytes non-empty");
  es.free();

  // Browser Response + WebAssembly.Instance loading paths
  for (const contentType of ["application/wasm", "application/wasm; charset=utf-8", "Application/Wasm"]) {
    const response = new Response(wasmBytes, { headers: { "content-type": contentType } });
    const resEngine = await loadEdgeCodeSculpt(response, { fresh: true });
    const rs = resEngine.createSession();
    assert.equal(rs.eval("a = box(1,1,1)", { strict: true }).ok, true, contentType);
    rs.free();
  }

  const rawInstance = new WebAssembly.Instance(wasmModule, {});
  const instEngine = await loadCodeSculpt(rawInstance, { fresh: true });
  const is = instEngine.createSession();
  assert.equal(is.eval("a = cyl(0.5, 2)", { strict: true }).ok, true);
  is.free();

  // Trap recovery: WebAssembly.RuntimeError evicts cached engine cleanly
  const trapMod = new WebAssembly.Module(wasmBytes);
  const cachedBeforeTrap = await loadEdgeCodeSculpt(trapMod);
  cachedBeforeTrap.exports = {
    ...cachedBeforeTrap.exports,
    codesculpt_spec() {
      throw new WebAssembly.RuntimeError("unreachable");
    },
  };
  assert.throws(() => cachedBeforeTrap.spec(), WebAssembly.RuntimeError);
  const recoveredEngine = await loadEdgeCodeSculpt(trapMod);
  assert.notEqual(recoveredEngine, cachedBeforeTrap, "trapped WASM engine is evicted from cache");
  assert.ok(recoveredEngine.spec().includes("CodeSculpt-Pipe"));
  console.log("PASS 2/5: Edge / Cloudflare Workers / Browser API (WebAssembly.Module, Response, trap recovery, zero node:*)");

  // 2. CLI bin/codesculpt.mjs
  // One version everywhere: Cargo.toml's [workspace.package], package.json, and the engine
  // inside wasm/codesculpt.wasm (its glTF generator is "codesculpt-core X.Y.Z"). The CLI and MCP
  // print package.json's, so they are checked against Cargo.toml, not against package.json.
  const cargoToml = readFileSync(join(ROOT, "Cargo.toml"), "utf-8");
  const cargoVersion = /^\[workspace\.package\]\s[^[]*?^version\s*=\s*"([^"]+)"/m.exec(cargoToml)?.[1];
  assert.ok(cargoVersion, "Cargo.toml must set version in [workspace.package]");
  const pkgVersion = JSON.parse(readFileSync(join(ROOT, "package.json"), "utf-8")).version;
  assert.equal(pkgVersion, cargoVersion, "package.json version must match Cargo.toml [workspace.package] version");
  const versionGlb = Buffer.from(await exportMesh("p = box(1,1,1)", "glb"));
  const versionAsset = JSON.parse(versionGlb.toString("utf8", 20, 20 + versionGlb.readUInt32LE(12))).asset;
  assert.equal(
    versionAsset.generator,
    `codesculpt-core ${cargoVersion}`,
    "wasm/codesculpt.wasm was built from another version than Cargo.toml: npm run build:wasm"
  );
  assert.equal(versionAsset.extras?.codesculpt_version, cargoVersion);
  const cli = join(ROOT, "bin", "codesculpt.mjs");
  const ver = execFileSync(process.execPath, [cli, "--version"], { encoding: "utf-8" }).trim();
  assert.equal(ver, `codesculpt ${cargoVersion}`, ver);
  const mcpInit = spawnSync(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs")], {
    input: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: {} }) + "\n",
    encoding: "utf-8",
  });
  assert.equal(JSON.parse(mcpInit.stdout).result.serverInfo.version, cargoVersion, mcpInit.stdout + mcpInit.stderr);
  assert.deepEqual(Object.keys(JSON.parse(mcpInit.stdout).result.capabilities), ["tools", "prompts", "resources"]);

  // MCP prompts and spec resources (as native): compiled-in text, no file is read for a URI
  const secretFile = join(tmp, "secret.txt");
  writeFileSync(secretFile, "secret");
  const mcpPrompts = spawnSync(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs"), "--root", tmp], {
    input:
      [
        { jsonrpc: "2.0", id: 1, method: "prompts/list" },
        { jsonrpc: "2.0", id: 2, method: "prompts/get", params: { name: "fit-parts", arguments: { parts: "a lid for a 50 mm box", fit: "snug" } } },
        { jsonrpc: "2.0", id: 3, method: "prompts/get", params: { name: "nope" } },
        { jsonrpc: "2.0", id: 4, method: "resources/list" },
        { jsonrpc: "2.0", id: 5, method: "resources/read", params: { uri: "codesculpt://spec/expect" } },
        { jsonrpc: "2.0", id: 6, method: "resources/read", params: { uri: `file://${secretFile}` } },
        { jsonrpc: "2.0", id: 7, method: "resources/read", params: { uri: secretFile } },
        { jsonrpc: "2.0", id: 8, method: "resources/read", params: { uri: "codesculpt://spec" } },
        { jsonrpc: "2.0", id: 9, method: "tools/list" },
      ]
        .map((r) => JSON.stringify(r))
        .join("\n") + "\n",
    encoding: "utf-8",
  });
  const pr = new Map(mcpPrompts.stdout.trim().split("\n").map((l) => JSON.parse(l)).map((r) => [r.id, r]));
  assert.deepEqual(pr.get(1).result.prompts.map((p) => p.name), ["print-part", "fit-parts", "review-model"]);
  const fitText = pr.get(2).result.messages[0].content.text;
  assert.ok(fitText.startsWith("Make a lid for a 50 mm box so they fit") && fitText.includes('clearance="snug"'), fitText);
  assert.equal(pr.get(3).error.code, -32602);
  const uris = pr.get(4).result.resources.map((r) => r.uri);
  assert.deepEqual(uris, ["codesculpt://spec", ...["maker", "deform", "curves", "sketch", "uv", "remesh", "scene", "expect", "params", "anim"].map((t) => `codesculpt://spec/${t}`)]);
  assert.ok(pr.get(5).result.contents[0].text.includes("expect("), JSON.stringify(pr.get(5)));
  for (const id of [6, 7]) {
    assert.equal(pr.get(id).error.code, -32002, JSON.stringify(pr.get(id)));
    assert.ok(!JSON.stringify(pr.get(id)).includes('"secret"'));
  }
  assert.ok(pr.get(9).result.tools[0].description.endsWith(pr.get(8).result.contents[0].text), "codesculpt://spec is eval's spec");
  assert.equal(pr.get(9).result.tools.length, 4);

  const boxInput = { input: "p = box(1,1,1)\n", encoding: "utf-8" };
  const critique = execFileSync(process.execPath, [cli, "eval", "--critique", "--raw-box"], boxInput);
  assert.match(critique, /^lint\[INFO\|RAW_BOX\]: p: .+/m);
  const cleanCritique = execFileSync(process.execPath, [cli, "eval", "--critique"], boxInput);
  assert.doesNotMatch(cleanCritique, /lint/i);

  const cliGlb = join(tmp, "cli.glb");
  const cliPng = join(tmp, "cli.png");
  const cliSvg = join(tmp, "cli.svg");
  const cliOut = execFileSync(
    process.execPath,
    [cli, "eval", "--strict", "--out", cliGlb, "--render", cliPng, "--draw", cliSvg],
    { input: flangeCode, encoding: "utf-8" }
  );
  assert.ok(cliOut.includes("WT=ok") && cliOut.includes("NM=0"), cliOut);
  assert.ok(statSync(cliGlb).size > 500 && statSync(cliPng).size > 1000 && statSync(cliSvg).size > 500);

  // CLI: several distinct --out files per eval (native parity), duplicate --out rejected, --terse
  const multiOut = ["multi.stl", "multi.3mf", "multi.html", "multi.bambu.3mf", "multi.studio.png"].map((f) => join(tmp, f));
  const multiRun = execFileSync(
    process.execPath,
    [cli, "eval", "--strict", "--terse", "--unit", "mm", "--size", "64", "--spp", "1",
      ...multiOut.flatMap((p) => ["--out", p])],
    { input: makerCode, encoding: "utf-8" }
  );
  assert.doesNotMatch(multiRun, /tags:/, "--terse observation");
  for (const p of multiOut) assert.ok(statSync(p).size > 100, `--out ${p}`);
  assert.ok(isZip(readFileSync(join(tmp, "multi.bambu.3mf"))));
  assert.deepEqual(pngSize(readFileSync(join(tmp, "multi.studio.png"))), [64, 49]);
  assert.match(readFileSync(join(tmp, "multi.html"), "utf8"), /^<!doctype html>/i);
  const dupOut = spawnSync(process.execPath, [cli, "eval", "--out", multiOut[0], "--out", multiOut[0]], {
    input: "p = box(1,1,1)\n", encoding: "utf-8",
  });
  assert.equal(dupOut.status, 2, dupOut.stderr);
  assert.match(dupOut.stderr, /given more than once/);
  const studioRender = join(tmp, "render.studio.png");
  execFileSync(process.execPath, [cli, "eval", "--scene", "--size", "48", "--spp", "1", "--render", studioRender], {
    input: makerCode, encoding: "utf-8",
  });
  assert.deepEqual(pngSize(readFileSync(studioRender)), [48, 37]);

  // CLI --unit flag and unit-labeled SVG blueprints
  const mmSvg = join(tmp, "mm.svg");
  const mmOut = execFileSync(
    process.execPath,
    [cli, "eval", "--strict", "--unit", "mm", "--draw", mmSvg],
    { input: "p = box(100, 50, 20)\n", encoding: "utf-8" }
  );
  assert.ok(mmOut.includes("unit=mm"), mmOut);
  const mmSvgText = readFileSync(mmSvg, "utf-8");
  assert.ok(mmSvgText.includes("100.000 mm") && mmSvgText.includes("mm^3"), "SVG labels reflect --unit mm");

  // Multi-part CLI --scene parity (.glb/.obj/.3mf/.stl/.step + --render --view iso + --draw) and single-part NOTE
  const multiCode = `
    base = box(3, 3, 0.4, z0=0) | mat("wood", color=(0.25, 0.16, 0.10))
    steam = sphere(0.5, at=(0, 0, 1.2)) | mat("steam", color=(1, 1, 1), alpha=0.3, double_sided=true)
  `;
  const noSceneGlb = join(tmp, "no-scene.glb");
  const noSceneRun = await new Promise((resolve, reject) => {
    const child = spawn(process.execPath, [cli, "eval", "--out", noSceneGlb], {
      stdio: ["pipe", "pipe", "pipe"],
    });
    let out = "";
    let err = "";
    child.stdout.on("data", (d) => (out += d.toString()));
    child.stderr.on("data", (d) => (err += d.toString()));
    child.on("error", reject);
    child.on("close", (code) => resolve({ code, out, err }));
    child.stdin.write(multiCode);
    child.stdin.end();
  });
  assert.equal(noSceneRun.code, 0, noSceneRun.err);
  assert.ok(noSceneRun.err.includes("--scene"), `expected --scene hint on stderr, got: ${noSceneRun.err}`);

  const multiSceneObj = join(tmp, "multi-scene.obj");
  const multiSceneGlb = join(tmp, "multi-scene.glb");
  const multiScene3mf = join(tmp, "multi-scene.3mf");
  const multiSceneStl = join(tmp, "multi-scene.stl");
  const multiSceneStep = join(tmp, "multi-scene.step");
  const multiSceneIsoPng = join(tmp, "multi-scene-iso.png");
  const multiSceneSvg = join(tmp, "multi-scene.svg");
  execFileSync(
    process.execPath,
    [cli, "eval", "--scene", "--out", multiSceneObj, "--render", multiSceneIsoPng, "--view", "iso", "--draw", multiSceneSvg],
    { input: multiCode, encoding: "utf-8" }
  );
  const sceneObjText = readFileSync(multiSceneObj, "utf-8");
  assert.ok(sceneObjText.includes("o base") && sceneObjText.includes("o steam"), "CLI --scene .obj exports all parts");
  assert.ok(statSync(multiSceneIsoPng).size > 500 && statSync(multiSceneSvg).size > 500);

  // OBJ up axis (upstream #801): load(yup=true) stands a Y-up .obj on Z, obj_up("y") writes it back Y-up
  const tallYup = join(tmp, "tall_yup.obj");
  writeFileSync(
    tallYup,
    "v -0.5 0 -0.5\nv 0.5 0 -0.5\nv 0.5 0 0.5\nv -0.5 0 0.5\nv -0.5 3 -0.5\nv 0.5 3 -0.5\nv 0.5 3 0.5\nv -0.5 3 0.5\n" +
      "f 1 2 3 4\nf 5 8 7 6\nf 1 5 6 2\nf 2 6 7 3\nf 3 7 8 4\nf 4 8 5 1\n"
  );
  const yupOut = join(tmp, "tall_again.obj");
  const yupRun = execFileSync(process.execPath, [cli, "eval", "--out", yupOut], {
    input: `obj_up("y")\na = load("${tallYup}") | move(5, 0, 0)\np = load("${tallYup}", yup=true)\n`,
    encoding: "utf-8",
  });
  assert.ok(yupRun.includes("size=[1.00,3.00,1.00]"), `default OBJ load stays Z-up: ${yupRun}`);
  assert.ok(yupRun.includes("size=[1.00,1.00,3.00]"), `load(yup=true) stands the OBJ on Z: ${yupRun}`);
  assert.ok(!yupRun.includes("WARN"), yupRun);
  const yupText = readFileSync(yupOut, "utf-8");
  assert.equal(yupText.split("\n")[1], "# up: Y", "obj_up(\"y\") names the axis");
  const objVerts = (t) => t.split("\n").filter((l) => l.startsWith("v ")).sort();
  assert.deepEqual(objVerts(yupText), objVerts(readFileSync(tallYup, "utf-8")), "Y-up round trip keeps the file's vertices");
  const cubeStl = join(tmp, "cube-yup.stl");
  execFileSync(process.execPath, [cli, "eval", "--out", cubeStl], { input: "p = box(1, 1, 1)\n", encoding: "utf-8" });
  const stlYupRun = execFileSync(process.execPath, [cli, "eval"], {
    input: `p = load("${cubeStl}", yup=true)\n`,
    encoding: "utf-8",
  });
  assert.ok(stlYupRun.includes("yup= has no effect on STL"), `yup= on .stl warns: ${stlYupRun}`);
  for (const p of [multiSceneGlb, multiScene3mf, multiSceneStl, multiSceneStep]) {
    execFileSync(process.execPath, [cli, "eval", "--scene", "--out", p], {
      input: multiCode,
      encoding: "utf-8",
    });
    assert.ok(statSync(p).size > 200, `CLI --scene export empty: ${p}`);
  }
  for (const scene of [false, true]) {
    const direct = join(tmp, scene ? "direct-scene.png" : "direct-part.png");
    const rendered = join(tmp, scene ? "rendered-scene.png" : "rendered-part.png");
    const flags = scene ? ["--scene"] : [];
    execFileSync(process.execPath, [
      cli, "eval", ...flags, "--out", direct, "--render", rendered, "--size", "128", "--view", "iso",
    ], { input: multiCode, encoding: "utf-8" });
    const image = readFileSync(direct);
    assert.equal(image.readUInt32BE(16), 128);
    assert.deepEqual(image, readFileSync(rendered));
  }
  assert.deepEqual(sceneNodeNames(multiSceneGlb), ["base", "steam"]);
  const helpText = execFileSync(process.execPath, [cli, "--help"], { encoding: "utf-8" });
  assert.ok(helpText.includes("KEY OPTIONS:") && helpText.includes("--scene"), "CLI --help explains --scene");

  // Unknown CLI flags exit with status 2 (usage error)
  let badFlagCode = 0;
  try {
    execFileSync(process.execPath, [cli, "eval", "--bogus-flag"], { input: "p = box(1,1,1)\n", stdio: "pipe" });
  } catch (err) {
    badFlagCode = err.status;
  }
  assert.equal(badFlagCode, 2, "unknown flag must exit with code 2");

  // An absent option value must not consume the next option.
  const missingOutPath = spawnSync(process.execPath, [cli, "eval", "--out", "--json"], boxInput);
  assert.equal(missingOutPath.status, 2, missingOutPath.stderr);
  assert.match(missingOutPath.stderr, /--out requires output path/);
  const oversized = spawnSync(process.execPath, [cli, "eval", "--size", "4294967296"], boxInput);
  assert.equal(oversized.status, 2, oversized.stderr);
  const dashScript = join(tmp, "-part.sculpt");
  writeFileSync(dashScript, boxInput.input);
  const dashInput = spawnSync(process.execPath, [cli, "eval", "--json", "--", "-part.sculpt"], {
    cwd: tmp,
    encoding: "utf-8",
  });
  assert.equal(dashInput.status, 0, dashInput.stderr);
  assert.equal(JSON.parse(dashInput.stdout).ok, true);

  // An invalid unit is discovered after stdin has been read and the WASM session opened.
  const invalidUnit = spawnSync(process.execPath, [cli, "eval", "--json", "--unit", "invalid", "-"], {
    input: "a = box(1,1,1)\n", encoding: "utf-8",
  });
  assert.equal(invalidUnit.status, 2, invalidUnit.stderr);
  assert.match(invalidUnit.stderr, /^ERR: .*invalid/m);
  assert.equal(invalidUnit.stdout, "", "usage errors are diagnostics on stderr even with --json");

  // Input I/O failures are operational errors, just like export I/O failures.
  const missingScript = join(tmp, "missing.sculpt");
  for (const command of ["eval", "lint"]) {
    const missingJson = spawnSync(process.execPath, [cli, command, "--json", missingScript], {
      encoding: "utf-8",
    });
    assert.equal(missingJson.status, 1, missingJson.stderr);
    assert.equal(missingJson.stderr, "");
    const failure = JSON.parse(missingJson.stdout);
    assert.equal(failure.ok, false);
    assert.match(failure.error, /ENOENT.*missing\.sculpt/u);
  }
  const missingText = spawnSync(process.execPath, [cli, "eval", missingScript], {
    encoding: "utf-8",
  });
  assert.equal(missingText.status, 1);
  assert.equal(missingText.stdout, "");
  assert.match(missingText.stderr, /^ERR: ENOENT.*missing\.sculpt/mu);

  // Issue #306: docs/agent-setup.md smoke test (including features(flange)) works on WASM CLI
  const setupSmoke = spawnSync(process.execPath, [cli, "eval", "--strict", "-"], {
    input: [
      "flange = box(4, 2, 0.4)",
      '  | mat("steel", color=(0.55, 0.68, 0.85), metallic=0.9, roughness=0.25)',
      "  | cut(cyl(0.5, 1))",
      "  | cut(cyl(0.25, 1), at=[(-1.4,-0.5,0), (-1.4,0.5,0), (1.4,-0.5,0), (1.4,0.5,0)])",
      "section(flange, 0.0)",
      "features(flange)",
      "",
    ].join("\n"),
    encoding: "utf-8",
  });
  assert.equal(setupSmoke.status, 0, setupSmoke.stderr);
  assert.ok(
    setupSmoke.stdout.includes("WT=ok") &&
      setupSmoke.stdout.includes("g=5") &&
      setupSmoke.stdout.includes("loops=6") &&
      setupSmoke.stdout.includes("planes(6):") &&
      setupSmoke.stdout.includes("cylinders(5):"),
    setupSmoke.stdout
  );

  // Issue #84: strict invariant violation exits with status 3 (while syntax error exits 1)
  let strictFailCode = 0;
  try {
    execFileSync(process.execPath, [cli, "eval", "--strict", "-"], { input: "a = revolve([(0.2, 0), (1, 0), (0.2, 1), (1, 1)])\n", stdio: "pipe" });
  } catch (err) {
    strictFailCode = err.status;
  }
  assert.equal(strictFailCode, 3, "strict invariant violation must exit with code 3");

  // Without --scene only the last part is written; --json readers get that in `warnings`, not only on stderr.
  const lastPartJson = spawnSync(process.execPath, [cli, "eval", "--json", "--out", join(tmp, "last-part.glb"), "-"], {
    input: "a = box(1,1,1)\nb = box(1,1,1, at=(3,0,0))\n", encoding: "utf-8",
  });
  assert.equal(lastPartJson.status, 0, lastPartJson.stderr);
  assert.ok(JSON.parse(lastPartJson.stdout).warnings.some((w) => w.includes("only the last part")), lastPartJson.stdout);
  const sceneJson = spawnSync(process.execPath, [cli, "eval", "--json", "--scene", "--out", join(tmp, "scene.glb"), "-"], {
    input: "a = box(1,1,1)\nb = box(1,1,1, at=(3,0,0))\n", encoding: "utf-8",
  });
  assert.deepEqual(JSON.parse(sceneJson.stdout).warnings, [], sceneJson.stdout);

  const strictJson = spawnSync(process.execPath, [cli, "eval", "--strict", "--json", "-"], {
    input: "a = revolve([(0.2, 0), (1, 0), (0.2, 1), (1, 1)])\n", encoding: "utf-8",
  });
  assert.equal(strictJson.status, 3, strictJson.stderr);
  const strictError = JSON.parse(strictJson.stdout);
  assert.equal(strictError.ok, false);
  assert.match(strictError.error, /invariant violation/);

  let syntaxErrCode = 0;
  try {
    execFileSync(process.execPath, [cli, "eval", "--strict", "-"], { input: "a = box(1,\n", stdio: "pipe" });
  } catch (err) {
    syntaxErrCode = err.status;
  }
  assert.equal(syntaxErrCode, 1, "syntax error must exit with code 1");

  // pow's last bit can differ between native and WASM, so rand rejects such a value instead of moving
  // the part: 2^1.5 is not whole, and 3^33.2 is whole on both targets but a different number and beyond 2^32.
  // crates/codesculpt-lang/tests/expression_maths.rs pins the same text on native.
  for (const expr of ["pow(2,1.5)", "pow(3,33.2)"]) {
    let randErr = "";
    try {
      execFileSync(process.execPath, [cli, "eval", "--strict", "-"], {
        input: `_p = box(0.05,0.05,0.05)\ninst(_p, at=[(rand(${expr}),0,0)], name="sample")\n`,
        stdio: "pipe",
      });
    } catch (err) {
      randErr = String(err.stderr);
    }
    assert.equal(
      randErr.trim(),
      "ERR: line 2: rand(): i must be a whole number from -2^32 to 2^32, such as a loop index or a literal seed",
      `rand(${expr}) must fail the same way on every target`
    );
  }

  // --render always writes PNG and --draw always writes SVG: a path with another extension exits 2 and writes nothing
  for (const [args, msg, file] of [
    [["eval", "--render", join(tmp, "shot.jpg")], "--render expects a .png path", "shot.jpg"],
    [["eval", "--draw", join(tmp, "sheet.png")], "--draw expects a .svg path", "sheet.png"],
    [["render", "--out", join(tmp, "r.jpg")], "--out expects a .png path", "r.jpg"],
    [["draw", "--out", join(tmp, "d.png")], "--out expects a .svg path", "d.png"],
  ]) {
    let code = 0;
    let stderr = "";
    try {
      execFileSync(process.execPath, [cli, ...args, "-"], { input: "a = box(1, 1, 1)\n", stdio: "pipe" });
    } catch (err) {
      code = err.status;
      stderr = String(err.stderr);
    }
    assert.equal(code, 2, `${args.join(" ")} must exit with code 2`);
    assert.ok(stderr.includes(msg), `${args.join(" ")}: ${stderr}`);
    assert.throws(() => statSync(join(tmp, file)), `${args.join(" ")} must not write ${file}`);
  }

  // A .pdf drawing path writes the blueprint as one A4 PDF page (part, --scene, draw --out)
  for (const [args, file] of [
    [["eval", "--draw", join(tmp, "sheet.pdf")], "sheet.pdf"],
    [["eval", "--scene", "--draw", join(tmp, "all.PDF")], "all.PDF"],
    [["draw", "--out", join(tmp, "d.pdf")], "d.pdf"],
    [["eval", "--out", join(tmp, "o.pdf")], "o.pdf"],
  ]) {
    execFileSync(process.execPath, [cli, ...args, "-"], { input: "a = box(1, 1, 1)\nb = cyl(0.5, 2) | move(3, 0, 0)\n", stdio: "pipe" });
    const pdf = readFileSync(join(tmp, file));
    const text = pdf.toString("latin1");
    assert.ok(text.startsWith("%PDF-1.4") && text.endsWith("%%EOF\n"), `${args.join(" ")}: a PDF file`);
    assert.equal(text.match(/\/Type \/Page /g)?.length, 1, `${args.join(" ")}: one page`);
    assert.ok(text.includes("/Producer (CodeSculpt)"), `${args.join(" ")}: producer`);
  }
  // the WASM PDF is the native one: same title (the part's name) and the same bytes for the same part
  assert.ok(readFileSync(join(tmp, "sheet.pdf")).toString("latin1").includes("/Title (b)"));
  assert.ok(readFileSync(join(tmp, "all.PDF")).toString("latin1").includes("/Title (codesculpt_scene)"));

  // Seeded noise, scatter and deform("noise") give the same bits as native: the values below are
  // pinned in crates/codesculpt-lang/tests/geom_port.rs too.
  const noiseRun = spawnSync(process.execPath, [cli, "eval", "--strict", "--json", "-"], {
    input: [
      "assert noise(0.3, 1.7, 2.2, seed=5) == 0.3565228684440046",
      "pts = scatter(box(10, 10, 2), 3, seed=42)",
      "assert pts[2][0] == -0.9995314680206118 and pts[2][1] == 2.785752141482342",
      'r = icosphere(2, subdiv=3) | deform("noise", amount=0.2, scale=1.2, seed=3)',
      "",
    ].join("\n"),
    encoding: "utf-8",
  });
  assert.equal(noiseRun.status, 0, noiseRun.stdout + noiseRun.stderr);
  assert.equal(JSON.parse(noiseRun.stdout).parts.r.volume, 33.161276484084134, "deform noise volume as native");

  // Issue #58: --scene renders & draws all named parts, and --view selects single-angle camera
  const twoPartCode = "a = box(1, 1, 1)\nb = sphere(0.5) | move(3, 0, 0)\n";
  const singlePng = join(tmp, "single.png");
  const singleSvg = join(tmp, "single.svg");
  const scenePng = join(tmp, "scene.png");
  const sceneIsoPng = join(tmp, "scene-iso.png");
  const sceneSvg = join(tmp, "scene.svg");
  execFileSync(
    process.execPath,
    [cli, "eval", "--strict", "--render", singlePng, "--draw", singleSvg],
    { input: twoPartCode, encoding: "utf-8" }
  );
  execFileSync(
    process.execPath,
    [cli, "eval", "--strict", "--scene", "--render", scenePng, "--draw", sceneSvg],
    { input: twoPartCode, encoding: "utf-8" }
  );
  execFileSync(
    process.execPath,
    [cli, "render", "--scene", "--size", "256", "--view", "iso", "--out", sceneIsoPng],
    { input: twoPartCode, encoding: "utf-8" }
  );
  const singleSvgText = readFileSync(singleSvg, "utf-8");
  const sceneSvgText = readFileSync(sceneSvg, "utf-8");
  assert.ok(singleSvgText.includes("1.000 m"), "single-part SVG should span only sphere (1.000 m)");
  assert.ok(sceneSvgText.includes("4.000 m"), "scene SVG must span both box and shifted sphere (4.000 m)");
  const singlePngBytes = readFileSync(singlePng);
  const scenePngBytes = readFileSync(scenePng);
  const sceneIsoBytes = readFileSync(sceneIsoPng);
  assert.ok(!singlePngBytes.equals(scenePngBytes), "--scene --render PNG must differ from single-part PNG");
  assert.equal(sceneIsoBytes[0], 0x89);
  assert.equal(sceneIsoBytes[1], 0x50);
  const topViewBytes = await renderPng(twoPartCode, 128, { scene: true, view: "top", strict: true });
  assert.equal(topViewBytes[0], 0x89);
  assert.equal(topViewBytes[1], 0x50);

  // The WASM engine reads no files itself: the CLI hands it the files a script names (trace,
  // outline, heightmap, displace texture, text3d font=, load), from the script's folder.
  const assetDir = join(tmp, "assets", "sub");
  writeAssetFixtures(assetDir);
  writeFileSync(join(assetDir, "all.sculpt"), ASSET_SCRIPT);
  const assetRun = spawnSync(process.execPath, [cli, "eval", "--json", join("assets", "sub", "all.sculpt")], {
    cwd: tmp,
    encoding: "utf-8",
  });
  assert.equal(assetRun.status, 0, assetRun.stdout + assetRun.stderr);
  checkAssetParts(JSON.parse(assetRun.stdout).parts, "CLI script file");
  assert.equal(assetRun.stderr, "", "assets found next to the script need no note");
  // stdin scripts read from the current directory
  const stdinAssets = spawnSync(process.execPath, [cli, "eval", "--json", "-"], { cwd: assetDir, input: ASSET_SCRIPT, encoding: "utf-8" });
  assert.equal(stdinAssets.status, 0, stdinAssets.stdout + stdinAssets.stderr);
  checkAssetParts(JSON.parse(stdinAssets.stdout).parts, "CLI stdin");
  // a script written for the old cwd-relative lookup still runs, with the native CLI's note
  writeFileSync(join(assetDir, "old.sculpt"), 'units("mm")\nl = load("assets/sub/tet.stl")\n');
  const oldAssets = spawnSync(process.execPath, [cli, "eval", join("assets", "sub", "old.sculpt")], { cwd: tmp, encoding: "utf-8" });
  assert.equal(oldAssets.status, 0, oldAssets.stderr);
  assert.match(oldAssets.stderr, /NOTE: asset paths were resolved from the current directory/);
  // a missing file says where it was looked for; --no-fs reads nothing, as native
  writeFileSync(join(assetDir, "missing.sculpt"), 't = trace("nope.png", 0, 1, width=5)\n');
  const missingAsset = spawnSync(process.execPath, [cli, "eval", join(assetDir, "missing.sculpt")], { encoding: "utf-8" });
  assert.equal(missingAsset.status, 1);
  assert.ok(missingAsset.stderr.includes(`cannot read 'nope.png': no such file in '${assetDir}'`), missingAsset.stderr);
  const noFsAssets = spawnSync(process.execPath, [cli, "eval", "--no-fs", join(assetDir, "all.sculpt")], { encoding: "utf-8" });
  assert.equal(noFsAssets.status, 1);
  assert.match(noFsAssets.stderr, /filesystem import disabled in sandboxed mode; upload 'blob.png'/);
  // a path held in a variable is not read: the error says to quote it in the call
  const varAsset = spawnSync(process.execPath, [cli, "eval", "-"], { cwd: assetDir, input: 'p = "blob.png"\nt = trace(p, 0, 1, width=5)\n', encoding: "utf-8" });
  assert.equal(varAsset.status, 1);
  assert.match(varAsset.stderr, /cannot read 'blob.png': the npm build reads a file only when the call names it as a quoted path/);
  // load_scene / load_solid files are read too; a call in a `#` comment is not (upstream #794)
  const sceneDir = join(tmp, "scene-assets");
  mkdirSync(sceneDir, { recursive: true });
  execFileSync(process.execPath, [cli, "eval", "--unit", "mm", "--scene", "--out", join(sceneDir, "two.glb"), "-"], {
    input: "a = box(10, 10, 10)\nb = cyl(4, 12) | move(30, 0, 0)\n",
  });
  const sceneScript = 'units("mm")\n# g = load("ghost.stl")\ns = load_scene("two.glb")\nk = load_solid("two.glb") | move(0, 40, 0)\n';
  assert.deepEqual([...findLocalAssets(sceneScript)], [["two.glb", "load_scene"]], "load_scene/load_solid found, comments skipped");
  writeFileSync(join(sceneDir, "scene.sculpt"), sceneScript);
  const sceneRun = spawnSync(process.execPath, [cli, "eval", "--json", join(sceneDir, "scene.sculpt")], { encoding: "utf-8" });
  assert.equal(sceneRun.status, 0, sceneRun.stdout + sceneRun.stderr);
  const sceneParts = JSON.parse(sceneRun.stdout).parts;
  assert.deepEqual(Object.keys(sceneParts).sort(), ["a", "b", "k"], "load_scene parts a, b and load_solid k");
  assert.ok(Math.abs(sceneParts.k.volume - (sceneParts.a.volume + sceneParts.b.volume)) < 1e-3, sceneRun.stdout);
  // a file over the asset cap is refused from its size alone (a sparse file: nothing is read)
  const bigStl = join(sceneDir, "big.stl");
  writeFileSync(bigStl, "");
  truncateSync(bigStl, MAX_ASSET_BYTES + 1);
  const bigRun = spawnSync(process.execPath, [cli, "eval", "-"], { cwd: sceneDir, input: 'b = load("big.stl")\n', encoding: "utf-8" });
  assert.equal(bigRun.status, 1, bigRun.stderr);
  assert.match(bigRun.stderr, /cannot read 'big\.stl': .*big\.stl' is larger than \d+ MiB/);

  // `codesculpt inspect FILE`: invariants and features of a mesh file, as the native CLI prints them (upstream #794)
  const inspectRun = (...a) => spawnSync(process.execPath, [cli, "inspect", ...a], { encoding: "utf-8" });
  const partStl = join(sceneDir, "part.stl");
  execFileSync(process.execPath, [cli, "eval", "--unit", "mm", "--out", partStl, "-"], {
    input: "p = box(40, 20, 6) | cut(cyl(3, 10, segs=48))\n",
  });
  const inspText = inspectRun("--unit", "mm", partStl);
  assert.equal(inspText.status, 0, inspText.stderr);
  assert.match(inspText.stdout, /^OK \[\d+\.\d\dms\]\n- part: V=\d+ F=208 WT=ok NM=0 B=0 g=1 vol=4630\.838 /);
  assert.match(inspText.stdout, /\nfeatures\(part\): size=\[40\.000,20\.000,6\.000\]/);
  assert.match(inspText.stdout, /bore axis=\+z r=3\.000 d=6\.000/);
  const inspJson = JSON.parse(inspectRun("--json", "-u", "mm", partStl).stdout);
  assert.equal(inspJson.ok, true);
  assert.equal(inspJson.part, "part");
  assert.equal(inspJson.unit, "mm");
  assert.equal(inspJson.invariants.watertight, true);
  assert.equal(inspJson.invariants.genus, 1);
  assert.equal(inspJson.features.cylinders.length, 1);
  assert.ok(inspJson.elapsed_ms > 0 && inspJson.text.startsWith(`OK [${inspJson.elapsed_ms.toFixed(2)}ms]\n`), inspJson.text);
  // a multi-node .glb: one line per node, `parts` in JSON; .glb carries metres, read here in cm
  const glbJson = JSON.parse(inspectRun("--json", "--unit", "cm", join(sceneDir, "two.glb")).stdout);
  assert.deepEqual(glbJson.parts.map((p) => p.name), ["a", "b"]);
  assert.deepEqual(glbJson.features.size.map((v) => Math.round(v * 1000) / 1000), [3.9, 1, 1.2]);
  assert.match(glbJson.text, /\n {2}- a: V=8 F=12 WT=ok/);
  // usage errors exit 2, file errors exit 1 (JSON on stdout with --json), --help prints the usage
  for (const [args, msg] of [
    [[], "'codesculpt inspect' requires a mesh file"],
    [["--bogus", partStl], "unknown flag '--bogus' for 'codesculpt inspect'"],
    [["--unit", "furlong", partStl], "unknown unit 'furlong'"],
    [[partStl, partStl], "unexpected extra argument"],
  ]) {
    const r = inspectRun(...args);
    assert.equal(r.status, 2, `${args.join(" ")}: ${r.stderr}`);
    assert.ok(r.stderr.includes(msg), r.stderr);
  }
  const inspMissing = inspectRun(join(sceneDir, "nope.stl"));
  assert.equal(inspMissing.status, 1);
  assert.match(inspMissing.stderr, /^ERR: cannot read '.*nope\.stl': no such file/);
  const inspMissingJson = inspectRun("--json", join(sceneDir, "nope.stl"));
  assert.equal(inspMissingJson.status, 1);
  assert.equal(JSON.parse(inspMissingJson.stdout).ok, false);
  const inspBig = inspectRun(bigStl);
  assert.equal(inspBig.status, 1);
  assert.match(inspBig.stderr, /big\.stl' is larger than \d+ MiB/);
  const inspHelp = inspectRun("--help");
  assert.equal(inspHelp.status, 0);
  assert.ok(inspHelp.stdout.includes("codesculpt inspect [--unit m|cm|mm|um|in|ft] [--yup|--no-yup] [--json] [--full] FILE"));
  assert.ok(execFileSync(process.execPath, [cli, "--help"], { encoding: "utf-8" }).includes("codesculpt inspect [--unit"));
  // the same through the library: session.insertAsset + session.inspectAsset
  const inspSession = (await loadCodeSculpt()).createSession();
  inspSession.setUnit("mm");
  inspSession.insertAsset("part.stl", readFileSync(partStl));
  assert.equal(inspSession.inspectAsset("part.stl", { full: true }).invariants.faces, inspJson.invariants.faces);
  inspSession.free();
  // the same report as the native CLI, apart from the time (numbers to 1e-9: libm may differ in the last bit)
  if (existsSync(nativeWeldCli)) {
    const same = (a, b, at) => {
      if (typeof a === "number" && typeof b === "number") {
        assert.ok(Math.abs(a - b) <= 1e-9 * Math.max(1, Math.abs(a)), `${at}: native ${a}, WASM ${b}`);
      } else if (a !== null && typeof a === "object") {
        assert.deepEqual(Object.keys(b ?? {}), Object.keys(a), at);
        for (const k of Object.keys(a)) same(a[k], b[k], `${at}.${k}`);
      } else {
        assert.equal(b, a, at);
      }
    };
    for (const args of [["--unit", "mm", partStl], ["--unit", "cm", join(sceneDir, "two.glb")]]) {
      const native = JSON.parse(execFileSync(nativeWeldCli, ["inspect", "--json", ...args], { encoding: "utf8" }));
      const wasm = JSON.parse(inspectRun("--json", ...args).stdout);
      for (const r of [native, wasm]) {
        delete r.elapsed_ms;
        r.text = r.text.replace(/^OK \[[\d.]+ms\]/, "OK");
      }
      same(native, wasm, `inspect ${args.join(" ")}`);
    }
  }
  // `codesculpt convert IN OUT`, the interchange formats and `.gltf` input, as the native CLI
  const convDir = join(tmp, "convert");
  mkdirSync(join(convDir, "model", "bin"), { recursive: true });
  const convRun = (...a) => spawnSync(process.execPath, [cli, "convert", ...a], { encoding: "utf-8" });
  const kitScript = join(convDir, "kit.sculpt");
  writeFileSync(
    kitScript,
    'units("mm")\nbase = box(40, 30, 8) | mat("red", color=(0.9, 0.1, 0.1))\n' +
      'lid = box(20, 20, 10, at=(60, 0, 0)) | mat("blue", color=(0.1, 0.2, 0.9)) | smooth(40)\ngroup("kit", ["base", "lid"])\n'
  );
  const newFormats = ["ply", "off", "amf", "x3d", "dae", "usda", "usdz"];
  const kitOuts = newFormats.map((e) => join(convDir, `kit.${e}`));
  const kitGlb = join(convDir, "kit.glb");
  const kitStl = join(convDir, "kit.stl");
  const kitEval = spawnSync(
    process.execPath,
    [cli, "eval", "--scene", ...[...kitOuts, kitGlb, kitStl].flatMap((o) => ["--out", o]), kitScript],
    { encoding: "utf-8" }
  );
  assert.equal(kitEval.status, 0, kitEval.stderr);
  assert.ok(readFileSync(join(convDir, "kit.usda"), "utf-8").includes('def Xform "kit"'));
  assert.ok(readFileSync(join(convDir, "kit.amf"), "utf-8").startsWith('<?xml version="1.0" encoding="UTF-8"?>\n<amf unit="millimeter"'));
  const kitUsdz = readFileSync(join(convDir, "kit.usdz"));
  assert.equal(kitUsdz.toString("latin1", 30, 30 + kitUsdz.readUInt16LE(26)), "scene.usda");
  const inchOff = join(convDir, "kit_in.off");
  const inchRun = convRun(kitStl, inchOff, "--from", "in", "--to", "mm");
  assert.equal(inchRun.status, 0, inchRun.stderr);
  assert.ok(inchRun.stdout.startsWith(`OK convert '${kitStl}' -> '${inchOff}' (in -> mm, 1 part)\n- kit: V=16 F=24 WT=ok`), inchRun.stdout);
  const inchInv = JSON.parse(inspectRun("--json", "--unit", "mm", inchOff).stdout).invariants;
  assert.ok(Math.abs(inchInv.volume / 13600 - 25.4 ** 3) < 1e-6, String(inchInv.volume));
  const sceneConv = convRun(kitGlb, join(convDir, "kit_m.dae"), "--scene", "--to", "m");
  assert.equal(sceneConv.status, 0, sceneConv.stderr);
  assert.match(sceneConv.stdout, /\(m, 2 parts\)/);
  // an existing file is kept without --force; a .3mf CodeSculpt did not write, even with it
  const keepFile = convRun(kitStl, inchOff);
  assert.equal(keepFile.status, 1);
  assert.match(keepFile.stderr, /^ERR: '.*kit_in\.off' exists; pass --force to replace it/);
  assert.equal(convRun(kitStl, inchOff, "--force").status, 0);
  const foreignConv = join(convDir, "foreign.3mf");
  const foreignBytes = 'PK..3D/3dmodel.model..<metadata name="Application">SomeTool</metadata>';
  writeFileSync(foreignConv, foreignBytes);
  const foreignRun = spawnSync(process.execPath, [cli, "convert", kitStl, foreignConv, "--force"], {
    encoding: "utf-8",
    env: { ...process.env, CODESCULPT_OVERWRITE_SLICER_3MF: "" },
  });
  assert.equal(foreignRun.status, 1, foreignRun.stderr);
  assert.match(foreignRun.stderr, /was not written by CodeSculpt; it will not be overwritten/);
  assert.equal(readFileSync(foreignConv, "latin1"), foreignBytes);
  for (const [args, msg] of [
    [[kitStl], "takes an input file and an output file"],
    [[kitStl, "x.png"], "cannot write '.png'"],
    [[kitStl, "y.ply", "--from", "yd"], "unknown unit 'yd'"],
    [[kitStl, "y.ply", "--bogus"], "unknown flag '--bogus'"],
  ]) {
    const r = convRun(...args);
    assert.equal(r.status, 2, `${args.join(" ")}: ${r.stderr}`);
    assert.ok(r.stderr.includes(msg) && r.stderr.includes("Usage: codesculpt convert IN."), r.stderr);
  }
  assert.ok(convRun("--help").stdout.includes("codesculpt convert IN.(glb|gltf|3mf|obj|stl|ply|off) OUT."));
  // a .gltf with its buffer in a folder below it, and one reaching outside its folder (refused)
  const cubeBin = Buffer.alloc(168);
  for (let i = 0; i < 8; i++) for (let a = 0; a < 3; a++) cubeBin.writeFloatLE((i >> a) & 1 ? 0.01 : 0, (i * 3 + a) * 4);
  [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]]
    .flatMap((q) => [q[0], q[1], q[2], q[0], q[2], q[3]])
    .forEach((v, k) => cubeBin.writeUInt16LE(v, 96 + 2 * k));
  const cubeGltf = (uri) =>
    JSON.stringify({
      asset: { version: "2.0" },
      scene: 0,
      scenes: [{ nodes: [0] }],
      nodes: [{ mesh: 0, name: "cube" }],
      meshes: [{ primitives: [{ attributes: { POSITION: 0 }, indices: 1 }] }],
      buffers: [{ byteLength: 168, uri }],
      bufferViews: [{ buffer: 0, byteOffset: 0, byteLength: 96 }, { buffer: 0, byteOffset: 96, byteLength: 72 }],
      accessors: [
        { bufferView: 0, componentType: 5126, count: 8, type: "VEC3", min: [0, 0, 0], max: [0.01, 0.01, 0.01] },
        { bufferView: 1, componentType: 5123, count: 36, type: "SCALAR" },
      ],
    });
  writeFileSync(join(convDir, "model", "cube.gltf"), cubeGltf("bin/cube%20data.bin"));
  writeFileSync(join(convDir, "model", "bin", "cube data.bin"), cubeBin);
  writeFileSync(join(convDir, "model", "inline.gltf"), cubeGltf(`data:application/octet-stream;base64,${cubeBin.toString("base64")}`));
  for (const g of ["cube.gltf", "inline.gltf"]) {
    const inv = JSON.parse(inspectRun("--json", "--unit", "mm", join(convDir, "model", g)).stdout).invariants;
    assert.ok(inv.watertight && Math.abs(inv.volume - 1000) < 1e-3, `${g}: ${JSON.stringify(inv)}`);
  }
  const gltfLoad = spawnSync(process.execPath, [cli, "eval", "-"], { cwd: convDir, input: 'units("mm")\nc = load("model/cube.gltf")\n', encoding: "utf-8" });
  assert.equal(gltfLoad.status, 0, gltfLoad.stderr);
  assert.match(gltfLoad.stdout, /vol=1000\.000/);
  writeFileSync(join(convDir, "secret.bin"), cubeBin);
  writeFileSync(join(convDir, "model", "escape.gltf"), cubeGltf("../secret.bin"));
  const escape = inspectRun(join(convDir, "model", "escape.gltf"));
  assert.equal(escape.status, 1);
  assert.match(escape.stderr, /leaves the \.gltf's folder/);
  // the library: session.convertAsset
  const convSession = (await loadCodeSculpt()).createSession();
  convSession.insertAsset("kit.stl", readFileSync(kitStl));
  const converted = convSession.convertAsset("kit.stl", "kit.ply", { from: "cm", to: "mm" });
  assert.equal(converted.report.format, "ply");
  assert.equal(converted.report.unit, "mm");
  assert.equal(Buffer.from(converted.bytes).toString("latin1", 0, 4), "ply\n");
  assert.throws(() => convSession.convertAsset("kit.stl", "again.ply"), /new session/);
  convSession.free();
  // byte for byte the files of the native CLI
  if (existsSync(nativeWeldCli)) {
    const nativeDir = join(convDir, "native");
    mkdirSync(nativeDir, { recursive: true });
    const nativeOuts = newFormats.map((e) => join(nativeDir, `kit.${e}`));
    execFileSync(nativeWeldCli, ["eval", "--scene", ...nativeOuts.flatMap((o) => ["--out", o]), kitScript]);
    newFormats.forEach((e, i) => assert.ok(readFileSync(nativeOuts[i]).equals(readFileSync(kitOuts[i])), `native/WASM eval --out .${e}`));
    for (const [input, out, ...flags] of [
      [kitStl, "c.ply", "--from", "in", "--to", "mm"],
      [kitGlb, "c.usdz", "--scene", "--to", "m"],
      [kitGlb, "c.dae", "--scene"],
      [kitGlb, "c.x3d"],
      [kitGlb, "c.amf", "--scene", "--from", "in"],
      [join(convDir, "model", "cube.gltf"), "c.off"],
      [kitStl, "c.bambu.3mf"],
    ]) {
      const [w, n] = [join(convDir, `wasm-${out}`), join(nativeDir, out)];
      const wr = convRun(input, w, ...flags);
      const nr = spawnSync(nativeWeldCli, ["convert", input, n, ...flags], { encoding: "utf-8" });
      assert.equal(wr.status, 0, wr.stderr);
      assert.equal(nr.status, 0, nr.stderr);
      assert.equal(wr.stdout.replaceAll(w, n), nr.stdout, `native/WASM convert ${out} report`);
      assert.ok(readFileSync(w).equals(readFileSync(n)), `native/WASM convert ${out} bytes`);
    }
  }
  // Never overwrite a slicer-saved .3mf (same rule and wording as the native overwrite_guard).
  const guardDir = join(tmp, "guard");
  mkdirSync(guardDir, { recursive: true });
  const slicer3mf = join(guardDir, "slicer.3mf");
  const slicerBytes = "PK..<metadata name=\"Application\">CodeSculpt</metadata>..Metadata/project_settings.config";
  writeFileSync(slicer3mf, slicerBytes);
  const foreign3mf = join(guardDir, "foreign.bambu.3mf");
  writeFileSync(foreign3mf, "PK..3D/3dmodel.model..<metadata name=\"Application\">SomeTool</metadata>");
  const toSlicer = spawnSync(process.execPath, [cli, "eval", "--out", slicer3mf, "-"], boxInput);
  assert.equal(toSlicer.status, 1, toSlicer.stderr);
  assert.match(toSlicer.stderr, /was saved by a slicer .*will not overwrite it/);
  assert.equal(readFileSync(slicer3mf, "latin1"), slicerBytes, "a slicer-saved .3mf must be left untouched");
  const toForeign = spawnSync(process.execPath, [cli, "eval", "--out", foreign3mf, "-"], boxInput);
  assert.equal(toForeign.status, 1, toForeign.stderr);
  assert.match(toForeign.stderr, /was not written by CodeSculpt; it will not be overwritten/);
  const own3mf = join(guardDir, "own.3mf");
  for (let i = 0; i < 2; i++) {
    const r = spawnSync(process.execPath, [cli, "eval", "--out", own3mf, "-"], boxInput);
    assert.equal(r.status, 0, `own .3mf export ${i}: ${r.stderr}`);
  }
  const forced = spawnSync(process.execPath, [cli, "eval", "--out", foreign3mf, "-"], {
    ...boxInput,
    env: { ...process.env, CODESCULPT_OVERWRITE_SLICER_3MF: "1" },
  });
  assert.equal(forced.status, 0, forced.stderr);
  const mcpGuard = spawnSync(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs")], {
    input:
      [
        { jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "eval", arguments: { code: "p = box(1,1,1)" } } },
        { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "export", arguments: { path: slicer3mf } } },
      ]
        .map((r) => JSON.stringify(r))
        .join("\n") + "\n",
    encoding: "utf-8",
  });
  const mcpGuardText = mcpGuard.stdout.trim().split("\n").map((l) => JSON.parse(l)).find((r) => r.id === 2)?.result?.content?.[0]?.text ?? "";
  assert.match(mcpGuardText, /ERR: export .*was saved by a slicer/, mcpGuardText);
  assert.equal(readFileSync(slicer3mf, "latin1"), slicerBytes, "MCP export must leave a slicer-saved .3mf untouched");
  // A scene of only instances exports all of them, so no "only the last part" note.
  const instOnly = spawnSync(process.execPath, [cli, "eval", "--out", join(guardDir, "rocks.glb"), "-"], {
    input: "_r = box(1,1,1)\nrocks = inst(_r, at=[(0,0,0), (3,0,0)])\n",
    encoding: "utf-8",
  });
  assert.equal(instOnly.status, 0, instOnly.stderr);
  assert.ok(!instOnly.stderr.includes("only the last part"), instOnly.stderr);
  // --set NAME=VALUE (as native) and .html of a script with param(): a customizer page with this package's engine
  const tagScript = 'units("mm")\nw = param("width", 60, min=40, max=120, label="Width")\nb = box(w, 20, 5)\n';
  const tagHtml = join(guardDir, "tag.html");
  const setRun = spawnSync(process.execPath, [cli, "eval", "--json", "--set", "width=80", "--set", "widht=1", "--out", tagHtml, "-"], {
    input: tagScript,
    encoding: "utf-8",
  });
  assert.equal(setRun.status, 0, setRun.stderr);
  const setObs = JSON.parse(setRun.stdout);
  assert.deepEqual(setObs.parts.b.size, [80, 20, 5]);
  assert.equal(setObs.params[0].value, 80);
  assert.ok(setObs.warnings.some((w) => w.includes("param 'widht' is not in this script (did you mean 'width'?)")), setRun.stdout);
  const tagPage = readFileSync(tagHtml, "utf-8");
  assert.ok(tagPage.includes('id="cs-custom"') && tagPage.includes('id="cs-engine"') && tagPage.includes('"file":"model"'));
  for (const bad of [["--set", "width"], ["--set", "2x=1"], ["--set", "width=1", "--set", "width=2"], ["--dialect", "compact", "--set", "width=1"]]) {
    const r = spawnSync(process.execPath, [cli, "eval", ...bad, "-"], { input: tagScript, encoding: "utf-8" });
    assert.equal(r.status, 2, `${bad.join(" ")}: ${r.stderr}`);
    assert.match(r.stderr, /--set/);
  }
  console.log("PASS 3/5: CLI bin/codesculpt.mjs (eval --strict, --unit mm, --scene, --view, exit codes, .glb/.png/.svg, local files, inspect, convert, slicer .3mf guard)");

  // 3. Test every recipe inside SKILL.md via npm WASM CLI + verify packaged docs/llms.txt links (#102, #103)
  const skillMd = readFileSync(join(ROOT, "SKILL.md"), "utf-8");
  const recipes = [...skillMd.matchAll(/```codesculpt\r?\n([\s\S]*?)\r?\n```/g)].map((m) => m[1]);
  assert.equal(recipes.length, 5, "SKILL.md has 5 recipes");
  const docsReadme = readFileSync(join(ROOT, "docs", "README.md"), "utf-8");
  assert.ok(docsReadme.includes("five smoke-tested `CodeSculpt-Pipe` recipes"), "docs/README.md recipe count matches SKILL.md");
  const pkgJson = JSON.parse(readFileSync(join(ROOT, "package.json"), "utf-8"));
  assert.ok(pkgJson.files.includes("docs/"), "package.json files must include docs/ so llms.txt links resolve");
  const llmsTxt = readFileSync(join(ROOT, "llms.txt"), "utf-8");
  const docsLinks = [...llmsTxt.matchAll(/\]\((docs\/[^)]+)\)/g)].map((m) => m[1]);
  assert.ok(docsLinks.length >= 6, "llms.txt links docs/ pages");
  for (const rel of docsLinks) {
    assert.ok(statSync(join(ROOT, rel)).isFile(), `llms.txt link target missing: ${rel}`);
  }
  for (let i = 0; i < recipes.length; i++) {
    const out = execFileSync(process.execPath, [cli, "eval", "--strict"], {
      input: recipes[i],
      encoding: "utf-8",
    });
    assert.ok(out.includes("WT=ok") && out.includes("NM=0"), `SKILL.md recipe ${i + 1} failed: ${out}`);
  }
  console.log(`PASS 4/5: SKILL.md (${recipes.length}/${recipes.length} recipes verified on WASM CLI)`);

  // 4. MCP stdio server bin/codesculpt-mcp.mjs (full native parity: fused eval+out, batch paths[], view, inspect(part), delta-first, staleness, --log)
  const mcpGlb = join(tmp, "mcp.glb");
  const mcpSceneGlb = join(tmp, "mcp-scene.glb");
  const mcpPng = join(tmp, "nested", "mcp.png");
  const mcpIsoPng = join(tmp, "mcp-iso.png");
  const mcpSvg = join(tmp, "mcp-scene.svg");
  const completedExport = join(tmp, "partial-export.glb");
  const failedExport = join(tmp, "blocked-export.glb");
  const skippedExport = join(tmp, "skipped-export.glb");
  mkdirSync(failedExport);
  const mcpLog = join(tmp, "mcp-session.jsonl");
  const requests = [
    { jsonrpc: "2.0", id: 1, method: "initialize", params: {} },
    { jsonrpc: "2.0", id: 2, method: "tools/list", params: {} },
    {
      jsonrpc: "2.0",
      id: 3,
      method: "tools/call",
      params: {
        name: "eval",
        arguments: {
          code: "p0 = box(2,2,1) | bevel(vertical, 0.2)\np1 = box(1,1,1, at=(4,0,0))\np2 = cyl(0.5, 1, at=(8,0,0))",
          strict: true,
          out: [mcpIsoPng, mcpSceneGlb, mcpSvg],
          scene: true,
          size: 128,
          view: "iso",
        },
      },
    },
    { jsonrpc: "2.0", id: 4, method: "tools/call", params: { name: "inspect", arguments: { topic: "deform" } } },
    { jsonrpc: "2.0", id: 5, method: "tools/call", params: { name: "inspect", arguments: { part: "p2" } } },
    { jsonrpc: "2.0", id: 6, method: "tools/call", params: { name: "tx", arguments: { action: "checkpoint", tag: "base" } } },
    { jsonrpc: "2.0", id: 7, method: "tools/call", params: { name: "eval", arguments: { code: "p1 = p1 | bevel(vertical, 0.1)", strict: true } } },
    { jsonrpc: "2.0", id: 8, method: "tools/call", params: { name: "export", arguments: { paths: [mcpGlb, mcpPng], size: 256, view: "front" } } },
    { jsonrpc: "2.0", id: 9, method: "tools/call", params: { name: "inspect", arguments: { lint: true } } },
    { jsonrpc: "2.0", id: 10, method: "tools/call", params: { name: "eval", arguments: { code: "clash = box(2,2,2, at=(0.5,0,0))" } } },
    { jsonrpc: "2.0", id: 11, method: "tools/call", params: { name: "eval", arguments: { code: "bad = box(1,1,1) | solidify()" } } },
    { jsonrpc: "2.0", id: 12, method: "tools/call", params: { name: "eval", arguments: { code: "extra = box(1,1,1, at=(12,0,0))", out: [join(tmp, "bad.xyz")], scene: true } } },
    { jsonrpc: "2.0", id: 13, method: "tools/call", params: { name: "eval", arguments: { code: "tiny = box(0.012,0.01,0.008)", out: [join(tmp, "tiny.glb")] } } },
    { jsonrpc: "2.0", id: 14, method: "tools/call", params: { name: "export", arguments: { paths: [completedExport, failedExport, skippedExport] } } },
  ];
  const mcpResponses = await new Promise((resolve, reject) => {
    const child = spawn(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs"), "--log", mcpLog], {
      stdio: ["pipe", "pipe", "pipe"],
    });
    let out = "";
    let err = "";
    child.stdout.on("data", (d) => (out += d.toString()));
    child.stderr.on("data", (d) => (err += d.toString()));
    child.on("error", reject);
    child.on("close", (code) => {
      if (code !== 0) return reject(new Error(`MCP exited ${code}: ${err}`));
      resolve(out.trim().split("\n").map((l) => JSON.parse(l)));
    });
    child.stdin.write(requests.map((r) => JSON.stringify(r)).join("\n") + "\n");
    child.stdin.end();
  });

  assert.equal(mcpResponses.length, requests.length);
  assert.equal(mcpResponses[1].result.tools.length, 4);
  assert.equal(mcpResponses[1].result.tools[0].inputSchema.properties.part.type, "string");
  const inspectTool = mcpResponses[1].result.tools.find((t) => t.name === "inspect");
  assert.match(mcpResponses[1].result.tools.find((t) => t.name === "export").description, /\.ply\/\.off\/\.amf\/\.x3d\/\.dae\/\.usda\/\.usdz\//);
  assert.ok(
    inspectTool.inputSchema.properties.topic.enum.includes("normals"),
    `inspect topic enum must advertise normals: ${JSON.stringify(inspectTool.inputSchema.properties.topic.enum)}`
  );
  for (let i = 2; i <= 9; i++) {
    assert.equal(
      mcpResponses[i].result.isError,
      false,
      `MCP tool call ${i} unexpectedly errored: ${JSON.stringify(mcpResponses[i])}`
    );
  }
  // Fused eval + out[] returned text + inline iso PNG (and 0 lint tokens on clean scene)
  assert.ok(mcpResponses[2].result.content[0].text.includes("WT=ok"));
  assert.ok(!mcpResponses[2].result.content[0].text.includes("lint["));
  assert.ok(mcpResponses[2].result.content[0].text.includes("scene iso preview"));
  assert.equal(mcpResponses[2].result.content.length, 2);
  assert.equal(mcpResponses[2].result.content[1].type, "image");
  assert.ok(mcpResponses[3].result.content[0].text.includes("solidify"));
  // Single-part drill-down omits p0/p1, reports sync status, and includes compiled CAD features
  const partText = mcpResponses[4].result.content[0].text;
  assert.ok(partText.includes("- p2:") && !partText.includes("- p0:") && partText.includes("sync: rev=r1"), partText);
  assert.ok(partText.includes("features(p2):") && partText.includes("boss axis=+z r=0.500") && partText.includes("wall_p01="), partText);
  // Delta-first incremental eval collapses unchanged p0, p2 and reports stale render/export
  const incText = mcpResponses[6].result.content[0].text;
  assert.ok(incText.includes("unchanged(2): p0, p2 (all WT=ok)"), incText);
  assert.ok(incText.includes("sync: rev=r2 render=r1(stale) export=r1(stale)"), incText);
  // Batched export(paths[]) auto-creates nested dirs, returns inline front PNG, and warns about single-part multi-part export
  const pngContent = mcpResponses[7].result.content;
  assert.equal(pngContent.length, 2, "PNG export must return text + inline MCP image block");
  assert.ok(pngContent[0].text.includes("NOTE: exported last part 'p1' only (parts=3); pass scene=true for all parts"), pngContent[0].text);
  assert.equal(pngContent[1].type, "image");
  assert.equal(pngContent[1].mimeType, "image/png");
  assert.deepEqual(sceneNodeNames(mcpSceneGlb), ["p0", "p1", "p2"]);
  assert.ok(Buffer.from(pngContent[1].data, "base64").subarray(0, 4).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47])));
  assert.ok(statSync(mcpGlb).size > 200 && statSync(mcpSceneGlb).size > 200 && statSync(mcpPng).size > 1000 && statSync(mcpIsoPng).size > 1000 && statSync(mcpSvg).size > 500);
  // Verify MCP inspect({ lint: true }) reports clean lint
  const lintText = mcpResponses[8].result.content[0].text;
  assert.ok(lintText.includes("OK lint: 0 findings"), lintText);
  // Verify auto-critique piggybacks onto MCP eval when an intersection is introduced
  const clashText = mcpResponses[9].result.content[0].text;
  assert.ok(clashText.includes("lint[WARN|PART_INTERSECTION]"), clashText);
  // Verify progressive-topic op error includes inline usage hint
  assert.equal(mcpResponses[10].result.isError, true);
  assert.ok(mcpResponses[10].result.content[0].text.includes("(usage: solidify(t, offset=-1.0, open_top=false))"), mcpResponses[10].result.content[0].text);
  // Verify partial eval(out=[...]) export failure preserves obs.text and reports committed revision
  assert.equal(mcpResponses[11].result.isError, true);
  const partialText = mcpResponses[11].result.content[0].text;
  assert.ok(partialText.includes("- extra:") && partialText.includes("failed after eval succeeded (scene at r"), partialText);
  assert.match(mcpResponses[12].result.content[0].text, /OK exported [^\n]+ vol=9\.60e-7/);
  const failedBatch = mcpResponses.find(({ id }) => id === 14).result;
  assert.equal(failedBatch.isError, true);
  assert.ok(statSync(completedExport).size > 200);
  assert.equal(existsSync(skippedExport), false);
  assert.ok(failedBatch.content[0].text.includes(`OK exported '${completedExport}'`), failedBatch.content[0].text);
  assert.ok(failedBatch.content[0].text.includes(`ERR: export '${failedExport}' failed`), failedBatch.content[0].text);
  // Verify JSONL session journal
  const journal = readFileSync(mcpLog, "utf-8").trim().split("\n").map((l) => JSON.parse(l));
  assert.equal(journal.length, 12);
  assert.equal(journal[0].rec, "r1");
  assert.equal(journal[4].stale_render, true);
  assert.equal(journal[5].stale_render, false);

  // Verify DAG provenance (zero false-positive auto-lint), text3d, --scene helper note, and native parity
  const parityCode = [
    "raw = box(4, 2, 0.5)",
    "bev = raw | bevel(vertical, 0.2, segs=2)",
    "wall = box(4, 0.4, 2, z0=0)",
    "bracket = bev | add(wall)",
    'lbl = text3d("OK", height=0.8, depth=0.1) | move(6, 0, 0)',
  ].join("\n");
  const parityOut = join(tmp, "parity-scene.glb");
  const parityReqs = [
    { jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2024-11-05", capabilities: {}, clientInfo: { name: "parity", version: "1.0" } } },
    { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "eval", arguments: { code: parityCode, strict: true, out: [parityOut], scene: true } } },
    { jsonrpc: "2.0", id: 3, method: "tools/call", params: { name: "eval", arguments: { code: "clash = box(2, 2, 2, at=(0, 0, 0))", strict: true } } },
    { jsonrpc: "2.0", id: 4, method: "tools/call", params: { name: "tx", arguments: { action: "checkpoint", tag: "parity" } } },
  ];
  const runMcpServer = (cmd, argv) =>
    new Promise((resolve, reject) => {
      const child = spawn(cmd, argv, { stdio: ["pipe", "pipe", "pipe"] });
      let out = "";
      let err = "";
      child.stdout.on("data", (d) => (out += d.toString()));
      child.stderr.on("data", (d) => (err += d.toString()));
      child.on("error", reject);
      child.on("close", (code) => {
        if (code !== 0) return reject(new Error(`${cmd} exited ${code}: ${err}`));
        resolve(out.trim().split("\n").map((l) => JSON.parse(l)));
      });
      child.stdin.write(parityReqs.map((r) => JSON.stringify(r)).join("\n") + "\n");
      child.stdin.end();
    });

  const wasmParity = await runMcpServer(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs")]);
  const w1 = wasmParity[1].result.content[0].text;
  assert.ok(!w1.includes("lint["), `expected 0 auto-lint warnings on clean DAG+text3d scene, got:\n${w1}`);
  assert.ok(w1.includes("note: scene includes") && w1.includes("consumed helper"), `expected --scene helper note, got:\n${w1}`);
  const w2 = wasmParity[2].result.content[0].text;
  assert.ok(w2.includes("lint[WARN|PART_INTERSECTION]"), `expected auto-lint clash, got:\n${w2}`);
  const w3 = wasmParity[3].result.content[0].text;
  assert.match(w3, /^OK checkpoint 'parity' saved \(parts=\d+, rev=r\d+\)$/, `checkpoint text must name the revision, got:\n${w3}`);

  const nativeMcp = join(ROOT, "target", "release", "codesculpt-mcp");
  if (existsSync(nativeMcp)) {
    const nativeParity = await runMcpServer(nativeMcp, []);
    const n1 = nativeParity[1].result.content[0].text;
    const n2 = nativeParity[2].result.content[0].text;
    assert.ok(!n1.includes("lint["), `native mismatch:\n${n1}`);
    assert.ok(n1.includes("note: scene includes") && n1.includes("consumed helper"), `native missing helper note:\n${n1}`);
    assert.ok(n2.includes("lint[WARN|PART_INTERSECTION]"), `native missing clash:\n${n2}`);
    assert.equal(w3, nativeParity[3].result.content[0].text, "native/WASM tx checkpoint text");
  }
  const invalidPreview = join(tmp, "invalid-preview.png");
  const invalidPreviewGlb = join(tmp, "invalid-preview.glb");
  const renderOptionsRun = spawnSync(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs")], {
    encoding: "utf-8",
    input: [
      ["eval", { code: "base = box(1,1,1)" }],
      ["eval", { code: "extra = box(2,2,2)", view: "typo", out: [invalidPreviewGlb, invalidPreview] }],
      ["export", { size: 0x1_0000_0080, path: invalidPreview }],
      ["inspect", {}],
    ].map(([name, args], index) => JSON.stringify({
      jsonrpc: "2.0", id: index + 1, method: "tools/call", params: { name, arguments: args },
    })).join("\n") + "\n",
  });
  assert.equal(renderOptionsRun.status, 0, renderOptionsRun.stderr);
  const [, badView, badSize, afterBadView] = renderOptionsRun.stdout.trim().split("\n").map((line) => JSON.parse(line));
  assert.equal(badView.result.isError, true);
  assert.match(badView.result.content[0].text, /must name a preview angle/);
  assert.equal(badSize.result.isError, true);
  assert.match(badSize.result.content[0].text, /32-bit integer/);
  assert.doesNotMatch(afterBadView.result.content[0].text, /extra:/);
  assert.equal(existsSync(invalidPreviewGlb), false);
  assert.equal(existsSync(invalidPreview), false);

  // A wrong-typed argument is refused instead of meaning the default; null means "not given".
  const typesPng = join(tmp, "types.png");
  const typesReqs = [
    { name: "eval", arguments: { code: "a = box(1, 1, 1)\nb = sphere(0.5, at=(3, 0, 0))" } },
    { name: "export", arguments: { path: typesPng, scene: "true" } },
    { name: "export", arguments: { path: typesPng, size: "64" } },
    { name: "inspect", arguments: { lint: "true" } },
    { name: "tx", arguments: { action: "checkpoint", tag: 7 } },
    { name: "eval", arguments: { code: "r = box(4, 4, 4) | cut(box(3, 3, 3)) | add(sphere(0.5))", strict: "false" } },
    { name: "export", arguments: { path: typesPng, scene: null, size: null, view: null, part: null } },
  ].map((params, i) => ({ jsonrpc: "2.0", id: i + 1, method: "tools/call", params }));
  const runTypes = (cmd, argv) => {
    rmSync(typesPng, { force: true });
    const run = spawnSync(cmd, argv, {
      input: typesReqs.map((r) => JSON.stringify(r)).join("\n") + "\n",
      encoding: "utf-8",
    });
    return run.stdout.trim().split("\n").map((l) => JSON.parse(l).result);
  };
  const typesExpected = [
    `ERR: 'scene' must be a boolean, got "true"`,
    `ERR: 'size' must be an integer, got "64"`,
    `ERR: 'lint' must be a boolean, got "true"`,
    "ERR: 'tag' must be a string, got 7",
    `ERR: 'strict' must be a boolean, got "false"`,
  ];
  const wasmTypes = runTypes(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs")]);
  assert.deepEqual(wasmTypes.slice(1, 6).map((r) => [r.isError, r.content[0].text]), typesExpected.map((t) => [true, t]));
  assert.equal(wasmTypes[6].isError, false, wasmTypes[6].content[0].text);
  assert.ok(wasmTypes[6].content[0].text.includes("512x512"), wasmTypes[6].content[0].text);
  if (existsSync(nativeMcp)) {
    const nativeTypes = runTypes(nativeMcp, []);
    assert.deepEqual(nativeTypes.map((r) => r.content[0].text.split("\n")[0].replace(/\[[\d.]+ms\]/, "")).slice(1),
      wasmTypes.map((r) => r.content[0].text.split("\n")[0].replace(/\[[\d.]+ms\]/, "")).slice(1));
  }
  const badJournalPath = join(tmp, "journal-directory");
  mkdirSync(badJournalPath);
  const checkJournalFailure = (cmd, argv) => {
    const journalFailure = spawnSync(cmd, [...argv, "--log", badJournalPath], {
      encoding: "utf-8",
      input: [
        ["eval", { code: "part = box(1,1,1)" }],
        ["inspect", {}],
      ].map(([name, args], index) => JSON.stringify({
        jsonrpc: "2.0", id: index + 1, method: "tools/call", params: { name, arguments: args },
      })).join("\n") + "\n",
    });
    assert.equal(journalFailure.status, 0, journalFailure.stderr);
    const journalFailureResponses = journalFailure.stdout.trim().split("\n").map((line) => JSON.parse(line));
    assert.equal(journalFailureResponses.length, 2);
    assert.ok(journalFailureResponses.every((reply) => !reply.result.isError));
    const journalWarnings = journalFailure.stderr.trim().split("\n");
    assert.equal(journalWarnings.length, 1);
    assert.match(journalWarnings[0], /could not write the MCP journal/);
    assert.ok(journalWarnings[0].includes(badJournalPath));
  };
  checkJournalFailure(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs")]);
  if (existsSync(nativeMcp)) checkJournalFailure(nativeMcp, []);

  // Issue #144, #168, #171: tagless rollback, stale render preserved on PNG write error, clamped preview size text
  const mcpRegDir = join(tmp, "mcp-regressions");
  mkdirSync(mcpRegDir, { recursive: true });
  const regOldPng = join(mcpRegDir, "original.png");
  const regBlockedPng = join(mcpRegDir, "nested", "revised.png");
  mkdirSync(regBlockedPng, { recursive: true }); // directory blocks writeFile with EISDIR
  const regGlb = join(mcpRegDir, "revised.glb");
  const regClampedPng = join(mcpRegDir, "clamped.png");
  const regControlPng = join(mcpRegDir, "control.png");
  const regReqs = [
    { jsonrpc: "2.0", id: 1, method: "initialize", params: {} },
    // #168 step 1: initial eval + PNG render at r1
    { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "eval", arguments: { code: 'units("mm")\nshim = box(12, 8, 2)', out: [regOldPng] } } },
    // #168 step 2: edit at r2 with GLB ok + blocked PNG write (EISDIR)
    { jsonrpc: "2.0", id: 3, method: "tools/call", params: { name: "eval", arguments: { code: "shim = box(17, 8, 2)", out: [regGlb, regBlockedPng] } } },
    // #168 step 3: both inspect modes must report render=r1(stale) export=r2(ok)
    { jsonrpc: "2.0", id: 4, method: "tools/call", params: { name: "inspect", arguments: {} } },
    { jsonrpc: "2.0", id: 5, method: "tools/call", params: { name: "inspect", arguments: { part: "shim" } } },
    // #171: size=96 clamps to 128x128 in both text and PNG IHDR; size=192 stays 192x192
    { jsonrpc: "2.0", id: 6, method: "tools/call", params: { name: "export", arguments: { paths: [regClampedPng], scene: true, view: "top", size: 96 } } },
    { jsonrpc: "2.0", id: 7, method: "tools/call", params: { name: "export", arguments: { paths: [regControlPng], scene: true, view: "top", size: 192 } } },
    // #144: tx rollback without tag restores latest named checkpoint ("before")
    { jsonrpc: "2.0", id: 8, method: "tools/call", params: { name: "tx", arguments: { action: "checkpoint", tag: "before" } } },
    { jsonrpc: "2.0", id: 9, method: "tools/call", params: { name: "eval", arguments: { code: "extra = sphere(3)" } } },
    { jsonrpc: "2.0", id: 10, method: "tools/call", params: { name: "tx", arguments: { action: "rollback" } } },
  ];
  const regResps = await new Promise((resolve, reject) => {
    const child = spawn(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs")], {
      stdio: ["pipe", "pipe", "pipe"],
    });
    let out = "";
    let err = "";
    child.stdout.on("data", (d) => (out += d.toString()));
    child.stderr.on("data", (d) => (err += d.toString()));
    child.on("error", reject);
    child.on("close", (code) => {
      if (code !== 0) return reject(new Error(`MCP reg exited ${code}: ${err}`));
      resolve(out.trim().split("\n").map((l) => JSON.parse(l)));
    });
    child.stdin.write(regReqs.map((r) => JSON.stringify(r)).join("\n") + "\n");
    child.stdin.end();
  });
  assert.equal(regResps[1].result.isError, false, JSON.stringify(regResps[1]));
  assert.equal(regResps[2].result.isError, true, "blocked PNG write must error");
  assert.ok(readFileSync(regGlb).subarray(0, 4).equals(Buffer.from("glTF")), "GLB persisted before PNG failure");
  assert.ok(
    regResps[3].result.content[0].text.includes("sync: rev=r2 render=r1(stale) export=r2(ok)"),
    regResps[3].result.content[0].text
  );
  assert.ok(
    regResps[4].result.content[0].text.includes("sync: rev=r2 render=r1(stale) export=r2(ok)"),
    regResps[4].result.content[0].text
  );
  const clampedPngBuf = readFileSync(regClampedPng);
  assert.equal(clampedPngBuf.readUInt32BE(16), 128);
  assert.equal(clampedPngBuf.readUInt32BE(20), 128);
  assert.ok(
    regResps[5].result.content[0].text.includes("OK rendered 128x128 scene top preview"),
    regResps[5].result.content[0].text
  );
  const controlPngBuf = readFileSync(regControlPng);
  assert.equal(controlPngBuf.readUInt32BE(16), 192);
  assert.equal(controlPngBuf.readUInt32BE(20), 192);
  assert.ok(
    regResps[6].result.content[0].text.includes("OK rendered 192x192 scene top preview"),
    regResps[6].result.content[0].text
  );
  assert.equal(regResps[9].result.isError, false, JSON.stringify(regResps[9]));
  assert.ok(
    regResps[9].result.content[0].text.includes("OK rolled back to 'before'") &&
      regResps[9].result.content[0].text.includes("parts=1"),
    regResps[9].result.content[0].text
  );
  // An argument the tool does not declare is refused with the valid names, as on native.
  const argCam = join(tmp, "unknown-arg-cam.png");
  const argRequests = [
    { jsonrpc: "2.0", id: 1, method: "initialize", params: {} },
    { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "eval", arguments: { code: "b = box(1,1,1)" } } },
    { jsonrpc: "2.0", id: 3, method: "tools/call", params: { name: "export", arguments: { path: argCam, scene: true, camera: { eye: [3, -4, 2] } } } },
    { jsonrpc: "2.0", id: 4, method: "tools/call", params: { name: "eval", arguments: { code: "c = box(1,1,1)", stirct: false } } },
    { jsonrpc: "2.0", id: 5, method: "tools/call", params: { name: "inspect", arguments: { lnit: true } } },
    { jsonrpc: "2.0", id: 6, method: "tools/call", params: { name: "tx", arguments: { action: "checkpoint", name: "v1" } } },
    { jsonrpc: "2.0", id: 7, method: "tools/call", params: { name: "inspect", arguments: {} } },
  ];
  const runArgMcp = (command, args) =>
    new Promise((resolve, reject) => {
      const child = spawn(command, args, { stdio: ["pipe", "pipe", "pipe"] });
      let out = "";
      child.stdout.on("data", (d) => (out += d.toString()));
      child.on("error", reject);
      child.on("close", () => resolve(out.trim().split("\n").map((l) => JSON.parse(l))));
      child.stdin.write(argRequests.map((r) => JSON.stringify(r)).join("\n") + "\n");
      child.stdin.end();
    });
  const argResps = await runArgMcp(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs")]);
  const argTexts = argResps.slice(2, 6).map((r) => [r.result.isError, r.result.content[0].text]);
  assert.deepEqual(argTexts, [
    [true, "ERR: export: unknown argument 'camera' (valid: part, path, paths, scene, size, view)"],
    [true, "ERR: eval: unknown argument 'stirct' (valid: code, out, params, part, scene, size, strict, view)"],
    [true, "ERR: inspect: unknown argument 'lnit' (valid: lint, part, topic)"],
    [true, "ERR: tx: unknown argument 'name' (valid: action, tag)"],
  ]);
  assert.ok(!existsSync(argCam), "a refused export must not write");
  // eval params (same checks and WARNs as native); eval out .html of a script with param() is a customizer page, inside --root only
  const mcpPage = join(tmp, "mcp-plate.html");
  const outsidePage = join(dirname(tmp), `codesculpt-outside-${process.pid}.html`);
  const paramCode = 'units("mm")\nw = param("w", 20, min=10, max=40)\nb = box(w, 10, 2)';
  const paramRun = spawnSync(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs"), "--root", tmp], {
    input: [
      { name: "eval", arguments: { code: paramCode, params: { w: 99 }, out: [mcpPage] } },
      { name: "eval", arguments: { code: paramCode, params: [1] } },
      { name: "eval", arguments: { code: paramCode, params: { w: "wide" } } },
      { name: "eval", arguments: { code: paramCode, out: [outsidePage] } },
    ].map((params, i) => JSON.stringify({ jsonrpc: "2.0", id: i + 1, method: "tools/call", params })).join("\n") + "\n",
    encoding: "utf-8",
  });
  const paramTexts = paramRun.stdout.trim().split("\n").map((l) => JSON.parse(l).result.content[0].text);
  assert.match(paramTexts[0], /param w=99 clamped to 40/);
  assert.match(paramTexts[0], /OK exported customizer '.*mcp-plate\.html' \(\d+ bytes, params: w\)/);
  const mcpPageText = readFileSync(mcpPage, "utf-8");
  assert.ok(mcpPageText.includes('id="cs-custom"') && mcpPageText.includes('"file":"mcp-plate"'));
  assert.match(paramTexts[1], /ERR: params must be an object of name: value, got \[1\]/);
  assert.match(paramTexts[2], /"wide" is not a number/);
  assert.match(paramTexts[3], /outside the allowed --root/);
  assert.ok(!existsSync(outsidePage), "a customizer page outside --root must not be written");
  assert.ok(argResps[6].result.content[0].text.includes("parts=1"), argResps[6].result.content[0].text);
  if (existsSync(nativeMcp)) {
    const nativeArgResps = await runArgMcp(nativeMcp, []);
    // The native eval also takes print= and strict_expect= (the print check and strict expect() are native only).
    const nativeTexts = argTexts.map(([err, text]) => [
      err,
      text.replace("params, part, scene", "params, part, print, scene").replace("strict, view)", "strict, strict_expect, view)"),
    ]);
    assert.deepEqual(
      nativeArgResps.slice(2, 6).map((r) => [r.result.isError, r.result.content[0].text]),
      nativeTexts
    );
  }

  const conflictPath = join(tmp, "conflicting-target.glb");
  const selectionRun = spawnSync(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs")], {
    encoding: "utf-8",
    input: [
      ["eval", { code: "base = box(1,1,1)" }],
      ["eval", { code: "extra = box(2,2,2)", part: "base", scene: true, out: [conflictPath] }],
      ["export", { part: "base", scene: true, path: conflictPath }],
      ["inspect", {}],
    ].map(([name, arguments_], index) => JSON.stringify({
      jsonrpc: "2.0", id: index + 1, method: "tools/call", params: { name, arguments: arguments_ },
    })).join("\n") + "\n",
  });
  assert.equal(selectionRun.status, 0, selectionRun.stderr);
  const [, rejectedEval, rejectedExport, afterRejectedEval] = selectionRun.stdout.trim().split("\n").map((line) => JSON.parse(line));
  for (const rejected of [rejectedEval, rejectedExport]) {
    assert.equal(rejected.result.isError, true);
    assert.match(rejected.result.content[0].text, /Choose 'part' or 'scene=true'/);
  }
  assert.equal(existsSync(conflictPath), false);
  assert.doesNotMatch(afterRejectedEval.result.content[0].text, /extra:/);
  console.log("PASS 5/5: MCP stdio server bin/codesculpt-mcp.mjs (fused eval+out, auto-lint, DAG provenance, inline hints, batch paths[], view, inspect(part+features), delta-first, staleness, --log, native parity, #144/#168/#171)");

  // 6. Opt-in --root confinement: refuse writes/loads outside the root (all-or-nothing), follow symlinks (including dangling)
  const rootDir = join(tmp, "root");
  const outsideDir = join(tmp, "outside");
  mkdirSync(rootDir, { recursive: true });
  mkdirSync(outsideDir, { recursive: true });
  symlinkSync(outsideDir, join(rootDir, "link"));
  symlinkSync(join(outsideDir, "dangling-target.stl"), join(rootDir, "dangling.stl"));
  const rootReqs = [
    { jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "eval", arguments: { code: "r = box(1,1,1)", out: [join(rootDir, "in.stl"), join(outsideDir, "out.stl")] } } },
    { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "export", arguments: { path: join(rootDir, "link", "via-link.stl") } } },
    { jsonrpc: "2.0", id: 3, method: "tools/call", params: { name: "export", arguments: { path: join(rootDir, "..", "outside", "dotdot.stl") } } },
    { jsonrpc: "2.0", id: 4, method: "tools/call", params: { name: "eval", arguments: { code: `l = load("${join(outsideDir, "t.obj")}")` } } },
    { jsonrpc: "2.0", id: 5, method: "tools/call", params: { name: "export", arguments: { path: join(rootDir, "dangling.stl") } } },
    { jsonrpc: "2.0", id: 6, method: "tools/call", params: { name: "export", arguments: { paths: [join(rootDir, "nested", "ok.glb")] } } },
  ];
  const rootResponses = await new Promise((resolve, reject) => {
    const child = spawn(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs"), "--root", rootDir], {
      stdio: ["pipe", "pipe", "pipe"],
    });
    let out = "";
    let err = "";
    child.stdout.on("data", (d) => (out += d.toString()));
    child.stderr.on("data", (d) => (err += d.toString()));
    child.on("error", reject);
    child.on("close", (code) => {
      if (code !== 0) return reject(new Error(`MCP --root exited ${code}: ${err}`));
      resolve(out.trim().split("\n").map((l) => JSON.parse(l)));
    });
    child.stdin.write(rootReqs.map((r) => JSON.stringify(r)).join("\n") + "\n");
    child.stdin.end();
  });
  for (const i of [0, 1, 2, 3, 4]) {
    assert.equal(rootResponses[i].result.isError, true, rootResponses[i].result.content[0].text);
    assert.ok(rootResponses[i].result.content[0].text.includes("outside the allowed --root"), rootResponses[i].result.content[0].text);
  }
  assert.equal(existsSync(join(rootDir, "in.stl")), false, "mixed in/out request must write nothing");
  assert.equal(existsSync(join(outsideDir, "via-link.stl")), false);
  assert.equal(existsSync(join(outsideDir, "dangling-target.stl")), false);
  assert.equal(rootResponses[5].result.isError, true); // scene empty after refused eval, but path accepted
  assert.ok(rootResponses[5].result.content[0].text.includes("no parts"), rootResponses[5].result.content[0].text);
  // A .blend goes where the root check said it would: root/deep links to root/x/y/z, so
  // root/deep/../../newdir is root/x/newdir on disk, not tmp/newdir as read on paper.
  // A stand-in Blender writes the file named in save_as_mainfile.
  mkdirSync(join(rootDir, "x", "y", "z"), { recursive: true });
  symlinkSync(join(rootDir, "x", "y", "z"), join(rootDir, "deep"));
  const fakeBlender = join(tmp, "fake-blender.cjs");
  writeFileSync(
    fakeBlender,
    "#!/usr/bin/env node\nconst m = process.argv.at(-1).match(/save_as_mainfile\\(filepath=(\".*\")\\)/);\nrequire(\"fs\").writeFileSync(JSON.parse(m[1]), \"BLEND\");\n",
    { mode: 0o755 }
  );
  const fakeBrokenBlender = join(__dirname, "fixtures", "blender-python-error.sh");
  const failedBlend = join(rootDir, "failed.blend");
  const failedBlendRun = spawnSync(process.execPath, [join(ROOT, "bin", "codesculpt.mjs"), "eval", "--json", "--out", failedBlend], {
    input: "p = box(1,1,1)\n",
    env: { ...process.env, BLENDER_BIN: fakeBrokenBlender },
    encoding: "utf-8",
  });
  assert.equal(failedBlendRun.status, 1, failedBlendRun.stdout);
  assert.match(JSON.parse(failedBlendRun.stdout).error, /Simulated Blender Python exception/);
  assert.equal(existsSync(failedBlend), false);
  const blendReqs = [
    { jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "eval", arguments: { code: "r = box(1,1,1)" } } },
    { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "export", arguments: { path: rootDir + "/deep/../../newdir/b.blend" } } },
    // root/link/.. is tmp on disk, though it reads as root on paper.
    { jsonrpc: "2.0", id: 3, method: "tools/call", params: { name: "export", arguments: { path: rootDir + "/link/../escape.stl" } } },
  ];
  const blendRun = spawnSync(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs"), "--root", rootDir], {
    input: blendReqs.map((r) => JSON.stringify(r)).join("\n") + "\n",
    env: { ...process.env, BLENDER_BIN: fakeBlender },
    encoding: "utf-8",
  });
  const [, blendResp, escapeResp] = blendRun.stdout.trim().split("\n").map((l) => JSON.parse(l));
  const blendText = blendResp.result.content[0].text;
  const escapeText = escapeResp.result.content[0].text;
  assert.ok(escapeText.includes("outside the allowed --root"), escapeText);
  assert.equal(existsSync(join(tmp, "escape.stl")), false, escapeText);
  assert.equal(existsSync(join(tmp, "newdir")), false, `.blend export left the root: ${blendText}`);
  assert.ok(existsSync(join(rootDir, "x", "newdir", "b.blend")), blendText);
  // Started from a folder outside the root, as an MCP client does, a relative path lands in the
  // root (the same as native); the journal stays where --log asked for it.
  const relReqs = [
    { jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "eval", arguments: { code: "b = box(1,1,1)", out: ["rel.glb"] } } },
    { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "export", arguments: { paths: ["rel-parts/b.stl"] } } },
    { jsonrpc: "2.0", id: 3, method: "tools/call", params: { name: "eval", arguments: { code: 'c = load("rel.glb")' } } },
    { jsonrpc: "2.0", id: 4, method: "tools/call", params: { name: "export", arguments: { path: "../rel-escape.glb" } } },
  ];
  const relRun = spawnSync(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs"), "--root", rootDir, "--log", "rel.jsonl"], {
    cwd: outsideDir,
    input: relReqs.map((r) => JSON.stringify(r)).join("\n") + "\n",
    encoding: "utf-8",
    env: { ...process.env, CODESCULPT_MCP_ROOT: "", CODESCULPT_MCP_LOG: "" },
  });
  const relResps = relRun.stdout.trim().split("\n").map((l) => JSON.parse(l));
  for (const i of [0, 1, 2]) {
    assert.equal(relResps[i].result.isError, false, relResps[i].result.content[0].text);
  }
  assert.ok(relResps[3].result.content[0].text.includes("outside the allowed --root"), relResps[3].result.content[0].text);
  assert.ok(existsSync(join(rootDir, "rel.glb")) && existsSync(join(rootDir, "rel-parts", "b.stl")));
  assert.equal(existsSync(join(outsideDir, "rel.glb")), false);
  assert.equal(existsSync(join(tmp, "rel-escape.glb")), false);
  assert.ok(existsSync(join(outsideDir, "rel.jsonl")), "the journal must stay in the launch folder");
  assert.equal(existsSync(join(rootDir, "rel.jsonl")), false);
  // Files the code names (trace, outline, heightmap, displace, text3d font=, load) are read
  // from the root, and the same --root rules refuse one outside it: '..', or a symlink out.
  writeAssetFixtures(rootDir);
  writeFileSync(join(tmp, "outside.png"), readFileSync(join(rootDir, "blob.png")));
  writeFileSync(join(outsideDir, "out.png"), readFileSync(join(rootDir, "blob.png")));
  const assetReqs = [
    ["eval", { code: ASSET_SCRIPT }],
    ["eval", { code: 'x = trace("../outside.png", 0, 1, width=5)' }],
    ["eval", { code: 'x = trace(path="link/out.png", z0=0, z1=1, width=5)' }],
    ["eval", { code: `x = text3d("H", height=10, depth=1, font="${join(outsideDir, "out.png")}")` }],
    ["eval", { code: 'x = heightmap("nope.png", width=5)' }],
    ["inspect", {}],
  ];
  const assetMcp = spawnSync(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs"), "--root", rootDir], {
    cwd: outsideDir,
    input: assetReqs.map(([name, args], i) => JSON.stringify({
      jsonrpc: "2.0", id: i + 1, method: "tools/call", params: { name, arguments: args },
    })).join("\n") + "\n",
    encoding: "utf-8",
    env: { ...process.env, CODESCULPT_MCP_ROOT: "", CODESCULPT_MCP_LOG: "" },
  });
  const assetResps = assetMcp.stdout.trim().split("\n").map((l) => JSON.parse(l).result);
  const assetText = (i) => assetResps[i].content[0].text;
  assert.equal(assetResps[0].isError, false, assetText(0));
  // "- t: V=.. size=[20.00,20.00,2.00]" and "tags: displaced(N)" lines of the observation
  const mcpParts = {};
  let lastPart = null;
  for (const line of assetText(0).split("\n")) {
    const m = /^- (\w+): .*size=\[([^\]]+)\]/.exec(line);
    if (m) mcpParts[(lastPart = m[1])] = { size: m[2].split(",").map(Number), tags: {} };
    const tag = /displaced\((\d+)\)/.exec(line);
    if (tag && lastPart) mcpParts[lastPart].tags.displaced = Number(tag[1]);
  }
  checkAssetParts(mcpParts, "MCP --root");
  for (const i of [1, 2, 3]) {
    assert.equal(assetResps[i].isError, true, assetText(i));
    assert.ok(assetText(i).includes("outside the allowed --root"), assetText(i));
  }
  assert.ok(assetText(1).includes("trace() path '../outside.png'"), assetText(1));
  assert.equal(assetResps[4].isError, true);
  assert.ok(assetText(4).includes("cannot read 'nope.png': no such file"), assetText(4));
  assert.doesNotMatch(assetText(5), /- x:/, "a refused file must not make a part");
  // mat(maps=) texture sets and mat(map=): files load from inside the root; a set folder outside is refused
  for (const dir of [join(rootDir, "tex"), join(tmp, "tex")]) {
    mkdirSync(dir, { recursive: true });
    for (const n of ["wood_color.png", "wood_rough.png", "woodtree.png"]) {
      writeFileSync(join(dir, n), readFileSync(join(rootDir, "blob.png")));
    }
  }
  const texReqs = [
    ["eval", { code: 'b = box(20, 20, 4) | mat("w", maps="tex/wood")' }],
    ["eval", { code: 'c = box(20, 20, 4) | mat("w", maps="../tex/wood")' }],
    ["eval", { code: 'd = box(20, 20, 4) | mat("w", map="tex/wood_color.png", rough_map="tex/wood_rough.png")' }],
  ];
  const texMcp = spawnSync(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs"), "--root", rootDir], {
    cwd: outsideDir,
    input: texReqs.map(([name, args], i) => JSON.stringify({
      jsonrpc: "2.0", id: i + 1, method: "tools/call", params: { name, arguments: args },
    })).join("\n") + "\n",
    encoding: "utf-8",
    env: { ...process.env, CODESCULPT_MCP_ROOT: "", CODESCULPT_MCP_LOG: "" },
  });
  const texResps = texMcp.stdout.trim().split("\n").map((l) => JSON.parse(l).result);
  const texText = (i) => texResps[i].content[0].text;
  assert.equal(texResps[0].isError, false, texText(0));
  assert.match(texText(0), /map wood_color\.png .*rough wood_rough\.png/, texText(0));
  assert.doesNotMatch(texText(0), /woodtree/, "maps=\"wood\" must not pick woodtree.png");
  assert.equal(texResps[1].isError, true, texText(1));
  assert.ok(texText(1).includes("mat(maps=) folder '../tex/'") && texText(1).includes("outside the allowed --root"), texText(1));
  assert.equal(texResps[2].isError, false, texText(2));
  assert.match(texText(2), /map wood_color\.png/, texText(2));
  // a .gltf's buffer files are read inside --root only (a folder symlinked out of it is refused)
  const gltfRoot = join(rootDir, "gltfin");
  mkdirSync(gltfRoot, { recursive: true });
  writeFileSync(join(gltfRoot, "cube.bin"), cubeBin);
  writeFileSync(join(gltfRoot, "ok.gltf"), cubeGltf("cube.bin"));
  writeFileSync(join(outsideDir, "cube.bin"), cubeBin);
  symlinkSync(outsideDir, join(gltfRoot, "out"));
  writeFileSync(join(gltfRoot, "escape.gltf"), cubeGltf("out/cube.bin"));
  const gltfMcp = spawnSync(process.execPath, [join(ROOT, "bin", "codesculpt-mcp.mjs"), "--root", rootDir], {
    cwd: outsideDir,
    input: [`g = load("${join(gltfRoot, "ok.gltf")}")`, `h = load("${join(gltfRoot, "escape.gltf")}")`]
      .map((code, i) => JSON.stringify({ jsonrpc: "2.0", id: i + 1, method: "tools/call", params: { name: "eval", arguments: { code } } }))
      .join("\n") + "\n",
    encoding: "utf-8",
    env: { ...process.env, CODESCULPT_MCP_ROOT: "", CODESCULPT_MCP_LOG: "" },
  });
  const gltfResps = gltfMcp.stdout.trim().split("\n").map((l) => JSON.parse(l).result);
  assert.equal(gltfResps[0].isError, false, gltfResps[0].content[0].text);
  assert.equal(gltfResps[1].isError, true, gltfResps[1].content[0].text);
  assert.ok(gltfResps[1].content[0].text.includes("glTF buffer") && gltfResps[1].content[0].text.includes("outside the allowed --root"), gltfResps[1].content[0].text);
  console.log("PASS 6/6: MCP --root confinement (writes, symlinks, dangling symlinks, '..' after a symlink, .blend, load(), local files, texture sets, glTF buffers)");
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
