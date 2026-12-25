//! X3D 3.3 (`.x3d`, XML encoding) export: one `Shape` per part and material (`Material`
//! colours), `group()` paths as nested `Group`s, `IndexedFaceSet` triangles whose `creaseAngle`
//! follows the part's `smooth()` angle. X3D is metres and Y-up by definition, so positions are
//! scaled to metres and turned like glTF.

use std::collections::HashSet;
use std::fmt::Write as _;

use super::tris::{group_tree, ident, mat_slot, material, non_empty, rgb_text, short, triangles, xml_escape, yup, GroupNode, OutPart};
use crate::units::Unit;

/// X3D XML of `parts` (model in `unit`).
pub fn write_x3d(parts: &[OutPart<'_>], unit: Unit) -> Result<Vec<u8>, String> {
    let parts = non_empty(parts, "X3D")?;
    let mut s = String::with_capacity(4096);
    let _ = write!(
        s,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <X3D profile=\"Interchange\" version=\"3.3\" xmlns:xsd=\"http://www.w3.org/2001/XMLSchema-instance\" xsd:noNamespaceSchemaLocation=\"http://www.web3d.org/specifications/x3d-3.3.xsd\">\n\
         <head>\n<meta name=\"generator\" content=\"{}\"/>\n</head>\n<Scene>\n",
        xml_escape(crate::GENERATOR)
    );
    let mut defs = HashSet::new();
    write_group(&mut s, &group_tree(&parts), &parts, unit.meters_per_unit(), &mut defs);
    s.push_str("</Scene>\n</X3D>\n");
    Ok(s.into_bytes())
}

fn write_group(s: &mut String, node: &GroupNode, parts: &[OutPart<'_>], k: f64, defs: &mut HashSet<String>) {
    for &i in &node.parts {
        write_part(s, &parts[i], k, defs);
    }
    for child in &node.children {
        let _ = writeln!(s, "<Group DEF=\"{}\">", ident(&child.name, defs));
        write_group(s, child, parts, k, defs);
        s.push_str("</Group>\n");
    }
}

fn write_part(s: &mut String, part: &OutPart<'_>, k: f64, defs: &mut HashSet<String>) {
    let mesh = part.mesh;
    let tris = triangles(mesh);
    if tris.is_empty() {
        return;
    }
    let name = ident(part.name, defs);
    let points_def = ident(&format!("{name}_points"), defs);
    let crease = mesh.smooth_angle_deg.filter(|a| *a > 0.0).map_or(0.0, f64::to_radians);
    let mut used = vec![false; mesh.verts.len()];
    for t in &tris {
        for v in t.verts(mesh) {
            used[v] = true;
        }
    }
    let mut remap = vec![0usize; mesh.verts.len()];
    let mut points = String::new();
    let mut n = 0usize;
    for (i, v) in mesh.verts.iter().enumerate() {
        if used[i] {
            remap[i] = n;
            n += 1;
            let p = yup(*v * k);
            if !points.is_empty() {
                points.push_str(", ");
            }
            let _ = write!(points, "{} {} {}", p.x as f32, p.y as f32, p.z as f32);
        }
    }
    let _ = writeln!(s, "<Transform DEF=\"{name}\">");
    let slots = mesh.materials.len().max(1);
    let mut first = true;
    for slot in 0..slots {
        let in_slot: Vec<_> = tris.iter().filter(|t| mat_slot(mesh, t.face) == slot).collect();
        if in_slot.is_empty() {
            continue;
        }
        let m = material(mesh, slot);
        let c = m.color;
        let mut mat = format!("diffuseColor=\"{}\"", rgb_text([c[0], c[1], c[2]]));
        if c[3] < 1.0 {
            let _ = write!(mat, " transparency=\"{}\"", short(1.0 - c[3]));
        }
        if m.emissive.iter().any(|e| *e > 0.0) {
            let e = m.emissive.map(|x| x * m.emissive_strength.min(1.0));
            let _ = write!(mat, " emissiveColor=\"{}\"", rgb_text(e));
        }
        let mut index = String::with_capacity(in_slot.len() * 16);
        for t in in_slot {
            let [a, b, c] = t.verts(mesh);
            let _ = write!(index, "{} {} {} -1 ", remap[a], remap[b], remap[c]);
        }
        let coord = if first {
            format!("<Coordinate DEF=\"{points_def}\" point=\"{points}\"/>")
        } else {
            format!("<Coordinate USE=\"{points_def}\"/>")
        };
        first = false;
        let _ = writeln!(
            s,
            "<Shape>\n<Appearance>\n<Material {mat}/>\n</Appearance>\n<IndexedFaceSet solid=\"{}\" creaseAngle=\"{}\" coordIndex=\"{}\">\n{coord}\n</IndexedFaceSet>\n</Shape>",
            !m.double_sided,
            crease as f32,
            index.trim_end()
        );
    }
    s.push_str("</Transform>\n");
}
