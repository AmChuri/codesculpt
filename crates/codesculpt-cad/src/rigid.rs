//! Rigid placement shared by workplanes, joints and analytic solids: moves the vertices, the
//! analytic surface records and any photo-texture projection together, so a placed part keeps
//! its exact surfaces and its textures.

use codesculpt_core::math::Vec3;
use codesculpt_core::PolyMesh;

/// Move every point `p` of `mesh` to `cols[0] * p.x + cols[1] * p.y + cols[2] * p.z + t`.
///
/// `cols` must be an orthonormal right-handed frame (a proper rotation), so face winding and
/// analytic surface senses stay valid.
pub(crate) fn apply(mesh: &mut PolyMesh, cols: [Vec3; 3], t: Vec3) {
    let m = [
        [cols[0].x, cols[1].x, cols[2].x],
        [cols[0].y, cols[1].y, cols[2].y],
        [cols[0].z, cols[1].z, cols[2].z],
    ];
    for v in &mut mesh.verts {
        *v = v.mul_mat3(&m) + t;
    }
    for s in &mut mesh.surfaces {
        *s = s.rotated_mat3(&m).translated(t);
    }
    mesh.textures_follow(&m, t);
}
