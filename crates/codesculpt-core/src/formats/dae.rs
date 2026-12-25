//! Collada 1.4.1 (`.dae`) export: one `<geometry>` per part (positions, corner normals that
//! follow `smooth()` / `flat()`, one `<triangles>` per material), Lambert `<effect>` colours,
//! and a visual scene whose nested nodes are the `group()` paths. Coordinates stay in model
//! units and Z-up: `<unit>` and `<up_axis>Z_UP</up_axis>` declare both.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use super::tris::{group_tree, ident, mat_slot, material, non_empty, short, triangles, xml_escape, CornerNormals, GroupNode, OutPart};
use crate::mesh::Material;
use crate::units::Unit;

/// Collada XML of `parts` (model in `unit`).
pub fn write_dae(parts: &[OutPart<'_>], unit: Unit) -> Result<Vec<u8>, String> {
    let parts = non_empty(parts, "Collada")?;
    let mut ids: HashSet<String> = ["scene".to_string()].into();
    // materials shared by name and colour
    let mut mat_ids: HashMap<(String, [u32; 4]), String> = HashMap::new();
    let mut mats: Vec<(String, Material)> = Vec::new();
    // per part: geometry id, and per slot the material id
    let mut geo = String::new();
    let mut part_info: Vec<Option<(String, Vec<String>)>> = Vec::with_capacity(parts.len());
    for part in &parts {
        part_info.push(write_geometry(&mut geo, part, &mut ids, &mut |m: &Material, ids: &mut HashSet<String>| {
            let key = (m.name.clone(), m.color.map(f32::to_bits));
            mat_ids
                .entry(key)
                .or_insert_with(|| {
                    let id = ident(&format!("mat_{}", m.name), ids);
                    mats.push((id.clone(), m.clone()));
                    id
                })
                .clone()
        }));
    }
    let mut s = String::with_capacity(geo.len() + 4096);
    let _ = write!(
        s,
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <COLLADA xmlns=\"http://www.collada.org/2005/11/COLLADASchema\" version=\"1.4.1\">\n\
         <asset>\n<contributor>\n<authoring_tool>{}</authoring_tool>\n</contributor>\n\
         <created>1970-01-01T00:00:00Z</created>\n<modified>1970-01-01T00:00:00Z</modified>\n\
         <unit name=\"{}\" meter=\"{}\"/>\n<up_axis>Z_UP</up_axis>\n</asset>\n",
        xml_escape(crate::GENERATOR),
        unit.threemf_name(),
        unit.meters_per_unit()
    );
    s.push_str("<library_effects>\n");
    for (id, m) in &mats {
        let c = m.color;
        let e = m.emissive.map(|x| x * m.emissive_strength.min(1.0));
        let _ = write!(
            s,
            "<effect id=\"{id}_fx\">\n<profile_COMMON>\n<technique sid=\"common\">\n<lambert>\n\
             <emission><color sid=\"emission\">{} {} {} 1</color></emission>\n\
             <diffuse><color sid=\"diffuse\">{} {} {} {}</color></diffuse>\n",
            short(e[0]),
            short(e[1]),
            short(e[2]),
            short(c[0]),
            short(c[1]),
            short(c[2]),
            short(c[3])
        );
        if c[3] < 1.0 {
            let _ = write!(
                s,
                "<transparent opaque=\"A_ONE\"><color>1 1 1 {}</color></transparent>\n<transparency><float>1</float></transparency>\n",
                short(c[3])
            );
        }
        s.push_str("</lambert>\n</technique>\n</profile_COMMON>\n</effect>\n");
    }
    s.push_str("</library_effects>\n<library_materials>\n");
    for (id, m) in &mats {
        let _ = writeln!(s, "<material id=\"{id}\" name=\"{}\"><instance_effect url=\"#{id}_fx\"/></material>", xml_escape(&m.name));
    }
    s.push_str("</library_materials>\n<library_geometries>\n");
    s.push_str(&geo);
    s.push_str("</library_geometries>\n<library_visual_scenes>\n<visual_scene id=\"scene\" name=\"scene\">\n");
    write_nodes(&mut s, &group_tree(&parts), &parts, &part_info, &mut ids);
    s.push_str("</visual_scene>\n</library_visual_scenes>\n<scene>\n<instance_visual_scene url=\"#scene\"/>\n</scene>\n</COLLADA>\n");
    Ok(s.into_bytes())
}

/// One `<geometry>`; returns its id and the material id of each slot that has triangles
/// (`material_id` names a material, adding it on first use).
fn write_geometry(
    out: &mut String,
    part: &OutPart<'_>,
    ids: &mut HashSet<String>,
    material_id: &mut dyn FnMut(&Material, &mut HashSet<String>) -> String,
) -> Option<(String, Vec<String>)> {
    let mesh = part.mesh;
    let tris = triangles(mesh);
    if tris.is_empty() {
        return None;
    }
    let gid = ident(&format!("geo_{}", part.name), ids);
    let mut used = vec![false; mesh.verts.len()];
    for t in &tris {
        for v in t.verts(mesh) {
            used[v] = true;
        }
    }
    let mut remap = vec![0usize; mesh.verts.len()];
    let mut pos = String::new();
    let mut n = 0usize;
    for (i, v) in mesh.verts.iter().enumerate() {
        if used[i] {
            remap[i] = n;
            n += 1;
            let _ = write!(pos, "{} {} {} ", v.x as f32 + 0.0, v.y as f32 + 0.0, v.z as f32 + 0.0);
        }
    }
    // corner normals, equal ones shared
    let cn = CornerNormals::of(mesh);
    let mut nrm_index: HashMap<[u32; 3], usize> = HashMap::new();
    let mut nrm = String::new();
    let mut tri_nrm: Vec<[usize; 3]> = Vec::with_capacity(tris.len());
    for t in &tris {
        let mut idx = [0usize; 3];
        for k in 0..3 {
            let v = cn.get(t.face, t.corners[k]);
            let f = [v.x as f32 + 0.0, v.y as f32 + 0.0, v.z as f32 + 0.0];
            let next = nrm_index.len();
            idx[k] = *nrm_index.entry(f.map(f32::to_bits)).or_insert_with(|| {
                let _ = write!(nrm, "{} {} {} ", f[0], f[1], f[2]);
                next
            });
        }
        tri_nrm.push(idx);
    }
    let accessor = |id: &str, count: usize| {
        format!(
            "<technique_common><accessor source=\"#{id}_array\" count=\"{count}\" stride=\"3\"><param name=\"X\" type=\"float\"/><param name=\"Y\" type=\"float\"/><param name=\"Z\" type=\"float\"/></accessor></technique_common>"
        )
    };
    let _ = write!(
        out,
        "<geometry id=\"{gid}\" name=\"{}\">\n<mesh>\n\
         <source id=\"{gid}_pos\"><float_array id=\"{gid}_pos_array\" count=\"{}\">{}</float_array>{}</source>\n\
         <source id=\"{gid}_nrm\"><float_array id=\"{gid}_nrm_array\" count=\"{}\">{}</float_array>{}</source>\n\
         <vertices id=\"{gid}_vtx\"><input semantic=\"POSITION\" source=\"#{gid}_pos\"/></vertices>\n",
        xml_escape(part.name),
        n * 3,
        pos.trim_end(),
        accessor(&format!("{gid}_pos"), n),
        nrm_index.len() * 3,
        nrm.trim_end(),
        accessor(&format!("{gid}_nrm"), nrm_index.len()),
    );
    let mut slot_mats = Vec::new();
    for slot in 0..mesh.materials.len().max(1) {
        let in_slot: Vec<usize> = (0..tris.len()).filter(|&i| mat_slot(mesh, tris[i].face) == slot).collect();
        if in_slot.is_empty() {
            continue;
        }
        let mid = material_id(&material(mesh, slot), ids);
        let _ = write!(
            out,
            "<triangles material=\"{mid}\" count=\"{}\">\n<input semantic=\"VERTEX\" source=\"#{gid}_vtx\" offset=\"0\"/>\n<input semantic=\"NORMAL\" source=\"#{gid}_nrm\" offset=\"1\"/>\n<p>",
            in_slot.len()
        );
        let mut p = String::with_capacity(in_slot.len() * 24);
        for i in in_slot {
            let vs = tris[i].verts(mesh);
            for k in 0..3 {
                let _ = write!(p, "{} {} ", remap[vs[k]], tri_nrm[i][k]);
            }
        }
        out.push_str(p.trim_end());
        out.push_str("</p>\n</triangles>\n");
        if !slot_mats.contains(&mid) {
            slot_mats.push(mid);
        }
    }
    out.push_str("</mesh>\n</geometry>\n");
    Some((gid, slot_mats))
}

fn write_nodes(s: &mut String, node: &GroupNode, parts: &[OutPart<'_>], info: &[Option<(String, Vec<String>)>], ids: &mut HashSet<String>) {
    for &i in &node.parts {
        let Some((gid, mats)) = &info[i] else { continue };
        let nid = ident(&format!("node_{}", parts[i].name), ids);
        let _ = write!(
            s,
            "<node id=\"{nid}\" name=\"{}\" type=\"NODE\">\n<instance_geometry url=\"#{gid}\" name=\"{}\">\n<bind_material><technique_common>\n",
            xml_escape(parts[i].name),
            xml_escape(parts[i].name)
        );
        for m in mats {
            let _ = writeln!(s, "<instance_material symbol=\"{m}\" target=\"#{m}\"/>");
        }
        s.push_str("</technique_common></bind_material>\n</instance_geometry>\n</node>\n");
    }
    for child in &node.children {
        let nid = ident(&format!("group_{}", child.name), ids);
        let _ = writeln!(s, "<node id=\"{nid}\" name=\"{}\" type=\"NODE\">", xml_escape(&child.name));
        write_nodes(s, child, parts, info, ids);
        s.push_str("</node>\n");
    }
}
