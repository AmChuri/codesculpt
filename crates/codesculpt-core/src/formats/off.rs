//! Object File Format (`.off`, Geomview): ASCII export (`OFF`, triangles, full-precision
//! coordinates) and import of `OFF`, `COFF`, `NOFF` and `CNOFF` files with polygon faces and
//! optional face colours. No unit field: coordinates are model units both ways, Z-up as modelled.

use std::collections::HashMap;
use std::fmt::Write as _;

use smallvec::SmallVec;

use super::tris::triangles;
use crate::math::{Aabb, Vec3};
use crate::mesh::PolyMesh;

const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_FACES: usize = 200_000;
const MAX_VERTS: usize = 3 * MAX_FACES;
const MAX_FACE_VERTS: usize = 4096;

/// ASCII `OFF` of `mesh`: the vertices faces use, then one triangle per face triangle.
pub fn write_off(mesh: &PolyMesh) -> Result<Vec<u8>, String> {
    let tris = triangles(mesh);
    if tris.is_empty() {
        return Err("cannot export empty mesh to OFF".into());
    }
    // only the vertices a face uses, in their model order
    let mut used = vec![false; mesh.verts.len()];
    for t in &tris {
        for v in t.verts(mesh) {
            used[v] = true;
        }
    }
    let mut remap = vec![0usize; mesh.verts.len()];
    let mut n = 0usize;
    for (i, u) in used.iter().enumerate() {
        if *u {
            remap[i] = n;
            n += 1;
        }
    }
    let mut s = String::with_capacity(n * 40 + tris.len() * 24 + 32);
    let _ = writeln!(s, "OFF\n{n} {} 0", tris.len());
    for (v, u) in mesh.verts.iter().zip(&used) {
        if *u {
            let _ = writeln!(s, "{} {} {}", v.x + 0.0, v.y + 0.0, v.z + 0.0);
        }
    }
    for t in &tris {
        let [a, b, c] = t.verts(mesh);
        let _ = writeln!(s, "3 {} {} {}", remap[a], remap[b], remap[c]);
    }
    Ok(s.into_bytes())
}

/// Read an OFF file into one mesh. The header keyword may carry `C` (vertex colours), `N`
/// (vertex normals, skipped) and `ST` (texture coordinates, skipped) prefixes; counts may follow
/// it on the same line; `#` starts a comment. Face lines may end with a colour (`r g b [a]`,
/// `0..1` floats or `0..255` integers). Vertices at the same position are welded.
pub fn read_off(bytes: &[u8]) -> Result<PolyMesh, String> {
    if bytes.len() > MAX_BYTES {
        return Err(format!("OFF exceeds max size ({MAX_BYTES} bytes)"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "OFF is not text (binary OFF is not read)")?;
    let mut lines = text.lines().map(|l| l.split('#').next().unwrap_or("").trim()).filter(|l| !l.is_empty());
    let first = lines.next().ok_or("empty OFF file")?;
    let mut words = first.split_whitespace();
    let key = words.next().unwrap_or("");
    let flags = key.strip_suffix("OFF").ok_or_else(|| format!("not an OFF file (first word '{key}', expected OFF)"))?;
    if flags.contains('4') || flags.contains("n") {
        return Err(format!("{key} files (4D or n-dimensional) are not read"));
    }
    let (has_st, has_c, has_n) = (flags.contains("ST"), flags.contains('C'), flags.contains('N'));
    if words.clone().any(|w| w == "BINARY") || lines.clone().next() == Some("BINARY") {
        return Err("binary OFF is not read; write it as ASCII".into());
    }
    let on_header: Vec<&str> = words.collect();
    let counts: Vec<&str> = if on_header.is_empty() {
        lines.next().ok_or("OFF has no counts line")?.split_whitespace().collect()
    } else {
        on_header
    };
    let num = |s: Option<&&str>, what: &str| -> Result<usize, String> {
        s.and_then(|s| s.parse::<usize>().ok()).ok_or_else(|| format!("OFF {what} count is missing or not a number"))
    };
    let nv = num(counts.first(), "vertex")?;
    let nf = num(counts.get(1), "face")?;
    if nv > MAX_VERTS {
        return Err(format!("OFF has {nv} vertices, over the import budget ({MAX_VERTS})"));
    }
    if nf > MAX_FACES {
        return Err(format!("OFF has {nf} faces, over the import budget ({MAX_FACES})"));
    }
    let per_vertex = 3 + if has_n { 3 } else { 0 } + if has_c { 4 } else { 0 } + if has_st { 2 } else { 0 };
    let mut points = Vec::with_capacity(nv);
    let mut bb = Aabb::empty();
    for i in 0..nv {
        let line = lines.next().ok_or_else(|| format!("OFF ends after {i} of {nv} vertices"))?;
        let vals: Vec<f64> = line.split_whitespace().take(per_vertex).map(|w| w.parse::<f64>()).collect::<Result<_, _>>().map_err(|_| format!("OFF vertex line '{line}' is not numbers"))?;
        if vals.len() < 3 {
            return Err(format!("OFF vertex line '{line}' has fewer than 3 numbers"));
        }
        let p = Vec3::new(vals[0], vals[1], vals[2]);
        if !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()) {
            return Err("OFF contains a non-finite vertex".into());
        }
        bb.include(p);
        points.push(p);
    }
    let quant = crate::import::weld_quant_from_aabb(&bb);
    let mut mesh = PolyMesh::new();
    let mut weld: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(points.len());
    let mut coloured = false;
    let mut face_colours: Vec<Option<[f32; 4]>> = Vec::new();
    for i in 0..nf {
        let line = lines.next().ok_or_else(|| format!("OFF ends after {i} of {nf} faces"))?;
        let mut w = line.split_whitespace();
        let k = w.next().and_then(|s| s.parse::<usize>().ok()).ok_or_else(|| format!("OFF face line '{line}' has no vertex count"))?;
        if k > MAX_FACE_VERTS {
            return Err(format!("OFF face with {k} vertices"));
        }
        let mut fv: SmallVec<[usize; 4]> = SmallVec::new();
        for _ in 0..k {
            let vi = w.next().and_then(|s| s.parse::<usize>().ok()).ok_or_else(|| format!("OFF face line '{line}' is short of indices"))?;
            let p = *points.get(vi).ok_or_else(|| format!("OFF face index {vi} out of range ({nv} vertices)"))?;
            let id = *weld.entry(crate::import::weld_key_q(p, quant)).or_insert_with(|| mesh.add_vert(p));
            if fv.last() != Some(&id) {
                fv.push(id);
            }
        }
        if fv.len() >= 3 && fv.first() == fv.last() {
            fv.pop();
        }
        let rest: Vec<f64> = w.filter_map(|s| s.parse::<f64>().ok()).collect();
        let colour = (rest.len() >= 3).then(|| {
            let scale = if rest.iter().take(4).any(|x| *x > 1.0) { 255.0 } else { 1.0 };
            let ch = |j: usize| rest.get(j).map_or(1.0, |x| (x / scale).clamp(0.0, 1.0) as f32);
            [ch(0), ch(1), ch(2), ch(3)]
        });
        if fv.len() < 3 {
            continue;
        }
        coloured |= colour.is_some();
        mesh.add_face(fv, 0, Some("imported"));
        face_colours.push(colour);
    }
    if mesh.faces.is_empty() {
        return Err("OFF has no faces".into());
    }
    if coloured {
        for (f, c) in mesh.faces.iter_mut().zip(face_colours) {
            f.colors = vec![c.unwrap_or([1.0; 4]); f.verts.len()];
        }
    }
    crate::import::ensure_outward_winding_if_closed(&mut mesh);
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::make_box;

    #[test]
    fn round_trip_keeps_coordinates_exactly() {
        let mut m = make_box(2.0, 3.0, 4.0, 0);
        m.translate(Vec3::new(0.1, -0.2, 1.0 / 3.0));
        let back = read_off(&write_off(&m).unwrap()).unwrap();
        assert_eq!((back.verts.len(), back.faces.len()), (8, 12));
        assert!((back.signed_volume() - 24.0).abs() < 1e-9);
        let mut want = m.verts.clone();
        let mut got = back.verts;
        let key = |v: &Vec3| (v.x.to_bits(), v.y.to_bits(), v.z.to_bits());
        want.sort_by_key(key);
        got.sort_by_key(key);
        assert_eq!(want, got);
    }

    #[test]
    fn reads_counts_on_the_header_line_comments_and_face_colours() {
        let off = "OFF 4 1 0 # a quad\n0 0 0\n1 0 0\n1 1 0\n# comment line\n0 1 0\n4 0 1 2 3 255 0 0\n";
        let m = read_off(off.as_bytes()).unwrap();
        assert_eq!((m.verts.len(), m.faces.len()), (4, 1));
        assert_eq!(m.faces[0].colors[0], [1.0, 0.0, 0.0, 1.0]);
        let coff = "COFF\n3 1 0\n0 0 0 1 0 0 1\n1 0 0 1 0 0 1\n0 1 0 1 0 0 1\n3 0 1 2\n";
        assert_eq!(read_off(coff.as_bytes()).unwrap().faces.len(), 1);
    }

    #[test]
    fn bad_files_are_errors() {
        for bad in ["", "PLY\n", "OFF\n3 1 0\n0 0 0\n1 0 0\n", "OFF\n3 1 0\n0 0 0\n1 0 0\n0 1 0\n3 0 1 9\n", "OFF\n1 0 0\n0 0 x\n"] {
            assert!(read_off(bad.as_bytes()).is_err(), "{bad}");
        }
    }
}
