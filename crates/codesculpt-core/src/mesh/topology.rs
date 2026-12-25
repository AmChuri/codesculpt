//! Topology queries, plans and selection-scoped edits on [`PolyMesh`]: each returns a report, a
//! plan or a new mesh (with an index map where vertices move) and leaves the input untouched
//! (upstream #861, #871-#873, #899, #903, #904).
#![warn(missing_docs)]

use super::{edge_key, weld_remap, EdgeAdjacency, PolyMesh};
use crate::math::Vec3;
use smallvec::SmallVec;
use std::collections::{BTreeMap, HashMap};

/// Open-surface topological diagnostics computed by [`EdgeAdjacency::surface_report`] (#904).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceReport {
    /// Number of undirected edges with exactly 1 incident face.
    pub boundary_edges: usize,
    /// Number of undirected edges with 2 incident faces traversing the edge in the same direction.
    pub inconsistent_edges: usize,
    /// Number of undirected edges with 3 or more incident faces.
    pub overused_edges: usize,
    /// Sorted vertex indices whose incident faces split into 2 or more edge-disconnected fans.
    pub disconnected_fans: Vec<usize>,
}

impl EdgeAdjacency {
    /// Build edge adjacency directly from an iterator of simple indexed face loops (#904).
    ///
    /// Consecutive equal vertex indices are skipped, matching [`PolyMesh::build_adjacency`].
    pub fn from_loops<'a>(loops: impl IntoIterator<Item = &'a [usize]>) -> Self {
        let mut edge_faces: HashMap<(usize, usize), SmallVec<[usize; 2]>> = HashMap::new();
        let mut directed_counts: HashMap<(usize, usize), usize> = HashMap::new();
        for (fi, ring) in loops.into_iter().enumerate() {
            let n = ring.len();
            for i in 0..n {
                let u = ring[i];
                let v = ring[(i + 1) % n];
                if u == v {
                    continue;
                }
                edge_faces.entry(edge_key(u, v)).or_default().push(fi);
                *directed_counts.entry((u, v)).or_insert(0) += 1;
            }
        }
        Self {
            edge_faces,
            directed_counts,
        }
    }

    /// Count boundary, winding-conflicting, and overused edges and locate vertices whose incident
    /// faces form disconnected fans (pinch vertices) (#904).
    pub fn surface_report(&self) -> Result<SurfaceReport, String> {
        let mut boundary_edges = 0usize;
        let mut inconsistent_edges = 0usize;
        let mut overused_edges = 0usize;

        // Assign each `(vertex, face)` incidence a compact `u32` corner ID and union faces
        // sharing an undirected edge incident to `vertex`.
        let mut vf_to_id: HashMap<(usize, usize), u32> = HashMap::new();
        let mut vert_corners: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        let mut parent: Vec<u32> = Vec::new();

        let register = |v: usize,
                        fi: usize,
                        vf_to_id: &mut HashMap<(usize, usize), u32>,
                        vert_corners: &mut BTreeMap<usize, Vec<u32>>,
                        parent: &mut Vec<u32>|
         -> Result<u32, String> {
            if let Some(&id) = vf_to_id.get(&(v, fi)) {
                return Ok(id);
            }
            let id = u32::try_from(parent.len())
                .map_err(|_| "surface_report: corner count exceeds u32::MAX".to_string())?;
            parent.push(id);
            vf_to_id.insert((v, fi), id);
            vert_corners.entry(v).or_default().push(id);
            Ok(id)
        };

        fn dsu_find(parent: &mut [u32], mut x: u32) -> u32 {
            while parent[x as usize] != x {
                let p = parent[x as usize];
                parent[x as usize] = parent[p as usize];
                x = p;
            }
            x
        }

        fn dsu_union(parent: &mut [u32], a: u32, b: u32) {
            let ra = dsu_find(parent, a);
            let rb = dsu_find(parent, b);
            if ra != rb {
                if ra < rb {
                    parent[rb as usize] = ra;
                } else {
                    parent[ra as usize] = rb;
                }
            }
        }

        for (&(u, v), faces) in &self.edge_faces {
            match faces.len() {
                0 => continue,
                1 => boundary_edges += 1,
                2 => {
                    let fwd = self.directed_counts.get(&(u, v)).copied().unwrap_or(0);
                    let rev = self.directed_counts.get(&(v, u)).copied().unwrap_or(0);
                    if !(fwd == 1 && rev == 1) {
                        inconsistent_edges += 1;
                    }
                }
                _ => overused_edges += 1,
            }
            for w in [u, v] {
                let first_id =
                    register(w, faces[0], &mut vf_to_id, &mut vert_corners, &mut parent)?;
                for &fi in &faces[1..] {
                    let id = register(w, fi, &mut vf_to_id, &mut vert_corners, &mut parent)?;
                    dsu_union(&mut parent, first_id, id);
                }
            }
        }

        let mut disconnected_fans = Vec::new();
        for (v, ids) in vert_corners {
            if ids.len() <= 1 {
                continue;
            }
            let r0 = dsu_find(&mut parent, ids[0]);
            if ids[1..].iter().any(|&id| dsu_find(&mut parent, id) != r0) {
                disconnected_fans.push(v);
            }
        }

        Ok(SurfaceReport {
            boundary_edges,
            inconsistent_edges,
            overused_edges,
            disconnected_fans,
        })
    }
}

/// Reusable one-shot lookup index for matching simple directed face rings up to cyclic rotation (#903).
///
/// Ambiguous duplicate rings in the source set are marked unmatchable; reversed windings do not
/// match and do not consume a donor; each unique donor can be taken at most once.
#[derive(Debug, Clone)]
pub struct DirectedFaceIndex {
    entries: HashMap<SmallVec<[usize; 4]>, Option<(usize, usize)>>,
}

impl DirectedFaceIndex {
    fn canonicalize(ring: &[usize]) -> Option<(SmallVec<[usize; 4]>, usize)> {
        let m = ring.len();
        if m < 3 {
            return None;
        }
        // Require distinct vertex indices (simple ring).
        for i in 0..m {
            if ring[i + 1..].contains(&ring[i]) {
                return None;
            }
        }
        let min_pos = ring
            .iter()
            .enumerate()
            .min_by_key(|&(_, &v)| v)
            .map(|(i, _)| i)?;
        let mut key = SmallVec::with_capacity(m);
        key.extend_from_slice(&ring[min_pos..]);
        key.extend_from_slice(&ring[..min_pos]);
        Some((key, min_pos))
    }

    /// Build a directed face index from source face vertex rings in a common vertex index space.
    pub fn new<'a>(faces: impl IntoIterator<Item = &'a [usize]>) -> Self {
        let mut entries: HashMap<SmallVec<[usize; 4]>, Option<(usize, usize)>> = HashMap::new();
        for (fi, ring) in faces.into_iter().enumerate() {
            let Some((key, k_src)) = Self::canonicalize(ring) else {
                continue;
            };
            entries
                .entry(key)
                .and_modify(|slot| *slot = None)
                .or_insert(Some((fi, k_src)));
        }
        Self { entries }
    }

    /// Match `face` against a unique unused donor ring with identical directed winding.
    ///
    /// Returns `Some((source_face_idx, rotation))` where rotating the source face's corner arrays
    /// left by `rotation` aligns them with `face`'s corner order (`face[j] == source[(j + rotation) % m]`).
    pub fn take(&mut self, face: &[usize]) -> Option<(usize, usize)> {
        let (key, k_q) = Self::canonicalize(face)?;
        let slot = self.entries.get_mut(&key)?;
        let (src_idx, k_src) = slot.take()?;
        let m = face.len();
        let rot = (k_src + m - k_q) % m;
        Some((src_idx, rot))
    }
}

/// Read-only topology plan for reversing regular quad subdivision (#873).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsubdividePlan {
    /// Original vertex indices surviving after each alternating bipartite dissolve pass.
    pub survivors: Vec<Vec<usize>>,
    /// Resulting oriented coarse quad loops in original vertex indices.
    pub quads: Vec<[usize; 4]>,
}

impl PolyMesh {
    /// Keep a nonempty proper subset of whole vertex-connected shells selected by `mask`
    /// (`mask.len() == self.verts.len()`), returning `(submesh, source_verts, source_faces)` in
    /// ascending original index order and leaving `self` unchanged (upstream #899).
    ///
    /// Errors on an empty or full mask, a face mixing selected and unselected vertices (so the
    /// mask must follow whole shells), and a selected vertex that no face uses. Faces keep their
    /// corner UVs, colours, lineage, tags and materials; the submesh keeps the analytic surfaces,
    /// pivot and smoothing settings of `self`.
    pub fn masked_shells(&self, mask: &[bool]) -> Result<(PolyMesh, Vec<usize>, Vec<usize>), String> {
        if mask.len() != self.verts.len() {
            return Err(format!(
                "masked_shells: mask length ({}) does not match vertex count ({})",
                mask.len(),
                self.verts.len()
            ));
        }
        if self.verts.is_empty() || self.faces.is_empty() {
            return Err("masked_shells: empty mesh".into());
        }
        let selected_count = mask.iter().filter(|&&b| b).count();
        if selected_count == 0 || selected_count == self.verts.len() {
            return Err("masked_shells: mask must select a nonempty proper subset of vertices".into());
        }

        let mut used_by_face = vec![false; self.verts.len()];
        let mut kept_faces = Vec::new();
        for (fi, f) in self.faces.iter().enumerate() {
            let mut any_sel = false;
            let mut any_unsel = false;
            for &vi in &f.verts {
                if vi >= self.verts.len() {
                    return Err(format!("masked_shells: face {fi} references out-of-range vertex {vi}"));
                }
                used_by_face[vi] = true;
                if mask[vi] {
                    any_sel = true;
                } else {
                    any_unsel = true;
                }
            }
            if any_sel && any_unsel {
                return Err(format!("masked_shells: face {fi} mixes selected and unselected vertices"));
            }
            if any_sel {
                kept_faces.push(fi);
            }
        }
        if kept_faces.is_empty() || kept_faces.len() == self.faces.len() {
            return Err("masked_shells: mask must select a nonempty proper subset of faces".into());
        }

        let mut kept_verts = Vec::with_capacity(selected_count);
        let mut v_remap = vec![usize::MAX; self.verts.len()];
        for (vi, &sel) in mask.iter().enumerate() {
            if sel {
                if !used_by_face[vi] {
                    return Err(format!(
                        "masked_shells: selected vertex {vi} is isolated (not referenced by any face)"
                    ));
                }
                v_remap[vi] = kept_verts.len();
                kept_verts.push(vi);
            }
        }

        let mut out = PolyMesh::new();
        out.verts = kept_verts.iter().map(|&vi| self.verts[vi]).collect();
        out.materials = self.materials.clone();
        out.surfaces = self.surfaces.clone();
        out.pivot = self.pivot;
        out.smooth_angle_deg = self.smooth_angle_deg;
        out.weighted_normals = self.weighted_normals;
        out.next_lineage = self.next_lineage;
        out.faces.reserve(kept_faces.len());
        for &old_fi in &kept_faces {
            let mut nf = self.faces[old_fi].clone();
            for vi in &mut nf.verts {
                *vi = v_remap[*vi];
            }
            out.faces.push(nf);
        }
        Ok((out, kept_verts, kept_faces))
    }

    pub(crate) fn clear_certs(&mut self) {
        self.si_cert = None;
        self.manifold_cert = None;
    }

    /// Selection-scoped distance weld returning `(welded_mesh, old_to_new_vertex_map)` (#861).
    ///
    /// Only vertices listed in `selected` are candidates for merging within `tol`. Within each
    /// merged cluster, the lowest original vertex index is kept as the representative position;
    /// any cluster member whose distance to that representative exceeds `tol` returns an error.
    /// Every face and directed corner is preserved (rejecting any weld that collapses a face).
    /// Analytic surface references are cleared on faces whose corners move.
    pub fn weld_selected(
        &self,
        selected: &[usize],
        tol: f64,
    ) -> Result<(PolyMesh, Vec<usize>), String> {
        if !tol.is_finite() || tol < 0.0 {
            return Err(format!(
                "weld_selected: tolerance must be finite and non-negative (got {tol})"
            ));
        }
        let nv = self.verts.len();
        for (vi, p) in self.verts.iter().enumerate() {
            if !p.is_finite() {
                return Err(format!("weld_selected: vertex {vi} has non-finite position"));
            }
        }
        let mut sel_flag = vec![false; nv];
        for &vi in selected {
            if vi >= nv {
                return Err(format!(
                    "weld_selected: vertex index {vi} out of range (verts={nv})"
                ));
            }
            sel_flag[vi] = true;
        }
        let sel_indices: Vec<usize> = (0..nv).filter(|&i| sel_flag[i]).collect();

        // Cluster only selected vertices using the sorted weld sweep, then keep the lowest
        // original index per cluster and verify all displacements stay within `tol`.
        let mut raw_target: Vec<usize> = (0..nv).collect();
        if !sel_indices.is_empty() {
            let sel_pos: Vec<Vec3> = sel_indices.iter().map(|&i| self.verts[i]).collect();
            let wr = weld_remap(&sel_pos, tol);
            let mut cluster_min: Vec<usize> = vec![usize::MAX; wr.verts.len()];
            for (local_i, &orig_v) in sel_indices.iter().enumerate() {
                let cid = wr.remap[local_i];
                cluster_min[cid] = cluster_min[cid].min(orig_v);
            }
            let tol_sq = tol * tol;
            for (local_i, &orig_v) in sel_indices.iter().enumerate() {
                let rep = cluster_min[wr.remap[local_i]];
                if (self.verts[orig_v] - self.verts[rep]).len_sq() > tol_sq + 1e-24 {
                    return Err(format!(
                        "weld_selected: vertex {orig_v} exceeds tolerance {tol} from cluster representative {rep}"
                    ));
                }
                raw_target[orig_v] = rep;
            }
        }

        // Compact surviving vertex indices in ascending original order.
        let mut new_verts = Vec::with_capacity(nv);
        let mut rep_to_new = vec![usize::MAX; nv];
        for vi in 0..nv {
            if raw_target[vi] == vi {
                rep_to_new[vi] = new_verts.len();
                new_verts.push(self.verts[vi]);
            }
        }
        let map: Vec<usize> = (0..nv).map(|vi| rep_to_new[raw_target[vi]]).collect();

        let mut out = self.clone();
        out.verts = new_verts;
        for (fi, f) in out.faces.iter_mut().enumerate() {
            let mut moved = false;
            for v_slot in &mut f.verts {
                let old_v = *v_slot;
                let new_v = map[old_v];
                if out.verts[new_v] != self.verts[old_v] {
                    moved = true;
                }
                *v_slot = new_v;
            }
            if f.verts.len() < 3 {
                return Err(format!("weld_selected: face {fi} collapsed below 3 corners"));
            }
            for i in 0..f.verts.len() {
                if f.verts[i + 1..].contains(&f.verts[i]) {
                    return Err(format!(
                        "weld_selected: face {fi} collapsed with repeated vertex {}",
                        f.verts[i]
                    ));
                }
            }
            if moved {
                f.surface = None;
            }
        }
        out.clear_certs();
        Ok((out, map))
    }

    /// Dissolve one short collinear edge `[a, b]` on a closed oriented solid where exactly one
    /// endpoint is a valence-2 interior point on a shared straight span, returning `(mesh, map)` (#871).
    ///
    /// The short edge length must be strictly below `threshold` and its collinear neighbor edge
    /// strictly above `threshold`. Both incident faces survive with their own corner layers; any
    /// UV or color at the removed corner that deviates from linear interpolation between its
    /// span endpoints is rejected.
    pub fn dissolve_short_edge(
        &self,
        edge: [usize; 2],
        threshold: f64,
    ) -> Result<(PolyMesh, Vec<usize>), String> {
        if !threshold.is_finite() || threshold <= 0.0 {
            return Err(format!(
                "dissolve_short_edge: threshold must be finite and positive (got {threshold})"
            ));
        }
        let nv = self.verts.len();
        let [u, v] = edge;
        if u == v || u >= nv || v >= nv {
            return Err(format!("dissolve_short_edge: invalid edge [{u}, {v}]"));
        }
        let inv = crate::invariants::MeshInvariants::compute(self);
        if !inv.watertight
            || !inv.consistent_winding
            || inv.boundary_edges > 0
            || inv.non_manifold_edges > 0
            || inv.non_manifold_verts > 0
        {
            return Err("dissolve_short_edge: input must be a closed oriented solid".into());
        }
        for (fi, f) in self.faces.iter().enumerate() {
            if !f.uvs.is_empty() && f.uvs.len() != f.verts.len() {
                return Err(format!(
                    "dissolve_short_edge: incomplete UV layer on face {fi}"
                ));
            }
            if !f.colors.is_empty() && f.colors.len() != f.verts.len() {
                return Err(format!(
                    "dissolve_short_edge: incomplete color layer on face {fi}"
                ));
            }
        }

        let short_len = (self.verts[u] - self.verts[v]).len();
        if !short_len.is_finite() || short_len >= threshold {
            return Err(format!(
                "dissolve_short_edge: edge length ({short_len}) is not below threshold ({threshold})"
            ));
        }

        let adj = self.build_adjacency();
        let Some(inc_faces) = adj.edge_faces.get(&edge_key(u, v)) else {
            return Err(format!(
                "dissolve_short_edge: edge [{u}, {v}] does not exist on mesh"
            ));
        };
        if inc_faces.len() != 2 {
            return Err("dissolve_short_edge: edge must have exactly 2 incident faces".into());
        }
        let f1 = inc_faces[0];
        let f2 = inc_faces[1];
        if self.faces[f1].verts.len() < 4 || self.faces[f2].verts.len() < 4 {
            return Err(
                "dissolve_short_edge: both incident polygons must have at least 4 corners".into(),
            );
        }

        // Count total face incidences and distinct edge neighbors for each endpoint.
        let endpoint_candidate = |rm: usize, keep: usize| -> Option<(usize, f64)> {
            let mut face_count = 0usize;
            let mut nbrs: Vec<usize> = Vec::new();
            for f in &self.faces {
                if let Some(pos) = f.verts.iter().position(|&x| x == rm) {
                    face_count += 1;
                    let n = f.verts.len();
                    nbrs.push(f.verts[(pos + n - 1) % n]);
                    nbrs.push(f.verts[(pos + 1) % n]);
                }
            }
            if face_count != 2 {
                return None;
            }
            nbrs.sort_unstable();
            nbrs.dedup();
            if nbrs.len() != 2 {
                return None;
            }
            let other = if nbrs[0] == keep {
                nbrs[1]
            } else if nbrs[1] == keep {
                nbrs[0]
            } else {
                return None;
            };
            // Verify {rm, other} is shared by the exact same two faces f1 and f2.
            let inc_other = adj.edge_faces.get(&edge_key(rm, other))?;
            if inc_other.len() != 2
                || !((inc_other[0] == f1 && inc_other[1] == f2)
                    || (inc_other[0] == f2 && inc_other[1] == f1))
            {
                return None;
            }
            // Verify rm lies strictly inside the straight collinear span (keep, other),
            // and the neighbor segment (rm, other) is strictly above `threshold`.
            let p_keep = self.verts[keep];
            let p_rm = self.verts[rm];
            let p_other = self.verts[other];
            let span = p_other - p_keep;
            let span_len = span.len();
            if span_len <= 1e-12 {
                return None;
            }
            let t = (p_rm - p_keep).dot(span) / (span_len * span_len);
            if t <= 1e-9 || t >= 1.0 - 1e-9 {
                return None;
            }
            let proj = p_keep + span * t;
            if (p_rm - proj).len() > 1e-6 * span_len.max(1.0) {
                return None;
            }
            if (p_other - p_rm).len() <= threshold {
                return None;
            }
            Some((other, t))
        };

        let cand_u = endpoint_candidate(u, v);
        let cand_v = endpoint_candidate(v, u);
        let (rm, keep, other, t) = match (cand_u, cand_v) {
            (Some((o, t)), None) => (u, v, o, t),
            (None, Some((o, t))) => (v, u, o, t),
            (Some(_), Some(_)) => {
                return Err(
                    "dissolve_short_edge: both endpoints lie inside collinear spans (ambiguous)"
                        .into(),
                );
            }
            (None, None) => {
                return Err(
                    "dissolve_short_edge: neither endpoint lies strictly inside a valid collinear span above threshold"
                        .into(),
                );
            }
        };

        // Validate interpolated corner UVs and colors on both incident faces at `rm`.
        for fi in [f1, f2] {
            let f = &self.faces[fi];
            let n = f.verts.len();
            let pos = f
                .verts
                .iter()
                .position(|&x| x == rm)
                .ok_or_else(|| format!("dissolve_short_edge: missing vertex {rm} on face {fi}"))?;
            let prev_i = (pos + n - 1) % n;
            let next_i = (pos + 1) % n;
            let (i_keep, i_other) = if f.verts[prev_i] == keep && f.verts[next_i] == other {
                (prev_i, next_i)
            } else if f.verts[next_i] == keep && f.verts[prev_i] == other {
                (next_i, prev_i)
            } else {
                return Err(format!(
                    "dissolve_short_edge: non-adjacent span neighbors on face {fi}"
                ));
            };
            if !f.uvs.is_empty() {
                let expected_u =
                    f64::from(f.uvs[i_keep][0]) * (1.0 - t) + f64::from(f.uvs[i_other][0]) * t;
                let expected_v =
                    f64::from(f.uvs[i_keep][1]) * (1.0 - t) + f64::from(f.uvs[i_other][1]) * t;
                if (f64::from(f.uvs[pos][0]) - expected_u).abs() > 1e-4
                    || (f64::from(f.uvs[pos][1]) - expected_v).abs() > 1e-4
                {
                    return Err(format!(
                        "dissolve_short_edge: UV at removed corner on face {fi} deviates from span interpolation"
                    ));
                }
            }
            if !f.colors.is_empty() {
                for ch in 0..4 {
                    let expected = f64::from(f.colors[i_keep][ch]) * (1.0 - t)
                        + f64::from(f.colors[i_other][ch]) * t;
                    if (f64::from(f.colors[pos][ch]) - expected).abs() > 1e-4 {
                        return Err(format!(
                            "dissolve_short_edge: color at removed corner on face {fi} deviates from span interpolation"
                        ));
                    }
                }
            }
        }

        // Compact vertices (omitting `rm`, mapping `rm -> map[keep]`).
        let mut new_verts = Vec::with_capacity(nv - 1);
        let mut compact = vec![0usize; nv];
        for (vi, &p) in self.verts.iter().enumerate() {
            if vi == rm {
                continue;
            }
            compact[vi] = new_verts.len();
            new_verts.push(p);
        }
        compact[rm] = compact[keep];

        let mut out = self.clone();
        out.verts = new_verts;
        for (fi, f) in out.faces.iter_mut().enumerate() {
            if fi == f1 || fi == f2 {
                if let Some(pos) = f.verts.iter().position(|&x| x == rm) {
                    f.verts.remove(pos);
                    if !f.uvs.is_empty() {
                        f.uvs.remove(pos);
                    }
                    if !f.colors.is_empty() {
                        f.colors.remove(pos);
                    }
                }
            }
            for v_slot in &mut f.verts {
                *v_slot = compact[*v_slot];
            }
        }
        out.clear_certs();
        Ok((out, compact))
    }

    /// Insert one shared midpoint vertex on each selected edge while retaining all existing
    /// polygons and sampling each face's own UV and color layers independently (#872).
    ///
    /// New vertices are appended after the original vertices in selection order. Rejects open or
    /// non-manifold inputs, incomplete corner layers, non-edge diagonals, duplicate edges
    /// (including reversed duplicates), and midpoints that depart from a face's analytic surface.
    pub fn bisect_edges(&self, edges: &[[usize; 2]]) -> Result<PolyMesh, String> {
        let nv = self.verts.len();
        let inv = crate::invariants::MeshInvariants::compute(self);
        if !inv.watertight
            || !inv.consistent_winding
            || inv.boundary_edges > 0
            || inv.non_manifold_edges > 0
            || inv.non_manifold_verts > 0
        {
            return Err("bisect_edges: input must be a closed oriented solid".into());
        }
        for (fi, f) in self.faces.iter().enumerate() {
            if !f.uvs.is_empty() && f.uvs.len() != f.verts.len() {
                return Err(format!("bisect_edges: incomplete UV layer on face {fi}"));
            }
            if !f.colors.is_empty() && f.colors.len() != f.verts.len() {
                return Err(format!("bisect_edges: incomplete color layer on face {fi}"));
            }
        }
        let adj = self.build_adjacency();
        let surf_tol = 1e-4 * self.aabb().size().len().max(1.0);

        let mut out = self.clone();
        let mut edge_mid: HashMap<(usize, usize), usize> = HashMap::with_capacity(edges.len());
        for &[a, b] in edges {
            if a == b || a >= nv || b >= nv {
                return Err(format!("bisect_edges: invalid edge [{a}, {b}]"));
            }
            let key = edge_key(a, b);
            if edge_mid.contains_key(&key) {
                return Err(format!("bisect_edges: duplicate edge [{a}, {b}]"));
            }
            let Some(inc) = adj.edge_faces.get(&key) else {
                return Err(format!("bisect_edges: [{a}, {b}] is not a mesh edge"));
            };
            let mid = (self.verts[a] + self.verts[b]) * 0.5;
            for &fi in inc {
                if let Some(sr) = self.faces[fi].surface {
                    if let Some(surf) = self.surfaces.get(sr.id as usize) {
                        if surf.signed_distance(mid).abs() > surf_tol {
                            return Err(format!(
                                "bisect_edges: midpoint of [{a}, {b}] leaves analytic surface on face {fi}"
                            ));
                        }
                    }
                }
            }
            let mid_vid = out.add_vert(mid);
            edge_mid.insert(key, mid_vid);
        }

        for f in &mut out.faces {
            let n = f.verts.len();
            let has_uv = !f.uvs.is_empty();
            let has_col = !f.colors.is_empty();
            let mut new_v = SmallVec::with_capacity(n);
            let mut new_uv = Vec::with_capacity(if has_uv { n } else { 0 });
            let mut new_col = Vec::with_capacity(if has_col { n } else { 0 });
            for i in 0..n {
                let j = (i + 1) % n;
                let a = f.verts[i];
                let b = f.verts[j];
                new_v.push(a);
                if has_uv {
                    new_uv.push(f.uvs[i]);
                }
                if has_col {
                    new_col.push(f.colors[i]);
                }
                if let Some(&mid_vid) = edge_mid.get(&edge_key(a, b)) {
                    new_v.push(mid_vid);
                    if has_uv {
                        let ua = f.uvs[i];
                        let ub = f.uvs[j];
                        new_uv.push([
                            ((f64::from(ua[0]) + f64::from(ub[0])) * 0.5) as f32,
                            ((f64::from(ua[1]) + f64::from(ub[1])) * 0.5) as f32,
                        ]);
                    }
                    if has_col {
                        let ca = f.colors[i];
                        let cb = f.colors[j];
                        new_col.push([
                            ((f64::from(ca[0]) + f64::from(cb[0])) * 0.5) as f32,
                            ((f64::from(ca[1]) + f64::from(cb[1])) * 0.5) as f32,
                            ((f64::from(ca[2]) + f64::from(cb[2])) * 0.5) as f32,
                            ((f64::from(ca[3]) + f64::from(cb[3])) * 0.5) as f32,
                        ]);
                    }
                }
            }
            f.verts = new_v;
            if has_uv {
                f.uvs = new_uv;
            }
            if has_col {
                f.colors = new_col;
            }
        }
        out.clear_certs();
        Ok(out)
    }

    /// Compute a read-only topology plan for reversing regular quad subdivision via `iterations`
    /// alternating bipartite four-way fan dissolves while retaining `keep_vert` on every pass (#873).
    ///
    /// Two passes undo one Catmull-Clark refinement step in topology. Input mesh must be a single
    /// closed, consistently oriented, bipartite quad shell where every dissolved vertex has a
    /// regular 4-quad fan. Leaves `self` unchanged.
    pub fn unsubdivide_plan(
        &self,
        keep_vert: usize,
        iterations: usize,
    ) -> Result<UnsubdividePlan, String> {
        if self.faces.is_empty() {
            return Err("unsubdivide_plan: mesh has no faces".into());
        }
        let mut quads: Vec<[usize; 4]> = Vec::with_capacity(self.faces.len());
        for (fi, f) in self.faces.iter().enumerate() {
            if f.verts.len() != 4 {
                return Err(format!(
                    "unsubdivide_plan: face {fi} is not a quad ({} corners)",
                    f.verts.len()
                ));
            }
            let q = [f.verts[0], f.verts[1], f.verts[2], f.verts[3]];
            for i in 0..4 {
                if q[i] >= self.verts.len() {
                    return Err(format!(
                        "unsubdivide_plan: vertex {} out of range on face {fi}",
                        q[i]
                    ));
                }
                if q[i + 1..].contains(&q[i]) {
                    return Err(format!(
                        "unsubdivide_plan: repeated vertex {} on face {fi}",
                        q[i]
                    ));
                }
            }
            quads.push(q);
        }

        let validate_closed_quad_shell = |qs: &[[usize; 4]]| -> Result<Vec<usize>, String> {
            if qs.is_empty() {
                return Err("unsubdivide_plan: quad shell became empty".into());
            }
            let adj = EdgeAdjacency::from_loops(qs.iter().map(|q| q.as_slice()));
            let rep = adj.surface_report()?;
            if rep.boundary_edges > 0
                || rep.inconsistent_edges > 0
                || rep.overused_edges > 0
                || !rep.disconnected_fans.is_empty()
            {
                return Err(format!(
                    "unsubdivide_plan: not a closed oriented manifold quad shell (B={}, IW={}, OV={}, P={})",
                    rep.boundary_edges,
                    rep.inconsistent_edges,
                    rep.overused_edges,
                    rep.disconnected_fans.len()
                ));
            }
            let mut active: Vec<usize> = qs.iter().flat_map(|q| q.iter().copied()).collect();
            active.sort_unstable();
            active.dedup();
            // Verify single connected component via BFS over quad edges.
            let mut nbrs: HashMap<usize, Vec<usize>> = HashMap::with_capacity(active.len());
            for q in qs {
                for i in 0..4 {
                    let a = q[i];
                    let b = q[(i + 1) % 4];
                    nbrs.entry(a).or_default().push(b);
                    nbrs.entry(b).or_default().push(a);
                }
            }
            let mut visited: std::collections::HashSet<usize> =
                std::collections::HashSet::with_capacity(active.len());
            let mut stack = vec![active[0]];
            visited.insert(active[0]);
            while let Some(u) = stack.pop() {
                if let Some(ns) = nbrs.get(&u) {
                    for &w in ns {
                        if visited.insert(w) {
                            stack.push(w);
                        }
                    }
                }
            }
            if visited.len() != active.len() {
                return Err("unsubdivide_plan: input must be a single connected quad shell".into());
            }
            Ok(active)
        };

        let mut active = validate_closed_quad_shell(&quads)?;
        if !active.contains(&keep_vert) {
            return Err(format!(
                "unsubdivide_plan: keep_vert {keep_vert} is not on the quad shell"
            ));
        }

        let mut survivors = Vec::with_capacity(iterations);
        for pass in 0..iterations {
            // 2-color the bipartite quad graph starting from `keep_vert` (color 0 = keep, 1 = remove).
            let mut nbrs: HashMap<usize, Vec<usize>> = HashMap::with_capacity(active.len());
            for q in &quads {
                for i in 0..4 {
                    let a = q[i];
                    let b = q[(i + 1) % 4];
                    nbrs.entry(a).or_default().push(b);
                    nbrs.entry(b).or_default().push(a);
                }
            }
            let mut color: HashMap<usize, u8> = HashMap::with_capacity(active.len());
            let mut queue = std::collections::VecDeque::new();
            color.insert(keep_vert, 0);
            queue.push_back(keep_vert);
            while let Some(u) = queue.pop_front() {
                let c = color[&u];
                if let Some(ns) = nbrs.get(&u) {
                    for &w in ns {
                        if let Some(&wc) = color.get(&w) {
                            if wc == c {
                                return Err(format!(
                                    "unsubdivide_plan: quad shell is not bipartite at pass {pass}"
                                ));
                            }
                        } else {
                            color.insert(w, 1 - c);
                            queue.push_back(w);
                        }
                    }
                }
            }
            if color.len() != active.len() {
                return Err(format!(
                    "unsubdivide_plan: disconnected vertex during coloring at pass {pass}"
                ));
            }

            // For each color-1 vertex `r`, collect `(out_neighbor -> in_neighbor)` transitions from
            // every incident quad `[r, out_v, opp_v, in_v]`.
            let mut transitions: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
            for q in &quads {
                for i in 0..4 {
                    let r = q[i];
                    if color[&r] == 1 {
                        let out_v = q[(i + 1) % 4];
                        let in_v = q[(i + 3) % 4];
                        transitions.entry(r).or_default().push((out_v, in_v));
                    }
                }
            }

            let mut next_quads = Vec::with_capacity(transitions.len());
            for (&r, pairs) in &transitions {
                if pairs.len() != 4 {
                    return Err(format!(
                        "unsubdivide_plan: vertex {r} has valence {} (expected 4) at pass {pass}",
                        pairs.len()
                    ));
                }
                let mut next_map: HashMap<usize, usize> = HashMap::with_capacity(4);
                for &(a, b) in pairs {
                    if a == b || next_map.insert(a, b).is_some() {
                        return Err(format!(
                            "unsubdivide_plan: irregular fan around vertex {r} at pass {pass}"
                        ));
                    }
                }
                // Walk the 4-cycle starting at the smallest surviving neighbor for determinism.
                let start = *next_map.keys().min().ok_or_else(|| {
                    format!("unsubdivide_plan: empty fan around vertex {r} at pass {pass}")
                })?;
                let mut ring = [0usize; 4];
                let mut cur = start;
                for slot in &mut ring {
                    *slot = cur;
                    cur = *next_map.get(&cur).ok_or_else(|| {
                        format!(
                            "unsubdivide_plan: broken fan around vertex {r} at pass {pass}"
                        )
                    })?;
                }
                if cur != start {
                    return Err(format!(
                        "unsubdivide_plan: fan around vertex {r} does not form a 4-cycle at pass {pass}"
                    ));
                }
                for i in 0..4 {
                    if ring[i + 1..].contains(&ring[i]) {
                        return Err(format!(
                            "unsubdivide_plan: collapsed quad around vertex {r} at pass {pass}"
                        ));
                    }
                }
                next_quads.push(ring);
            }

            let mut pass_survivors: Vec<usize> = active
                .iter()
                .copied()
                .filter(|v| color[v] == 0)
                .collect();
            pass_survivors.sort_unstable();
            let validated_active = validate_closed_quad_shell(&next_quads)?;
            if validated_active != pass_survivors {
                return Err(format!(
                    "unsubdivide_plan: surviving vertices mismatch closed shell at pass {pass}"
                ));
            }
            survivors.push(pass_survivors);
            active = validated_active;
            quads = next_quads;
        }

        Ok(UnsubdividePlan { survivors, quads })
    }

}
