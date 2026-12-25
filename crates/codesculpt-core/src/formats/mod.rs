//! Interchange formats beyond glTF, OBJ, STL, 3MF and STEP: PLY, OFF, AMF, X3D, Collada (`.dae`)
//! and USD (`.usda` text, `.usdz` package) export; PLY, OFF and `.gltf` import.
//!
//! Every writer takes the parts of a scene ([`OutPart`]: a name, a `group()` path, a mesh in
//! world space); a single-part export is one part. PLY and OFF hold one mesh, so their parts are
//! merged. Print formats (PLY, OFF, AMF) are Z-up as modelled; display formats (X3D, USD) are
//! Y-up with the glTF turn `(x, y, z) -> (x, z, -y)`; Collada declares `Z_UP` and its unit.

pub mod amf;
pub mod dae;
pub mod gltf;
pub mod off;
pub mod ply;
pub(crate) mod tris;
pub mod usd;
pub mod x3d;

pub use tris::OutPart;

use crate::mesh::PolyMesh;
use crate::units::Unit;

/// Extensions the writers in this module handle.
pub const EXPORT_EXTS: [&str; 7] = ["ply", "off", "amf", "x3d", "dae", "usda", "usdz"];

/// The same list for messages.
pub const EXPORT_LIST: &str = ".ply, .off, .amf, .x3d, .dae, .usda, .usdz";

/// Whether [`write_parts`] writes `ext` (lower case, no dot).
pub fn is_export_ext(ext: &str) -> bool {
    EXPORT_EXTS.contains(&ext)
}

/// Write `parts` as `ext` (one of [`EXPORT_EXTS`]) for a model authored in `unit`;
/// `None` for another extension.
pub fn write_parts(parts: &[OutPart<'_>], ext: &str, unit: Unit) -> Option<Result<Vec<u8>, String>> {
    let res = match ext {
        "ply" => ply::write_ply(&merged(parts)),
        "off" => off::write_off(&merged(parts)),
        "amf" => amf::write_amf(parts, unit),
        "x3d" => x3d::write_x3d(parts, unit),
        "dae" => dae::write_dae(parts, unit),
        "usda" => usd::write_usda(parts, unit),
        "usdz" => usd::write_usdz(parts, unit),
        _ => return None,
    };
    Some(res)
}

/// [`write_parts`] for one mesh, written as one part named `name`.
pub fn write_mesh(mesh: &PolyMesh, ext: &str, unit: Unit, name: &str) -> Option<Result<Vec<u8>, String>> {
    write_parts(&[OutPart { name, group: None, mesh }], ext, unit)
}

/// All parts in one mesh (materials kept), for the single-mesh formats.
fn merged<'a>(parts: &[OutPart<'a>]) -> std::borrow::Cow<'a, PolyMesh> {
    match parts {
        [one] => std::borrow::Cow::Borrowed(one.mesh),
        _ => {
            let mut all = PolyMesh::new();
            for p in parts {
                all.append_mesh(p.mesh);
            }
            std::borrow::Cow::Owned(all)
        }
    }
}
