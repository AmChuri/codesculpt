//! Per-face inset that never merges neighbouring selected faces (upstream #865).
#![warn(missing_docs)]

use super::inset_one_face;
use crate::mesh::PolyMesh;
use crate::selector::FaceSelector;
use std::collections::HashSet;

/// Inset each selected face on its own, in source face order (upstream #865).
///
/// Unlike [`super::inset_faces`], selected faces that share edges and a plane are NOT merged
/// into one region: every selected face is replaced, in place, by its rim quads (tagged `rim`)
/// followed by its inner face (tagged `inner`, keeping the source face's lineage and tags).
/// Unselected faces keep their relative order.
///
/// Errors when the selector matches no face, `amount` is not a finite distance above zero,
/// `depth` is not finite, or a face cannot take a border of `amount`.
pub fn inset_individual_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    amount: f64,
    depth: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: Vec<usize> = sel.select(mesh);
    if selected.is_empty() {
        return Err("inset_individual_faces: face selector matched 0 faces".into());
    }
    if !amount.is_finite() || amount <= 0.0 {
        return Err(format!("inset_individual_faces: amount must be a finite distance > 0 (got {amount})"));
    }
    if !depth.is_finite() {
        return Err(format!("inset_individual_faces: depth must be finite (got {depth})"));
    }
    let sel_set: HashSet<usize> = selected.into_iter().collect();
    let mut out = PolyMesh::new();
    out.verts = mesh.verts.clone();
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    out.surfaces = mesh.surfaces.clone();

    for (fi, f) in mesh.faces.iter().enumerate() {
        if sel_set.contains(&fi) {
            inset_one_face(mesh, fi, amount, depth, op_id, &mut out)?;
        } else {
            out.faces.push(f.clone());
        }
    }
    out.compact_unused_verts();
    out.ensure_outward_winding();
    Ok(out)
}
