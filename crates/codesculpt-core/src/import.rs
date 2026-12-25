//! Pure-Rust, zero-external-crate 3D asset importers (`.glb`, `.obj`, `.stl`; `.3mf` in `import_3mf`;
//! `.gltf`, `.ply` and `.off` in `formats`).
//! Designed for fast, deterministic headless server item processing & CAD round-tripping.

use crate::math::{Aabb, Vec3};
use crate::mesh::{Material, PolyMesh};
use serde_json::Value;
use smallvec::SmallVec;
use std::collections::{HashMap, HashSet};
use std::path::Path;

const MAX_IMPORT_BYTES: usize = 32 * 1024 * 1024;
const MAX_IMPORT_FACES: usize = 200_000;

pub(crate) fn ensure_outward_winding_if_closed(mesh: &mut PolyMesh) {
    let inv = crate::invariants::MeshInvariants::compute(mesh);
    if inv.boundary_edges == 0 && inv.signed_volume < 0.0 {
        mesh.flip_winding();
    }
}

/// Compute a scale-adaptive quantization multiplier from mesh bounds so micro-scale (`um`) imports
/// never collapse vertices while normal/large meshes keep the `1e5` quantization grid.
pub(crate) fn weld_quant_from_aabb(bb: &Aabb) -> f64 {
    if !bb.is_valid() {
        return 1e5;
    }
    let extent = bb.size().len();
    if !extent.is_finite() || extent <= 0.0 {
        return 1e5;
    }
    let scale = extent.clamp(1e-12, 1.0);
    (1e5 / scale).min(1e12)
}

pub(crate) fn weld_key_q(v: Vec3, quant: f64) -> (i64, i64, i64) {
    (
        (v.x * quant).round() as i64,
        (v.y * quant).round() as i64,
        (v.z * quant).round() as i64,
    )
}

/// A 4,096-entry direct-mapped cache in front of an STL weld map: neighbouring triangles share
/// most corners, so most lookups hit here instead of hashing into the map (upstream #826, #827).
/// A hit returns the index the map holds for that key, so welding is unchanged.
struct StlWeldCache {
    slots: Vec<((i64, i64, i64), u32)>,
}

impl StlWeldCache {
    const LEN: usize = 4096;

    fn new() -> Self {
        Self { slots: vec![((0, 0, 0), u32::MAX); Self::LEN] }
    }

    #[inline]
    fn slot(k: (i64, i64, i64)) -> usize {
        let h = (k.0 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (k.1 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
            ^ (k.2 as u64).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((h ^ (h >> 32)) as usize) & (Self::LEN - 1)
    }

    /// The welded vertex index for `p` (key `key`), adding `p` to `mesh` the first time.
    #[inline]
    fn index(
        &mut self,
        weld: &mut HashMap<(i64, i64, i64), usize>,
        key: (i64, i64, i64),
        mesh: &mut PolyMesh,
        p: Vec3,
    ) -> usize {
        let si = Self::slot(key);
        let (cached_key, cached_idx) = self.slots[si];
        if cached_idx != u32::MAX && cached_key == key {
            return cached_idx as usize;
        }
        let idx = *weld.entry(key).or_insert_with(|| mesh.add_vert(p));
        if let Ok(i) = u32::try_from(idx) {
            if i != u32::MAX {
                self.slots[si] = (key, i);
            }
        }
        idx
    }
}

/// Blank for the ASCII STL fast path: only space and tab (other whitespace takes the
/// `split_whitespace` path).
#[inline]
fn stl_blank(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

/// Length of `kw` when `line` starts with it (ASCII case-insensitive) followed by a blank or
/// the end of the line.
#[inline]
fn stl_keyword(line: &[u8], kw: &[u8]) -> Option<usize> {
    if line.len() < kw.len() || !line[..kw.len()].eq_ignore_ascii_case(kw) {
        return None;
    }
    if line.len() == kw.len() || stl_blank(line[kw.len()]) {
        Some(kw.len())
    } else {
        None
    }
}

/// The three coordinates after `vertex`, read the way `split_whitespace` + `parse::<f64>`
/// read them. `None` when `rest` holds anything but printable ASCII, spaces and tabs, so the
/// caller falls back to the exact grammar.
fn stl_vertex_coords(rest: &[u8]) -> Option<Result<Vec3, String>> {
    if rest.iter().any(|&b| b >= 0x80 || (b < 0x20 && b != b'\t') || b == 0x7f) {
        return None;
    }
    let mut toks = rest.split(|&b| stl_blank(b)).filter(|t| !t.is_empty());
    let mut coord = |axis: &str| -> Result<f64, String> {
        let tok = toks.next().ok_or_else(|| format!("ASCII STL vertex {axis}"))?;
        // Printable ASCII only (checked above), so this is valid UTF-8.
        let text = std::str::from_utf8(tok).map_err(|e| format!("STL {axis}: {e}"))?;
        text.parse::<f64>().map_err(|e| format!("STL {axis}: {e}"))
    };
    let x = match coord("x") {
        Ok(v) => v,
        Err(e) => return Some(Err(e)),
    };
    let y = match coord("y") {
        Ok(v) => v,
        Err(e) => return Some(Err(e)),
    };
    let z = match coord("z") {
        Ok(v) => v,
        Err(e) => return Some(Err(e)),
    };
    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return Some(Err("ASCII STL contains non-finite vertex".into()));
    }
    Some(Ok(Vec3::new(x, y, z)))
}

/// Iterate Wavefront OBJ physical lines separated by `\r\n`, `\n`, or standalone `\r` (#845).
pub(crate) fn obj_lines(text: &str) -> impl Iterator<Item = &str> {
    struct ObjLines<'a>(&'a str);
    impl<'a> Iterator for ObjLines<'a> {
        type Item = &'a str;
        fn next(&mut self) -> Option<&'a str> {
            if self.0.is_empty() {
                return None;
            }
            let bytes = self.0.as_bytes();
            for (i, &b) in bytes.iter().enumerate() {
                if b == b'\n' || b == b'\r' {
                    let line = &self.0[..i];
                    let skip = if b == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                        2
                    } else {
                        1
                    };
                    self.0 = &self.0[i + skip..];
                    return Some(line);
                }
            }
            let line = self.0;
            self.0 = "";
            Some(line)
        }
    }
    ObjLines(text)
}

/// Import a Wavefront `.obj` mesh from bytes (supports `v`, `f`, `v/vt/vn`, negative indices, n-gons).
/// The file is read as Z-up unless its header says `# up: Y` (see [`read_obj_bytes_with_opts`]).
pub fn read_obj_bytes(bytes: &[u8]) -> Result<PolyMesh, String> {
    read_obj_bytes_with_opts(bytes, None)
}

/// Import a Wavefront `.obj` mesh from bytes with an optional explicit `yup` axis override.
///
/// OBJ has no axis field. `yup = Some(true)` reads a Y-up file (Blender's default OBJ export,
/// three.js, Maya) into CodeSculpt's Z-up with the same `(x, y, z) -> (x, -z, y)` turn as `.glb`;
/// `Some(false)` reads the coordinates as written. With `None`, a `# up: Y` or `# up: Z` comment
/// in the file's leading comment block (CodeSculpt writes one) decides, and a file without one is
/// read as Z-up, as before.
pub fn read_obj_bytes_with_opts(bytes: &[u8], yup: Option<bool>) -> Result<PolyMesh, String> {
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(format!("OBJ exceeds max size ({MAX_IMPORT_BYTES} bytes)"));
    }
    let text = std::str::from_utf8(bytes).map_err(|e| format!("OBJ invalid UTF-8: {e}"))?;
    let convert_yup = yup.or_else(|| obj_header_yup(text)).unwrap_or(false);
    let mut raw_verts: Vec<Vec3> = Vec::new();
    let mut raw_bb = Aabb::empty();
    let mut raw_faces: Vec<SmallVec<[usize; 4]>> = Vec::new();

    let mut lines = obj_lines(text);
    let mut continued = String::new();
    while let Some(line) = lines.next() {
        // OBJ records can span physical lines. Only copy records that actually wrap.
        let mut l = obj_line(line);
        continued.clear();
        while let Some(prefix) = l.strip_suffix('\\') {
            continued.push_str(prefix);
            continued.push(' ');
            l = obj_line(lines.next().ok_or("OBJ unfinished line continuation")?);
        }
        if !continued.is_empty() {
            continued.push_str(l);
            l = &continued;
        }
        let mut parts = l.split_whitespace();
        let Some(tag) = parts.next() else { continue };
        if tag == "v" {
            let x: f64 = parts.next().ok_or("OBJ v missing x")?.parse().map_err(|e| format!("OBJ v x: {e}"))?;
            let y: f64 = parts.next().ok_or("OBJ v missing y")?.parse().map_err(|e| format!("OBJ v y: {e}"))?;
            let z: f64 = parts.next().ok_or("OBJ v missing z")?.parse().map_err(|e| format!("OBJ v z: {e}"))?;
            if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                return Err("OBJ contains non-finite vertex coordinate".into());
            }
            // `+ 0.0` keeps a zero coordinate from turning into -0
            let p = if convert_yup { Vec3::new(x, -z + 0.0, y) } else { Vec3::new(x, y, z) };
            raw_bb.include(p);
            raw_verts.push(p);
        } else if tag == "f" {
            if raw_faces.len() >= MAX_IMPORT_FACES {
                return Err(format!("OBJ exceeds max face budget ({MAX_IMPORT_FACES})"));
            }
            let mut face_verts: SmallVec<[usize; 4]> = SmallVec::new();
            for tok in parts {
                let idx_str = tok.split('/').next().unwrap_or("");
                if idx_str.is_empty() {
                    continue;
                }
                let raw_idx: isize = idx_str.parse().map_err(|e| format!("OBJ face index '{tok}': {e}"))?;
                let vi = if raw_idx > 0 {
                    (raw_idx - 1) as usize
                } else if raw_idx < 0 {
                    let abs = raw_idx.unsigned_abs();
                    if abs > raw_verts.len() {
                        return Err(format!("OBJ negative vertex index {raw_idx} out of range"));
                    }
                    raw_verts.len() - abs
                } else {
                    return Err("OBJ vertex index 0 is invalid".into());
                };
                if vi >= raw_verts.len() {
                    return Err(format!("OBJ vertex index {raw_idx} out of range"));
                }
                face_verts.push(vi);
            }
            if face_verts.len() >= 3 {
                raw_faces.push(face_verts);
            }
        }
    }
    let quant = weld_quant_from_aabb(&raw_bb);
    let mut mesh = PolyMesh::new();
    let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(raw_verts.len());
    for raw_face in raw_faces {
        let mut face_verts: SmallVec<[usize; 4]> = SmallVec::with_capacity(raw_face.len());
        for vi in raw_face {
            let p = raw_verts[vi];
            let mapped = *weld.entry(weld_key_q(p, quant)).or_insert_with(|| mesh.add_vert(p));
            if face_verts.last().copied() != Some(mapped) {
                face_verts.push(mapped);
            }
        }
        if face_verts.len() >= 3 && face_verts.first() == face_verts.last() {
            face_verts.pop();
        }
        if face_verts.len() >= 3 {
            mesh.add_face(face_verts, 0, Some("imported"));
        }
    }
    if mesh.faces.is_empty() {
        return Err("OBJ contained no valid faces".into());
    }
    ensure_outward_winding_if_closed(&mut mesh);
    Ok(mesh)
}

fn obj_line(line: &str) -> &str {
    line.split('#').next().unwrap_or("").trim_end()
}

/// The up axis an OBJ's leading comment block declares: `# up: Y` -> `Some(true)`, `# up: Z` ->
/// `Some(false)` (case and spacing ignored), `None` when the header names no axis. Only comment
/// and blank lines before the first record are read.
fn obj_header_yup(text: &str) -> Option<bool> {
    for line in obj_lines(text) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let comment = line.strip_prefix('#')?.trim_start();
        let Some((key, value)) = comment.split_once(':') else { continue };
        if key.trim().eq_ignore_ascii_case("up") {
            match value.trim() {
                v if v.eq_ignore_ascii_case("y") => return Some(true),
                v if v.eq_ignore_ascii_case("z") => return Some(false),
                _ => {}
            }
        }
    }
    None
}

/// The format named in a warning when `yup=` is given for a file whose import ignores it:
/// `.stl`, `.3mf`, `.ply` and `.off` are Z-up by convention and a `.blend` keeps Blender's own
/// (Z-up) axes. `None` for `.glb`, `.gltf` and `.obj` (and asset keys without an extension, read
/// as `.glb`).
pub fn yup_ignored_format(path_or_key: &str) -> Option<&'static str> {
    let ext = Path::new(path_or_key).extension().and_then(|e| e.to_str())?;
    match ext.to_ascii_lowercase().as_str() {
        "stl" => Some("STL"),
        "3mf" => Some("3MF"),
        "ply" => Some("PLY"),
        "off" => Some("OFF"),
        "blend" => Some(".blend"),
        _ => None,
    }
}

/// Import a binary or ASCII `.stl` mesh from bytes with automatic vertex welding.
pub fn read_stl_bytes(bytes: &[u8]) -> Result<PolyMesh, String> {
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(format!("STL exceeds max size ({MAX_IMPORT_BYTES} bytes)"));
    }
    // Check binary STL exact length match
    if bytes.len() >= 84 {
        let n_tris = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        // A well-formed binary STL that is only too large must say so, not fall through to the
        // ASCII parser and report a misleading "neither valid binary nor UTF-8" error.
        // A header count can overflow a 32-bit byte length (wasm32): compare in 64 bits.
        let exact_binary = 84 + (n_tris as u64) * 50 == bytes.len() as u64;
        if n_tris > MAX_IMPORT_FACES && exact_binary {
            return Err(format!("STL exceeds max face budget ({MAX_IMPORT_FACES}); got {n_tris} triangles"));
        }
        if n_tris > 0 && n_tris <= MAX_IMPORT_FACES && exact_binary {
            let mut raw_pts: Vec<[Vec3; 3]> = Vec::with_capacity(n_tris);
            let mut bb = Aabb::empty();
            for i in 0..n_tris {
                let base = 84 + i * 50 + 12; // skip normal (12 bytes)
                let mut tri_pts = [Vec3::ZERO; 3];
                for (k, slot) in tri_pts.iter_mut().enumerate() {
                    let off = base + k * 12;
                    let x = f32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]) as f64;
                    let y = f32::from_le_bytes([bytes[off + 4], bytes[off + 5], bytes[off + 6], bytes[off + 7]]) as f64;
                    let z = f32::from_le_bytes([bytes[off + 8], bytes[off + 9], bytes[off + 10], bytes[off + 11]]) as f64;
                    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                        return Err("STL contains non-finite vertex".into());
                    }
                    let p = Vec3::new(x, y, z);
                    bb.include(p);
                    *slot = p;
                }
                raw_pts.push(tri_pts);
            }
            let quant = weld_quant_from_aabb(&bb);
            // A closed triangle mesh has about half as many vertices as triangles.
            let est_verts = n_tris / 2 + 2;
            let mut mesh = PolyMesh::new();
            mesh.verts.reserve(est_verts);
            mesh.faces.reserve(n_tris);
            let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(est_verts);
            let mut cache = StlWeldCache::new();
            for tri_pts in raw_pts {
                let mut tri = [0usize; 3];
                for (k, p) in tri_pts.into_iter().enumerate() {
                    tri[k] = cache.index(&mut weld, weld_key_q(p, quant), &mut mesh, p);
                }
                if tri[0] != tri[1] && tri[1] != tri[2] && tri[2] != tri[0] {
                    mesh.add_face(SmallVec::from_slice(&tri), 0, Some("imported"));
                }
            }
            if mesh.faces.is_empty() {
                return Err("binary STL contained no valid triangles".into());
            }
            ensure_outward_winding_if_closed(&mut mesh);
            return Ok(mesh);
        }
    }

    // Fallback: ASCII STL
    let text = std::str::from_utf8(bytes).map_err(|_| "STL is neither valid binary nor UTF-8 ASCII".to_string())?;
    let mut raw_tris: Vec<[Vec3; 3]> = Vec::new();
    let mut bb = Aabb::empty();
    // Collect whole facets only: never borrow vertices from the next facet to complete a
    // truncated triangle (upstream #49). Welding happens once the bounds are known.
    let mut facet: Option<SmallVec<[Vec3; 3]>> = None;
    // Byte-level fast path for the common records (upstream #827), with a cache of recently
    // parsed `vertex` coordinate texts; anything unusual (other whitespace, non-ASCII, unknown
    // keywords) takes the exact `split_whitespace` grammar below.
    const LINE_CACHE_LEN: usize = 4096;
    let mut line_cache: Vec<(usize, usize, Vec3)> = vec![(0, 0, Vec3::ZERO); LINE_CACHE_LEN];
    let tb = text.as_bytes();
    let mut pos = 0usize;
    while pos < tb.len() {
        // Same lines as `str::lines`: split on `\n`, drop one `\r` before it.
        let line_start = pos;
        let line_end = match tb[pos..].iter().position(|&b| b == b'\n') {
            Some(rel) => {
                pos = line_start + rel + 1;
                if rel > 0 && tb[line_start + rel - 1] == b'\r' {
                    line_start + rel - 1
                } else {
                    line_start + rel
                }
            }
            None => {
                pos = tb.len();
                tb.len()
            }
        };
        let mut s = line_start;
        while s < line_end && stl_blank(tb[s]) {
            s += 1;
        }
        if s == line_end {
            continue;
        }
        let trimmed = &tb[s..line_end];
        let handled = match trimmed[0] {
            b'v' | b'V' => match stl_keyword(trimmed, b"vertex") {
                Some(kw_end) => {
                    let mut cs = s + kw_end;
                    let mut ce = line_end;
                    while cs < ce && stl_blank(tb[cs]) {
                        cs += 1;
                    }
                    while ce > cs && stl_blank(tb[ce - 1]) {
                        ce -= 1;
                    }
                    let coords = &tb[cs..ce];
                    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
                    for &b in coords {
                        h ^= b as u64;
                        h = h.wrapping_mul(0x0000_0100_0000_01b3);
                    }
                    let h = ((h ^ (h >> 32)) as usize) & (LINE_CACHE_LEN - 1);
                    let (ls, le, lp) = line_cache[h];
                    let parsed = if le > ls && &tb[ls..le] == coords {
                        Some(Ok(lp))
                    } else {
                        stl_vertex_coords(coords)
                    };
                    match parsed {
                        Some(res) => {
                            let vertices = facet.as_mut().ok_or("ASCII STL vertex outside facet")?;
                            if vertices.len() == 3 {
                                return Err("ASCII STL facet must contain three vertices".into());
                            }
                            let p = res?;
                            line_cache[h] = (cs, ce, p);
                            bb.include(p);
                            vertices.push(p);
                            true
                        }
                        None => false,
                    }
                }
                None => false,
            },
            b'f' | b'F' if stl_keyword(trimmed, b"facet").is_some() => {
                if facet.is_some() {
                    return Err("ASCII STL facet is missing endfacet".into());
                }
                facet = Some(SmallVec::new());
                true
            }
            b'e' | b'E' if stl_keyword(trimmed, b"endfacet").is_some() => {
                let vertices = facet.take().ok_or("ASCII STL endfacet without facet")?;
                if vertices.len() != 3 {
                    return Err("ASCII STL facet must contain three vertices".into());
                }
                if raw_tris.len() >= MAX_IMPORT_FACES {
                    return Err(format!("STL exceeds max face budget ({MAX_IMPORT_FACES})"));
                }
                raw_tris.push([vertices[0], vertices[1], vertices[2]]);
                true
            }
            b'e' | b'E' if stl_keyword(trimmed, b"endloop").is_some() => true,
            b'o' | b'O' if stl_keyword(trimmed, b"outer").is_some() => true,
            b'e' | b'E' | b's' | b'S'
                if stl_keyword(trimmed, b"endsolid").is_some() || stl_keyword(trimmed, b"solid").is_some() =>
            {
                if facet.is_some() {
                    return Err("ASCII STL facet is missing endfacet".into());
                }
                true
            }
            _ => false,
        };
        if handled {
            continue;
        }
        let line = &text[line_start..line_end];
        let mut nums = line.split_whitespace();
        let Some(keyword) = nums.next() else { continue };
        if keyword.eq_ignore_ascii_case("facet") {
            if facet.is_some() {
                return Err("ASCII STL facet is missing endfacet".into());
            }
            facet = Some(SmallVec::new());
        } else if keyword.eq_ignore_ascii_case("vertex") {
            let vertices = facet.as_mut().ok_or("ASCII STL vertex outside facet")?;
            if vertices.len() == 3 {
                return Err("ASCII STL facet must contain three vertices".into());
            }
            let x: f64 = nums.next().ok_or("ASCII STL vertex x")?.parse().map_err(|e| format!("STL x: {e}"))?;
            let y: f64 = nums.next().ok_or("ASCII STL vertex y")?.parse().map_err(|e| format!("STL y: {e}"))?;
            let z: f64 = nums.next().ok_or("ASCII STL vertex z")?.parse().map_err(|e| format!("STL z: {e}"))?;
            if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                return Err("ASCII STL contains non-finite vertex".into());
            }
            let p = Vec3::new(x, y, z);
            bb.include(p);
            vertices.push(p);
        } else if keyword.eq_ignore_ascii_case("endfacet") {
            let vertices = facet.take().ok_or("ASCII STL endfacet without facet")?;
            if vertices.len() != 3 {
                return Err("ASCII STL facet must contain three vertices".into());
            }
            if raw_tris.len() >= MAX_IMPORT_FACES {
                return Err(format!("STL exceeds max face budget ({MAX_IMPORT_FACES})"));
            }
            raw_tris.push([vertices[0], vertices[1], vertices[2]]);
        } else if facet.is_some()
            && (keyword.eq_ignore_ascii_case("solid") || keyword.eq_ignore_ascii_case("endsolid"))
        {
            return Err("ASCII STL facet is missing endfacet".into());
        }
    }
    if facet.is_some() {
        return Err("ASCII STL facet is missing endfacet".into());
    }
    let quant = weld_quant_from_aabb(&bb);
    let mut mesh = PolyMesh::new();
    let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(raw_tris.len());
    for tri_pts in raw_tris {
        let mut tri = [0usize; 3];
        for (k, p) in tri_pts.into_iter().enumerate() {
            tri[k] = *weld.entry(weld_key_q(p, quant)).or_insert_with(|| mesh.add_vert(p));
        }
        if tri[0] != tri[1] && tri[1] != tri[2] && tri[2] != tri[0] {
            mesh.add_face(SmallVec::from_slice(&tri), 0, Some("imported"));
        }
    }
    if mesh.faces.is_empty() {
        return Err("STL contained no valid triangles".into());
    }
    ensure_outward_winding_if_closed(&mut mesh);
    Ok(mesh)
}

fn mat4_identity() -> [[f64; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn mat4_mul(a: &[[f64; 4]; 4], b: &[[f64; 4]; 4]) -> [[f64; 4]; 4] {
    let mut out = [[0.0; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c] + a[r][3] * b[3][c];
        }
    }
    out
}

fn mat4_transform_pt(m: &[[f64; 4]; 4], p: Vec3) -> Vec3 {
    Vec3::new(
        m[0][0] * p.x + m[0][1] * p.y + m[0][2] * p.z + m[0][3],
        m[1][0] * p.x + m[1][1] * p.y + m[1][2] * p.z + m[1][3],
        m[2][0] * p.x + m[2][1] * p.y + m[2][2] * p.z + m[2][3],
    )
}

fn mat4_det3(m: &[[f64; 4]; 4]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

fn node_local_matrix(node: &Value) -> [[f64; 4]; 4] {
    if let Some(arr) = node.get("matrix").and_then(|v| v.as_array()) {
        if arr.len() == 16 {
            // glTF column-major matrix
            let mut m = mat4_identity();
            for c in 0..4 {
                for r in 0..4 {
                    m[r][c] = arr[c * 4 + r].as_f64().unwrap_or(if r == c { 1.0 } else { 0.0 });
                }
            }
            return m;
        }
    }
    let t = node
        .get("translation")
        .and_then(|v| v.as_array())
        .filter(|a| a.len() == 3)
        .map(|a| [a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0), a[2].as_f64().unwrap_or(0.0)])
        .unwrap_or([0.0, 0.0, 0.0]);
    let s = node
        .get("scale")
        .and_then(|v| v.as_array())
        .filter(|a| a.len() == 3)
        .map(|a| [a[0].as_f64().unwrap_or(1.0), a[1].as_f64().unwrap_or(1.0), a[2].as_f64().unwrap_or(1.0)])
        .unwrap_or([1.0, 1.0, 1.0]);
    let q = node
        .get("rotation")
        .and_then(|v| v.as_array())
        .filter(|a| a.len() == 4)
        .map(|a| [a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0), a[2].as_f64().unwrap_or(0.0), a[3].as_f64().unwrap_or(1.0)])
        .unwrap_or([0.0, 0.0, 0.0, 1.0]);
    trs_matrix(t, q, s)
}

fn trs_matrix(t: [f64; 3], q: [f64; 4], s: [f64; 3]) -> [[f64; 4]; 4] {
    let qlen = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    let (qx, qy, qz, qw) = if qlen > 1e-12 {
        (q[0] / qlen, q[1] / qlen, q[2] / qlen, q[3] / qlen)
    } else {
        (0.0, 0.0, 0.0, 1.0)
    };
    let r00 = 1.0 - 2.0 * (qy * qy + qz * qz);
    let r01 = 2.0 * (qx * qy - qz * qw);
    let r02 = 2.0 * (qx * qz + qy * qw);
    let r10 = 2.0 * (qx * qy + qz * qw);
    let r11 = 1.0 - 2.0 * (qx * qx + qz * qz);
    let r12 = 2.0 * (qy * qz - qx * qw);
    let r20 = 2.0 * (qx * qz - qy * qw);
    let r21 = 2.0 * (qy * qz + qx * qw);
    let r22 = 1.0 - 2.0 * (qx * qx + qy * qy);
    [
        [r00 * s[0], r01 * s[1], r02 * s[2], t[0]],
        [r10 * s[0], r11 * s[1], r12 * s[2], t[1]],
        [r20 * s[0], r21 * s[1], r22 * s[2], t[2]],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// Expand a GPU batch before the ordinary world-space mesh import and welding steps.
fn gpu_instance_matrices(
    extension: &Value,
    accessors: &[Value],
    views: &[Value],
    bin: &[u8],
    remaining: usize,
) -> Result<Vec<[[f64; 4]; 4]>, String> {
    let attrs = extension["attributes"]
        .as_object()
        .ok_or("missing GPU instance attributes")?;
    let mut transforms = Vec::new();
    for (semantic, index) in attrs {
        let index = index
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .ok_or("invalid instance accessor")?;
        let acc = accessors.get(index).ok_or("missing instance accessor")?;
        let count = acc["count"]
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .ok_or("invalid instance count")?;
        if count == 0 || count > remaining {
            return Err("GLB instance count outside import budget".into());
        }
        if transforms.is_empty() {
            transforms.resize(count, ([0.0; 3], [0.0, 0.0, 0.0, 1.0], [1.0; 3]));
        } else if transforms.len() != count {
            return Err("inconsistent GPU instance counts".into());
        }
        let rotation = semantic == "ROTATION";
        if !rotation && semantic != "TRANSLATION" && semantic != "SCALE" {
            continue; // Custom attributes still determine the batch count.
        }
        let component = acc["componentType"].as_u64().ok_or("missing instance component type")?;
        let width = match component {
            5126 => 4,
            5120 if rotation && acc["normalized"] == true => 1,
            5122 if rotation && acc["normalized"] == true => 2,
            _ => return Err(format!("unsupported {semantic} component type")),
        };
        let lanes = if rotation { 4 } else { 3 };
        if acc["type"] != (if rotation { "VEC4" } else { "VEC3" }) || acc.get("sparse").is_some() {
            return Err(format!("unsupported {semantic} accessor layout"));
        }
        let number = |v: &Value| {
            v.as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or("invalid instance accessor offset")
        };
        let view = views
            .get(number(&acc["bufferView"])?)
            .ok_or("missing instance buffer view")?;
        if view["buffer"] != 0 {
            return Err("external instance buffer is unsupported".into());
        }
        let start = view.get("byteOffset").map(number).transpose()?.unwrap_or(0);
        let length = number(&view["byteLength"])?;
        let bytes = start
            .checked_add(length)
            .and_then(|end| bin.get(start..end))
            .ok_or("instance buffer view out of bounds")?;
        let stride = view.get("byteStride").map(number).transpose()?.unwrap_or(lanes * width);
        let offset = acc.get("byteOffset").map(number).transpose()?.unwrap_or(0);
        let span = (count - 1)
            .checked_mul(stride)
            .and_then(|n| n.checked_add(lanes * width));
        if stride < lanes * width
            || span
                .and_then(|n| n.checked_add(offset))
                .is_none_or(|end| end > bytes.len())
        {
            return Err("instance accessor out of bounds".into());
        }
        for (i, (translation, quaternion, scale)) in transforms.iter_mut().enumerate() {
            let values: &mut [f64] = match semantic.as_str() {
                "TRANSLATION" => translation,
                "ROTATION" => quaternion,
                _ => scale,
            };
            let row = &bytes[offset + i * stride..];
            for (value, raw) in values.iter_mut().zip(row.chunks_exact(width)) {
                *value = match component {
                    5120 => (f64::from(raw[0] as i8) / 127.0).max(-1.0),
                    5122 => (f64::from(i16::from_le_bytes([raw[0], raw[1]])) / 32767.0).max(-1.0),
                    _ => f64::from(f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]])),
                };
                if !value.is_finite() {
                    return Err("non-finite GPU instance transform".into());
                }
            }
        }
    }
    if transforms.is_empty() {
        return Err("empty GPU instance attributes".into());
    }
    Ok(transforms.into_iter().map(|(t, q, s)| trs_matrix(t, q, s)).collect())
}

/// Import a glTF 2.0 binary `.glb` mesh from bytes (positions, triangle indices, node transforms, PBR materials).
/// By default (`yup_override = None`), converts glTF 2.0 Y-up coordinates into CodeSculpt's Z-up convention
/// `(x, y, z) -> (x, -z, y)`, while auto-detecting legacy `codesculpt-core 0.2`/`0.4` Z-up exports.
pub fn read_glb_bytes(bytes: &[u8]) -> Result<PolyMesh, String> {
    read_glb_bytes_with_opts(bytes, None)
}

/// Import a glTF 2.0 binary `.glb` mesh from bytes with an optional explicit `yup` axis override.
pub fn read_glb_bytes_with_opts(bytes: &[u8], yup_override: Option<bool>) -> Result<PolyMesh, String> {
    read_glb_geometry(bytes, yup_override, false)?
        .pop()
        .map(|(_, _, mesh)| mesh)
        .ok_or_else(|| "GLB contained no triangle meshes".into())
}

/// Read the active glTF scene as named static geometry in world coordinates.
/// Collision and lower-detail nodes are excluded from the CAD view.
pub fn read_glb_parts(bytes: &[u8], yup_override: Option<bool>) -> Result<Vec<(String, PolyMesh)>, String> {
    Ok(read_glb_parts_with_groups(bytes, yup_override)?.into_iter().map(|(name, _, mesh)| (name, mesh)).collect())
}

/// Like [`read_glb_parts`], plus each part's group path: the names of its ancestor nodes joined
/// with `/` (empty at the scene root; unnamed ancestors are skipped), as `Scene::set_part_group` takes it.
pub fn read_glb_parts_with_groups(
    bytes: &[u8],
    yup_override: Option<bool>,
) -> Result<Vec<(String, String, PolyMesh)>, String> {
    read_glb_geometry(bytes, yup_override, true)
}

fn is_helper_node(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    name.starts_with("UCX_") || name.rsplit('_').next().is_some_and(|suffix| {
        suffix.strip_prefix("LOD").and_then(|level| level.parse::<u32>().ok()).is_some_and(|level| level > 0)
    })
}

/// Optional per-vertex `TEXCOORD_0` (glTF 2.0 "Vertex Attributes": VEC2 as float32, unorm8 or unorm16),
/// flipped to CodeSculpt's V-up convention so the GLB writer's `1 - v` gives back the file's values.
/// A layout this reader does not handle (another type, a count that is not POSITION's, no bufferView) drops the UVs.
fn read_texcoord0(
    prim: &Value,
    accessors: &[Value],
    buffer_views: &[Value],
    bin: &[u8],
    pos_count: usize,
) -> Result<Option<Vec<[f32; 2]>>, String> {
    let Some(acc_i) = prim.get("attributes").and_then(|a| a.get("TEXCOORD_0")).and_then(|v| v.as_u64()) else {
        return Ok(None);
    };
    let acc = accessors.get(acc_i as usize).ok_or("GLB TEXCOORD_0 accessor OOB")?;
    // No bufferView means zeros or sparse data (glTF 2.0 "Accessors"): nothing worth keeping.
    let Some(bv_i) = acc.get("bufferView").and_then(|v| v.as_u64()) else {
        return Ok(None);
    };
    let bv = buffer_views.get(bv_i as usize).ok_or("GLB TEXCOORD_0 bufferView OOB")?;
    let count = usize::try_from(acc.get("count").and_then(|v| v.as_u64()).unwrap_or(0))
        .map_err(|_| "GLB TEXCOORD_0 count overflow")?;
    let normalized = acc.get("normalized").and_then(|v| v.as_bool()).unwrap_or(false);
    let comp_sz: usize = match (acc.get("componentType").and_then(|v| v.as_u64()), normalized) {
        (Some(5126), _) => 4,
        (Some(5121), true) => 1,
        (Some(5123), true) => 2,
        _ => return Ok(None),
    };
    if count != pos_count || acc.get("type").and_then(|v| v.as_str()) != Some("VEC2") {
        return Ok(None);
    }
    let elem_sz = 2 * comp_sz;
    let bv_off = usize::try_from(bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
        .map_err(|_| "GLB TEXCOORD_0 bufferView offset overflow")?;
    let acc_off = usize::try_from(acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
        .map_err(|_| "GLB TEXCOORD_0 accessor offset overflow")?;
    let off = bv_off.checked_add(acc_off).ok_or("GLB TEXCOORD_0 offset overflow")?;
    let stride = usize::try_from(bv.get("byteStride").and_then(|v| v.as_u64()).unwrap_or(elem_sz as u64))
        .map_err(|_| "GLB TEXCOORD_0 stride overflow")?;
    let end = count
        .checked_sub(1)
        .and_then(|last| last.checked_mul(stride))
        .and_then(|span| off.checked_add(span))
        .and_then(|e| e.checked_add(elem_sz));
    if stride < elem_sz || end.is_none_or(|e| e > bin.len()) {
        return Ok(None);
    }
    let comp = |o: usize| -> f32 {
        match comp_sz {
            1 => bin[o] as f32 / 255.0,
            2 => u16::from_le_bytes([bin[o], bin[o + 1]]) as f32 / 65535.0,
            _ => {
                let v = f32::from_le_bytes([bin[o], bin[o + 1], bin[o + 2], bin[o + 3]]);
                if v.is_finite() { v } else { 0.0 }
            }
        }
    };
    Ok(Some(
        (0..count)
            .map(|i| {
                let base = off + i * stride;
                [comp(base), 1.0 - comp(base + comp_sz)]
            })
            .collect(),
    ))
}

fn read_glb_geometry(
    bytes: &[u8],
    yup_override: Option<bool>,
    separate_parts: bool,
) -> Result<Vec<(String, String, PolyMesh)>, String> {
    if bytes.len() < 20 {
        return Err("GLB too short".into());
    }
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(format!("GLB exceeds max size ({MAX_IMPORT_BYTES} bytes)"));
    }
    let magic = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if magic != 0x4654_6C67 {
        return Err("GLB invalid magic header (expected 'glTF')".into());
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != 2 {
        return Err(format!("unsupported GLB version {version} (expected 2)"));
    }
    let mut off = 12usize;
    let mut json_slice: Option<&[u8]> = None;
    let mut bin_slice: Option<&[u8]> = None;
    while bytes.len().saturating_sub(off) >= 8 {
        let clen = u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]) as usize;
        let ctype = u32::from_le_bytes([bytes[off + 4], bytes[off + 5], bytes[off + 6], bytes[off + 7]]);
        off += 8;
        let end = off.checked_add(clen).ok_or("GLB chunk length overflow")?;
        if end > bytes.len() {
            return Err("GLB chunk length out of bounds".into());
        }
        let chunk = &bytes[off..end];
        if ctype == 0x4E4F_534A {
            json_slice = Some(chunk);
        } else if ctype == 0x004E_4942 {
            bin_slice = Some(chunk);
        }
        off = end;
    }
    let json_bytes = json_slice.ok_or("GLB missing JSON chunk")?;
    let bin = bin_slice.ok_or("GLB missing BIN chunk")?;
    let gltf: Value = serde_json::from_slice(json_bytes).map_err(|e| format!("GLB JSON parse: {e}"))?;
    // Geometry compression this importer has no decoder for. When a file lists one in
    // `extensionsRequired`, its meshes exist only in compressed form (glTF 2.0, Specifying Extensions).
    const UNDECODED_GEOMETRY_EXTENSIONS: &[&str] =
        &["KHR_draco_mesh_compression", "EXT_meshopt_compression", "KHR_meshopt_compression"];
    let required = gltf.get("extensionsRequired").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    if let Some(name) = required.iter().filter_map(Value::as_str).find(|n| UNDECODED_GEOMETRY_EXTENSIONS.contains(n)) {
        // gltf-transform does not decode the ratified KHR_meshopt_compression yet; gltfpack does.
        let hint = if name == "KHR_meshopt_compression" {
            "write an uncompressed, optimized copy first, for example `gltfpack -i in.glb -o out.glb -noq`"
        } else {
            "write an uncompressed copy first, for example `gltf-transform copy in.glb out.glb`"
        };
        return Err(format!("GLB requires glTF extension '{name}', which this importer cannot decode; {hint}"));
    }

    // Determine whether to convert glTF Y-up -> CodeSculpt Z-up: (x, y, z) -> (x, -z, y).
    // Standard glTF 2.0 is strictly Y-up; legacy codesculpt-core 0.2/0.4 GLBs without `asset.extras.codesculpt_yup`
    // were emitted Z-up and are preserved transparently for backwards compatibility.
    let convert_yup = if let Some(explicit) = yup_override {
        explicit
    } else if let Some(flag) = gltf
        .get("asset")
        .and_then(|a| a.get("extras"))
        .and_then(|e| e.get("codesculpt_yup"))
        .and_then(|v| v.as_bool())
    {
        flag
    } else {
        let gen = gltf
            .get("asset")
            .and_then(|a| a.get("generator"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        !(gen.starts_with("codesculpt-core 0.2") || gen.starts_with("codesculpt-core 0.4"))
    };

    let accessors = gltf.get("accessors").and_then(|v| v.as_array()).ok_or("GLB missing accessors")?;
    let buffer_views = gltf.get("bufferViews").and_then(|v| v.as_array()).ok_or("GLB missing bufferViews")?;
    let meshes_arr = gltf.get("meshes").and_then(|v| v.as_array()).ok_or("GLB missing meshes")?;
    let mats_arr = gltf.get("materials").and_then(|v| v.as_array());

    // Build node world transforms -> (mesh_idx, world_matrix) starting from active scene roots
    let mut mesh_instances = Vec::new();
    let active_scene_idx = gltf.get("scene").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let active_scene = gltf
        .get("scenes")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.get(active_scene_idx).or_else(|| arr.first()));
    if let Some(nodes) = gltf.get("nodes").and_then(|v| v.as_array()) {
        // (node, parent world matrix, depth, names of the named ancestors joined with '/')
        let mut stack: Vec<(usize, [[f64; 4]; 4], usize, String)> = Vec::new();
        if let Some(root_nodes) = active_scene
            .and_then(|sc| sc.get("nodes"))
            .and_then(|v| v.as_array())
        {
            for rn in root_nodes.iter().rev() {
                if let Some(ri) = rn.as_u64().map(|x| x as usize) {
                    if ri < nodes.len() {
                        stack.push((ri, mat4_identity(), 0, String::new()));
                    }
                }
            }
        }
        if active_scene.is_none() {
            let mut has_parent = vec![false; nodes.len()];
            for n in nodes {
                if let Some(ch) = n.get("children").and_then(|v| v.as_array()) {
                    for c in ch {
                        if let Some(ci) = c.as_u64().map(|x| x as usize) {
                            if ci < has_parent.len() {
                                has_parent[ci] = true;
                            }
                        }
                    }
                }
            }
            for (i, &hp) in has_parent.iter().enumerate() {
                if !hp {
                    stack.push((i, mat4_identity(), 0, String::new()));
                }
            }
        }
        const MAX_GLB_NODE_VISITS: usize = 16_384;
        const MAX_GLB_MESH_INSTANCES: usize = 4_096;
        let mut visits = 0usize;
        while let Some((ni, parent_m, depth, group)) = stack.pop() {
            if depth > 64 || ni >= nodes.len() {
                continue;
            }
            visits += 1;
            if visits > MAX_GLB_NODE_VISITS {
                return Err(format!(
                    "GLB node hierarchy exceeds max traversal budget ({MAX_GLB_NODE_VISITS}; possible cycle or DAG blowup)"
                ));
            }
            let local = node_local_matrix(&nodes[ni]);
            let world = mat4_mul(&parent_m, &local);
            if let Some(mi) = nodes[ni].get("mesh").and_then(|v| v.as_u64()) {
                if mesh_instances.len() >= MAX_GLB_MESH_INSTANCES {
                    return Err(format!(
                        "GLB exceeds max mesh instance budget ({MAX_GLB_MESH_INSTANCES})"
                    ));
                }
                let mesh_idx = mi as usize;
                let name = nodes[ni].get("name").and_then(Value::as_str)
                    .or_else(|| meshes_arr.get(mesh_idx)?.get("name")?.as_str());
                if let Some(ext) = nodes[ni]["extensions"].get("EXT_mesh_gpu_instancing") {
                    let remaining = MAX_GLB_MESH_INSTANCES - mesh_instances.len();
                    for transform in gpu_instance_matrices(ext, accessors, buffer_views, bin, remaining)? {
                        mesh_instances.push((mesh_idx, mat4_mul(&world, &transform), name, group.clone()));
                    }
                } else {
                    mesh_instances.push((mesh_idx, world, name, group.clone()));
                }
            }
            if let Some(ch) = nodes[ni].get("children").and_then(|v| v.as_array()) {
                let child_group = match nodes[ni].get("name").and_then(Value::as_str).map(str::trim) {
                    Some(own) if !own.is_empty() && group.is_empty() => own.to_owned(),
                    Some(own) if !own.is_empty() => format!("{group}/{own}"),
                    _ => group,
                };
                for c in ch {
                    if let Some(ci) = c.as_u64() {
                        if let Ok(ci_usize) = usize::try_from(ci) {
                            stack.push((ci_usize, world, depth + 1, child_group.clone()));
                        }
                    }
                }
            }
        }
    }
    if mesh_instances.is_empty() {
        if active_scene.is_some() {
            return Err("selected GLB scene contains no triangle meshes".into());
        }
        for (i, mesh) in meshes_arr.iter().enumerate() {
            mesh_instances.push((i, mat4_identity(), mesh.get("name").and_then(Value::as_str), String::new()));
        }
    }

    let mut out = PolyMesh::new();
    let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut weld_quant: Option<f64> = None;
    let mut mat_map: HashMap<usize, u16> = HashMap::new();

    let mut parts = Vec::new();
    let mut names = HashSet::new();
    let mut face_count = 0;
    let mut vertex_count = 0;
    for (mesh_idx, world_m, name, group) in mesh_instances {
        if separate_parts && name.is_some_and(is_helper_node) {
            continue;
        }
        let Some(mobj) = meshes_arr.get(mesh_idx) else { continue };
        let Some(prims) = mobj.get("primitives").and_then(|v| v.as_array()) else { continue };
        let flip_winding = mat4_det3(&world_m) < 0.0;
        for prim in prims {
            // Mode defaults to 4 (TRIANGLES)
            let mode = prim.get("mode").and_then(|v| v.as_u64()).unwrap_or(4);
            if !matches!(mode, 4 | 5) {
                continue;
            }
            let Some(pos_acc_i) = prim.get("attributes").and_then(|a| a.get("POSITION")).and_then(|v| v.as_u64()) else {
                continue;
            };
            let pos_acc = accessors.get(pos_acc_i as usize).ok_or("GLB POSITION accessor OOB")?;
            let pos_bv_i = pos_acc.get("bufferView").and_then(|v| v.as_u64()).ok_or("GLB POSITION missing bufferView")? as usize;
            let pos_bv = buffer_views.get(pos_bv_i).ok_or("GLB POSITION bufferView OOB")?;
            let pos_count = usize::try_from(pos_acc.get("count").and_then(|v| v.as_u64()).unwrap_or(0))
                .map_err(|_| "GLB POSITION count overflow")?;
            let pos_bv_off = usize::try_from(pos_bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
                .map_err(|_| "GLB POSITION bufferView offset overflow")?;
            let pos_acc_off = usize::try_from(pos_acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
                .map_err(|_| "GLB POSITION accessor offset overflow")?;
            let pos_off = pos_bv_off.checked_add(pos_acc_off).ok_or("GLB POSITION offset overflow")?;
            // KHR_mesh_quantization stores positions as (normalized) 8- or 16-bit integers.
            let pos_ctype = pos_acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(5126);
            let pos_normalized = pos_acc.get("normalized").and_then(|v| v.as_bool()).unwrap_or(false);
            let pos_comp = match pos_ctype {
                5126 => 4usize,
                5122 | 5123 => 2,
                5120 | 5121 => 1,
                other => return Err(format!("GLB unsupported POSITION componentType {other}")),
            };
            let pos_elem = 3 * pos_comp;
            let pos_stride = usize::try_from(pos_bv.get("byteStride").and_then(|v| v.as_u64()).unwrap_or(pos_elem as u64))
                .map_err(|_| "GLB POSITION stride overflow")?;
            let pos_end = pos_count
                .checked_sub(1)
                .and_then(|last| last.checked_mul(pos_stride))
                .and_then(|span| pos_off.checked_add(span))
                .and_then(|end| end.checked_add(pos_elem));
            if pos_stride < pos_elem || pos_count == 0 || pos_end.is_none_or(|end| end > bin.len()) {
                return Err("GLB POSITION buffer slice out of bounds".into());
            }
            if pos_count > MAX_IMPORT_FACES * 3 {
                return Err(format!("GLB POSITION vertex count ({pos_count}) exceeds budget"));
            }

            if separate_parts {
                vertex_count += pos_count;
                if vertex_count > MAX_IMPORT_FACES * 3 {
                    return Err("GLB scene exceeds total position budget".into());
                }
            }

            let mut world_pts: Vec<Vec3> = Vec::with_capacity(pos_count);
            let mut prim_bb = Aabb::empty();
            for i in 0..pos_count {
                let p_off = pos_off + i * pos_stride;
                let [x, y, z] = [0, 1, 2].map(|k| {
                    let raw = &bin[p_off + k * pos_comp..];
                    // Normalized integers decode per the glTF 2.0 accessor rules.
                    let (value, max) = match pos_ctype {
                        5120 => (f64::from(raw[0] as i8), 127.0),
                        5121 => (f64::from(raw[0]), 255.0),
                        5122 => (f64::from(i16::from_le_bytes([raw[0], raw[1]])), 32767.0),
                        5123 => (f64::from(u16::from_le_bytes([raw[0], raw[1]])), 65535.0),
                        _ => return f64::from(f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]])),
                    };
                    if pos_normalized { (value / max).max(-1.0) } else { value }
                });
                if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                    return Err("GLB contains non-finite vertex".into());
                }
                let wp_raw = mat4_transform_pt(&world_m, Vec3::new(x, y, z));
                let wp = if convert_yup {
                    Vec3::new(wp_raw.x, -wp_raw.z, wp_raw.y)
                } else {
                    wp_raw
                };
                prim_bb.include(wp);
                world_pts.push(wp);
            }
            let quant = *weld_quant.get_or_insert_with(|| weld_quant_from_aabb(&prim_bb));
            let mut local_v: Vec<usize> = Vec::with_capacity(pos_count);
            for wp in world_pts {
                let vi = *weld.entry(weld_key_q(wp, quant)).or_insert_with(|| out.add_vert(wp));
                local_v.push(vi);
            }

            // Optional per-vertex COLOR_0 (glTF 2.0 linear VEC3/VEC4 in FLOAT/UNSIGNED_SHORT/UNSIGNED_BYTE)
            let local_colors: Option<Vec<[f32; 4]>> = if let Some(col_acc_i) =
                prim.get("attributes").and_then(|a| a.get("COLOR_0")).and_then(|v| v.as_u64())
            {
                let col_acc = accessors.get(col_acc_i as usize).ok_or("GLB COLOR_0 accessor OOB")?;
                let col_bv_i = col_acc
                    .get("bufferView")
                    .and_then(|v| v.as_u64())
                    .ok_or("GLB COLOR_0 missing bufferView")? as usize;
                let col_bv = buffer_views.get(col_bv_i).ok_or("GLB COLOR_0 bufferView OOB")?;
                let col_count = usize::try_from(col_acc.get("count").and_then(|v| v.as_u64()).unwrap_or(0))
                    .map_err(|_| "GLB COLOR_0 count overflow")?;
                let ctype = col_acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(5126);
                let num_comps: usize = match col_acc.get("type").and_then(|v| v.as_str()) {
                    Some("VEC3") => 3,
                    Some("VEC4") => 4,
                    _ => 0,
                };
                let comp_sz: usize = match ctype {
                    5121 => 1,
                    5123 => 2,
                    5126 => 4,
                    _ => 0,
                };
                if col_count == pos_count && num_comps >= 3 && comp_sz > 0 {
                    let elem_sz = num_comps * comp_sz;
                    let bv_off = usize::try_from(col_bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
                        .map_err(|_| "GLB COLOR_0 bufferView offset overflow")?;
                    let acc_off = usize::try_from(col_acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
                        .map_err(|_| "GLB COLOR_0 accessor offset overflow")?;
                    let off = bv_off.checked_add(acc_off).ok_or("GLB COLOR_0 offset overflow")?;
                    let stride = usize::try_from(col_bv.get("byteStride").and_then(|v| v.as_u64()).unwrap_or(elem_sz as u64))
                        .map_err(|_| "GLB COLOR_0 stride overflow")?;
                    let end_opt = col_count
                        .checked_sub(1)
                        .and_then(|last| last.checked_mul(stride))
                        .and_then(|span| off.checked_add(span))
                        .and_then(|e| e.checked_add(elem_sz));
                    if stride >= elem_sz && end_opt.is_some_and(|e| e <= bin.len()) {
                        let mut cols = Vec::with_capacity(col_count);
                        for i in 0..col_count {
                            let base = off + i * stride;
                            let mut lin = [1.0f32; 4];
                            for (k, ch) in lin.iter_mut().enumerate().take(num_comps) {
                                let o = base + k * comp_sz;
                                *ch = match ctype {
                                    5121 => bin[o] as f32 / 255.0,
                                    5123 => u16::from_le_bytes([bin[o], bin[o + 1]]) as f32 / 65535.0,
                                    5126 => {
                                        let v = f32::from_le_bytes([bin[o], bin[o + 1], bin[o + 2], bin[o + 3]]);
                                        if v.is_finite() { v.clamp(0.0, 1.0) } else { 1.0 }
                                    }
                                    _ => 1.0,
                                };
                            }
                            cols.push(crate::export::linear_rgba_to_srgb(lin));
                        }
                        Some(cols)
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };

            let local_uvs = read_texcoord0(prim, accessors, buffer_views, bin, pos_count)?;

            // Optional PBR material
            let mat_slot: Option<u16> = prim
                .get("material")
                .and_then(|v| v.as_u64())
                .map(|mi| mi as usize)
                .and_then(|mi| {
                    if let Some(&slot) = mat_map.get(&mi) {
                        return Some(slot);
                    }
                    let mval = mats_arr?.get(mi)?;
                    let pbr = mval.get("pbrMetallicRoughness");
                    // glTF 2.0: alpha is ignored unless alphaMode is BLEND or MASK (default OPAQUE).
                    let uses_alpha = matches!(mval.get("alphaMode").and_then(|v| v.as_str()), Some("BLEND" | "MASK"));
                    let col = pbr
                        .and_then(|p| p.get("baseColorFactor"))
                        .and_then(|v| v.as_array())
                        .filter(|a| a.len() >= 3)
                        .map(|a| {
                            crate::export::linear_rgba_to_srgb([
                                a[0].as_f64().unwrap_or(0.7) as f32,
                                a[1].as_f64().unwrap_or(0.7) as f32,
                                a[2].as_f64().unwrap_or(0.7) as f32,
                                a.get(3).and_then(|x| x.as_f64()).filter(|_| uses_alpha).unwrap_or(1.0) as f32,
                            ])
                        })
                        .unwrap_or([1.0; 4]);
                    let metallic = pbr.and_then(|p| p.get("metallicFactor")).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                    let roughness = pbr.and_then(|p| p.get("roughnessFactor")).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                    let emissive = mval
                        .get("emissiveFactor")
                        .and_then(|v| v.as_array())
                        .filter(|a| a.len() >= 3)
                        .map(|a| [
                            crate::export::linear_to_srgb(a[0].as_f64().unwrap_or(0.0) as f32),
                            crate::export::linear_to_srgb(a[1].as_f64().unwrap_or(0.0) as f32),
                            crate::export::linear_to_srgb(a[2].as_f64().unwrap_or(0.0) as f32),
                        ])
                        .unwrap_or([0.0, 0.0, 0.0]);
                    let exts = mval.get("extensions");
                    let emissive_strength = exts
                        .and_then(|e| e.get("KHR_materials_emissive_strength"))
                        .and_then(|e| e.get("emissiveStrength"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(1.0) as f32;
                    let transmission = exts
                        .and_then(|e| e.get("KHR_materials_transmission"))
                        .and_then(|e| e.get("transmissionFactor"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0) as f32;
                    let ior = exts
                        .and_then(|e| e.get("KHR_materials_ior"))
                        .and_then(|e| e.get("ior"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(1.5) as f32;
                    let double_sided = mval
                        .get("doubleSided")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let name = mval.get("name").and_then(|v| v.as_str()).unwrap_or("imported_mat").to_string();
                    // Slot 0 stays the default material so primitives without one keep it (#187).
                    if out.materials.is_empty() {
                        out.materials.push(Material::default());
                    }
                    let slot = out.materials.len() as u16;
                    out.materials.push(Material {
                        name,
                        color: col,
                        metallic,
                        roughness,
                        emissive,
                        emissive_strength,
                        transmission,
                        ior,
                        double_sided,
                        tex: None,
                    });
                    mat_map.insert(mi, slot);
                    Some(slot)
                });

            // Read triangle local indices (0..pos_count) so both vertices and COLOR_0 align.
            let local_indices: Vec<usize> = if let Some(idx_acc_i) = prim.get("indices").and_then(|v| v.as_u64()) {
                let idx_acc = accessors.get(idx_acc_i as usize).ok_or("GLB indices accessor OOB")?;
                let idx_bv_i = idx_acc.get("bufferView").and_then(|v| v.as_u64()).ok_or("GLB indices missing bufferView")? as usize;
                let idx_bv = buffer_views.get(idx_bv_i).ok_or("GLB indices bufferView OOB")?;
                let count = usize::try_from(idx_acc.get("count").and_then(|v| v.as_u64()).unwrap_or(0))
                    .map_err(|_| "GLB indices count overflow")?;
                let ctype = idx_acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(5123);
                let idx_bv_off = usize::try_from(idx_bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
                    .map_err(|_| "GLB indices bufferView offset overflow")?;
                let idx_acc_off = usize::try_from(idx_acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0))
                    .map_err(|_| "GLB indices accessor offset overflow")?;
                let ioff = idx_bv_off.checked_add(idx_acc_off).ok_or("GLB indices offset overflow")?;
                let elem_sz = match ctype {
                    5121 => 1usize,
                    5123 => 2usize,
                    5125 => 4usize,
                    other => return Err(format!("GLB unsupported index componentType {other}")),
                };
                let iend = count.checked_mul(elem_sz).and_then(|n| ioff.checked_add(n));
                if iend.is_none_or(|end| end > bin.len()) {
                    return Err("GLB indices buffer out of bounds".into());
                }
                if count > MAX_IMPORT_FACES * 3 + 3 {
                    return Err(format!("GLB exceeds max face budget ({MAX_IMPORT_FACES})"));
                }
                let mut v = Vec::with_capacity(count);
                for i in 0..count {
                    let o = ioff + i * elem_sz;
                    let ix = match ctype {
                        5121 => bin[o] as usize,
                        5123 => u16::from_le_bytes([bin[o], bin[o + 1]]) as usize,
                        5125 => u32::from_le_bytes([bin[o], bin[o + 1], bin[o + 2], bin[o + 3]]) as usize,
                        _ => 0,
                    };
                    if ix >= local_v.len() {
                        return Err("GLB index exceeds POSITION count".into());
                    }
                    v.push(ix);
                }
                v
            } else {
                (0..local_v.len()).collect()
            };

            // TRIANGLE_STRIP (mode 5): every 3-window is a triangle, odd ones wound the other way
            let stride = if mode == 5 { 1 } else { 3 };
            for (ti, tri_local) in local_indices.windows(3).step_by(stride).enumerate() {
                if mode != 5 && local_indices.len() % 3 != 0 && (ti + 1) * 3 > local_indices.len() {
                    break;
                }
                if face_count >= MAX_IMPORT_FACES {
                    return Err(format!("GLB exceeds max face budget ({MAX_IMPORT_FACES})"));
                }
                let tri = [local_v[tri_local[0]], local_v[tri_local[1]], local_v[tri_local[2]]];
                if tri[0] != tri[1] && tri[1] != tri[2] && tri[2] != tri[0] {
                    let (ordered, col_ord) = if flip_winding ^ (mode == 5 && ti % 2 != 0) {
                        ([tri[0], tri[2], tri[1]], [tri_local[0], tri_local[2], tri_local[1]])
                    } else {
                        ([tri[0], tri[1], tri[2]], [tri_local[0], tri_local[1], tri_local[2]])
                    };
                    face_count += 1;
                    let fi = out.add_face(SmallVec::from_slice(&ordered), 0, Some("imported"));
                    if let Some(slot) = mat_slot {
                        out.faces[fi].mat_id = slot;
                    }
                    if let Some(ref cols) = local_colors {
                        out.faces[fi].colors = vec![cols[col_ord[0]], cols[col_ord[1]], cols[col_ord[2]]];
                    }
                    if let Some(ref uvs) = local_uvs {
                        out.faces[fi].uvs = vec![uvs[col_ord[0]], uvs[col_ord[1]], uvs[col_ord[2]]];
                    }
                }
            }
        }
        if separate_parts {
            if !out.faces.is_empty() {
                let fallback = format!("part_{}", parts.len() + 1);
                let base = name.filter(|name| !name.is_empty()).unwrap_or(&fallback);
                let mut unique = base.to_owned();
                let mut suffix = 2;
                while !names.insert(unique.clone()) {
                    unique = format!("{base}_{suffix}");
                    suffix += 1;
                }
                drop_unused_default_slot(&mut out);
                ensure_outward_winding_if_closed(&mut out);
                parts.push((unique, group, std::mem::take(&mut out)));
            } else {
                out = PolyMesh::new();
            }
            weld.clear();
            weld_quant = None;
            mat_map.clear();
        }
    }
    if !separate_parts && !out.faces.is_empty() {
        drop_unused_default_slot(&mut out);
        ensure_outward_winding_if_closed(&mut out);
        parts.push((String::new(), String::new(), out));
    }
    if parts.is_empty() {
        return Err(if separate_parts { "GLB contained no visual triangle meshes" } else { "GLB contained no triangle meshes" }.into());
    }
    Ok(parts)
}

/// Load the active scene as named CAD parts from a binary glTF file.
/// Drop the reserved default material slot (#187) when every face has a real material.
fn drop_unused_default_slot(out: &mut PolyMesh) {
    if !out.materials.is_empty() && out.faces.iter().all(|f| f.mat_id != 0) {
        out.materials.remove(0);
        for f in &mut out.faces {
            f.mat_id -= 1;
        }
    }
}

pub fn read_glb_parts_file(path: &Path, yup: Option<bool>) -> Result<Vec<(String, PolyMesh)>, String> {
    Ok(read_glb_parts_with_groups_file(path, yup)?.into_iter().map(|(name, _, mesh)| (name, mesh)).collect())
}

/// File form of [`read_glb_parts_with_groups`], with the same bounded read as single-part imports.
pub fn read_glb_parts_with_groups_file(
    path: &Path,
    yup: Option<bool>,
) -> Result<Vec<(String, String, PolyMesh)>, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(MAX_IMPORT_BYTES as u64 + 1).read_to_end(&mut bytes)
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    read_glb_parts_with_groups(&bytes, yup)
}

/// Convert named static geometry into the explicit boolean union of its solids.
/// Verified multi-shell parts (including cavities) can be used as a single operand.
pub fn union_glb_parts(parts: Vec<(String, PolyMesh)>) -> Result<PolyMesh, String> {
    use crate::boolean::{boolean_op, check_overlapping_components, BoolOp, OverlapCheck};
    use crate::invariants::MeshInvariants;

    const MAX_OPERANDS: usize = 128;
    let mut operands = Vec::new();
    for (name, mesh) in parts {
        match check_overlapping_components(&mesh) {
            OverlapCheck::Clear => operands.push(mesh),
            OverlapCheck::Unverified => return Err(format!("cannot verify shells in '{name}'")),
            OverlapCheck::Overlap => {
                let groups = crate::boolean::connected_face_groups(&mesh);
                if operands.len() + groups.len() > MAX_OPERANDS {
                    return Err(format!("solid conversion exceeds {MAX_OPERANDS} operands"));
                }
                for group in groups {
                    let mut shell = PolyMesh::new();
                    let mut indices = HashMap::new();
                    for fi in group {
                        let src = &mesh.faces[fi];
                        let ring = src.verts.iter().map(|&v| {
                            *indices.entry(v).or_insert_with(|| shell.add_vert(mesh.verts[v]))
                        }).collect::<SmallVec<[usize; 4]>>();
                        let fi = shell.add_face(ring, src.op_id, Some("imported"));
                        shell.faces[fi].mat_id = src.mat_id;
                    }
                    if shell.signed_volume() <= 0.0 {
                        return Err(format!("cannot union inward or volume-less shell in '{name}'"));
                    }
                    shell.materials.clone_from(&mesh.materials);
                    operands.push(shell);
                }
            }
        }
        if operands.len() > MAX_OPERANDS {
            return Err(format!("solid conversion exceeds {MAX_OPERANDS} operands"));
        }
    }
    for operand in &operands {
        let inv = MeshInvariants::compute(operand);
        if !inv.watertight || !inv.consistent_winding || inv.has_negligible_volume() {
            return Err("solid conversion requires closed, consistently wound operands".into());
        }
    }
    let mut operands = operands.into_iter();
    let first = operands.next().ok_or("no visual solids to union")?;
    operands.try_fold(first, |out, shell| boolean_op(&out, &shell, BoolOp::Union, None, 0))
}

/// The mesh formats `load()` and `inspect` read, as named in error messages.
pub const IMPORT_EXTS: &str = ".glb, .gltf, .3mf, .obj, .stl, .ply, .off";

/// Import mesh bytes by format extension (`glb`, `gltf`, `3mf`, `obj`, `stl`, `ply`, `off`) with
/// optional `yup` override for `.glb`, `.gltf` and `.obj` (`.3mf`, `.stl`, `.ply` and `.off` are
/// Z-up and ignore it). `.glb`/`.gltf` and `.3mf` positions come back in metres (the formats carry
/// a unit); `.obj`, `.stl`, `.ply` and `.off` carry none and keep their numbers. A `.gltf` given as
/// bytes must hold its buffers as `data:` URIs (see [`import_mesh_with_opts`] for `.bin` files).
pub fn import_mesh_bytes_with_opts(bytes: &[u8], ext: &str, yup: Option<bool>) -> Result<PolyMesh, String> {
    match ext.trim_start_matches('.').to_lowercase().as_str() {
        "glb" => read_glb_bytes_with_opts(bytes, yup),
        "gltf" => {
            let glb = crate::formats::gltf::gltf_to_glb(bytes, &mut |rel| {
                Err(format!("glTF buffer '{rel}' is a separate file: load the .gltf by its path, or embed its buffers (data: URIs, or a .glb)"))
            })?;
            read_glb_bytes_with_opts(&glb, yup)
        }
        "3mf" => crate::import_3mf::read_3mf_mesh(bytes, crate::units::Unit::Meter),
        "obj" => read_obj_bytes_with_opts(bytes, yup),
        "stl" => read_stl_bytes(bytes),
        "ply" => crate::formats::ply::read_ply(bytes),
        "off" => crate::formats::off::read_off(bytes),
        // STEP export is in core, STEP import is only in the opt-in codesculpt-cad: name the way there.
        ext @ ("step" | "stp") => Err(format!(
            "unsupported import extension '.{ext}' (supported: {IMPORT_EXTS}); STEP import is in the opt-in codesculpt-cad: codesculpt-cad import-step part.{ext} --out part.glb, then load the .glb"
        )),
        other => Err(format!("unsupported import extension '.{other}' (supported: {IMPORT_EXTS})")),
    }
}

/// Import mesh bytes by format extension (`glb`, `gltf`, `3mf`, `obj`, `stl`, `ply`, `off`).
pub fn import_mesh_bytes(bytes: &[u8], ext: &str) -> Result<PolyMesh, String> {
    import_mesh_bytes_with_opts(bytes, ext, None)
}

/// At most `MAX_IMPORT_BYTES + 1` bytes of a file (one more than the importers accept, so an
/// oversized file is refused by size without reading all of it).
pub(crate) fn read_capped(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(MAX_IMPORT_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| format!("read {}: {e}", path.display()))?;
    Ok(bytes)
}

/// Import mesh file from disk by extension (`.glb`, `.gltf`, `.3mf`, `.obj`, `.stl`, `.ply`,
/// `.off`) with optional `yup` override for `.glb`, `.gltf` and `.obj`. A `.gltf`'s buffer files
/// are read from its folder (see [`crate::formats::gltf`]).
pub fn import_mesh_with_opts(path: &Path, yup: Option<bool>) -> Result<PolyMesh, String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if ext.eq_ignore_ascii_case("gltf") {
        let dir = path.parent().unwrap_or(Path::new(""));
        let glb = crate::formats::gltf::gltf_to_glb(&read_capped(path)?, &mut |rel| read_capped(&dir.join(rel)))?;
        return read_glb_bytes_with_opts(&glb, yup);
    }
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    import_mesh_bytes_with_opts(&bytes, ext, yup)
}

/// Import mesh file from disk by extension (`.glb`, `.gltf`, `.3mf`, `.obj`, `.stl`, `.ply`, `.off`).
pub fn import_mesh(path: &Path) -> Result<PolyMesh, String> {
    import_mesh_with_opts(path, None)
}
