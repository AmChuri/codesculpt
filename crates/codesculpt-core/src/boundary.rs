//! Read-only boundary and relative winding analysis for indexed polygon loops (upstream #900).
#![warn(missing_docs)]

use std::collections::{HashMap, VecDeque};

/// One edge-connected polygon component produced by [`winding_plan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindingComponent {
    /// Original face indices belonging to this component, in discovery (breadth-first) order.
    pub faces: Vec<usize>,
    /// `true` iff every undirected edge in this component is shared by exactly two faces.
    pub closed: bool,
}

/// Relative face-flip plan and edge-connected component breakdown for indexed polygon loops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindingPlan {
    /// Per-input-face flip flag relative to the first face of its connected component.
    pub flip: Vec<bool>,
    /// Edge-connected components in ascending anchor-face order.
    pub components: Vec<WindingComponent>,
}

#[inline]
fn undir_edge(a: usize, b: usize) -> (usize, usize) {
    if a < b { (a, b) } else { (b, a) }
}

/// Compute a read-only relative winding plan for indexed polygon `loops` (one vertex-index slice
/// per face) without touching any mesh (upstream #900).
///
/// The first face of each edge-connected component anchors the orientation (`flip = false`);
/// reversing every face whose `flip` is `true` makes each component consistently wound. Whether a
/// closed component then faces outward is left to the caller (signed volume).
///
/// Errors on degenerate loops (fewer than 3 vertices or a repeated vertex), non-manifold edges
/// (3 or more incident faces), a face that uses one edge twice, and non-orientable or
/// contradictory cycles such as a Möbius strip.
pub fn winding_plan(loops: &[&[usize]]) -> Result<WindingPlan, String> {
    let nf = loops.len();
    let mut adj_edges: HashMap<(usize, usize), Vec<(usize, bool)>> = HashMap::new();

    for (fi, &verts) in loops.iter().enumerate() {
        let n = verts.len();
        if n < 3 {
            return Err(format!("winding_plan: face {fi} has fewer than 3 vertices"));
        }
        for i in 0..n {
            if verts[i + 1..].contains(&verts[i]) {
                return Err(format!("winding_plan: face {fi} contains duplicate vertex {}", verts[i]));
            }
        }
        for i in 0..n {
            let u = verts[i];
            let v = verts[(i + 1) % n];
            adj_edges.entry(undir_edge(u, v)).or_default().push((fi, u < v));
        }
    }

    let mut face_adj: Vec<Vec<(usize, bool)>> = vec![Vec::new(); nf];
    for (&(u, v), list) in &adj_edges {
        if list.len() > 2 {
            return Err(format!("winding_plan: non-manifold edge ({u}, {v}) shared by {} faces", list.len()));
        }
        if let [(f0, d0), (f1, d1)] = list[..] {
            if f0 == f1 {
                return Err(format!("winding_plan: face {f0} reuses edge ({u}, {v})"));
            }
            // Neighbours are consistently oriented iff they traverse the shared edge in opposite
            // directions, so a pair walking it the same way needs a relative flip.
            let need_flip_rel = d0 == d1;
            face_adj[f0].push((f1, need_flip_rel));
            face_adj[f1].push((f0, need_flip_rel));
        }
    }

    let mut visited = vec![false; nf];
    let mut flip = vec![false; nf];
    let mut components = Vec::new();
    for start in 0..nf {
        if visited[start] {
            continue;
        }
        let mut comp_faces = Vec::new();
        let mut q = VecDeque::from([start]);
        visited[start] = true;
        while let Some(u) = q.pop_front() {
            comp_faces.push(u);
            for &(v, need_flip_rel) in &face_adj[u] {
                let expected = flip[u] ^ need_flip_rel;
                if !visited[v] {
                    visited[v] = true;
                    flip[v] = expected;
                    q.push_back(v);
                } else if flip[v] != expected {
                    return Err(format!("winding_plan: contradictory winding cycle between faces {u} and {v}"));
                }
            }
        }

        let mut comp_edges: HashMap<(usize, usize), usize> = HashMap::new();
        for &fi in &comp_faces {
            let verts = loops[fi];
            let n = verts.len();
            for i in 0..n {
                *comp_edges.entry(undir_edge(verts[i], verts[(i + 1) % n])).or_insert(0) += 1;
            }
        }
        let closed = !comp_edges.is_empty() && comp_edges.values().all(|&c| c == 2);
        components.push(WindingComponent { faces: comp_faces, closed });
    }

    Ok(WindingPlan { flip, components })
}
