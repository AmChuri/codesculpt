//! UV island inspection for an existing per-corner UV layer with explicit seams (upstream #905).
#![warn(missing_docs)]

use crate::mesh::PolyMesh;
use std::collections::{HashMap, VecDeque};

/// Partition mesh faces into UV islands for an existing per-corner UV layer and explicit seam flags (#905).
///
/// `uv` and `cut` are flat per-corner slices (length equal to the sum of `face.verts.len()` over
/// `mesh.faces`). Each `cut[corner]` marks the outgoing half-edge from that corner as an explicit
/// seam. Two faces sharing an opposite half-edge belong to the same island only when neither side
/// marks the shared edge as `cut` and both shared endpoints have identical finite `f32` UV samples.
///
/// Rejects mismatched slice lengths, non-finite UVs, degenerate polygons, out-of-range vertex
/// indices, and duplicate directed half-edges (such as a reversed face sharing the same directed edge).
///
/// Returns one list of face indices per island, each sorted ascending, ordered by lowest face.
pub fn indexed_islands(
    mesh: &PolyMesh,
    uv: &[[f32; 2]],
    cut: &[bool],
) -> Result<Vec<Vec<usize>>, String> {
    let nf = mesh.faces.len();
    let nv = mesh.verts.len();
    let total_corners: usize = mesh.faces.iter().map(|f| f.verts.len()).sum();
    if uv.len() != total_corners {
        return Err(format!(
            "indexed_islands: expected {total_corners} UV corners, got {}",
            uv.len()
        ));
    }
    if cut.len() != total_corners {
        return Err(format!(
            "indexed_islands: expected {total_corners} cut flags, got {}",
            cut.len()
        ));
    }
    for (ci, &[u, v]) in uv.iter().enumerate() {
        if !u.is_finite() || !v.is_finite() {
            return Err(format!("indexed_islands: non-finite UV at corner {ci}"));
        }
    }

    // Map directed half-edge (a, b) -> (face_idx, uv_a, uv_b, cut_flag).
    type IslandHalfEdge = (usize, [f32; 2], [f32; 2], bool);
    let mut half_edges: HashMap<(usize, usize), IslandHalfEdge> =
        HashMap::with_capacity(total_corners);
    let mut corner_offset = 0usize;
    for (fi, f) in mesh.faces.iter().enumerate() {
        let n = f.verts.len();
        if n < 3 {
            return Err(format!(
                "indexed_islands: face {fi} has fewer than 3 vertices"
            ));
        }
        for i in 0..n {
            let a = f.verts[i];
            let b = f.verts[(i + 1) % n];
            if a >= nv || b >= nv {
                return Err(format!(
                    "indexed_islands: vertex index out of range on face {fi}"
                ));
            }
            if a == b {
                return Err(format!("indexed_islands: degenerate edge on face {fi}"));
            }
            // Reject duplicate vertices within a single simple polygon.
            if f.verts[i + 1..].contains(&a) {
                return Err(format!(
                    "indexed_islands: repeated vertex {a} in face {fi}"
                ));
            }
            let ca = corner_offset + i;
            let cb = corner_offset + (i + 1) % n;
            if half_edges.insert((a, b), (fi, uv[ca], uv[cb], cut[ca])).is_some() {
                return Err(format!(
                    "indexed_islands: duplicate directed edge ({a}, {b})"
                ));
            }
        }
        corner_offset += n;
    }

    let mut face_nbrs: Vec<Vec<usize>> = vec![Vec::new(); nf];
    for (&(a, b), &(f1, uv1_a, uv1_b, cut1)) in &half_edges {
        if a > b {
            continue;
        }
        if let Some(&(f2, uv2_b, uv2_a, cut2)) = half_edges.get(&(b, a)) {
            if f1 != f2 && !cut1 && !cut2 && uv1_a == uv2_a && uv1_b == uv2_b {
                face_nbrs[f1].push(f2);
                face_nbrs[f2].push(f1);
            }
        }
    }
    for nbrs in &mut face_nbrs {
        nbrs.sort_unstable();
        nbrs.dedup();
    }

    let mut seen = vec![false; nf];
    let mut islands = Vec::new();
    let mut q = VecDeque::new();
    for start in 0..nf {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        q.push_back(start);
        let mut comp = Vec::new();
        while let Some(fi) = q.pop_front() {
            comp.push(fi);
            for &nb in &face_nbrs[fi] {
                if !seen[nb] {
                    seen[nb] = true;
                    q.push_back(nb);
                }
            }
        }
        comp.sort_unstable();
        islands.push(comp);
    }
    Ok(islands)
}
