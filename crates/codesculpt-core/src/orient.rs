//! Lean print orientation: lay a part on its best flat face and drop it onto z = 0.
//!
//! Pure geometry, no printer profile. Candidate resting faces are the planar faces on the
//! part's outer support planes; each is scored by stability (centre of mass over the contact
//! patch), downward overhang area (> 45 deg from vertical) and contact area. The full
//! DFM-scored search lives in `codesculpt-print` (`auto_orient`).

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
}

/// Overhang limit: faces whose normal points down more than this from horizontal need support.
const OVERHANG_SIN: f64 = std::f64::consts::FRAC_1_SQRT_2;
/// Faces within ~2 deg of the candidate direction count as one resting plane.
const COPLANAR_COS: f64 = 0.9994;
/// Most candidate faces scored (largest coplanar clusters first).
const MAX_CANDIDATES: usize = 48;

struct Score {
    cost: f64,
    contact: f64,
    overhang: f64,
}

/// Rotate `mesh` so its best resting face points down, then move it to sit on z = 0 with its
/// XY bounding-box centre unchanged. Keeps the current orientation unless another is clearly better.
pub fn lay_flat(mesh: &PolyMesh) -> (PolyMesh, LayFlatInfo) {
    let mut out = mesh.clone();
    let current = Vec3::new(0.0, 0.0, -1.0);
    let n_faces = mesh.faces.len();
    if n_faces == 0 || mesh.verts.is_empty() || mesh.verts.iter().any(|v| !v.is_finite()) {
        let info = LayFlatInfo { rotated: false, down: current, contact_area: 0.0, overhang_area: 0.0 };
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
        for fi in 0..n_faces {
            let n = normals[fi];
            let on_bed = n.dot(down) > COPLANAR_COS && centroids[fi].dot(up) - h0 <= tol;
            if on_bed {
                contact += areas[fi];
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
        let mut cost = overhang - contact;
        if !stable {
            cost += 4.0 * total_area;
        }
        Score { cost, contact, overhang }
    };

    let cur = score(current);
    let mut best = (current, cur.cost, cur.contact, cur.overhang);
    for &(down, _) in &cands {
        let s = score(down);
        if s.cost < best.1 {
            best = (down, s.cost, s.contact, s.overhang);
        }
    }
    // Keep the current pose unless the best one is clearly better (stable output for re-runs).
    let margin = 1e-3 * total_area;
    let (down, contact_area, overhang_area) = if cur.cost <= best.1 + margin {
        (current, cur.contact, cur.overhang)
    } else {
        (best.0, best.2, best.3)
    };
    let rotated = down.dot(current) < COPLANAR_COS;
    if rotated {
        let m = rotation_to_neg_z(down);
        for v in &mut out.verts {
            *v = v.mul_mat3(&m);
        }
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
    (out, LayFlatInfo { rotated, down, contact_area, overhang_area })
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
