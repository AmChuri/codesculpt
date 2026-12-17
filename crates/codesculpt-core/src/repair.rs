//! `repair()`: make an imported mesh printable. Welds near-coincident vertices, drops degenerate
//! and duplicated faces (both copies when they face opposite ways: a zero-thickness double wall),
//! orients every connected component consistently and outward, fills boundary holes (planar
//! ear clipping, centroid fan as a fallback) and optionally drops tiny loose shells.

use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, Debug)]
pub struct RepairOpts {
    /// Weld distance (model units); 0 = 1e-6 of the bounding-box diagonal.
    pub tol: f64,
    pub fill_holes: bool,
    /// Largest hole (boundary edges) to fill.
    pub max_hole: usize,
    /// Drop shells whose |volume| is below this share of the largest shell (0 = keep all).
    pub min_part: f64,
}

#[derive(Clone, Debug, Default)]
pub struct RepairReport {
    pub welded: usize,
    pub removed_faces: usize,
    pub flipped_faces: usize,
    pub holes_filled: usize,
    pub holes_left: usize,
    pub shells_dropped: usize,
}

impl RepairReport {
    pub fn summary(&self) -> String {
        format!(
            "repair: welded {} verts, removed {} bad faces, flipped {} faces, filled {} holes{}{}",
            self.welded,
            self.removed_faces,
            self.flipped_faces,
            self.holes_filled,
            if self.holes_left > 0 { format!(" ({} too large, left open)", self.holes_left) } else { String::new() },
            if self.shells_dropped > 0 { format!(", dropped {} tiny shells", self.shells_dropped) } else { String::new() }
        )
    }
}

fn tri_normal(m: &PolyMesh, t: &[usize; 3]) -> Vec3 {
    (m.verts[t[1]] - m.verts[t[0]]).cross(m.verts[t[2]] - m.verts[t[0]])
}

pub fn repair(mesh: &PolyMesh, o: &RepairOpts, op_id: u32) -> Result<(PolyMesh, RepairReport), String> {
    let mut rep = RepairReport::default();
    let mut m = mesh.triangulated();
    let n0 = m.verts.len();
    let bb = m.aabb();
    let diag = if bb.is_valid() { bb.size().len() } else { 1.0 };
    let tol = if o.tol > 0.0 { o.tol } else { (diag * 1e-6).max(1e-12) };
    let f0 = m.faces.len();
    m.weld_and_clean(tol);
    rep.welded = n0.saturating_sub(m.verts.len());
    let mut removed = f0 - m.faces.len();

    // triangles only from here
    let mut tris: Vec<[usize; 3]> = m.faces.iter().filter(|f| f.verts.len() == 3).map(|f| [f.verts[0], f.verts[1], f.verts[2]]).collect();
    // duplicates: same vertex set; same winding -> keep one, opposite winding -> drop both
    let mut seen: HashMap<[usize; 3], (usize, bool)> = HashMap::new();
    let mut drop = vec![false; tris.len()];
    for (i, t) in tris.iter().enumerate() {
        let mut k = *t;
        k.sort_unstable();
        let parity = {
            // even permutation of the sorted key?
            let pos = |v: usize| t.iter().position(|&x| x == v).unwrap_or(0);
            let p = [pos(k[0]), pos(k[1]), pos(k[2])];
            (p[1] + 3 - p[0]) % 3 == 1
        };
        match seen.get(&k) {
            Some(&(j, pj)) => {
                drop[i] = true;
                if pj != parity {
                    drop[j] = true;
                }
            }
            None => {
                seen.insert(k, (i, parity));
            }
        }
    }
    let before = tris.len();
    tris = tris.into_iter().zip(drop).filter(|(_, d)| !d).map(|(t, _)| t).collect();
    removed += before - tris.len();
    rep.removed_faces = removed;

    // fill holes first (so orientation sees the closed shells)
    if o.fill_holes {
        let (filled, left) = fill_holes(&mut m, &mut tris, o.max_hole);
        rep.holes_filled = filled;
        rep.holes_left = left;
    }

    // components by shared edges; orient consistently by BFS
    let before_orient = tris.clone();
    let mut edge_faces: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            edge_faces.entry((a.min(b), a.max(b))).or_default().push(i);
        }
    }
    let mut comp = vec![usize::MAX; tris.len()];
    let mut ncomp = 0;
    let mut flipped = 0;
    for seed in 0..tris.len() {
        if comp[seed] != usize::MAX {
            continue;
        }
        comp[seed] = ncomp;
        let mut q = VecDeque::from([seed]);
        while let Some(i) = q.pop_front() {
            let t = tris[i];
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let Some(nb) = edge_faces.get(&(a.min(b), a.max(b))) else { continue };
                if nb.len() != 2 {
                    continue; // boundary or non-manifold edge: do not propagate across it
                }
                for &j in nb {
                    if j == i || comp[j] != usize::MAX {
                        continue;
                    }
                    // consistent neighbour has the edge as b -> a
                    let tj = tris[j];
                    let same_dir = (0..3).any(|kk| tj[kk] == a && tj[(kk + 1) % 3] == b);
                    if same_dir {
                        tris[j].swap(1, 2);
                        flipped += 1;
                    }
                    comp[j] = ncomp;
                    q.push_back(j);
                }
            }
        }
        ncomp += 1;
    }
    // each component outward (positive signed volume)
    let mut vols = vec![0.0f64; ncomp];
    let origin = bb.center();
    for (i, t) in tris.iter().enumerate() {
        let (a, b, c) = (m.verts[t[0]] - origin, m.verts[t[1]] - origin, m.verts[t[2]] - origin);
        vols[comp[i]] += a.dot(b.cross(c)) / 6.0;
    }
    for (i, t) in tris.iter_mut().enumerate() {
        if vols[comp[i]] < 0.0 {
            t.swap(1, 2);
            flipped += 1;
        }
    }
    let _ = flipped;
    // report net changes, not the flips made along the way
    let same_cycle = |a: &[usize; 3], b: &[usize; 3]| (0..3).any(|r| a[0] == b[r] && a[1] == b[(r + 1) % 3] && a[2] == b[(r + 2) % 3]);
    rep.flipped_faces = tris.iter().zip(&before_orient).filter(|(a, b)| !same_cycle(a, b)).count();
    // tiny shells
    if o.min_part > 0.0 && ncomp > 1 {
        let vmax = vols.iter().fold(0.0f64, |a, v| a.max(v.abs()));
        let keep: Vec<bool> = vols.iter().map(|v| v.abs() >= o.min_part * vmax).collect();
        rep.shells_dropped = keep.iter().filter(|k| !**k).count();
        tris = tris.into_iter().zip(comp.iter()).filter(|(_, c)| keep[**c]).map(|(t, _)| t).collect();
    }
    let mut out = PolyMesh::new();
    out.verts = m.verts.clone();
    out.materials = m.materials.clone();
    for t in &tris {
        if tri_normal(&out, t).len_sq() > 1e-30 {
            out.add_face(vec![t[0], t[1], t[2]], op_id, Some("repaired"));
        }
    }
    out.compact_unused_verts();
    Ok((out, rep))
}

/// Fill boundary loops up to `max_edges` long. Returns (filled, left open).
fn fill_holes(m: &mut PolyMesh, tris: &mut Vec<[usize; 3]>, max_edges: usize) -> (usize, usize) {
    // boundary half-edges: a -> b used by exactly one face and no face uses b -> a
    let mut count: HashMap<(usize, usize), usize> = HashMap::new();
    for t in tris.iter() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *count.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    // Walk the boundary in face order, never in map order: HashMap order changes per process, and
    // with it which loop is filled first, where each loop starts and so the filled triangles.
    let mut next: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut starts: Vec<(usize, usize)> = Vec::new();
    for t in tris.iter() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if count[&(a.min(b), a.max(b))] == 1 {
                next.entry(a).or_default().push(b);
                starts.push((a, b));
            }
        }
    }
    let (mut filled, mut left) = (0, 0);
    let mut used: HashSet<(usize, usize)> = HashSet::new();
    for (a0, b0) in starts {
        if used.contains(&(a0, b0)) {
            continue;
        }
        let mut lp = vec![a0];
        let (mut a, mut b) = (a0, b0);
        let mut closed = false;
        for _ in 0..=max_edges.max(3) * 4 {
            used.insert((a, b));
            if b == a0 {
                closed = true;
                break;
            }
            lp.push(b);
            let Some(nx) = next.get(&b).and_then(|v| v.iter().copied().find(|&c| !used.contains(&(b, c)))) else { break };
            a = b;
            b = nx;
        }
        if !closed || lp.len() < 3 {
            continue;
        }
        if lp.len() > max_edges {
            left += 1;
            continue;
        }
        // the filler runs the loop backwards (its edges must be b -> a)
        lp.reverse();
        for t in triangulate_loop(m, &lp) {
            tris.push(t);
        }
        filled += 1;
    }
    (filled, left)
}

/// Ear-clip a closed 3D loop projected on its Newell plane; centroid fan if clipping stalls.
fn triangulate_loop(m: &mut PolyMesh, lp: &[usize]) -> Vec<[usize; 3]> {
    let n = lp.len();
    if n == 3 {
        return vec![[lp[0], lp[1], lp[2]]];
    }
    let mut nrm = Vec3::ZERO;
    for i in 0..n {
        let (p, q) = (m.verts[lp[i]], m.verts[lp[(i + 1) % n]]);
        nrm += Vec3::new((p.y - q.y) * (p.z + q.z), (p.z - q.z) * (p.x + q.x), (p.x - q.x) * (p.y + q.y));
    }
    let nl = nrm.len();
    if nl < 1e-18 {
        return fan(m, lp);
    }
    let nz = nrm * (1.0 / nl);
    let ax = if nz.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
    let u = ax.cross(nz);
    let u = u * (1.0 / u.len());
    let v = nz.cross(u);
    let p2: Vec<(f64, f64)> = lp.iter().map(|&i| (m.verts[i].dot(u), m.verts[i].dot(v))).collect();
    let cross = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let mut idx: Vec<usize> = (0..n).collect();
    let mut out = Vec::with_capacity(n - 2);
    let mut guard = 0;
    while idx.len() > 3 && guard < n * n {
        guard += 1;
        let k = idx.len();
        let mut clipped = false;
        for i in 0..k {
            let (ia, ib, ic) = (idx[(i + k - 1) % k], idx[i], idx[(i + 1) % k]);
            let (a, b, c) = (p2[ia], p2[ib], p2[ic]);
            if cross(a, b, c) <= 1e-14 {
                continue; // reflex or flat corner
            }
            let inside = idx.iter().any(|&j| {
                if j == ia || j == ib || j == ic {
                    return false;
                }
                let p = p2[j];
                cross(a, b, p) > 0.0 && cross(b, c, p) > 0.0 && cross(c, a, p) > 0.0
            });
            if inside {
                continue;
            }
            out.push([lp[ia], lp[ib], lp[ic]]);
            idx.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            return fan(m, lp);
        }
    }
    if idx.len() == 3 {
        out.push([lp[idx[0]], lp[idx[1]], lp[idx[2]]]);
    }
    out
}

fn fan(m: &mut PolyMesh, lp: &[usize]) -> Vec<[usize; 3]> {
    let mut c = Vec3::ZERO;
    for &i in lp {
        c += m.verts[i];
    }
    let ci = m.add_vert(c * (1.0 / lp.len() as f64));
    (0..lp.len()).map(|i| [lp[i], lp[(i + 1) % lp.len()], ci]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::make_box;
    use crate::MeshInvariants;

    fn opts() -> RepairOpts {
        RepairOpts { tol: 0.0, fill_holes: true, max_hole: 500, min_part: 0.0 }
    }

    #[test]
    fn fixes_holes_flips_and_duplicates() {
        let mut m = make_box(2.0, 2.0, 2.0, 1).triangulated();
        let removed = m.faces.remove(0); // a hole
        m.faces.remove(0);
        m.faces[0].verts.reverse(); // a flipped face
        let dup = m.faces[1].clone();
        m.faces.push(dup); // a duplicate
        let _ = removed;
        let bad = MeshInvariants::compute(&m);
        assert!(!bad.watertight);
        let (fixed, rep) = repair(&m, &opts(), 2).unwrap();
        let inv = MeshInvariants::compute(&fixed);
        assert!(inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0, "{inv:?} {rep:?}");
        assert!((inv.volume - 8.0).abs() < 1e-9, "{}", inv.volume);
        assert!(rep.holes_filled >= 1 && rep.flipped_faces >= 1, "{rep:?}");
    }

    #[test]
    fn inside_out_mesh_turns_outward_and_tiny_shells_drop() {
        let mut m = make_box(2.0, 2.0, 2.0, 1);
        m.flip_winding();
        let mut speck = make_box(0.01, 0.01, 0.01, 1);
        speck.translate(Vec3::new(5.0, 0.0, 0.0));
        m.append_mesh(&speck);
        let (fixed, rep) = repair(&m, &RepairOpts { min_part: 1e-3, ..opts() }, 2).unwrap();
        let inv = MeshInvariants::compute(&fixed);
        assert!(inv.volume > 7.99 && inv.components == 1, "{inv:?}");
        assert_eq!(rep.shells_dropped, 1);
    }
}
