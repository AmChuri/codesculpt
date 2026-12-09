//! `displace("texture.png", depth=, map="cyl"|"xy"|"box", where="sides"|"top"|"bottom"|"all",
//! repeat=(u, v), edge=)`: emboss a picture into a surface (weave, knurl, bark, lettering on a
//! curved pot). The mesh is split evenly (every triangle into four, shared midpoints, so no
//! cracks) until its edges are under `edge`, then the selected vertices move outward along their
//! normal by `depth * brightness`. Only vertices move, so a watertight solid stays watertight.

use crate::image_io::Gray;
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapMode {
    /// around the Z axis: u = angle, v = height
    Cyl,
    /// straight down: u = x, v = y over the part's footprint
    Xy,
    /// each face picks the axis it faces most (triplanar box mapping)
    Box,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Sides,
    Top,
    Bottom,
    All,
}

pub struct DisplaceOpts {
    pub depth: f64,
    pub map: MapMode,
    pub region: Region,
    pub repeat: (f64, f64),
    /// Target max edge length after refinement (model units); 0 = auto.
    pub edge: f64,
    pub invert: bool,
    pub max_faces: usize,
}

fn sample(img: &Gray, u: f64, v: f64) -> f64 {
    // bilinear, wrapping in u and v
    let fu = u.rem_euclid(1.0) * img.w as f64 - 0.5;
    let fv = (1.0 - v.rem_euclid(1.0)) * img.h as f64 - 0.5; // image row 0 is the top
    let (x0, y0) = (fu.floor(), fv.floor());
    let (tx, ty) = (fu - x0, fv - y0);
    let px = |x: f64, y: f64| {
        let xi = (x as i64).rem_euclid(img.w as i64) as usize;
        let yi = (y as i64).rem_euclid(img.h as i64) as usize;
        img.v[yi * img.w + xi]
    };
    let a = px(x0, y0) * (1.0 - tx) + px(x0 + 1.0, y0) * tx;
    let b = px(x0, y0 + 1.0) * (1.0 - tx) + px(x0 + 1.0, y0 + 1.0) * tx;
    a * (1.0 - ty) + b * ty
}

/// Split edges of the faces that `keep` accepts (by face normal) until they are under `edge` or
/// the face budget would be exceeded. Neighbouring faces split along the shared edges too (shared
/// midpoints, so no cracks); faces away from the textured region stay coarse.
fn refine(m: &PolyMesh, edge: f64, max_faces: usize, keep: &dyn Fn(Vec3) -> bool) -> PolyMesh {
    let t = m.triangulated();
    let mut verts = t.verts.clone();
    let mut tris: Vec<[usize; 3]> = t.faces.iter().map(|f| [f.verts[0], f.verts[1], f.verts[2]]).collect();
    let mut region: Vec<bool> = tris
        .iter()
        .map(|tr| keep((verts[tr[1]] - verts[tr[0]]).cross(verts[tr[2]] - verts[tr[0]])))
        .collect();
    loop {
        // edges to split: long edges of region faces
        let mut split: HashMap<(usize, usize), usize> = HashMap::new();
        for (tr, &r) in tris.iter().zip(&region) {
            if !r {
                continue;
            }
            for k in 0..3 {
                let (a, b) = (tr[k], tr[(k + 1) % 3]);
                if (verts[a] - verts[b]).len() > edge {
                    split.entry((a.min(b), a.max(b))).or_insert(usize::MAX);
                }
            }
        }
        if split.is_empty() || tris.len() + 3 * split.len() > max_faces {
            break;
        }
        for (&(a, b), v) in split.iter_mut() {
            verts.push((verts[a] + verts[b]) * 0.5);
            *v = verts.len() - 1;
        }
        let mid = |a: usize, b: usize| split.get(&(a.min(b), a.max(b))).copied();
        let mut next = Vec::with_capacity(tris.len() * 2);
        let mut next_r = Vec::with_capacity(tris.len() * 2);
        for (tr, &r) in tris.iter().zip(&region) {
            let ms: [Option<usize>; 3] = [mid(tr[0], tr[1]), mid(tr[1], tr[2]), mid(tr[2], tr[0])];
            let n = ms.iter().filter(|m| m.is_some()).count();
            let mut push = |t: [usize; 3]| {
                next.push(t);
                next_r.push(r);
            };
            match n {
                0 => push(*tr),
                3 => {
                    let (m0, m1, m2) = (ms[0].unwrap_or(0), ms[1].unwrap_or(0), ms[2].unwrap_or(0));
                    push([tr[0], m0, m2]);
                    push([m0, tr[1], m1]);
                    push([m2, m1, tr[2]]);
                    push([m0, m1, m2]);
                }
                1 => {
                    // rotate so the split edge is v0-v1
                    let k = (0..3).find(|&k| ms[k].is_some()).unwrap_or(0);
                    let (v0, v1, v2) = (tr[k], tr[(k + 1) % 3], tr[(k + 2) % 3]);
                    let m = ms[k].unwrap_or(0);
                    push([v0, m, v2]);
                    push([m, v1, v2]);
                }
                _ => {
                    // rotate so the unsplit edge is v2-v0
                    let k = (0..3).find(|&k| ms[(k + 2) % 3].is_none()).unwrap_or(0);
                    let (v0, v1, v2) = (tr[k], tr[(k + 1) % 3], tr[(k + 2) % 3]);
                    let (m0, m1) = (ms[k].unwrap_or(0), ms[(k + 1) % 3].unwrap_or(0));
                    push([m0, v1, m1]);
                    push([v0, m0, m1]);
                    push([v0, m1, v2]);
                }
            }
        }
        tris = next;
        region = next_r;
    }
    let mut out = PolyMesh::new();
    out.verts = verts;
    out.materials = m.materials.clone();
    for tr in tris {
        out.add_face(vec![tr[0], tr[1], tr[2]], 0, Some("displaced"));
    }
    out
}

pub fn displace(mesh: &PolyMesh, img: &Gray, o: &DisplaceOpts, op_id: u32) -> Result<PolyMesh, String> {
    if !o.depth.is_finite() || o.depth == 0.0 {
        return Err("displace: depth must be a non-zero number".into());
    }
    let bb = mesh.aabb();
    if !bb.is_valid() {
        return Err("displace: empty mesh".into());
    }
    let size = bb.size();
    let edge = if o.edge > 0.0 { o.edge } else { (size.x.max(size.y).max(size.z) / 150.0).max(o.depth.abs() * 0.75) };
    // faces in the region decide which vertices move: a vertex moves only when every face around
    // it is in the region (rims and creases stay put, so edges stay crisp and the top stays flat)
    let in_region = |n: Vec3| -> bool {
        let l = n.len();
        if l < 1e-18 {
            return false;
        }
        let nz = n.z / l;
        match o.region {
            Region::All => true,
            Region::Sides => nz.abs() < 0.7,
            Region::Top => nz >= 0.7,
            Region::Bottom => nz <= -0.7,
        }
    };
    let mut m = refine(mesh, edge, o.max_faces.max(1000), &in_region);
    for f in &mut m.faces {
        f.op_id = op_id;
    }
    let mut nrm = vec![Vec3::ZERO; m.verts.len()];
    let mut blocked = vec![false; m.verts.len()];
    // per-vertex bend: how far the surrounding face normals turn (used to fade the texture where
    // the surface curves tightly, e.g. inside a neck-to-lip turn, so neighbours cannot fold over)
    let mut fnorm: Vec<Vec3> = Vec::with_capacity(m.faces.len());
    for f in &m.faces {
        let (a, b, c) = (f.verts[0], f.verts[1], f.verts[2]);
        let n = (m.verts[b] - m.verts[a]).cross(m.verts[c] - m.verts[a]);
        let inside = in_region(n);
        let ln = n.len();
        fnorm.push(if ln > 1e-18 { n * (1.0 / ln) } else { Vec3::ZERO });
        for v in [a, b, c] {
            nrm[v] += n;
            if !inside {
                blocked[v] = true;
            }
        }
    }
    // smooth the push directions over the neighbourhood (concave turns stop folding neighbours
    // into each other), a few Laplacian rounds over the mesh edges
    let mut nb: Vec<Vec<usize>> = vec![Vec::new(); m.verts.len()];
    for f in &m.faces {
        for k in 0..3 {
            let (a, b) = (f.verts[k], f.verts[(k + 1) % 3]);
            nb[a].push(b);
            nb[b].push(a);
        }
    }
    let mut sn: Vec<Vec3> = nrm.iter().map(|n| { let l = n.len(); if l > 1e-18 { *n * (1.0 / l) } else { Vec3::ZERO } }).collect();
    for _ in 0..6 {
        let prev = sn.clone();
        for (i, list) in nb.iter().enumerate() {
            let mut acc = prev[i] * 2.0;
            for &j in list {
                acc += prev[j];
            }
            let l = acc.len();
            if l > 1e-18 {
                sn[i] = acc * (1.0 / l);
            }
        }
    }
    let mut bend = vec![0.0f64; m.verts.len()];
    for (fi, f) in m.faces.iter().enumerate() {
        for &v in f.verts.iter() {
            let l = nrm[v].len();
            if l > 1e-18 {
                bend[v] = bend[v].max(1.0 - fnorm[fi].dot(nrm[v] * (1.0 / l)));
            }
        }
    }
    // fade: full depth on gentle surfaces, none where neighbouring faces turn by more than ~25 deg
    let fade = |b: f64| (1.0 - b / 0.09).clamp(0.0, 1.0);
    let c = bb.center();
    let (ru, rv) = o.repeat;
    let mut moved = 0usize;
    let mut newv = m.verts.clone();
    for (i, p) in m.verts.iter().enumerate() {
        let l = nrm[i].len();
        if l < 1e-18 {
            continue;
        }
        let n = nrm[i] * (1.0 / l);
        if blocked[i] {
            continue;
        }
        if o.map == MapMode::Cyl && o.region == Region::Sides {
            // only the outside: the inner wall of a hollow pot faces the axis
            let (rx, ry) = (p.x - c.x, p.y - c.y);
            let rl = rx.hypot(ry);
            if rl < 1e-12 || (n.x * rx + n.y * ry) / rl < 0.2 {
                continue;
            }
        }
        let (u, v) = match o.map {
            MapMode::Cyl => ((p.y - c.y).atan2(p.x - c.x) / std::f64::consts::TAU + 0.5, (p.z - bb.min.z) / size.z.max(1e-12)),
            MapMode::Xy => ((p.x - bb.min.x) / size.x.max(1e-12), (p.y - bb.min.y) / size.y.max(1e-12)),
            MapMode::Box => {
                let (ax, ay, az) = (n.x.abs(), n.y.abs(), n.z.abs());
                let s = size.x.max(size.y).max(size.z).max(1e-12);
                if az >= ax && az >= ay {
                    ((p.x - bb.min.x) / s, (p.y - bb.min.y) / s)
                } else if ax >= ay {
                    ((p.y - bb.min.y) / s, (p.z - bb.min.z) / s)
                } else {
                    ((p.x - bb.min.x) / s, (p.z - bb.min.z) / s)
                }
            }
        };
        let mut val = sample(img, u * ru, v * rv);
        if o.invert {
            val = 1.0 - val;
        }
        // flat regions push straight along their normal (smoothing would tilt rim vertices sideways)
        let dir = if matches!(o.region, Region::Top | Region::Bottom) { n } else { sn[i] };
        let mut q = *p + dir * (o.depth * val * fade(bend[i]));
        // never push below the base (the part keeps standing on the bed); side textures also stay
        // under the top so rims stay level, a textured top may rise above it
        q.z = q.z.max(bb.min.z);
        if o.region == Region::Sides {
            q.z = q.z.min(bb.max.z);
        }
        newv[i] = q;
        moved += 1;
    }
    if moved == 0 {
        return Err("displace: no vertices in the selected region (where=)".into());
    }
    m.verts = newv;
    Ok(m)
}

/// Built-in seamless patterns (one tile, 0..1 height): knurl, weave, ribs, dots, brick.
pub fn pattern(name: &str) -> Result<Gray, String> {
    let n = 128usize;
    let tri = |x: f64| 1.0 - 2.0 * (x.rem_euclid(1.0) - 0.5).abs(); // 0 at edges, 1 in the middle
    let mut v = vec![0.0; n * n];
    for y in 0..n {
        for x in 0..n {
            let (u, w) = ((x as f64 + 0.5) / n as f64, (y as f64 + 0.5) / n as f64);
            v[y * n + x] = match name {
                "knurl" => tri(u + w).min(tri(u - w)),
                "ribs" => 0.5 + 0.5 * (std::f64::consts::TAU * u).cos(),
                "dots" => {
                    let d = ((u - 0.5).powi(2) + (w - 0.5).powi(2)).sqrt();
                    (1.0 - (d / 0.38).powi(2)).max(0.0).sqrt()
                }
                "brick" => {
                    let row = (w * 2.0).floor();
                    let uu = (u + if row as i64 % 2 == 1 { 0.5 } else { 0.0 }).rem_euclid(1.0);
                    let (bu, bw) = (tri(uu * 1.0 + 0.5), tri(w * 2.0 + 0.5));
                    if bu < 0.08 || bw < 0.16 { 0.0 } else { 1.0 }
                }
                "weave" => {
                    // 2 x 2 basket weave: strands alternate over/under; each strand rounded across
                    let (cu, cw) = ((u * 2.0).floor() as i64, (w * 2.0).floor() as i64);
                    let (fu, fw) = ((u * 2.0).fract(), (w * 2.0).fract());
                    if (cu + cw) % 2 == 0 {
                        (std::f64::consts::PI * fw).sin() * (0.65 + 0.35 * (std::f64::consts::PI * fu).sin())
                    } else {
                        (std::f64::consts::PI * fu).sin() * (0.65 + 0.35 * (std::f64::consts::PI * fw).sin())
                    }
                }
                other => return Err(format!("displace: unknown pattern '{other}' (knurl, weave, ribs, dots, brick) or give a .png/.pgm file")),
            };
        }
    }
    Ok(Gray { w: n, h: n, v, alpha: None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::make_cylinder;
    use crate::MeshInvariants;

    #[test]
    fn dots_on_a_flat_top_rise_above_it() {
        let b = crate::primitives::make_box(30.0, 30.0, 3.0, 1);
        let o = DisplaceOpts { depth: 0.4, map: MapMode::Xy, region: Region::Top, repeat: (6.0, 6.0), edge: 0.0, invert: false, max_faces: 400_000 };
        let m = displace(&b, &pattern("dots").unwrap(), &o, 2).unwrap();
        let inv = crate::MeshInvariants::compute(&m);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
        assert!(!crate::boolean::has_self_intersections(&m));
        assert!(inv.volume > 2700.0 + 1.0, "vol {}", inv.volume);
        assert!((inv.size[2] - 3.4).abs() < 0.05, "height {}", inv.size[2]);
    }

    #[test]
    fn knurled_cylinder_stays_watertight_and_grows() {
        // 2x2 checker
        let img = Gray { w: 2, h: 2, v: vec![1.0, 0.0, 0.0, 1.0], alpha: None };
        let base = make_cylinder(10.0, 20.0, 64, 1);
        let o = DisplaceOpts { depth: 0.6, map: MapMode::Cyl, region: Region::Sides, repeat: (24.0, 8.0), edge: 1.0, invert: false, max_faces: 400_000 };
        let m = displace(&base, &img, &o, 2).unwrap();
        let inv = MeshInvariants::compute(&m);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
        let v0 = MeshInvariants::compute(&base).volume;
        assert!(inv.volume > v0 && inv.volume < v0 * 1.13, "{} vs {v0}", inv.volume);
        // top and bottom untouched
        assert!((inv.size[2] - 20.0).abs() < 1e-9);
    }
}
