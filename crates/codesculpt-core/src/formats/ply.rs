//! Stanford PLY: binary little-endian export (triangles, `uchar` vertex colours when the part has
//! colours) and import of ASCII, binary little-endian and binary big-endian files.
//!
//! PLY has no unit field: coordinates are model units both ways, Z-up as modelled.

use std::collections::HashMap;

use smallvec::SmallVec;

use super::tris::{corner_color, has_vcolor, mat_slot, material, triangles};
use crate::math::{Aabb, Vec3};
use crate::mesh::PolyMesh;

/// Largest import, as for the other mesh importers.
const MAX_BYTES: usize = 32 * 1024 * 1024;
/// Largest number of faces read, as for OBJ.
const MAX_FACES: usize = 200_000;
/// Largest number of vertices read.
const MAX_VERTS: usize = 3 * MAX_FACES;
/// Largest vertex list of one face.
const MAX_FACE_VERTS: usize = 4096;

/// Binary little-endian PLY of `mesh`: `float` x, y, z, then `uchar` red, green, blue (and alpha
/// when a colour is translucent) when the mesh has `vcolor()` colours or materials, and one
/// `vertex_indices` triangle per face triangle. A vertex whose corners differ in colour is written
/// once per colour, since PLY colours belong to vertices.
pub fn write_ply(mesh: &PolyMesh) -> Result<Vec<u8>, String> {
    let tris = triangles(mesh);
    if tris.is_empty() {
        return Err("cannot export empty mesh to PLY".into());
    }
    let vcolor = has_vcolor(mesh);
    let coloured = vcolor || !mesh.materials.is_empty();
    // (source vertex, colour) -> written vertex, in first-use order
    let mut index: HashMap<(usize, [u8; 4]), u32> = HashMap::new();
    let mut out_verts: Vec<(usize, [u8; 4])> = Vec::new();
    let mut faces: Vec<[u32; 3]> = Vec::with_capacity(tris.len());
    for t in &tris {
        let slot = mat_slot(mesh, t.face);
        let mat = material(mesh, slot);
        // without materials, vertex colours stand alone (glTF's white default material)
        let base = if mesh.materials.is_empty() { [1.0, 1.0, 1.0, 1.0] } else { mat.color };
        let vs = t.verts(mesh);
        let mut tri = [0u32; 3];
        for k in 0..3 {
            let rgba = if coloured {
                let c = corner_color(mesh, t.face, t.corners[k]).unwrap_or([1.0; 4]);
                let q = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
                [q(base[0] * c[0]), q(base[1] * c[1]), q(base[2] * c[2]), q(base[3] * c[3])]
            } else {
                [0; 4]
            };
            let key = (vs[k], rgba);
            tri[k] = *index.entry(key).or_insert_with(|| {
                out_verts.push(key);
                (out_verts.len() - 1) as u32
            });
        }
        faces.push(tri);
    }
    let alpha = coloured && out_verts.iter().any(|(_, c)| c[3] < 255);
    let mut header = format!(
        "ply\nformat binary_little_endian 1.0\ncomment {}\nelement vertex {}\nproperty float x\nproperty float y\nproperty float z\n",
        crate::GENERATOR,
        out_verts.len()
    );
    if coloured {
        header.push_str("property uchar red\nproperty uchar green\nproperty uchar blue\n");
        if alpha {
            header.push_str("property uchar alpha\n");
        }
    }
    header.push_str(&format!("element face {}\nproperty list uchar int vertex_indices\nend_header\n", faces.len()));
    let vsize = 12 + if coloured { 3 + usize::from(alpha) } else { 0 };
    let mut out = Vec::with_capacity(header.len() + out_verts.len() * vsize + faces.len() * 13);
    out.extend_from_slice(header.as_bytes());
    for (vi, c) in &out_verts {
        for x in mesh.verts[*vi].to_f32_array() {
            out.extend_from_slice(&x.to_le_bytes());
        }
        if coloured {
            out.extend_from_slice(&c[..if alpha { 4 } else { 3 }]);
        }
    }
    for f in &faces {
        out.push(3);
        for i in f {
            out.extend_from_slice(&(*i as i32).to_le_bytes());
        }
    }
    Ok(out)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Scalar {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl Scalar {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "char" | "int8" => Self::I8,
            "uchar" | "uint8" => Self::U8,
            "short" | "int16" => Self::I16,
            "ushort" | "uint16" => Self::U16,
            "int" | "int32" => Self::I32,
            "uint" | "uint32" => Self::U32,
            "float" | "float32" => Self::F32,
            "double" | "float64" => Self::F64,
            _ => return None,
        })
    }

    fn size(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    /// Full scale of an integer colour channel (`None` for floats, read as `0..1`).
    fn colour_max(self) -> Option<f64> {
        match self {
            Self::U8 | Self::I8 => Some(255.0),
            Self::U16 | Self::I16 => Some(65535.0),
            Self::U32 | Self::I32 => Some(4_294_967_295.0),
            Self::F32 | Self::F64 => None,
        }
    }
}

struct Property {
    name: String,
    ty: Scalar,
    /// `Some(count type)` for a list property.
    list: Option<Scalar>,
}

struct Element {
    name: String,
    count: usize,
    props: Vec<Property>,
}

#[derive(Clone, Copy, PartialEq)]
enum Encoding {
    Ascii,
    Le,
    Be,
}

/// The values of the body, read one at a time in the header's order.
struct Body<'a> {
    bytes: &'a [u8],
    pos: usize,
    enc: Encoding,
}

impl Body<'_> {
    fn next(&mut self, ty: Scalar) -> Result<f64, String> {
        if self.enc == Encoding::Ascii {
            let b = self.bytes;
            while self.pos < b.len() && b[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            let start = self.pos;
            while self.pos < b.len() && !b[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            if start == self.pos {
                return Err("PLY data ends early".into());
            }
            let tok = std::str::from_utf8(&b[start..self.pos]).map_err(|_| "PLY ASCII data is not text")?;
            return tok.parse::<f64>().map_err(|_| format!("PLY value '{tok}' is not a number"));
        }
        let n = ty.size();
        let raw = self.bytes.get(self.pos..self.pos + n).ok_or("PLY data ends early")?;
        self.pos += n;
        let mut a = [0u8; 8];
        a[..n].copy_from_slice(raw);
        if self.enc == Encoding::Be {
            a[..n].reverse();
        }
        Ok(match ty {
            Scalar::I8 => f64::from(a[0] as i8),
            Scalar::U8 => f64::from(a[0]),
            Scalar::I16 => f64::from(i16::from_le_bytes([a[0], a[1]])),
            Scalar::U16 => f64::from(u16::from_le_bytes([a[0], a[1]])),
            Scalar::I32 => f64::from(i32::from_le_bytes([a[0], a[1], a[2], a[3]])),
            Scalar::U32 => f64::from(u32::from_le_bytes([a[0], a[1], a[2], a[3]])),
            Scalar::F32 => f64::from(f32::from_le_bytes([a[0], a[1], a[2], a[3]])),
            Scalar::F64 => f64::from_le_bytes(a),
        })
    }
}

/// The header: encoding, elements, and where the body starts.
fn parse_header(bytes: &[u8]) -> Result<(Encoding, Vec<Element>, usize), String> {
    if !bytes.starts_with(b"ply\n") && !bytes.starts_with(b"ply\r\n") {
        return Err("not a PLY file (expected 'ply' on the first line)".into());
    }
    const END: &[u8] = b"end_header";
    let limit = bytes.len().min(1 << 20);
    let at = bytes[..limit].windows(END.len()).position(|w| w == END).ok_or("PLY header has no end_header")?;
    let mut body = at + END.len();
    if bytes.get(body) == Some(&b'\r') {
        body += 1;
    }
    if bytes.get(body) == Some(&b'\n') {
        body += 1;
    }
    let head = std::str::from_utf8(&bytes[..at]).map_err(|_| "PLY header is not text")?;
    let mut enc = None;
    let mut elements: Vec<Element> = Vec::new();
    for line in head.lines().skip(1) {
        let mut w = line.split_whitespace();
        match w.next() {
            Some("format") => {
                enc = Some(match w.next() {
                    Some("ascii") => Encoding::Ascii,
                    Some("binary_little_endian") => Encoding::Le,
                    Some("binary_big_endian") => Encoding::Be,
                    other => return Err(format!("PLY format '{}' is not ascii or binary", other.unwrap_or(""))),
                });
            }
            Some("element") => {
                let name = w.next().ok_or("PLY element without a name")?.to_string();
                let count = w.next().and_then(|c| c.parse::<usize>().ok()).ok_or_else(|| format!("PLY element '{name}' without a count"))?;
                elements.push(Element { name, count, props: Vec::new() });
            }
            Some("property") => {
                let el = elements.last_mut().ok_or("PLY property before any element")?;
                let first = w.next().ok_or("PLY property without a type")?;
                let prop = if first == "list" {
                    let count = w.next().and_then(Scalar::parse).ok_or("PLY list property with an unknown count type")?;
                    let ty = w.next().and_then(Scalar::parse).ok_or("PLY list property with an unknown item type")?;
                    if matches!(count, Scalar::F32 | Scalar::F64) {
                        return Err("PLY list count type must be an integer".into());
                    }
                    Property { name: w.next().unwrap_or("").to_string(), ty, list: Some(count) }
                } else {
                    let ty = Scalar::parse(first).ok_or_else(|| format!("PLY property type '{first}' is unknown"))?;
                    Property { name: w.next().unwrap_or("").to_string(), ty, list: None }
                };
                el.props.push(prop);
            }
            _ => {} // comment, obj_info, blank
        }
    }
    Ok((enc.ok_or("PLY header has no format line")?, elements, body))
}

/// Indices of the colour properties of an element: red, green, blue, alpha.
fn colour_props(el: &Element) -> Option<[Option<usize>; 4]> {
    let find = |names: &[&str]| el.props.iter().position(|p| p.list.is_none() && names.contains(&p.name.as_str()));
    let r = find(&["red", "r", "diffuse_red"])?;
    let g = find(&["green", "g", "diffuse_green"])?;
    let b = find(&["blue", "b", "diffuse_blue"])?;
    Some([Some(r), Some(g), Some(b), find(&["alpha", "a", "diffuse_alpha"])])
}

fn colour_of(vals: &[f64], el: &Element, idx: &[Option<usize>; 4]) -> [f32; 4] {
    let ch = |k: usize, default: f32| match idx[k] {
        Some(i) => {
            let v = match el.props[i].ty.colour_max() {
                Some(max) => vals[i] / max,
                None => vals[i],
            };
            if v.is_finite() { v.clamp(0.0, 1.0) as f32 } else { default }
        }
        None => default,
    };
    [ch(0, 1.0), ch(1, 1.0), ch(2, 1.0), ch(3, 1.0)]
}

/// One face read from a file: its vertex indices and its colour, if it has one.
type FaceIn = (SmallVec<[usize; 4]>, Option<[f32; 4]>);

/// Read a PLY file (ASCII or binary) into one mesh: the `vertex` element's x, y, z (and colours),
/// the `face` element's `vertex_indices` (or `vertex_index`) polygons (and colours). Vertices at
/// the same position are welded; vertex or face colours become per-corner colours (`vcolor()`).
/// Other elements and properties are skipped.
pub fn read_ply(bytes: &[u8]) -> Result<PolyMesh, String> {
    if bytes.len() > MAX_BYTES {
        return Err(format!("PLY exceeds max size ({MAX_BYTES} bytes)"));
    }
    let (enc, elements, start) = parse_header(bytes)?;
    let mut body = Body { bytes, pos: start, enc };
    let mut points: Vec<Vec3> = Vec::new();
    let mut point_colours: Vec<[f32; 4]> = Vec::new();
    let mut polys: Vec<FaceIn> = Vec::new();
    let mut bb = Aabb::empty();
    for el in &elements {
        if el.props.is_empty() {
            continue;
        }
        let is_vertex = el.name == "vertex";
        let is_face = el.name == "face";
        let xyz = if is_vertex {
            let at = |n: &str| el.props.iter().position(|p| p.list.is_none() && p.name == n);
            match (at("x"), at("y"), at("z")) {
                (Some(x), Some(y), Some(z)) => Some([x, y, z]),
                _ => return Err("PLY vertex element has no x, y, z".into()),
            }
        } else {
            None
        };
        if is_vertex && el.count > MAX_VERTS {
            return Err(format!("PLY has {} vertices, over the import budget ({MAX_VERTS})", el.count));
        }
        if is_face && el.count > MAX_FACES {
            return Err(format!("PLY has {} faces, over the import budget ({MAX_FACES})", el.count));
        }
        let colours = if is_vertex || is_face { colour_props(el) } else { None };
        let list_at = if is_face {
            Some(
                el.props
                    .iter()
                    .position(|p| p.list.is_some() && (p.name == "vertex_indices" || p.name == "vertex_index"))
                    .ok_or("PLY face element has no vertex_indices list")?,
            )
        } else {
            None
        };
        let mut vals = vec![0.0f64; el.props.len()];
        let mut list: SmallVec<[usize; 4]> = SmallVec::new();
        for _ in 0..el.count {
            for (pi, p) in el.props.iter().enumerate() {
                if let Some(count_ty) = p.list {
                    let n = body.next(count_ty)?;
                    if !(0.0..=MAX_FACE_VERTS as f64).contains(&n) {
                        return Err(format!("PLY list of {n} items in '{}'", el.name));
                    }
                    let keep = Some(pi) == list_at;
                    if keep {
                        list.clear();
                    }
                    for _ in 0..n as usize {
                        let v = body.next(p.ty)?;
                        if keep {
                            if !(v >= 0.0 && v.fract() == 0.0) {
                                return Err(format!("PLY face index {v} is not a vertex index"));
                            }
                            list.push(v as usize);
                        }
                    }
                } else {
                    vals[pi] = body.next(p.ty)?;
                }
            }
            if let Some([x, y, z]) = xyz {
                let p = Vec3::new(vals[x], vals[y], vals[z]);
                if !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()) {
                    return Err("PLY contains a non-finite vertex".into());
                }
                bb.include(p);
                points.push(p);
                if let Some(idx) = &colours {
                    point_colours.push(colour_of(&vals, el, idx));
                }
            } else if is_face {
                let colour = colours.as_ref().map(|idx| colour_of(&vals, el, idx));
                polys.push((list.clone(), colour));
            }
        }
    }
    if points.is_empty() {
        return Err("PLY has no vertices".into());
    }
    let quant = crate::import::weld_quant_from_aabb(&bb);
    let mut mesh = PolyMesh::new();
    let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(points.len());
    let any_colour = !point_colours.is_empty() || polys.iter().any(|(_, c)| c.is_some());
    for (poly, face_colour) in polys {
        let mut fv: SmallVec<[usize; 4]> = SmallVec::new();
        let mut cols: Vec<[f32; 4]> = Vec::new();
        for vi in poly {
            let p = *points.get(vi).ok_or_else(|| format!("PLY face index {vi} out of range ({} vertices)", points.len()))?;
            let w = *weld.entry(crate::import::weld_key_q(p, quant)).or_insert_with(|| mesh.add_vert(p));
            if fv.last() == Some(&w) {
                continue;
            }
            fv.push(w);
            cols.push(point_colours.get(vi).copied().or(face_colour).unwrap_or([1.0; 4]));
        }
        if fv.len() >= 3 && fv.first() == fv.last() {
            fv.pop();
            cols.pop();
        }
        if fv.len() < 3 {
            continue;
        }
        let fi = mesh.add_face(fv, 0, Some("imported"));
        if any_colour {
            mesh.faces[fi].colors = cols;
        }
    }
    if mesh.faces.is_empty() {
        return Err("PLY has no faces (a point cloud has no surface to model)".into());
    }
    crate::import::ensure_outward_winding_if_closed(&mut mesh);
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::make_box;

    #[test]
    fn binary_round_trip_keeps_the_solid() {
        let m = make_box(2.0, 3.0, 4.0, 0);
        let bytes = write_ply(&m).unwrap();
        assert!(bytes.starts_with(b"ply\nformat binary_little_endian 1.0\n"));
        let back = read_ply(&bytes).unwrap();
        assert_eq!(back.verts.len(), 8);
        assert_eq!(back.faces.len(), 12);
        assert!((back.signed_volume() - 24.0).abs() < 1e-4);
    }

    #[test]
    fn reads_ascii_and_big_endian_with_colours() {
        let ascii = "ply\nformat ascii 1.0\ncomment hi\nelement vertex 4\nproperty double x\nproperty double y\nproperty double z\n\
                     property uchar red\nproperty uchar green\nproperty uchar blue\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n\
                     0 0 0 255 0 0\n1 0 0 255 0 0\n1 1 0 0 255 0\n0 1 0 0 0 255\n4 0 1 2 3\n";
        let m = read_ply(ascii.as_bytes()).unwrap();
        assert_eq!((m.verts.len(), m.faces.len()), (4, 1));
        assert_eq!(m.faces[0].colors[2], [0.0, 1.0, 0.0, 1.0]);
        let mut be = b"ply\nformat binary_big_endian 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar uint vertex_indices\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n".to_vec();
        for v in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            for x in v {
                be.extend_from_slice(&x.to_be_bytes());
            }
        }
        be.push(3);
        for i in [0u32, 1, 2] {
            be.extend_from_slice(&i.to_be_bytes());
        }
        be.extend_from_slice(&[0, 0, 255]);
        let m = read_ply(&be).unwrap();
        assert_eq!((m.verts.len(), m.faces.len()), (3, 1));
        assert_eq!(m.verts[1], Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(m.faces[0].colors[0], [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn bad_files_are_errors_not_panics() {
        for bad in [
            &b"plx\n"[..],
            b"ply\nformat ascii 1.0\nelement vertex 1\nproperty float x\nend_header\n0\n",
            b"ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0 1 0 0 0 1 0\n3 0 1 7\n",
            b"ply\nformat binary_little_endian 1.0\nelement vertex 99\nproperty float x\nproperty float y\nproperty float z\nend_header\n\0\0",
            b"ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nend_header\n0 0 0 1 0 0 0 1 0\n",
        ] {
            assert!(read_ply(bad).is_err(), "{}", String::from_utf8_lossy(bad));
        }
    }
}
