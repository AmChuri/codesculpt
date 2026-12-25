//! Non-mutating position, normal, UV and transform samplers on [`PolyMesh`]: each returns values
//! in input order and leaves the mesh unchanged (upstream #854, #862-#864, #890-#892, #895).
#![warn(missing_docs)]

use super::PolyMesh;
use crate::math::Vec3;
use std::collections::HashMap;

impl PolyMesh {
    /// Sample vertex positions resized about a bounds-relative `anchor` by a positive `scale` and
    /// moved by `shift` multiples of the original bounding-box size, in vertex order, leaving
    /// `self` unchanged (upstream #895).
    ///
    /// `anchor` components run from `-0.5` (box minimum) through `0` (centre) to `0.5` (box
    /// maximum) on each axis. Errors on an empty mesh, non-finite arguments, or a scale component
    /// that is not positive.
    pub fn bounds_positions(&self, anchor: Vec3, scale: Vec3, shift: Vec3) -> Result<Vec<Vec3>, String> {
        if self.verts.is_empty() {
            return Err("bounds_positions: empty mesh".into());
        }
        if !anchor.is_finite() || !scale.is_finite() || !shift.is_finite() {
            return Err("bounds_positions: anchor, scale, and shift must be finite".into());
        }
        if scale.x <= 0.0 || scale.y <= 0.0 || scale.z <= 0.0 {
            return Err("bounds_positions: scale components must be positive".into());
        }
        let bb = self.aabb();
        let ext = bb.size();
        let center = bb.center();
        let pivot = Vec3::new(center.x + anchor.x * ext.x, center.y + anchor.y * ext.y, center.z + anchor.z * ext.z);
        let delta = Vec3::new(shift.x * ext.x, shift.y * ext.y, shift.z * ext.z);
        Ok(self
            .verts
            .iter()
            .map(|&p| {
                Vec3::new(
                    pivot.x + (p.x - pivot.x) * scale.x + delta.x,
                    pivot.y + (p.y - pivot.y) * scale.y + delta.y,
                    pivot.z + (p.z - pivot.z) * scale.z + delta.z,
                )
            })
            .collect())
    }

    /// One unit vertex normal per vertex, the sum of the incident face normals weighted by face
    /// area (the neutral face-area weighting of Blender's `MOD_weighted_normal.cc`,
    /// GPL-2.0-or-later) (upstream #892).
    ///
    /// Errors on an empty mesh and on a vertex that no face uses or whose weighted sum is
    /// (nearly) zero.
    pub fn area_weighted_vertex_normals(&self) -> Result<Vec<Vec3>, String> {
        if self.verts.is_empty() || self.faces.is_empty() {
            return Err("area_weighted_vertex_normals: empty mesh".into());
        }
        let mut acc = vec![Vec3::ZERO; self.verts.len()];
        for (fi, f) in self.faces.iter().enumerate() {
            let n = self.face_normal(fi);
            let area = self.face_area(fi);
            if n.len_sq() <= 1e-24 || !area.is_finite() || area <= 0.0 {
                continue;
            }
            let w = n.normalized() * area;
            for (ci, &vi) in f.verts.iter().enumerate() {
                if vi < acc.len() && !f.verts[..ci].contains(&vi) {
                    acc[vi] += w;
                }
            }
        }
        let mut out = Vec::with_capacity(self.verts.len());
        for (vi, sum) in acc.into_iter().enumerate() {
            let len = sum.len();
            if !len.is_finite() || len <= 1e-6 {
                return Err(format!(
                    "area_weighted_vertex_normals: degenerate or isolated vertex {vi} (weight={len})"
                ));
            }
            out.push(sum / len);
        }
        Ok(out)
    }

    /// One unit radial vertex normal per vertex: the gradient of the ellipsoid through each
    /// vertex centred at `center` with the bounding-box size as its axes (the radial mode of
    /// Blender's `MOD_normal_edit.cc`, GPL-2.0-or-later) (upstream #892).
    ///
    /// Errors on an empty mesh, a non-finite `center`, a bounding box flat on any axis (below
    /// `1e-6`), and a vertex lying on `center`.
    pub fn radial_vertex_normals(&self, center: Vec3) -> Result<Vec<Vec3>, String> {
        if self.verts.is_empty() {
            return Err("radial_vertex_normals: empty mesh".into());
        }
        if !center.is_finite() {
            return Err("radial_vertex_normals: center must be finite".into());
        }
        let ext = self.aabb().size();
        if !ext.is_finite() || ext.x < 1e-6 || ext.y < 1e-6 || ext.z < 1e-6 {
            return Err(format!(
                "radial_vertex_normals: degenerate AABB extents ({}, {}, {})",
                ext.x, ext.y, ext.z
            ));
        }
        let inv_sq = Vec3::new(1.0 / (ext.x * ext.x), 1.0 / (ext.y * ext.y), 1.0 / (ext.z * ext.z));
        let mut out = Vec::with_capacity(self.verts.len());
        for (vi, &p) in self.verts.iter().enumerate() {
            let d = p - center;
            let grad = Vec3::new(d.x * inv_sq.x, d.y * inv_sq.y, d.z * inv_sq.z);
            let len = grad.len();
            if !len.is_finite() || len < 1e-9 {
                return Err(format!("radial_vertex_normals: vertex {vi} coincides with radial center"));
            }
            out.push(grad / len);
        }
        Ok(out)
    }

    /// Stations along an existing face edge `[a, b]` for sweeping a round or square section of
    /// `radius` along it, from `verts[a]` to `verts[b]` (upstream #891).
    ///
    /// The edge gets one interior station per full diameter, `floor(len / (2 * radius))` (in
    /// single precision, at most 128), spaced evenly, as Blender's skin modifier
    /// (`MOD_skin.cc`, GPL-2.0-or-later) subdivides edges. Errors on a non-positive or
    /// non-finite radius, out-of-range or equal indices, a pair that is not an edge of any face
    /// (a diagonal), and a zero-length edge.
    pub fn skin_link_path(&self, edge: [usize; 2], radius: f64) -> Result<Vec<Vec3>, String> {
        if !radius.is_finite() || radius <= 0.0 {
            return Err("skin_link_path: radius must be finite and positive".into());
        }
        let [a, b] = edge;
        if a >= self.verts.len() || b >= self.verts.len() || a == b {
            return Err(format!(
                "skin_link_path: invalid edge [{a}, {b}] for mesh with {} vertices",
                self.verts.len()
            ));
        }
        let is_face_edge = self.faces.iter().any(|f| {
            let n = f.verts.len();
            (0..n).any(|i| {
                let u = f.verts[i];
                let v = f.verts[(i + 1) % n];
                (u == a && v == b) || (u == b && v == a)
            })
        });
        if !is_face_edge {
            return Err(format!("skin_link_path: [{a}, {b}] is not an edge of any face"));
        }
        let p0 = self.verts[a];
        let p1 = self.verts[b];
        let delta = p1 - p0;
        let len = delta.len();
        if !len.is_finite() || len <= 1e-12 {
            return Err("skin_link_path: degenerate zero-length edge".into());
        }
        let interior = ((len as f32 / (2.0_f32 * radius as f32)).floor().max(0.0) as usize).min(128);
        let steps = interior + 1;
        let mut path = Vec::with_capacity(steps + 1);
        path.push(p0);
        for i in 1..steps {
            path.push(p0 + delta * (i as f64 / steps as f64));
        }
        path.push(p1);
        Ok(path)
    }

    /// Affine fit `(scale_x, yaw_deg, translation)` that lays this mesh's X extent along a
    /// horizontal segment `a -> b`, keeping vertex and face indices (upstream #890).
    ///
    /// Applying `m.scale(Vec3::new(scale_x, 1.0, 1.0))`, then `m.rotate_deg(0.0, 0.0, yaw_deg)`,
    /// then `m.translate(translation)` maps the mesh's minimum-X plane onto `a` and its
    /// maximum-X plane onto `b`, keeping any cross-section offset from the local X axis (as
    /// Blender's `curve_deform.cc`, GPL-2.0-or-later, fits a beam to a straight curve). Errors on
    /// an empty mesh, zero X extent, non-finite endpoints, a zero-length segment, and a segment
    /// that is not horizontal (`a.z != b.z`).
    pub fn x_segment_transform(&self, a: Vec3, b: Vec3) -> Result<(f64, f64, Vec3), String> {
        if self.verts.is_empty() {
            return Err("x_segment_transform: empty mesh".into());
        }
        if !a.is_finite() || !b.is_finite() {
            return Err("x_segment_transform: segment endpoints must be finite".into());
        }
        let d = b - a;
        if d.z.abs() > 1e-9 {
            return Err(format!("x_segment_transform: segment must be horizontal (dz={})", d.z));
        }
        let seg_len = d.x.hypot(d.y);
        if !seg_len.is_finite() || seg_len <= 1e-12 {
            return Err("x_segment_transform: zero-length segment".into());
        }
        let bb = self.aabb();
        let dx = bb.max.x - bb.min.x;
        if !dx.is_finite() || dx <= 1e-12 {
            return Err("x_segment_transform: mesh has zero X extent".into());
        }
        let k = seg_len / dx;
        let yaw_rad = d.y.atan2(d.x);
        let (sin_y, cos_y) = yaw_rad.sin_cos();
        let x0 = k * bb.min.x;
        let t = Vec3::new(a.x - x0 * cos_y, a.y - x0 * sin_y, a.z);
        Ok((k, yaw_rad.to_degrees(), t))
    }

    /// Simultaneous one-step uniform Laplacian position update for `selected` vertices (#854).
    ///
    /// Each distinct edge neighbor contributes once (including unselected neighbors). Output
    /// positions follow the order of `selected` and leave `self` unchanged. Rejects duplicate
    /// indices, out-of-range indices, and non-finite `factor` or coordinates.
    pub fn smoothed_positions(&self, selected: &[usize], factor: f64) -> Result<Vec<Vec3>, String> {
        if !factor.is_finite() {
            return Err("smoothed_positions: factor must be finite".into());
        }
        let nv = self.verts.len();
        let mut seen = vec![false; nv];
        for &vi in selected {
            if vi >= nv {
                return Err(format!(
                    "smoothed_positions: vertex index {vi} out of range (verts={nv})"
                ));
            }
            if seen[vi] {
                return Err(format!(
                    "smoothed_positions: duplicate vertex index {vi} in selection"
                ));
            }
            seen[vi] = true;
        }
        for (vi, p) in self.verts.iter().enumerate() {
            if !p.is_finite() {
                return Err(format!(
                    "smoothed_positions: vertex {vi} has non-finite position"
                ));
            }
        }
        let mut nbrs: Vec<Vec<usize>> = vec![Vec::new(); nv];
        for f in &self.faces {
            let n = f.verts.len();
            for i in 0..n {
                let u = f.verts[i];
                let v = f.verts[(i + 1) % n];
                if u == v || u >= nv || v >= nv {
                    continue;
                }
                if seen[u] {
                    nbrs[u].push(v);
                }
                if seen[v] {
                    nbrs[v].push(u);
                }
            }
        }
        let mut out = Vec::with_capacity(selected.len());
        for &vi in selected {
            let list = &mut nbrs[vi];
            list.sort_unstable();
            list.dedup();
            if list.is_empty() {
                out.push(self.verts[vi]);
            } else {
                let mut sum = Vec3::ZERO;
                for &nb in list.iter() {
                    sum += self.verts[nb];
                }
                let mean = sum / (list.len() as f64);
                out.push(self.verts[vi].lerp(mean, factor));
            }
        }
        Ok(out)
    }

    /// Snap uniquely paired opposite selected vertices to plane symmetry across `axis` (#862).
    ///
    /// Follows Blender's `mesh_symmetry_snap_exec` (GPL-2.0-or-later) interpolation convention:
    /// `factor = 0.0` keeps the negative side, `factor = 1.0` keeps the positive side, and
    /// `factor = 0.5` averages both sides. Output follows `selected` order and leaves `self`
    /// unchanged. Every selected vertex must match a unique opposite-side partner in the full
    /// mesh within absolute distance `threshold`, and that partner must also be selected.
    pub fn symmetric_positions(
        &self,
        selected: &[usize],
        axis: char,
        threshold: f64,
        factor: f64,
    ) -> Result<Vec<Vec3>, String> {
        let axis_idx = match axis {
            'x' | 'X' => 0usize,
            'y' | 'Y' => 1usize,
            'z' | 'Z' => 2usize,
            _ => {
                return Err(format!(
                    "symmetric_positions: invalid axis '{axis}' (expected X, Y, or Z)"
                ));
            }
        };
        if !threshold.is_finite() || threshold < 0.0 {
            return Err(format!(
                "symmetric_positions: threshold must be finite and non-negative (got {threshold})"
            ));
        }
        if !factor.is_finite() {
            return Err("symmetric_positions: factor must be finite".into());
        }
        let nv = self.verts.len();
        for (vi, p) in self.verts.iter().enumerate() {
            if !p.is_finite() {
                return Err(format!(
                    "symmetric_positions: vertex {vi} has non-finite position"
                ));
            }
        }
        let mut is_selected = vec![false; nv];
        for &vi in selected {
            if vi >= nv {
                return Err(format!(
                    "symmetric_positions: vertex index {vi} out of range (verts={nv})"
                ));
            }
            if is_selected[vi] {
                return Err(format!(
                    "symmetric_positions: duplicate vertex index {vi} in selection"
                ));
            }
            is_selected[vi] = true;
        }

        let reflect = |p: Vec3| -> Vec3 {
            match axis_idx {
                0 => Vec3::new(-p.x, p.y, p.z),
                1 => Vec3::new(p.x, -p.y, p.z),
                _ => Vec3::new(p.x, p.y, -p.z),
            }
        };
        let coord = |p: Vec3| -> f64 {
            match axis_idx {
                0 => p.x,
                1 => p.y,
                _ => p.z,
            }
        };

        // Find unique symmetric partner in the full mesh for every selected vertex.
        let mut partner: HashMap<usize, usize> = HashMap::with_capacity(selected.len());
        for &vi in selected {
            let mirrored = reflect(self.verts[vi]);
            let mut found = None;
            for (vj, &q) in self.verts.iter().enumerate() {
                if vj == vi {
                    continue;
                }
                if (q - mirrored).len() <= threshold {
                    if found.is_some() {
                        return Err(format!(
                            "symmetric_positions: vertex {vi} has ambiguous mirror neighbors within {threshold}"
                        ));
                    }
                    found = Some(vj);
                }
            }
            let Some(vj) = found else {
                return Err(format!(
                    "symmetric_positions: vertex {vi} has no mirror partner within {threshold}"
                ));
            };
            if !is_selected[vj] {
                return Err(format!(
                    "symmetric_positions: mirror partner {vj} of vertex {vi} is not selected"
                ));
            }
            let ci = coord(self.verts[vi]);
            let cj = coord(self.verts[vj]);
            if ci * cj >= 0.0 {
                return Err(format!(
                    "symmetric_positions: paired vertices ({vi}, {vj}) do not lie on opposite sides of axis '{axis}'"
                ));
            }
            partner.insert(vi, vj);
        }
        // Ensure mutual pairing (bijection).
        for (&vi, &vj) in &partner {
            if partner.get(&vj) != Some(&vi) {
                return Err(format!(
                    "symmetric_positions: asymmetric partner mapping between {vi} and {vj}"
                ));
            }
        }

        let mut out = Vec::with_capacity(selected.len());
        for &vi in selected {
            let vj = partner[&vi];
            let pi = self.verts[vi];
            let pj = self.verts[vj];
            let snapped = if coord(pi) > 0.0 {
                reflect(pj).lerp(pi, factor)
            } else {
                pi.lerp(reflect(pj), factor)
            };
            out.push(snapped);
        }
        Ok(out)
    }

    /// Project corners of one warped polygon (`>= 4` corners) toward its original Newell plane
    /// anchored at its edge-length-weighted center, scaled by `factor` (#863).
    ///
    /// Follows Blender's single-face planar projection (`BMO_planar_faces_exec` /
    /// `BM_face_calc_center_median_weighted`, GPL-2.0-or-later). Corners within `1e-5` units of
    /// the plane remain unchanged. Returns positions in face loop order and leaves `self` intact.
    pub fn planar_face_positions(
        &self,
        face_idx: usize,
        factor: f64,
    ) -> Result<Vec<Vec3>, String> {
        if !factor.is_finite() {
            return Err("planar_face_positions: factor must be finite".into());
        }
        let Some(f) = self.faces.get(face_idx) else {
            return Err(format!(
                "planar_face_positions: face index {face_idx} out of range (faces={})",
                self.faces.len()
            ));
        };
        let n = f.verts.len();
        if n < 4 {
            return Err(format!(
                "planar_face_positions: face {face_idx} has {n} corners (requires >= 4)"
            ));
        }
        for &vi in &f.verts {
            if vi >= self.verts.len() || !self.verts[vi].is_finite() {
                return Err(format!(
                    "planar_face_positions: invalid vertex {vi} on face {face_idx}"
                ));
            }
        }
        let normal = self.face_normal(face_idx);
        let n_len = normal.len();
        if !n_len.is_finite() || n_len <= 1e-12 {
            return Err(format!(
                "planar_face_positions: face {face_idx} has degenerate normal"
            ));
        }
        let unit_n = normal / n_len;

        // Edge-length-weighted median center.
        let mut center_sum = Vec3::ZERO;
        let mut weight_sum = 0.0f64;
        for i in 0..n {
            let p_prev = self.verts[f.verts[(i + n - 1) % n]];
            let p_curr = self.verts[f.verts[i]];
            let p_next = self.verts[f.verts[(i + 1) % n]];
            let w = (p_curr - p_prev).len() + (p_next - p_curr).len();
            center_sum += p_curr * w;
            weight_sum += w;
        }
        if !weight_sum.is_finite() || weight_sum <= 1e-12 {
            return Err(format!(
                "planar_face_positions: face {face_idx} has zero perimeter"
            ));
        }
        let center = center_sum / weight_sum;

        let mut out = Vec::with_capacity(n);
        for &vi in &f.verts {
            let p = self.verts[vi];
            let dist = (p - center).dot(unit_n);
            if dist.abs() <= 1e-5 {
                out.push(p);
            } else {
                out.push(p - unit_n * (dist * factor));
            }
        }
        Ok(out)
    }

    /// Unfold per-corner UVs onto an extrusion `wall_face` across its shared edge with `cap_face`
    /// using `cap_uvs` (#864).
    ///
    /// Returns four UV pairs in `wall_face` corner order, reusing both shared-edge cap UVs exactly
    /// and unfolding the opposite wall vertices outward from the cap chart at the shared edge's
    /// isotropic UV-to-3D scale. Rejects incomplete, constant, or collinear cap charts, non-quad
    /// walls, non-convex/non-planar caps, and face pairs without a unique opposite shared edge.
    pub fn extrusion_wall_uvs(
        &self,
        cap_face: usize,
        wall_face: usize,
        cap_uvs: &[[f32; 2]],
    ) -> Result<[[f32; 2]; 4], String> {
        let Some(cap) = self.faces.get(cap_face) else {
            return Err(format!("extrusion_wall_uvs: cap face {cap_face} out of range"));
        };
        let Some(wall) = self.faces.get(wall_face) else {
            return Err(format!("extrusion_wall_uvs: wall face {wall_face} out of range"));
        };
        if cap_face == wall_face {
            return Err("extrusion_wall_uvs: cap and wall must be distinct faces".into());
        }
        let nc = cap.verts.len();
        if nc < 3 {
            return Err("extrusion_wall_uvs: cap face has fewer than 3 corners".into());
        }
        if wall.verts.len() != 4 {
            return Err(format!(
                "extrusion_wall_uvs: wall face must be a quad (got {} corners)",
                wall.verts.len()
            ));
        }
        if cap_uvs.len() != nc {
            return Err(format!(
                "extrusion_wall_uvs: expected {nc} cap UVs, got {}",
                cap_uvs.len()
            ));
        }
        for (i, &[u, v]) in cap_uvs.iter().enumerate() {
            if !u.is_finite() || !v.is_finite() {
                return Err(format!("extrusion_wall_uvs: non-finite cap UV at corner {i}"));
            }
        }
        // Validate cap UV chart has non-zero 2D signed area (rejects constant or collinear charts).
        let mut uv_area2 = 0.0f64;
        for i in 0..nc {
            let [u0, v0] = cap_uvs[i];
            let [u1, v1] = cap_uvs[(i + 1) % nc];
            uv_area2 += f64::from(u0) * f64::from(v1) - f64::from(v0) * f64::from(u1);
        }
        if !uv_area2.is_finite() || uv_area2.abs() <= 1e-10 {
            return Err("extrusion_wall_uvs: cap UV chart is degenerate or collinear".into());
        }

        // Validate cap is convex and planar in 3D.
        let cap_n = self.face_normal(cap_face);
        let cap_nl = cap_n.len();
        if !cap_nl.is_finite() || cap_nl <= 1e-12 {
            return Err("extrusion_wall_uvs: cap face has degenerate normal".into());
        }
        let cap_unit_n = cap_n / cap_nl;
        let cap_c = self.face_centroid(cap_face);
        let plane_tol = 1e-4 * self.aabb().size().len().max(1.0);
        for i in 0..nc {
            let p0 = self.verts[cap.verts[i]];
            let p1 = self.verts[cap.verts[(i + 1) % nc]];
            let p2 = self.verts[cap.verts[(i + 2) % nc]];
            if (p0 - cap_c).dot(cap_unit_n).abs() > plane_tol {
                return Err("extrusion_wall_uvs: cap face is not planar".into());
            }
            if (p1 - p0).cross(p2 - p1).dot(cap_unit_n) <= -1e-9 {
                return Err("extrusion_wall_uvs: cap face is not convex".into());
            }
        }

        // Locate the unique opposite shared edge: cap has `a -> b`, wall has `b -> a`.
        let mut shared: Option<(usize, usize)> = None;
        for ci in 0..nc {
            let a = cap.verts[ci];
            let b = cap.verts[(ci + 1) % nc];
            for wi in 0..4 {
                if wall.verts[wi] == b && wall.verts[(wi + 1) % 4] == a {
                    if shared.is_some() {
                        return Err(
                            "extrusion_wall_uvs: cap and wall share multiple opposite edges".into(),
                        );
                    }
                    shared = Some((ci, wi));
                }
            }
        }
        let Some((ci, wi)) = shared else {
            return Err(
                "extrusion_wall_uvs: wall face does not share an opposite edge with cap face"
                    .into(),
            );
        };

        let ci_next = (ci + 1) % nc;
        let va = cap.verts[ci];
        let vb = cap.verts[ci_next];
        let vc = wall.verts[(wi + 2) % 4]; // adjacent to va
        let vd = wall.verts[(wi + 3) % 4]; // adjacent to vb
        if vc == va || vc == vb || vd == va || vd == vb || vc == vd {
            return Err("extrusion_wall_uvs: wall quad has repeated vertices".into());
        }

        let pa = self.verts[va];
        let pb = self.verts[vb];
        let pc = self.verts[vc];
        let pd = self.verts[vd];

        let e3 = pb - pa;
        let len_3d = e3.len();
        if !len_3d.is_finite() || len_3d <= 1e-12 {
            return Err("extrusion_wall_uvs: shared edge has zero 3D length".into());
        }
        let t_dir = e3 / len_3d;

        let uv_a = cap_uvs[ci];
        let uv_b = cap_uvs[ci_next];
        let du = f64::from(uv_b[0]) - f64::from(uv_a[0]);
        let dv = f64::from(uv_b[1]) - f64::from(uv_a[1]);
        let len_uv = du.hypot(dv);
        if !len_uv.is_finite() || len_uv <= 1e-12 {
            return Err("extrusion_wall_uvs: shared edge has zero UV length".into());
        }
        let scale = len_uv / len_3d;
        // Outward perpendicular in UV space: right of `a -> b` when cap chart is CCW (`uv_area2 > 0`),
        // left when cap chart is CW (`uv_area2 < 0`).
        let (out_u, out_v) = if uv_area2 > 0.0 {
            (dv / len_uv, -du / len_uv)
        } else {
            (-dv / len_uv, du / len_uv)
        };
        let (tan_u, tan_v) = (du / len_uv, dv / len_uv);

        let dc = pc - pa;
        let tc = dc.dot(t_dir);
        let perp_c = dc - t_dir * tc;
        let hc = perp_c.len();

        let dd = pd - pb;
        let td = dd.dot(t_dir);
        let perp_d = dd - t_dir * td;
        let hd = perp_d.len();

        if hc <= 1e-12 || hd <= 1e-12 || perp_c.dot(perp_d) <= 0.0 {
            return Err("extrusion_wall_uvs: degenerate or folded wall quad".into());
        }

        let uv_c = [
            (f64::from(uv_a[0]) + tan_u * (tc * scale) + out_u * (hc * scale)) as f32,
            (f64::from(uv_a[1]) + tan_v * (tc * scale) + out_v * (hc * scale)) as f32,
        ];
        let uv_d = [
            (f64::from(uv_b[0]) + tan_u * (td * scale) + out_u * (hd * scale)) as f32,
            (f64::from(uv_b[1]) + tan_v * (td * scale) + out_v * (hd * scale)) as f32,
        ];

        let mut out = [[0.0f32; 2]; 4];
        out[wi] = uv_b;
        out[(wi + 1) % 4] = uv_a;
        out[(wi + 2) % 4] = uv_c;
        out[(wi + 3) % 4] = uv_d;
        Ok(out)
    }
}
