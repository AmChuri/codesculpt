//! Non-mutating position, normal and transform samplers on [`PolyMesh`]: each returns values in
//! input order and leaves the mesh unchanged (upstream #890, #891, #892, #895).
#![warn(missing_docs)]

use super::PolyMesh;
use crate::math::Vec3;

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
}
