//! Lean print orientation: lay a part on its best flat face and drop it onto z = 0.
//!
//! Pure geometry, no printer profile. Candidate resting faces are the planar faces on the
//! part's outer support planes; each is scored by stability (centre of mass over the contact
//! patch), downward overhang area (> 45 deg from vertical) and contact area. A part without a
//! usable flat face (a sphere, an egg, a torus) instead rests on the facet of its convex hull that
//! leaves the least overhang while it still stands. The full DFM-scored search lives in
//! `codesculpt-print` (`auto_orient`).

use crate::math::Vec3;
use crate::PolyMesh;
use std::collections::HashMap;

/// Result of [`lay_flat`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayFlatInfo {
    /// The part was rotated (false = it already sat on its best face; it may still be moved to z = 0).
    pub rotated: bool,
    /// Original-space direction that now points down (-Z).
    pub down: Vec3,
    /// Area resting on the bed, in model units squared.
    pub contact_area: f64,
    /// Downward area steeper than 45 deg from vertical (would want support), model units squared.
    pub overhang_area: f64,
    /// The part has no usable flat face, so it rests on the convex-hull facet with the least
    /// overhang that still stands (it may touch the bed only at points or along an edge).
    pub curved: bool,
}

/// Overhang limit: faces whose normal points down more than this from horizontal need support.
const OVERHANG_SIN: f64 = std::f64::consts::FRAC_1_SQRT_2;
/// Faces within ~2 deg of the candidate direction count as one resting plane.
const COPLANAR_COS: f64 = 0.9994;
/// Most candidate faces scored (largest coplanar clusters first).
const MAX_CANDIDATES: usize = 48;
/// A flat resting face is usable when it covers at least this share of the surface.
const GOOD_BASE_SHARE: f64 = 0.01;
/// Most convex-hull facets scored for a part without a flat face (largest first).
const MAX_HULL_CANDIDATES: usize = 256;
/// A hull-facet pose stands when the centre of mass is over the footprint and the footprint is not
/// tiny next to the height: sqrt(footprint area) >= this x centre-of-mass height (an egg lies on
/// its side rather than balancing on its tip).
const MIN_FOOT_PER_HEIGHT: f64 = 0.05;

struct Score {
    cost: f64,
    contact: f64,
    overhang: f64,
    stable: bool,
}

/// Rotate `mesh` so its best resting face points down, then move it to sit on z = 0 with its
/// XY bounding-box centre unchanged. Keeps the current orientation unless another is clearly better.
pub fn lay_flat(mesh: &PolyMesh) -> (PolyMesh, LayFlatInfo) {
    let mut out = mesh.clone();
    let current = Vec3::new(0.0, 0.0, -1.0);
    let n_faces = mesh.faces.len();
    if n_faces == 0 || mesh.verts.is_empty() || mesh.verts.iter().any(|v| !v.is_finite()) {
        let info = LayFlatInfo { rotated: false, down: current, contact_area: 0.0, overhang_area: 0.0, curved: false };
        return (out, info);
    }
    let normals: Vec<Vec3> = (0..n_faces).map(|fi| mesh.face_normal(fi)).collect();
    let areas: Vec<f64> = (0..n_faces).map(|fi| mesh.face_area(fi)).collect();
    let centroids: Vec<Vec3> = (0..n_faces).map(|fi| mesh.face_centroid(fi)).collect();
    let total_area: f64 = areas.iter().sum();
    let bb = mesh.aabb();
    let diag = (bb.max - bb.min).len().max(1e-9);
    let tol = 1e-4 * diag;
    let com = surface_centroid(&centroids, &areas);

    // Candidate down directions: area-weighted normals of quantised normal buckets.
    let mut buckets: HashMap<(i32, i32, i32), (Vec3, f64)> = HashMap::new();
    for fi in 0..n_faces {
        let n = normals[fi];
        if !n.is_finite() || n.len_sq() < 0.5 || areas[fi] <= 0.0 {
            continue;
        }
        let key = ((n.x * 50.0).round() as i32, (n.y * 50.0).round() as i32, (n.z * 50.0).round() as i32);
        let e = buckets.entry(key).or_insert((Vec3::ZERO, 0.0));
        e.0 += n * areas[fi];
        e.1 += areas[fi];
    }
    let mut cands: Vec<(Vec3, f64)> = buckets
        .into_values()
        .filter(|(sum, _)| sum.len_sq() > 0.0)
        .map(|(sum, a)| (sum.normalized(), a))
        .collect();
    cands.sort_by(|a, b| b.1.total_cmp(&a.1).then(cmp_vec(a.0, b.0)));
    cands.truncate(MAX_CANDIDATES);

    let score = |down: Vec3| -> Score {
        let up = down * -1.0;
        let h0 = mesh.verts.iter().map(|v| v.dot(up)).fold(f64::INFINITY, f64::min);
        let mut contact = 0.0;
        let mut overhang = 0.0;
        let mut contact_pts: Vec<Vec3> = Vec::new();
        let mut contact_faces: Vec<usize> = Vec::new();
        for fi in 0..n_faces {
            let n = normals[fi];
            let on_bed = n.dot(down) > COPLANAR_COS && centroids[fi].dot(up) - h0 <= tol;
            if on_bed {
                contact += areas[fi];
                contact_faces.push(fi);
                for &vi in &mesh.faces[fi].verts {
                    if let Some(p) = mesh.verts.get(vi) {
                        contact_pts.push(*p);
                    }
                }
            } else if n.dot(up) < -OVERHANG_SIN {
                overhang += areas[fi];
            }
        }
        let stable = contact > 0.0 && com_over_patch(com, &contact_pts, down, tol);
        // Score the resting face with its holes filled: a window or a few bolt holes in a
        // bracket's big side do not make it a worse base than a smaller solid face.
        let support = filled_contact_area(mesh, &contact_faces, down).max(contact);
        let mut cost = overhang - support;
        if !stable {
            cost += 4.0 * total_area;
        }
        Score { cost, contact, overhang, stable }
    };

    let cur = score(current);
    let mut best = (current, cur.cost, cur.contact, cur.overhang, cur.stable);
    for &(down, _) in &cands {
        let s = score(down);
        if s.cost < best.1 {
            best = (down, s.cost, s.contact, s.overhang, s.stable);
        }
    }
    // Keep the current pose unless the best one is clearly better (stable output for re-runs).
    let margin = 1e-3 * total_area;
    let (mut down, mut contact_area, mut overhang_area, stable) = if cur.cost <= best.1 + margin {
        (current, cur.contact, cur.overhang, cur.stable)
    } else {
        (best.0, best.2, best.3, best.4)
    };
    // No usable flat face (a sphere only touches with one facet): rest on the hull facet that
    // leaves the least overhang instead.
    let mut curved = false;
    if !(stable && contact_area >= GOOD_BASE_SHARE * total_area) {
        if let Some((d, c, o)) = hull_rest(mesh, &normals, &areas, &centroids, com, total_area, tol) {
            (down, contact_area, overhang_area, curved) = (d, c, o, true);
        }
    }
    let rotated = down.dot(current) < COPLANAR_COS;
    if rotated {
        let m = rotation_to_neg_z(down);
        for v in &mut out.verts {
            *v = v.mul_mat3(&m);
        }
        out.textures_follow(&m, Vec3::ZERO);
        for s in &mut out.surfaces {
            *s = s.rotated_mat3(&m);
        }
    }
    let nb = out.aabb();
    if nb.is_valid() && bb.is_valid() {
        let shift = Vec3::new(
            0.5 * (bb.min.x + bb.max.x) - 0.5 * (nb.min.x + nb.max.x),
            0.5 * (bb.min.y + bb.max.y) - 0.5 * (nb.min.y + nb.max.y),
            -nb.min.z,
        );
        out.translate(shift);
    }
    (out, LayFlatInfo { rotated, down, contact_area, overhang_area, curved })
}

/// Best resting pose on a convex-hull facet: stands (centre of mass over a footprint that is not
/// tiny next to its height) with the least overhang, then the largest footprint. Keeps the current pose unless another is
/// clearly better. Returns (down, area of faces flat on the bed, overhang area).
fn hull_rest(
    mesh: &PolyMesh,
    normals: &[Vec3],
    areas: &[f64],
    centroids: &[Vec3],
    com: Vec3,
    total_area: f64,
    tol: f64,
) -> Option<(Vec3, f64, f64)> {
    let hull = convex_hull_3d(&mesh.verts);
    if hull.is_empty() {
        return None;
    }
    // Candidate directions: hull facet normals, coplanar facets merged, largest first.
    let mut facets: Vec<(Vec3, f64)> = hull
        .iter()
        .filter_map(|&[a, b, c]| {
            let cr = (mesh.verts[b] - mesh.verts[a]).cross(mesh.verts[c] - mesh.verts[a]);
            let l = cr.len();
            (l > 0.0 && l.is_finite()).then(|| (cr * (1.0 / l), 0.5 * l))
        })
        .collect();
    facets.sort_by(|a, b| b.1.total_cmp(&a.1).then(cmp_vec(a.0, b.0)));
    let mut cands: Vec<Vec3> = Vec::new();
    for (n, _) in facets {
        if cands.len() >= MAX_HULL_CANDIDATES {
            break;
        }
        if !cands.iter().any(|c| c.dot(n) > COPLANAR_COS) {
            cands.push(n);
        }
    }
    // (cost, area flat on the bed, overhang)
    let score = |down: Vec3| -> (f64, f64, f64) {
        let up = down * -1.0;
        let h0 = mesh.verts.iter().map(|v| v.dot(up)).fold(f64::INFINITY, f64::min);
        let contact: Vec<Vec3> = mesh.verts.iter().copied().filter(|v| v.dot(up) - h0 <= tol).collect();
        let overhang: f64 = (0..normals.len()).filter(|&fi| normals[fi].dot(up) < -OVERHANG_SIN).map(|fi| areas[fi]).sum();
        let (foot, inset) = footprint(com, &contact, down);
        let height = (com.dot(up) - h0).max(0.0);
        let stands = foot > 0.0 && inset >= -tol && foot.sqrt() >= MIN_FOOT_PER_HEIGHT * height;
        let cost = overhang - foot + if stands { 0.0 } else { 4.0 * total_area };
        let touch: f64 = (0..normals.len())
            .filter(|&fi| normals[fi].dot(down) > COPLANAR_COS && centroids[fi].dot(up) - h0 <= tol)
            .map(|fi| areas[fi])
            .sum();
        (cost, touch, overhang)
    };
    let current = Vec3::new(0.0, 0.0, -1.0);
    let cur = score(current);
    let mut best = (current, cur);
    for &d in &cands {
        let s = score(d);
        if s.0 < best.1 .0 {
            best = (d, s);
        }
    }
    let (down, (_, touch, overhang)) = if cur.0 <= best.1 .0 + 1e-3 * total_area { (current, cur) } else { best };
    Some((down, touch, overhang))
}

/// Footprint of `pts` seen along `down`: (area of their convex hull, how far the centre of mass
/// sits inside it; negative = outside).
fn footprint(com: Vec3, pts: &[Vec3], down: Vec3) -> (f64, f64) {
    let helper = if down.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
    let u = down.cross(helper).normalized();
    let v = down.cross(u).normalized();
    let mut p2: Vec<(f64, f64)> = pts.iter().map(|p| (p.dot(u), p.dot(v))).collect();
    let hull = convex_hull(&mut p2);
    if hull.len() < 3 {
        return (0.0, f64::NEG_INFINITY);
    }
    let q = (com.dot(u), com.dot(v));
    let n = hull.len();
    let mut area2 = 0.0;
    let mut inset = f64::INFINITY;
    for i in 0..n {
        let a = hull[i];
        let b = hull[(i + 1) % n];
        area2 += a.0 * b.1 - b.0 * a.1;
        let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-300);
        inset = inset.min(((b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0)) / len);
    }
    (0.5 * area2.abs(), inset)
}

/// Convex hull of a point set (quickhull with conflict lists): outward-wound triangles of point
/// indices. Empty when the points are flat or fewer than four.
fn convex_hull_3d(pts: &[Vec3]) -> Vec<[usize; 3]> {
    struct Face {
        v: [usize; 3],
        n: Vec3,
        d: f64,
        alive: bool,
        outside: Vec<usize>,
    }
    let idx: Vec<usize> = (0..pts.len()).filter(|&i| pts[i].is_finite()).collect();
    if idx.len() < 4 {
        return Vec::new();
    }
    let (mut lo, mut hi) = (Vec3::splat(f64::INFINITY), Vec3::splat(f64::NEG_INFINITY));
    for &i in &idx {
        lo = lo.min(pts[i]);
        hi = hi.max(pts[i]);
    }
    let eps = 1e-9 * (hi - lo).len().max(1e-12);
    // initial tetrahedron: widest pair of axis extremes, then farthest from that line and plane
    let mut ext = [idx[0]; 6];
    for &i in &idx {
        let p = pts[i];
        for (k, c) in [p.x, p.y, p.z].into_iter().enumerate() {
            let pick = |j: usize| [pts[j].x, pts[j].y, pts[j].z][k];
            if c < pick(ext[2 * k]) {
                ext[2 * k] = i;
            }
            if c > pick(ext[2 * k + 1]) {
                ext[2 * k + 1] = i;
            }
        }
    }
    let (mut i0, mut i1, mut far) = (ext[0], ext[1], -1.0);
    for a in 0..6 {
        for b in (a + 1)..6 {
            let d = (pts[ext[a]] - pts[ext[b]]).len_sq();
            if d > far {
                (i0, i1, far) = (ext[a], ext[b], d);
            }
        }
    }
    let line = (pts[i1] - pts[i0]).normalized();
    let off_line = |i: usize| {
        let w = pts[i] - pts[i0];
        (w - line * w.dot(line)).len()
    };
    let i2 = idx.iter().copied().max_by(|&a, &b| off_line(a).total_cmp(&off_line(b))).unwrap_or(i0);
    if off_line(i2) <= eps {
        return Vec::new();
    }
    let pn = (pts[i1] - pts[i0]).cross(pts[i2] - pts[i0]).normalized();
    let off_plane = |i: usize| (pts[i] - pts[i0]).dot(pn);
    let i3 = idx.iter().copied().max_by(|&a, &b| off_plane(a).abs().total_cmp(&off_plane(b).abs())).unwrap_or(i0);
    if off_plane(i3).abs() <= eps {
        return Vec::new();
    }
    let centre = (pts[i0] + pts[i1] + pts[i2] + pts[i3]) * 0.25;

    let mut faces: Vec<Face> = Vec::new();
    let mut edges: HashMap<(usize, usize), usize> = HashMap::new();
    let add_face = |faces: &mut Vec<Face>, edges: &mut HashMap<(usize, usize), usize>, a: usize, b: usize, c: usize| -> usize {
        let mut v = [a, b, c];
        let mut n = (pts[b] - pts[a]).cross(pts[c] - pts[a]);
        if n.dot(pts[a] - centre) < 0.0 {
            v.swap(1, 2);
            n = n * -1.0;
        }
        let n = n.normalized();
        let fi = faces.len();
        for k in 0..3 {
            edges.insert((v[k], v[(k + 1) % 3]), fi);
        }
        faces.push(Face { v, n, d: n.dot(pts[v[0]]), alive: true, outside: Vec::new() });
        fi
    };
    for (a, b, c) in [(i0, i1, i2), (i0, i1, i3), (i0, i2, i3), (i1, i2, i3)] {
        add_face(&mut faces, &mut edges, a, b, c);
    }
    let assign = |faces: &mut Vec<Face>, cand: &[usize], targets: &[usize], p: usize| {
        let mut best: Option<(usize, f64)> = None;
        for &fi in cand.iter().chain(targets) {
            let f = &faces[fi];
            let dist = f.n.dot(pts[p]) - f.d;
            if dist > eps && best.is_none_or(|(_, bd)| dist > bd) {
                best = Some((fi, dist));
            }
        }
        if let Some((fi, _)) = best {
            faces[fi].outside.push(p);
        }
    };
    for &p in &idx {
        if ![i0, i1, i2, i3].contains(&p) {
            assign(&mut faces, &[0, 1, 2, 3], &[], p);
        }
    }

    let mut cursor = 0usize;
    let mut guard = 0usize;
    while cursor < faces.len() {
        if !faces[cursor].alive || faces[cursor].outside.is_empty() {
            cursor += 1;
            continue;
        }
        guard += 1;
        if guard > 4 * idx.len() + 16 {
            break;
        }
        let f0 = cursor;
        let eye = {
            let f = &faces[f0];
            f.outside.iter().copied().max_by(|&a, &b| (f.n.dot(pts[a]) - f.d).total_cmp(&(f.n.dot(pts[b]) - f.d))).unwrap_or(f.outside[0])
        };
        // faces the eye sees, and the horizon around them
        let mut visible = vec![f0];
        let mut seen: HashMap<usize, bool> = HashMap::from([(f0, true)]);
        let mut horizon: Vec<(usize, usize)> = Vec::new();
        let mut k = 0;
        while k < visible.len() {
            let g = visible[k];
            k += 1;
            let v = faces[g].v;
            for e in 0..3 {
                let (a, b) = (v[e], v[(e + 1) % 3]);
                let nb = edges.get(&(b, a)).copied().filter(|&h| faces[h].alive);
                match nb {
                    Some(h) => match seen.get(&h) {
                        Some(&vis) => {
                            if !vis {
                                horizon.push((a, b));
                            }
                        }
                        None => {
                            let vis = faces[h].n.dot(pts[eye]) - faces[h].d > eps;
                            seen.insert(h, vis);
                            if vis {
                                visible.push(h);
                            } else {
                                horizon.push((a, b));
                            }
                        }
                    },
                    None => horizon.push((a, b)),
                }
            }
        }
        let mut orphans: Vec<usize> = Vec::new();
        for &g in &visible {
            let f = &mut faces[g];
            f.alive = false;
            orphans.append(&mut f.outside);
            let v = f.v;
            for e in 0..3 {
                if edges.get(&(v[e], v[(e + 1) % 3])) == Some(&g) {
                    edges.remove(&(v[e], v[(e + 1) % 3]));
                }
            }
        }
        let new_faces: Vec<usize> = horizon
            .iter()
            .map(|&(a, b)| {
                let fi = faces.len();
                let n = (pts[b] - pts[a]).cross(pts[eye] - pts[a]).normalized();
                for (x, y) in [(a, b), (b, eye), (eye, a)] {
                    edges.insert((x, y), fi);
                }
                faces.push(Face { v: [a, b, eye], n, d: n.dot(pts[a]), alive: true, outside: Vec::new() });
                fi
            })
            .collect();
        for p in orphans {
            if p != eye {
                assign(&mut faces, &new_faces, &[], p);
            }
        }
    }
    faces.into_iter().filter(|f| f.alive && f.n.is_finite()).map(|f| f.v).collect()
}

fn cmp_vec(a: Vec3, b: Vec3) -> std::cmp::Ordering {
    a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)).then(a.z.total_cmp(&b.z))
}

fn surface_centroid(centroids: &[Vec3], areas: &[f64]) -> Vec3 {
    let total: f64 = areas.iter().sum();
    if total <= 0.0 {
        return Vec3::ZERO;
    }
    let mut c = Vec3::ZERO;
    for (p, a) in centroids.iter().zip(areas) {
        c += *p * *a;
    }
    c * (1.0 / total)
}

/// Minimal rotation that turns `down` into -Z (Rodrigues).
fn rotation_to_neg_z(down: Vec3) -> [[f64; 3]; 3] {
    let target = Vec3::new(0.0, 0.0, -1.0);
    let d = down.normalized();
    let c = d.dot(target);
    if c > 1.0 - 1e-12 {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    if c < -1.0 + 1e-12 {
        // Upside down: half turn about X.
        return [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]];
    }
    let axis = d.cross(target).normalized();
    let s = (1.0 - c * c).max(0.0).sqrt();
    let t = 1.0 - c;
    let (x, y, z) = (axis.x, axis.y, axis.z);
    [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
    ]
}

/// Does the centre of mass project inside the convex hull of the contact points (seen along `down`)?
fn com_over_patch(com: Vec3, pts: &[Vec3], down: Vec3, tol: f64) -> bool {
    let helper = if down.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
    let u = down.cross(helper).normalized();
    let v = down.cross(u).normalized();
    let mut p2: Vec<(f64, f64)> = pts.iter().map(|p| (p.dot(u), p.dot(v))).collect();
    let hull = convex_hull(&mut p2);
    if hull.len() < 3 {
        return false;
    }
    let q = (com.dot(u), com.dot(v));
    let n = hull.len();
    (0..n).all(|i| {
        let a = hull[i];
        let b = hull[(i + 1) % n];
        let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-300);
        ((b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0)) / len >= -tol
    })
}

/// Area of the contact faces `faces` (normals along `down`) with the holes in them filled: the
/// sum over the outer loops of their boundary, seen along `down`. Faces wind counter-clockwise
/// around `down`, so outer loops come out positive and holes negative; a loop inside an
/// already counted outer loop (an island in a hole) adds nothing.
fn filled_contact_area(mesh: &PolyMesh, faces: &[usize], down: Vec3) -> f64 {
    let helper = if down.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
    let u = helper.cross(down).normalized();
    let v = down.cross(u);
    let mut half: Vec<(usize, usize)> = Vec::new();
    for &fi in faces {
        let f = &mesh.faces[fi].verts;
        half.extend((0..f.len()).map(|k| (f[k], f[(k + 1) % f.len()])));
    }
    half.sort_unstable();
    let mut boundary: Vec<(usize, usize)> =
        half.iter().copied().filter(|&(a, b)| half.binary_search(&(b, a)).is_err()).collect();
    boundary.dedup();
    let mut used = vec![false; boundary.len()];
    let to2 = |vi: usize| mesh.verts.get(vi).map_or((0.0, 0.0), |p| (p.dot(u), p.dot(v)));
    let mut outer: Vec<(f64, Vec<(f64, f64)>)> = Vec::new();
    for start in 0..boundary.len() {
        if used[start] {
            continue;
        }
        let mut lp: Vec<(f64, f64)> = Vec::new();
        let mut cur = start;
        loop {
            used[cur] = true;
            let (a, b) = boundary[cur];
            lp.push(to2(a));
            let lo = boundary.partition_point(|e| e.0 < b);
            match (lo..boundary.len()).take_while(|&k| boundary[k].0 == b).find(|&k| !used[k]) {
                Some(k) => cur = k,
                None => break,
            }
        }
        let n = lp.len();
        let area = 0.5 * (0..n).map(|i| lp[i].0 * lp[(i + 1) % n].1 - lp[(i + 1) % n].0 * lp[i].1).sum::<f64>();
        if area > 0.0 {
            outer.push((area, lp));
        }
    }
    outer.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut total = 0.0;
    for i in 0..outer.len() {
        let p = outer[i].1[0];
        if !outer[..i].iter().any(|(_, o)| point_in_loop(p, o)) {
            total += outer[i].0;
        }
    }
    total
}

fn point_in_loop(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let mut j = poly.len().saturating_sub(1);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Counter-clockwise convex hull (monotone chain).
fn convex_hull(pts: &mut Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    pts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    pts.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-12 && (a.1 - b.1).abs() < 1e-12);
    if pts.len() < 3 {
        return pts.clone();
    }
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let mut lower: Vec<(f64, f64)> = Vec::new();
    for &p in pts.iter() {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<(f64, f64)> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives;

    fn bbox_size(m: &PolyMesh) -> Vec3 {
        let b = m.aabb();
        b.max - b.min
    }

    #[test]
    fn plate_standing_on_edge_lies_down() {
        // 40 x 3 x 20 plate standing up: best face is a 40 x 20 side.
        let mut m = primitives::make_box(40.0, 3.0, 20.0, 0);
        m.translate(Vec3::new(5.0, 7.0, 30.0));
        let (out, info) = lay_flat(&m);
        assert!(info.rotated);
        let s = bbox_size(&out);
        assert!((s.z - 3.0).abs() < 1e-6, "height {}", s.z);
        assert!(out.aabb().min.z.abs() < 1e-9);
        assert!((info.contact_area - 800.0).abs() < 1e-6);
        assert!(info.overhang_area < 1e-9);
        // XY centre kept
        let b = out.aabb();
        assert!((0.5 * (b.min.x + b.max.x) - 5.0).abs() < 1e-6);
        assert!((0.5 * (b.min.y + b.max.y) - 7.0).abs() < 1e-6);
    }

    #[test]
    fn already_flat_part_only_drops_to_bed() {
        let mut m = primitives::make_box(40.0, 20.0, 3.0, 0);
        m.translate(Vec3::new(0.0, 0.0, 12.0));
        let (out, info) = lay_flat(&m);
        assert!(!info.rotated);
        assert!(out.aabb().min.z.abs() < 1e-9);
        assert!((bbox_size(&out).z - 3.0).abs() < 1e-9);
    }

    #[test]
    fn sphere_without_flat_face_rests_on_a_hull_facet() {
        let mut m = primitives::make_sphere(10.0, 32, 16, 0);
        m.translate(Vec3::new(0.0, 0.0, 40.0));
        let (out, info) = lay_flat(&m);
        assert!(info.curved, "{info:?}");
        assert!(out.aabb().min.z.abs() < 1e-9);
        // it now sits on a facet, not on the pole vertex
        assert!(info.contact_area > 1.0, "{info:?}");
        let low = out.verts.iter().filter(|v| v.z < 1e-6).count();
        assert!(low >= 3, "rests on a facet: {low} points on the bed");
    }

    #[test]
    fn long_egg_lies_on_its_side_and_flat_parts_are_not_curved() {
        // ellipsoid 10 x 10 x 25 standing up: lying down halves the overhang
        let mut m = primitives::make_sphere(10.0, 32, 16, 0);
        m.scale(Vec3::new(1.0, 1.0, 2.5));
        let (out, info) = lay_flat(&m);
        assert!(info.curved && info.rotated, "{info:?}");
        assert!(bbox_size(&out).z < 21.0, "lies down: {:?}", bbox_size(&out));

        let (_, flat) = lay_flat(&primitives::make_box(10.0, 10.0, 10.0, 0));
        assert!(!flat.curved);
    }

    #[test]
    fn convex_hull_of_a_cube_with_inner_points() {
        let mut pts: Vec<Vec3> = Vec::new();
        for x in [-1.0, 1.0] {
            for y in [-1.0, 1.0] {
                for z in [-1.0, 1.0] {
                    pts.push(Vec3::new(x, y, z));
                }
            }
        }
        pts.push(Vec3::ZERO);
        pts.push(Vec3::new(0.5, 0.2, -0.3));
        pts.push(Vec3::new(1.0, 0.0, 0.0)); // on a face
        let hull = convex_hull_3d(&pts);
        assert!(hull.len() >= 12, "{}", hull.len());
        let used: std::collections::BTreeSet<usize> = hull.iter().flatten().copied().collect();
        assert!(used.iter().all(|&i| i < 8 || i == 10), "{used:?}");
        // every face points outward
        for t in &hull {
            let n = (pts[t[1]] - pts[t[0]]).cross(pts[t[2]] - pts[t[0]]);
            assert!(n.dot(pts[t[0]]) > 0.0);
        }
        assert!(convex_hull_3d(&pts[..3]).is_empty());
    }

    #[test]
    fn upside_down_cone_flips_onto_its_base() {
        // Cone point down: unstable, all overhang. Must end base-down.
        let mut m = primitives::make_cone(10.0, 0.0, 20.0, 32, 0);
        m.rotate_deg(180.0, 0.0, 0.0);
        let (out, info) = lay_flat(&m);
        assert!(info.rotated);
        assert!(info.overhang_area < 1e-6);
        let b = out.aabb();
        assert!(b.min.z.abs() < 1e-9);
        // widest section at the bottom
        let low: Vec<_> = out.verts.iter().filter(|v| v.z < 1e-6).collect();
        assert!(low.len() >= 32);
    }
}
