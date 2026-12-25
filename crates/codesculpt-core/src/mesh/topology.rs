//! Read-only topology queries and plans on [`PolyMesh`] that return new meshes or index maps and
//! leave the input untouched (upstream #899).
#![warn(missing_docs)]

use super::PolyMesh;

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
}
