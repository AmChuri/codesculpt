//! Additive Manufacturing File Format (`.amf`, ISO/ASTM 52915) export: plain XML, one `<object>`
//! per part, one `<volume>` per material, `<material>` colours. Written in millimetres (the unit
//! slicers assume) and Z-up as modelled.

use std::collections::HashMap;
use std::fmt::Write as _;

use super::tris::{mat_slot, material, non_empty, short, triangles, xml_escape, OutPart};
use crate::units::Unit;

/// AMF XML of `parts` (model in `unit`), declared `unit="millimeter"`. Parts with the same
/// material (name and colour) share one `<material>`.
pub fn write_amf(parts: &[OutPart<'_>], unit: Unit) -> Result<Vec<u8>, String> {
    let parts = non_empty(parts, "AMF")?;
    let k = unit.meters_per_unit() / Unit::Millimeter.meters_per_unit();
    let mut s = String::with_capacity(4096);
    let _ = write!(
        s,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<amf unit=\"millimeter\" version=\"1.1\">\n<metadata type=\"producer\">{}</metadata>\n",
        xml_escape(crate::GENERATOR)
    );
    // (name, rgba bits) -> material id, ids from 1
    let mut mat_ids: HashMap<(String, [u32; 4]), usize> = HashMap::new();
    let mut materials = String::new();
    let mut objects = String::new();
    for (oid, part) in parts.iter().enumerate() {
        let mesh = part.mesh;
        let tris = triangles(mesh);
        if tris.is_empty() {
            continue;
        }
        let mut used = vec![false; mesh.verts.len()];
        for t in &tris {
            for v in t.verts(mesh) {
                used[v] = true;
            }
        }
        let mut remap = vec![0usize; mesh.verts.len()];
        let _ = write!(objects, "<object id=\"{oid}\">\n<metadata type=\"name\">{}</metadata>\n<mesh>\n<vertices>\n", xml_escape(part.name));
        let mut n = 0usize;
        for (i, v) in mesh.verts.iter().enumerate() {
            if used[i] {
                remap[i] = n;
                n += 1;
                let _ = writeln!(
                    objects,
                    "<vertex><coordinates><x>{}</x><y>{}</y><z>{}</z></coordinates></vertex>",
                    v.x * k + 0.0,
                    v.y * k + 0.0,
                    v.z * k + 0.0
                );
            }
        }
        objects.push_str("</vertices>\n");
        // one volume per material slot, in slot order
        let slots = mesh.materials.len().max(1);
        for slot in 0..slots {
            let in_slot: Vec<_> = tris.iter().filter(|t| mat_slot(mesh, t.face) == slot).collect();
            if in_slot.is_empty() {
                continue;
            }
            let attr = if mesh.materials.is_empty() {
                String::new()
            } else {
                let m = material(mesh, slot);
                let key = (m.name.clone(), m.color.map(f32::to_bits));
                let next = mat_ids.len() + 1;
                let id = *mat_ids.entry(key).or_insert_with(|| {
                    let c = m.color;
                    let _ = write!(
                        materials,
                        "<material id=\"{next}\">\n<metadata type=\"name\">{}</metadata>\n<color><r>{}</r><g>{}</g><b>{}</b><a>{}</a></color>\n</material>\n",
                        xml_escape(&m.name),
                        short(c[0]),
                        short(c[1]),
                        short(c[2]),
                        short(c[3])
                    );
                    next
                });
                format!(" materialid=\"{id}\"")
            };
            let _ = writeln!(objects, "<volume{attr}>");
            for t in in_slot {
                let [a, b, c] = t.verts(mesh);
                let _ = writeln!(objects, "<triangle><v1>{}</v1><v2>{}</v2><v3>{}</v3></triangle>", remap[a], remap[b], remap[c]);
            }
            objects.push_str("</volume>\n");
        }
        objects.push_str("</mesh>\n</object>\n");
    }
    s.push_str(&materials);
    s.push_str(&objects);
    s.push_str("</amf>\n");
    Ok(s.into_bytes())
}
