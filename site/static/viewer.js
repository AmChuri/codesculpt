// A small WebGL2 viewer for the playground, adapted from CodeSculpt's own HTML viewer
// (crates/codesculpt-core/src/viewer/template.html): same GLB reader, shading and camera.
// Colours come from the page theme (--cs-viewer-grid, --pg-edge, --pg-wire); the canvas is transparent so
// the page's studio backdrop shows through. Shading: smooth (default) or wireframe (every triangle edge
// over a faint fill that hides the lines behind it).

// ---------------------------------------------------------------- math (column-major 4x4)
const M = {
  ident() { return [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]; },
  mul(a, b) { const o = new Array(16); for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) { let s = 0; for (let k = 0; k < 4; k++) s += a[k * 4 + r] * b[c * 4 + k]; o[c * 4 + r] = s; } return o; },
  persp(fovy, asp, n, f) { const t = 1 / Math.tan(fovy / 2); return [t / asp, 0, 0, 0, 0, t, 0, 0, 0, 0, (f + n) / (n - f), -1, 0, 0, 2 * f * n / (n - f), 0]; },
  lookAt(e, c, u) {
    const z = norm(sub(e, c)), x = norm(cross(u, z)), y = cross(z, x);
    return [x[0], y[0], z[0], 0, x[1], y[1], z[1], 0, x[2], y[2], z[2], 0, -dot(x, e), -dot(y, e), -dot(z, e), 1];
  },
  trs(t, q, s) {
    const [x, y, z, w] = q || [0, 0, 0, 1], [sx, sy, sz] = s || [1, 1, 1], [tx, ty, tz] = t || [0, 0, 0];
    return [(1 - 2 * (y * y + z * z)) * sx, 2 * (x * y + z * w) * sx, 2 * (x * z - y * w) * sx, 0,
      2 * (x * y - z * w) * sy, (1 - 2 * (x * x + z * z)) * sy, 2 * (y * z + x * w) * sy, 0,
      2 * (x * z + y * w) * sz, 2 * (y * z - x * w) * sz, (1 - 2 * (x * x + y * y)) * sz, 0, tx, ty, tz, 1];
  },
  xf(m, p) { return [m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12], m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13], m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14]]; },
  xv(m, v) { return [m[0] * v[0] + m[4] * v[1] + m[8] * v[2], m[1] * v[0] + m[5] * v[1] + m[9] * v[2], m[2] * v[0] + m[6] * v[1] + m[10] * v[2]]; },
};
function sub(a, b) { return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]; }
function add(a, b) { return [a[0] + b[0], a[1] + b[1], a[2] + b[2]]; }
function scl(a, s) { return [a[0] * s, a[1] * s, a[2] * s]; }
function dot(a, b) { return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]; }
function cross(a, b) { return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]; }
function norm(a) { const l = Math.hypot(a[0], a[1], a[2]) || 1; return [a[0] / l, a[1] / l, a[2] / l]; }
function lin2srgb(c) { return c <= 0.0031308 ? c * 12.92 : 1.055 * Math.pow(c, 1 / 2.4) - 0.055; }

// ---------------------------------------------------------------- GLB reader
/** Parse a .glb into parts: [{name, prims: [{pos, nrm, col, idx, color, alpha, metal, rough}]}] (Y-up, metres). */
export function parseGLB(buf) {
  const dv = new DataView(buf);
  if (dv.getUint32(0, true) !== 0x46546c67) throw new Error("not a GLB file");
  let off = 12, json = null, bin = null;
  while (off < buf.byteLength) {
    const len = dv.getUint32(off, true), type = dv.getUint32(off + 4, true);
    if (type === 0x4e4f534a) json = JSON.parse(new TextDecoder().decode(new Uint8Array(buf, off + 8, len)));
    else if (type === 0x004e4942) bin = new Uint8Array(buf, off + 8, len);
    off += 8 + len;
  }
  const comps = { SCALAR: 1, VEC2: 2, VEC3: 3, VEC4: 4, MAT4: 16 };
  const ctor = { 5120: Int8Array, 5121: Uint8Array, 5122: Int16Array, 5123: Uint16Array, 5125: Uint32Array, 5126: Float32Array };
  const maxv = { 5120: 127, 5121: 255, 5122: 32767, 5123: 65535 };
  function acc(i) {
    const a = json.accessors[i], bv = json.bufferViews[a.bufferView], n = comps[a.type], C = ctor[a.componentType];
    const base = (bv.byteOffset || 0) + (a.byteOffset || 0), stride = bv.byteStride || n * C.BYTES_PER_ELEMENT;
    const out = new Float32Array(a.count * n), d = new DataView(bin.buffer, bin.byteOffset + base);
    for (let k = 0; k < a.count; k++) for (let j = 0; j < n; j++) {
      const o = k * stride + j * C.BYTES_PER_ELEMENT; let v;
      switch (a.componentType) {
        case 5126: v = d.getFloat32(o, true); break; case 5125: v = d.getUint32(o, true); break;
        case 5123: v = d.getUint16(o, true); break; case 5121: v = d.getUint8(o); break;
        case 5122: v = d.getInt16(o, true); break; default: v = d.getInt8(o);
      }
      if (a.normalized && maxv[a.componentType]) v = Math.max(v / maxv[a.componentType], -1);
      out[k * n + j] = v;
    }
    return { data: out, n };
  }
  const parts = new Map();
  function visit(ni, parent, label) {
    const node = json.nodes[ni];
    const world = M.mul(parent, node.matrix || M.trs(node.translation, node.rotation, node.scale));
    const name = node.name || label || ("part " + (parts.size + 1));
    if (node.mesh !== undefined) {
      for (const pr of json.meshes[node.mesh].primitives) {
        if ((pr.mode ?? 4) !== 4 || pr.attributes.POSITION === undefined) continue;
        const P = acc(pr.attributes.POSITION).data, N = pr.attributes.NORMAL !== undefined ? acc(pr.attributes.NORMAL).data : null;
        let C = null, cn = 0;
        if (pr.attributes.COLOR_0 !== undefined) { const c = acc(pr.attributes.COLOR_0); C = c.data; cn = c.n; }
        const nv = P.length / 3, idx = pr.indices !== undefined ? acc(pr.indices).data : Float32Array.from({ length: nv }, (_, i) => i);
        const pos = new Float32Array(nv * 3), nrm = new Float32Array(nv * 3), col = C ? new Float32Array(nv * 3) : null;
        for (let v = 0; v < nv; v++) {
          pos.set(M.xf(world, [P[3 * v], P[3 * v + 1], P[3 * v + 2]]), 3 * v);
          if (N) nrm.set(norm(M.xv(world, [N[3 * v], N[3 * v + 1], N[3 * v + 2]])), 3 * v);
          if (col) col.set([C[cn * v], C[cn * v + 1], C[cn * v + 2]], 3 * v);
        }
        if (!N) flatNormals(pos, idx, nrm);
        const mat = pr.material !== undefined ? json.materials[pr.material] : {};
        const pbr = mat.pbrMetallicRoughness || {};
        const bc = pbr.baseColorFactor || [0.8, 0.8, 0.8, 1];
        const entry = parts.get(name) || { name, prims: [] };
        entry.prims.push({ pos, nrm, col, idx: Uint32Array.from(idx), color: [lin2srgb(bc[0]), lin2srgb(bc[1]), lin2srgb(bc[2])], alpha: bc[3] ?? 1,
          metal: pbr.metallicFactor ?? 0, rough: pbr.roughnessFactor ?? 0.5 });
        parts.set(name, entry);
      }
    }
    for (const c of node.children || []) visit(c, world, node.name ? name : label);
  }
  const sc = json.scenes ? json.scenes[json.scene || 0] : { nodes: json.nodes.map((_, i) => i) };
  for (const ni of sc.nodes) visit(ni, M.ident(), null);
  return [...parts.values()];
}

function flatNormals(pos, idx, nrm) {
  for (let t = 0; t < idx.length; t += 3) {
    const a = idx[t] * 3, b = idx[t + 1] * 3, c = idx[t + 2] * 3;
    const n = norm(cross(sub([pos[b], pos[b + 1], pos[b + 2]], [pos[a], pos[a + 1], pos[a + 2]]), sub([pos[c], pos[c + 1], pos[c + 2]], [pos[a], pos[a + 1], pos[a + 2]])));
    for (const k of [a, b, c]) { nrm[k] += n[0]; nrm[k + 1] += n[1]; nrm[k + 2] += n[2]; }
  }
  for (let i = 0; i < nrm.length; i += 3) { const n = norm([nrm[i], nrm[i + 1], nrm[i + 2]]); nrm[i] = n[0]; nrm[i + 1] = n[1]; nrm[i + 2] = n[2]; }
}

/** Every triangle edge once (by vertex index; edges split by flat shading may appear twice). */
function triEdges(pr) {
  const seen = new Set(), out = [], nv = pr.pos.length / 3;
  for (let t = 0; t < pr.idx.length; t += 3) {
    for (let k = 0; k < 3; k++) {
      const i = pr.idx[t + k], j = pr.idx[t + (k + 1) % 3], key = i < j ? i * nv + j : j * nv + i;
      if (seen.has(key)) continue;
      seen.add(key);
      out.push(pr.pos[3 * i], pr.pos[3 * i + 1], pr.pos[3 * i + 2], pr.pos[3 * j], pr.pos[3 * j + 1], pr.pos[3 * j + 2]);
    }
  }
  return new Float32Array(out);
}

function featureEdges(pr) {
  if (pr.idx.length > 600000) return new Float32Array(0);
  const key = (i) => `${pr.pos[3 * i].toFixed(6)},${pr.pos[3 * i + 1].toFixed(6)},${pr.pos[3 * i + 2].toFixed(6)}`;
  const faceN = (t) => { const a = pr.idx[t] * 3, b = pr.idx[t + 1] * 3, c = pr.idx[t + 2] * 3; return norm(cross(sub([pr.pos[b], pr.pos[b + 1], pr.pos[b + 2]], [pr.pos[a], pr.pos[a + 1], pr.pos[a + 2]]), sub([pr.pos[c], pr.pos[c + 1], pr.pos[c + 2]], [pr.pos[a], pr.pos[a + 1], pr.pos[a + 2]]))); };
  const map = new Map(), out = [];
  for (let t = 0; t < pr.idx.length; t += 3) {
    const n = faceN(t);
    for (let k = 0; k < 3; k++) {
      const i = pr.idx[t + k], j = pr.idx[t + (k + 1) % 3], ki = key(i), kj = key(j), id = ki < kj ? ki + "|" + kj : kj + "|" + ki;
      const prev = map.get(id);
      if (prev) { if (dot(prev.n, n) < 0.866) out.push(...prev.p); map.delete(id); } else map.set(id, { n, p: [pr.pos[3 * i], pr.pos[3 * i + 1], pr.pos[3 * i + 2], pr.pos[3 * j], pr.pos[3 * j + 1], pr.pos[3 * j + 2]] });
    }
  }
  for (const v of map.values()) out.push(...v.p);
  return new Float32Array(out);
}

// ---------------------------------------------------------------- shaders (as in the HTML viewer)
const VS = `#version 300 es
in vec3 aP; in vec3 aN; in vec3 aC;
uniform mat4 uVP;
out vec3 vN; out vec3 vW; out vec3 vC;
void main(){ vW = aP; vN = aN; vC = aC; gl_Position = uVP * vec4(aP, 1.0); }`;
const FS = `#version 300 es
precision highp float;
in vec3 vN; in vec3 vW; in vec3 vC;
uniform vec3 uCol; uniform float uMetal; uniform float uRough; uniform float uUseVC; uniform vec3 uEye; uniform float uAlpha;
out vec4 o;
vec3 toLin(vec3 c){ return pow(c, vec3(2.2)); }
vec3 env(vec3 r){ float t = clamp(r.y * 0.5 + 0.5, 0.0, 1.0); return mix(vec3(0.32,0.30,0.28), vec3(1.05,1.05,1.1), smoothstep(0.35, 0.75, t)) + vec3(0.6) * pow(max(dot(r, normalize(vec3(-0.4,0.8,0.45))), 0.0), 24.0); }
void main(){
  vec3 n = normalize(vN);
  vec3 v = normalize(uEye - vW); if (dot(n, v) < 0.0) n = -n;
  vec3 base = toLin(uUseVC > 0.5 ? vC : uCol);
  vec3 L1 = normalize(vec3(-0.5, 0.9, 0.6)), L2 = normalize(vec3(0.7, 0.3, -0.5));
  float sh = mix(8.0, 180.0, pow(1.0 - uRough, 2.0));
  vec3 F0 = mix(vec3(0.04), base, uMetal);
  vec3 diff = base * (1.0 - uMetal);
  vec3 c = diff * (0.32 + 0.55 * max(dot(n, L1), 0.0) + 0.22 * max(dot(n, L2), 0.0) + 0.12 * (n.y * 0.5 + 0.5));
  for (int i = 0; i < 2; i++) { vec3 L = i == 0 ? L1 : L2; vec3 h = normalize(L + v); float s = pow(max(dot(n, h), 0.0), sh) * (sh + 8.0) / 25.0; c += F0 * s * (i == 0 ? 0.9 : 0.35) * max(dot(n, L), 0.0); }
  vec3 F = F0 + (1.0 - F0) * pow(1.0 - max(dot(n, v), 0.0), 5.0);
  c += F * env(reflect(-v, n)) * mix(0.9, 0.25, uRough) * (0.35 + 0.65 * uMetal);
  c = c / (c + vec3(0.9)) * 1.55;
  o = vec4(pow(c, vec3(1.0/2.2)), uAlpha);
}`;
const LVS = `#version 300 es
in vec3 aP; uniform mat4 uVP; void main(){ gl_Position = uVP * vec4(aP, 1.0); }`;
const LFS = `#version 300 es
precision highp float; uniform vec4 uCol; out vec4 o; void main(){ o = uCol; }`;

const VIEWS = { iso: [0.75, 0.45], front: [0, 0], right: [Math.PI / 2, 0], top: [0, Math.PI / 2 - 1e-3], bottom: [0, -Math.PI / 2 + 1e-3] };

export class Viewer {
  constructor(canvas) {
    this.canvas = canvas;
    this.gl = canvas.getContext("webgl2", { antialias: true, alpha: true, premultipliedAlpha: true });
    this.ok = !!this.gl;
    this.parts = [];
    this.st = { yaw: 0.75, pitch: 0.45, dist: 3, target: [0, 0, 0], center: [0, 0, 0], radius: 1, bb: null };
    this.grid = true; this.edges = false; this.wire = false; this.dirty = true;
    this.colors = new Map();
    if (!this.ok) return;
    const gl = this.gl;
    this.P = this._prog(VS, FS); this.PL = this._prog(LVS, LFS);
    this.U = (p, n) => gl.getUniformLocation(p, n);
    this._input();
    document.addEventListener("cs-theme", () => { this.colors.clear(); this.dirty = true; });
    const loop = () => { if (this.dirty) this.draw(); requestAnimationFrame(loop); };
    requestAnimationFrame(loop);
    if (window.ResizeObserver) new ResizeObserver(() => { this.dirty = true; }).observe(canvas);
  }

  _prog(vs, fs) {
    const gl = this.gl, p = gl.createProgram();
    for (const [t, s] of [[gl.VERTEX_SHADER, vs], [gl.FRAGMENT_SHADER, fs]]) {
      const sh = gl.createShader(t); gl.shaderSource(sh, s); gl.compileShader(sh);
      if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(sh));
      gl.attachShader(p, sh);
    }
    gl.linkProgram(p); return p;
  }

  _buf(data, attr, n) {
    const gl = this.gl, b = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, b); gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
    gl.enableVertexAttribArray(attr); gl.vertexAttribPointer(attr, n, gl.FLOAT, false, 0, 0);
    return b;
  }

  _free() {
    const gl = this.gl;
    for (const p of this.parts) for (const pr of p.prims) {
      for (const b of pr.bufs || []) gl.deleteBuffer(b);
      if (pr.vao) gl.deleteVertexArray(pr.vao);
      if (pr.lvao) gl.deleteVertexArray(pr.lvao);
      if (pr.wvao) gl.deleteVertexArray(pr.wvao);
    }
    if (this.gridVao) { gl.deleteVertexArray(this.gridVao); gl.deleteBuffer(this.gridBuf); this.gridVao = null; }
    this.parts = [];
  }

  /** Show a GLB. keepView: keep the camera (live edits of the same model). Returns {tris, parts}. */
  setGLB(arrayBuffer, { keepView = false } = {}) {
    const parts = parseGLB(arrayBuffer);
    let tris = 0;
    for (const p of parts) for (const pr of p.prims) tris += pr.idx.length / 3;
    if (!this.ok) return { tris, parts: parts.length };
    const gl = this.gl, had = this.parts.length > 0;
    this._free();
    for (const part of parts) for (const pr of part.prims) {
      pr.bufs = [];
      pr.vao = gl.createVertexArray(); gl.bindVertexArray(pr.vao);
      pr.bufs.push(this._buf(pr.pos, gl.getAttribLocation(this.P, "aP"), 3), this._buf(pr.nrm, gl.getAttribLocation(this.P, "aN"), 3));
      const ac = gl.getAttribLocation(this.P, "aC");
      if (pr.col) pr.bufs.push(this._buf(pr.col, ac, 3)); else { gl.disableVertexAttribArray(ac); gl.vertexAttrib3f(ac, 1, 1, 1); }
      const ib = gl.createBuffer(); gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ib); gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, pr.idx, gl.STATIC_DRAW);
      pr.bufs.push(ib); pr.count = pr.idx.length;
      pr.lvao = null; pr.lcount = 0; pr.wvao = null; pr.wcount = 0;
      gl.bindVertexArray(null);
    }
    this.parts = parts;
    let lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
    for (const p of parts) for (const pr of p.prims) for (let i = 0; i < pr.pos.length; i += 3) for (let k = 0; k < 3; k++) { lo[k] = Math.min(lo[k], pr.pos[i + k]); hi[k] = Math.max(hi[k], pr.pos[i + k]); }
    const st = this.st;
    st.bb = { lo, hi }; st.center = scl(add(lo, hi), 0.5); st.radius = Math.hypot(...sub(hi, lo)) / 2 || 1;
    this._grid();
    if (!keepView || !had) this.setView("iso");
    if (this.edges) this._edges();
    if (this.wire) this._wires();
    this.dirty = true;
    return { tris, parts: parts.length };
  }

  clear() { if (this.ok) { this._free(); this.st.bb = null; this.dirty = true; } }

  _edges() {
    const gl = this.gl;
    for (const p of this.parts) for (const pr of p.prims) {
      if (pr.lvao) continue;
      const e = featureEdges(pr);
      pr.lvao = gl.createVertexArray(); gl.bindVertexArray(pr.lvao);
      pr.bufs.push(this._buf(e, gl.getAttribLocation(this.PL, "aP"), 3)); pr.lcount = e.length / 3;
      gl.bindVertexArray(null);
    }
  }

  _wires() {
    const gl = this.gl;
    for (const p of this.parts) for (const pr of p.prims) {
      if (pr.wvao) continue;
      const e = triEdges(pr);
      pr.wvao = gl.createVertexArray(); gl.bindVertexArray(pr.wvao);
      pr.bufs.push(this._buf(e, gl.getAttribLocation(this.PL, "aP"), 3)); pr.wcount = e.length / 3;
      gl.bindVertexArray(null);
    }
  }

  _grid() {
    const gl = this.gl, st = this.st, { lo, hi } = st.bb, s = Math.max(hi[0] - lo[0], hi[2] - lo[2]) * 1.6 || 1;
    const step = Math.pow(10, Math.floor(Math.log10(s / 8)));
    const n = Math.ceil(s / step / 2), y = lo[1] - 1e-4 * s, v = [];
    for (let i = -n; i <= n; i++) {
      const t = i * step;
      v.push(st.center[0] + t, y, st.center[2] - n * step, st.center[0] + t, y, st.center[2] + n * step,
        st.center[0] - n * step, y, st.center[2] + t, st.center[0] + n * step, y, st.center[2] + t);
    }
    this.gridVao = gl.createVertexArray(); gl.bindVertexArray(this.gridVao);
    this.gridBuf = this._buf(new Float32Array(v), gl.getAttribLocation(this.PL, "aP"), 3);
    gl.bindVertexArray(null); this.gridCount = v.length / 3;
  }

  setView(name) { [this.st.yaw, this.st.pitch] = VIEWS[name] || VIEWS.iso; this.fit(); }
  fit() {
    // fit the bounding sphere in the narrower of the two fields of view (portrait phones)
    const st = this.st, c = this.canvas, asp = (c.clientWidth || 1) / (c.clientHeight || 1);
    const half = Math.min(Math.PI / 8, Math.atan(Math.tan(Math.PI / 8) * asp));
    st.target = st.center.slice(); st.dist = st.radius / Math.sin(half) * 1.12; this.dirty = true;
  }
  setGrid(on) { this.grid = on; this.dirty = true; }
  setEdges(on) { this.edges = on; if (on && this.ok) this._edges(); this.dirty = true; }
  /** Wireframe: every triangle edge over a faint fill (false = smooth shading). */
  setWireframe(on) { this.wire = !!on; if (this.wire && this.ok) this._wires(); this.dirty = true; }
  eye() { const st = this.st, cp = Math.cos(st.pitch); return add(st.target, scl([Math.sin(st.yaw) * cp, Math.sin(st.pitch), Math.cos(st.yaw) * cp], st.dist)); }

  _color(name, fallback) {
    if (!this.colors.has(name)) {
      const v = getComputedStyle(this.canvas).getPropertyValue(name).trim() || fallback;
      const n = v.startsWith("#") ? [1, 3, 5].map((o) => parseInt(v.substr(o, 2), 16)).concat(255) : (v.match(/[\d.]+/g) || [0, 0, 0, 1]).map(Number);
      this.colors.set(name, [n[0] / 255, n[1] / 255, n[2] / 255, v.startsWith("#") ? 1 : n[3] ?? 1]);
    }
    return this.colors.get(name);
  }

  draw() {
    this.dirty = false;
    if (!this.ok) return;
    const gl = this.gl, c = this.canvas, st = this.st;
    const dpr = Math.min(window.devicePixelRatio || 1, 2), w = Math.max(1, c.clientWidth * dpr | 0), h = Math.max(1, c.clientHeight * dpr | 0);
    if (c.width !== w || c.height !== h) { c.width = w; c.height = h; }
    gl.viewport(0, 0, w, h);
    gl.clearColor(0, 0, 0, 0); gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    if (!st.bb) return;
    const e = this.eye(), near = Math.max(st.dist - st.radius * 4, st.radius * 0.002), far = st.dist + st.radius * 6;
    const vp = M.mul(M.persp(Math.PI / 4, w / h, near, far), M.lookAt(e, st.target, [0, 1, 0]));
    gl.enable(gl.DEPTH_TEST); gl.enable(gl.BLEND); gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    const U = this.U;
    if (this.grid && this.gridVao) {
      gl.useProgram(this.PL); gl.uniformMatrix4fv(U(this.PL, "uVP"), false, vp);
      gl.uniform4fv(U(this.PL, "uCol"), this._color("--cs-viewer-grid", "rgba(90,70,40,0.28)"));
      gl.bindVertexArray(this.gridVao); gl.drawArrays(gl.LINES, 0, this.gridCount);
    }
    gl.useProgram(this.P); gl.uniformMatrix4fv(U(this.P, "uVP"), false, vp); gl.uniform3fv(U(this.P, "uEye"), e);
    gl.enable(gl.POLYGON_OFFSET_FILL); gl.polygonOffset(1, 1);
    for (const p of this.parts) for (const pr of p.prims) {
      gl.uniform3fv(U(this.P, "uCol"), pr.color); gl.uniform1f(U(this.P, "uMetal"), pr.metal); gl.uniform1f(U(this.P, "uRough"), pr.rough);
      gl.uniform1f(U(this.P, "uUseVC"), pr.col ? 1 : 0); gl.uniform1f(U(this.P, "uAlpha"), this.wire ? pr.alpha * 0.16 : pr.alpha);
      gl.bindVertexArray(pr.vao); gl.drawElements(gl.TRIANGLES, pr.count, gl.UNSIGNED_INT, 0);
    }
    gl.disable(gl.POLYGON_OFFSET_FILL);
    if (this.wire) {
      gl.useProgram(this.PL); gl.uniformMatrix4fv(U(this.PL, "uVP"), false, vp); gl.uniform4fv(U(this.PL, "uCol"), this._color("--pg-wire", "rgba(26,24,20,0.7)"));
      for (const p of this.parts) for (const pr of p.prims) if (pr.wvao) { gl.bindVertexArray(pr.wvao); gl.drawArrays(gl.LINES, 0, pr.wcount); }
    }
    if (this.edges && !this.wire) {
      gl.useProgram(this.PL); gl.uniformMatrix4fv(U(this.PL, "uVP"), false, vp); gl.uniform4fv(U(this.PL, "uCol"), this._color("--pg-edge", "rgba(26,24,20,0.8)"));
      for (const p of this.parts) for (const pr of p.prims) if (pr.lvao) { gl.bindVertexArray(pr.lvao); gl.drawArrays(gl.LINES, 0, pr.lcount); }
    }
    gl.bindVertexArray(null);
  }

  _input() {
    const c = this.canvas, st = this.st;
    let drag = null, pinch = null;
    c.addEventListener("pointerdown", (e) => { c.setPointerCapture(e.pointerId); drag = { x: e.clientX, y: e.clientY, pan: e.button === 2 || e.shiftKey }; });
    c.addEventListener("pointermove", (e) => {
      if (!drag || pinch) return;
      const dx = e.clientX - drag.x, dy = e.clientY - drag.y; drag.x = e.clientX; drag.y = e.clientY;
      if (drag.pan) {
        const f = norm(sub(st.target, this.eye())), r = norm(cross(f, [0, 1, 0])), u = cross(r, f), k = st.dist * 0.0012;
        st.target = add(st.target, add(scl(r, -dx * k), scl(u, dy * k)));
      } else { st.yaw -= dx * 0.008; st.pitch = Math.max(-1.55, Math.min(1.55, st.pitch + dy * 0.008)); }
      this.dirty = true;
    });
    const end = () => { drag = null; };
    c.addEventListener("pointerup", end); c.addEventListener("pointercancel", end);
    c.addEventListener("contextmenu", (e) => e.preventDefault());
    c.addEventListener("wheel", (e) => { e.preventDefault(); st.dist *= Math.exp(e.deltaY * 0.0012); this.dirty = true; }, { passive: false });
    const span = (t) => Math.hypot(t[0].clientX - t[1].clientX, t[0].clientY - t[1].clientY);
    c.addEventListener("touchstart", (e) => { if (e.touches.length === 2) pinch = span(e.touches); }, { passive: true });
    c.addEventListener("touchmove", (e) => { if (pinch && e.touches.length === 2) { const d = span(e.touches); st.dist *= pinch / d; pinch = d; this.dirty = true; } }, { passive: true });
    c.addEventListener("touchend", () => { pinch = null; });
    c.addEventListener("keydown", (e) => {
      const k = e.key.toLowerCase(), step = 0.12;
      if (k === "arrowleft") st.yaw += step; else if (k === "arrowright") st.yaw -= step;
      else if (k === "arrowup") st.pitch = Math.min(1.55, st.pitch + step); else if (k === "arrowdown") st.pitch = Math.max(-1.55, st.pitch - step);
      else if (k === "+" || k === "=") st.dist *= 0.9; else if (k === "-") st.dist *= 1.1;
      else if (k === "f") this.fit(); else return;
      e.preventDefault(); this.dirty = true;
    });
  }
}
