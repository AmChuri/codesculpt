//! Bambu Studio project 3MF (`*.bambu.3mf`): every distinct part colour becomes a filament slot
//! (1, 2, ... in order of first use), parts that share a `group()` become one multi-part object
//! (aligned colour inlays print as one piece), other parts are separate objects; everything sits
//! on plate 1, centred on the bed, in millimetres. Layer colour changes (`changes`) are written as
//! Bambu's per-layer filament swaps. Open it in Bambu Studio, pick your printer/filaments, slice.

use crate::mesh::PolyMesh;
use crate::units::Unit;

pub struct BambuPart<'a> {
    pub name: &'a str,
    pub mesh: &'a PolyMesh,
    pub group: Option<&'a str>,
}

/// Dominant display colour of a part (face-area weighted over its materials), sRGB 0..1.
fn part_color(m: &PolyMesh) -> [f32; 3] {
    if m.materials.is_empty() {
        return [0.8, 0.8, 0.8];
    }
    let mut w = vec![0.0f64; m.materials.len()];
    for (fi, f) in m.faces.iter().enumerate() {
        let k = (f.mat_id as usize).min(m.materials.len() - 1);
        let mut a = 0.0;
        for [x, y, z] in m.triangulate_face(fi) {
            a += (m.verts[y] - m.verts[x]).cross(m.verts[z] - m.verts[x]).len() * 0.5;
        }
        w[k] += a;
    }
    let best = w.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(i, _)| i);
    let c = m.materials[best].color;
    [c[0], c[1], c[2]]
}

fn hex(c: [f32; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", (c[0].clamp(0.0, 1.0) * 255.0).round() as u8, (c[1].clamp(0.0, 1.0) * 255.0).round() as u8, (c[2].clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// Deterministic UUID-shaped id (the 3MF production extension wants a p:UUID on objects,
/// components and build items; Bambu Studio crashes without them).
fn uuid(kind: u32, n: usize) -> String {
    let a = 0x9e37_79b9u32.wrapping_mul(kind.wrapping_add(1)) ^ (n as u32).wrapping_mul(0x85eb_ca6b);
    format!("{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}", a, kind & 0xffff, n & 0xfff, (n >> 12) & 0xfff, (n as u64) * 0x1_0001 + u64::from(kind))
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Stored (uncompressed) zip of `files`.
pub(crate) fn zip_store(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let off = zip.len() as u32;
        let crc = crate::export::zip_crc32_pub(data);
        let len = data.len() as u32;
        let nb = name.as_bytes();
        zip.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        for v in [20u16, 0, 0, 0, 0] {
            zip.extend_from_slice(&v.to_le_bytes());
        }
        zip.extend_from_slice(&crc.to_le_bytes());
        zip.extend_from_slice(&len.to_le_bytes());
        zip.extend_from_slice(&len.to_le_bytes());
        zip.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(nb);
        zip.extend_from_slice(data);
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        for v in [20u16, 20, 0, 0, 0, 0] {
            central.extend_from_slice(&v.to_le_bytes());
        }
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        for v in [0u16, 0, 0, 0] {
            central.extend_from_slice(&v.to_le_bytes());
        }
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&off.to_le_bytes());
        central.extend_from_slice(nb);
    }
    let (cd_off, cd_len) = (zip.len() as u32, central.len() as u32);
    zip.extend_from_slice(&central);
    zip.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&(files.len() as u16).to_le_bytes());
    zip.extend_from_slice(&(files.len() as u16).to_le_bytes());
    zip.extend_from_slice(&cd_len.to_le_bytes());
    zip.extend_from_slice(&cd_off.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip
}

/// A layer colour change: from height `z` (mm, top of the layer) print with filament `slot` (1-based).
#[derive(Clone, Copy, Debug)]
pub struct LayerChange {
    pub z: f64,
    pub slot: usize,
}

const NS: &str = r#"xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:BambuStudio="http://schemas.bambulab.com/package/2021" xmlns:p="http://schemas.microsoft.com/3dmanufacturing/production/2015/06" requiredextensions="p""#;

pub fn bambu_3mf(parts: &[BambuPart], unit: Unit, changes: &[LayerChange]) -> Result<(Vec<u8>, Vec<String>), String> {
    if parts.is_empty() {
        return Err("bambu 3mf: no parts".into());
    }
    let mm = unit.meters_per_unit() * 1000.0;
    // filament slots by colour
    let mut colours: Vec<String> = Vec::new();
    let slot_of: Vec<usize> = parts
        .iter()
        .map(|p| {
            let h = hex(part_color(p.mesh));
            match colours.iter().position(|c| *c == h) {
                Some(i) => i + 1,
                None => {
                    colours.push(h);
                    colours.len()
                }
            }
        })
        .collect();
    if colours.len() > 16 {
        return Err(format!("bambu 3mf: {} colours, Bambu supports at most 16 filaments", colours.len()));
    }
    // layer colour changes: split each part at those heights into stacked pieces, one filament per
    // piece. Every slicer then swaps filament at exactly that layer (Bambu's own per-layer swaps are
    // only honoured on single-filament plates of its own projects).
    let mut changes: Vec<LayerChange> = changes.to_vec();
    changes.sort_by(|a, b| a.z.total_cmp(&b.z));
    for c in &changes {
        while colours.len() < c.slot {
            colours.push("#D4A437".into());
        }
    }
    struct Piece {
        name: String,
        mesh: PolyMesh,
        slot: usize,
        key: String,
    }
    let mut pieces: Vec<Piece> = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let key = p.group.unwrap_or(p.name).to_string();
        let bb = p.mesh.aabb();
        let mut cur = p.mesh.clone();
        let mut slot = slot_of[i];
        let mut k = 0;
        for c in &changes {
            let z = c.z / mm; // model units
            if z <= bb.min.z + 1e-9 {
                slot = c.slot;
                continue;
            }
            if z >= bb.max.z - 1e-9 {
                continue;
            }
            let below = crate::remesh::bisect_mesh(&cur, crate::math::Vec3::new(0.0, 0.0, 1.0), z, false, 0)?;
            let above = crate::remesh::bisect_mesh(&cur, crate::math::Vec3::new(0.0, 0.0, 1.0), z, true, 0)?;
            pieces.push(Piece { name: if k == 0 { p.name.to_string() } else { format!("{}_{k}", p.name) }, mesh: below, slot, key: key.clone() });
            k += 1;
            cur = above;
            slot = c.slot;
        }
        pieces.push(Piece { name: if k == 0 { p.name.to_string() } else { format!("{}_{k}", p.name) }, mesh: cur, slot, key });
    }
    // objects: group name (or the part's own name) -> piece indices, in first-seen order
    let mut objects: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, p) in pieces.iter().enumerate() {
        match objects.iter_mut().find(|o| o.0 == p.key) {
            Some(o) => o.1.push(i),
            None => objects.push((p.key.clone(), vec![i])),
        }
    }
    // whole-scene bounds (mm) to centre it on a 256 mm bed
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for p in &pieces {
        for v in &p.mesh.verts {
            for (k, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                lo[k] = lo[k].min(c * mm);
                hi[k] = hi[k].max(c * mm);
            }
        }
    }
    let shift = [128.0 - (lo[0] + hi[0]) / 2.0, 128.0 - (lo[1] + hi[1]) / 2.0, -lo[2]];
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let (mut mains, mut items, mut rels, mut cfg) = (String::new(), String::new(), String::new(), String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<config>\n"));
    let mut plate = String::from("  <plate>\n    <metadata key=\"plater_id\" value=\"1\"/>\n    <metadata key=\"plater_name\" value=\"\"/>\n    <metadata key=\"locked\" value=\"false\"/>\n");
    let mut pid = 0usize;
    let mut notes = Vec::new();
    for (oi, (oname, idxs)) in objects.iter().enumerate() {
        let oid = oi + 1;
        // object origin: centre of its parts (x, y), bottom (z)
        let (mut olo, mut ohi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for &i in idxs {
            for v in &pieces[i].mesh.verts {
                for (k, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    olo[k] = olo[k].min(c * mm + shift[k]);
                    ohi[k] = ohi[k].max(c * mm + shift[k]);
                }
            }
        }
        let org = [(olo[0] + ohi[0]) / 2.0, (olo[1] + ohi[1]) / 2.0, olo[2]];
        let mut sub = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<model unit=\"millimeter\" xml:lang=\"en-US\" {NS}>\n <resources>\n");
        let mut comps = String::new();
        let mid = 1000 + oid;
        let mut part_cfg = String::new();
        for &i in idxs {
            pid += 1;
            let t = pieces[i].mesh.triangulated();
            sub.push_str(&format!(" <object id=\"{pid}\" p:UUID=\"{}\" type=\"model\">\n  <mesh>\n   <vertices>\n", uuid(1, pid)));
            for v in &t.verts {
                sub.push_str(&format!(
                    "    <vertex x=\"{:.4}\" y=\"{:.4}\" z=\"{:.4}\"/>\n",
                    v.x * mm + shift[0] - org[0],
                    v.y * mm + shift[1] - org[1],
                    v.z * mm + shift[2] - org[2]
                ));
            }
            sub.push_str("   </vertices>\n   <triangles>\n");
            for f in &t.faces {
                sub.push_str(&format!("    <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>\n", f.verts[0], f.verts[1], f.verts[2]));
            }
            sub.push_str("   </triangles>\n  </mesh>\n </object>\n");
            comps.push_str(&format!("    <component p:path=\"/3D/Objects/object_{oid}.model\" objectid=\"{pid}\" p:UUID=\"{}\" transform=\"1 0 0 0 1 0 0 0 1 0 0 0\"/>\n", uuid(2, pid)));
            part_cfg.push_str(&format!(
                "    <part id=\"{pid}\" subtype=\"normal_part\">\n      <metadata key=\"name\" value=\"{}\"/>\n      <metadata key=\"matrix\" value=\"1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1\"/>\n      <metadata key=\"extruder\" value=\"{}\"/>\n    </part>\n",
                xml(&pieces[i].name),
                pieces[i].slot
            ));
        }
        sub.push_str(" </resources>\n <build/>\n</model>\n");
        files.push((format!("3D/Objects/object_{oid}.model"), sub.into_bytes()));
        rels.push_str(&format!(" <Relationship Target=\"/3D/Objects/object_{oid}.model\" Id=\"rel-{oid}\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\n"));
        mains.push_str(&format!("  <object id=\"{mid}\" p:UUID=\"{}\" type=\"model\">\n   <components>\n{comps}   </components>\n  </object>\n", uuid(3, mid)));
        items.push_str(&format!("  <item objectid=\"{mid}\" p:UUID=\"{}\" transform=\"1 0 0 0 1 0 0 0 1 {:.3} {:.3} {:.3}\" printable=\"1\"/>\n", uuid(4, mid), org[0], org[1], org[2]));
        cfg.push_str(&format!(
            "  <object id=\"{mid}\">\n    <metadata key=\"name\" value=\"{}\"/>\n    <metadata key=\"extruder\" value=\"{}\"/>\n{part_cfg}  </object>\n",
            xml(oname),
            pieces[idxs[0]].slot
        ));
        plate.push_str(&format!(
            "    <model_instance>\n      <metadata key=\"object_id\" value=\"{mid}\"/>\n      <metadata key=\"instance_id\" value=\"0\"/>\n      <metadata key=\"identify_id\" value=\"{}\"/>\n    </model_instance>\n",
            mid + 500
        ));
        if ohi[0] - olo[0] > 256.0 || ohi[1] - olo[1] > 256.0 {
            notes.push(format!("object '{oname}' is wider than a 256 mm bed"));
        }
    }
    plate.push_str("  </plate>\n");
    cfg.push_str(&plate);
    cfg.push_str("</config>\n");
    let model = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<model unit=\"millimeter\" xml:lang=\"en-US\" {NS}>\n <metadata name=\"Application\">CodeSculpt</metadata>\n <metadata name=\"Title\">CodeSculpt model</metadata>\n <resources>\n{mains} </resources>\n <build>\n{items} </build>\n</model>\n"
    );
    let per_layer = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<custom_gcodes_per_layer>\n</custom_gcodes_per_layer>\n".to_string();
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n <Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\n <Default Extension=\"png\" ContentType=\"image/png\"/>\n <Default Extension=\"gcode\" ContentType=\"text/x.gcode\"/>\n</Types>";
    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n <Relationship Target=\"/3D/3dmodel.model\" Id=\"rel-1\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\n</Relationships>";
    let model_rels = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n{rels}</Relationships>");
    let mut all: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("3D/_rels/3dmodel.model.rels", model_rels.as_bytes()),
        ("3D/3dmodel.model", model.as_bytes()),
        ("Metadata/model_settings.config", cfg.as_bytes()),
        ("Metadata/custom_gcode_per_layer.xml", per_layer.as_bytes()),
    ];
    for (n, d) in &files {
        all.push((n.as_str(), d.as_slice()));
    }
    notes.insert(0, format!("bambu: {} object(s), filaments {}", objects.len(), colours.iter().enumerate().map(|(i, c)| format!("{}={c}", i + 1)).collect::<Vec<_>>().join(" ")));
    Ok((zip_store(&all), notes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Material;
    use crate::primitives::make_box;

    #[test]
    fn colours_become_slots_and_groups_become_objects() {
        let mut a = make_box(10.0, 10.0, 2.0, 1);
        a.materials = vec![Material { color: [1.0, 0.0, 0.0, 1.0], ..Material::default() }];
        let mut b = make_box(4.0, 4.0, 1.0, 1);
        b.materials = vec![Material { color: [0.83, 0.64, 0.22, 1.0], ..Material::default() }];
        let c = make_box(5.0, 5.0, 5.0, 1);
        let parts = [
            BambuPart { name: "base", mesh: &a, group: Some("tile") },
            BambuPart { name: "inlay", mesh: &b, group: Some("tile") },
            BambuPart { name: "cube", mesh: &c, group: None },
        ];
        let (zip, notes) = bambu_3mf(&parts, Unit::Millimeter, &[LayerChange { z: 0.5, slot: 2 }]).unwrap();
        let s = String::from_utf8_lossy(&zip);
        assert!(s.contains("<metadata key=\"extruder\" value=\"2\"/>"), "inlay gets slot 2");
        assert!(notes[0].contains("1=#FF0000 2=#D4A338 3=#CCCCCC"), "{notes:?}");
        assert_eq!(s.matches("<model_instance>").count(), 2, "tile + cube");
        // the base (2 mm) is split at z = 1: its top half prints in slot 2 as part "base_1"
        assert!(s.contains("value=\"base_1\""), "{s}");
        assert!(notes[0].contains("2 object(s)"));
    }
}
