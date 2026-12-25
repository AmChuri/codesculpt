//! Maker features for printing: lithophanes ([`lithophane`]), text wrapped onto curved surfaces
//! ([`emboss`]), cutting a part that is too big for the printer into pieces with alignment dowels
//! ([`split`]) and single-nozzle filament swaps by height ([`layer_colors`]). Each is one short
//! call in the script language with defaults that print on an FDM printer as they are.

pub mod emboss;
pub mod layer_colors;
pub mod lithophane;
pub mod split;

use crate::math::Vec3;
use crate::mesh::PolyMesh;

/// Add triangle `(a, b, c)` to `m`, turned so its normal (at the vertices' current positions)
/// points along `want`. Builders place vertices in a simple space, add faces, then map them.
pub(crate) fn tri_facing(m: &mut PolyMesh, t: [usize; 3], want: Vec3, op_id: u32, tag: &str) {
    let p = &m.verts;
    let n = (p[t[1]] - p[t[0]]).cross(p[t[2]] - p[t[0]]);
    if n.dot(want) < 0.0 {
        m.add_face(vec![t[0], t[2], t[1]], op_id, Some(tag));
    } else {
        m.add_face(vec![t[0], t[1], t[2]], op_id, Some(tag));
    }
}

/// Add quad `a b c d` (in order around it) as two triangles facing `want`.
pub(crate) fn quad_facing(m: &mut PolyMesh, q: [usize; 4], want: Vec3, op_id: u32, tag: &str) {
    tri_facing(m, [q[0], q[1], q[2]], want, op_id, tag);
    tri_facing(m, [q[0], q[2], q[3]], want, op_id, tag);
}

/// "12.5" / "3" for notes: at most 2 decimals, no trailing zeros.
pub(crate) fn num(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}
