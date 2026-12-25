//! Multi-colour slicer project 3MF (`*.bambu.3mf`), one file for Bambu Studio, OrcaSlicer,
//! PrusaSlicer and Cura. Every distinct part colour becomes a filament slot (1, 2, ... in order of
//! first use, i.e. part creation order); parts that share a `group()` become one multi-part object
//! (aligned colour inlays print as one piece), other parts are separate objects; in millimetres.
//! Layer colour changes (`changes`) split parts into stacked pieces, one filament each.
//!
//! Placement: without a layout everything sits on plate 1, centred on a 256 mm bed. With an
//! `arrange()` layout ([`crate::arrange::Layout`]) every object keeps its place on its bed and
//! goes on the plate it stands over (plate `n` is centred on scene x = `(n - 1) * (bed + 20 mm)`);
//! Bambu Studio / OrcaSlicer get real plates: one `<plate>` per bed with its `model_instance`s,
//! objects at the slicers' plate grid offsets ([`crate::arrange::plate_origin`]). PrusaSlicer has
//! no plates in 3MF: it loads every object onto its one bed at those offsets (arrange there, or
//! slice the plates in Bambu Studio / OrcaSlicer). `Metadata/codesculpt_layout.config` records the
//! bed so `load()` puts the plates back.
//!
//! Per-object print settings ([`ObjectSettings`], script `| print(layer=0.12, infill=15)`) are
//! written as object metadata: Bambu / Orca keys in `model_settings.config`, PrusaSlicer keys in
//! `Slic3r_PE_model.config`.
//!
//! All geometry is in `3D/3dmodel.model` (core 3MF: mesh objects plus component objects, no
//! external model files). Slot assignment is written three ways:
//! - `Metadata/model_settings.config`: Bambu Studio / OrcaSlicer, per object and per part `extruder`.
//! - `Metadata/Slic3r_PE_model.config`: PrusaSlicer / SuperSlicer, per volume `extruder`.
//! - core `<basematerials>` `displaycolor` on every mesh object: the slot colour for any 3MF reader
//!   (Bambu Studio reads it as colour groups; Cura shows named objects per colour).
//!
//! No printer, process or filament settings are embedded (a partial `project_settings.config`
//! crashes Bambu Studio's CLI), so the slicer's own printer and filaments apply.

use crate::mesh::PolyMesh;
use crate::units::Unit;

pub struct BambuPart<'a> {
    pub name: &'a str,
    pub mesh: &'a PolyMesh,
    pub group: Option<&'a str>,
    /// per-object slicer settings for this part (merged over the parts of one object)
    pub settings: Option<&'a ObjectSettings>,
}

/// Infill patterns `| print(pattern=...)` accepts: the same name in Bambu Studio, OrcaSlicer and
/// PrusaSlicer.
pub const INFILL_PATTERNS: &[&str] = &["grid", "gyroid", "cubic", "adaptivecubic", "honeycomb", "3dhoneycomb", "line", "triangles", "concentric", "lightning"];

/// Per-object slicer settings (`| print(...)`); unset fields keep the slicer's process preset.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectSettings {
    /// layer height (mm)
    pub layer: Option<f64>,
    /// sparse infill density (percent)
    pub infill: Option<f64>,
    /// wall loops / perimeters
    pub walls: Option<u32>,
    /// top shell layers
    pub top: Option<u32>,
    /// bottom shell layers
    pub bottom: Option<u32>,
    /// iron the top surfaces
    pub ironing: Option<bool>,
    /// generate supports
    pub support: Option<bool>,
    /// outer brim width (mm); 0 = no brim
    pub brim: Option<f64>,
    /// sparse infill pattern, one of [`INFILL_PATTERNS`]
    pub pattern: Option<String>,
}

fn num(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

impl ObjectSettings {
    /// True when nothing is set.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Take every field `other` sets.
    pub fn merge(&mut self, other: &Self) {
        macro_rules! take {
            ($($f:ident),*) => {$(if other.$f.is_some() { self.$f = other.$f.clone(); })*};
        }
        take!(layer, infill, walls, top, bottom, ironing, support, brim, pattern);
    }

    /// Range checks; `Err` names the bad setting.
    pub fn validate(&self) -> Result<(), String> {
        let bad = |what: &str, v: String, range: &str| Err(format!("{what}={v} is out of range ({range})"));
        if let Some(l) = self.layer.filter(|l| !(0.04..=0.6).contains(l)) {
            return bad("layer", num(l), "0.04 to 0.6 mm");
        }
        if let Some(i) = self.infill.filter(|i| !(0.0..=100.0).contains(i)) {
            return bad("infill", num(i), "0 to 100 %");
        }
        for (what, v, hi) in [("walls", self.walls, 20), ("top", self.top, 50), ("bottom", self.bottom, 50)] {
            if let Some(n) = v.filter(|n| *n > hi) {
                return bad(what, n.to_string(), &format!("0 to {hi}"));
            }
        }
        if let Some(b) = self.brim.filter(|b| !(0.0..=50.0).contains(b)) {
            return bad("brim", num(b), "0 to 50 mm");
        }
        if let Some(p) = self.pattern.as_deref().filter(|p| !INFILL_PATTERNS.contains(p)) {
            return Err(format!("pattern='{p}' is not an infill pattern ({})", INFILL_PATTERNS.join(", ")));
        }
        Ok(())
    }

    /// Bambu Studio / OrcaSlicer object keys (`Metadata/model_settings.config`).
    pub fn bambu_keys(&self) -> Vec<(&'static str, String)> {
        let mut k = Vec::new();
        if let Some(v) = self.layer {
            k.push(("layer_height", num(v)));
        }
        if let Some(v) = self.infill {
            k.push(("sparse_infill_density", format!("{}%", num(v))));
        }
        if let Some(v) = &self.pattern {
            k.push(("sparse_infill_pattern", v.clone()));
        }
        if let Some(v) = self.walls {
            k.push(("wall_loops", v.to_string()));
        }
        if let Some(v) = self.top {
            k.push(("top_shell_layers", v.to_string()));
        }
        if let Some(v) = self.bottom {
            k.push(("bottom_shell_layers", v.to_string()));
        }
        if let Some(v) = self.ironing {
            k.push(("ironing_type", if v { "top" } else { "no ironing" }.to_string()));
        }
        if let Some(v) = self.support {
            k.push(("enable_support", if v { "1" } else { "0" }.to_string()));
        }
        if let Some(v) = self.brim {
            k.push(("brim_type", if v > 0.0 { "outer_only" } else { "no_brim" }.to_string()));
            if v > 0.0 {
                k.push(("brim_width", num(v)));
            }
        }
        k
    }

    /// PrusaSlicer object keys (`Metadata/Slic3r_PE_model.config`).
    pub fn prusa_keys(&self) -> Vec<(&'static str, String)> {
        let mut k = Vec::new();
        if let Some(v) = self.layer {
            k.push(("layer_height", num(v)));
        }
        if let Some(v) = self.infill {
            k.push(("fill_density", format!("{}%", num(v))));
        }
        if let Some(v) = &self.pattern {
            k.push(("fill_pattern", v.clone()));
        }
        if let Some(v) = self.walls {
            k.push(("perimeters", v.to_string()));
        }
        if let Some(v) = self.top {
            k.push(("top_solid_layers", v.to_string()));
        }
        if let Some(v) = self.bottom {
            k.push(("bottom_solid_layers", v.to_string()));
        }
        if let Some(v) = self.ironing {
            k.push(("ironing", if v { "1" } else { "0" }.to_string()));
        }
        if let Some(v) = self.support {
            k.push(("support_material", if v { "1" } else { "0" }.to_string()));
        }
        if let Some(v) = self.brim {
            k.push(("brim_width", num(v)));
        }
        k
    }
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

/// The filament colour a part gets in the project (`#RRGGBB`): one slot per distinct colour.
pub fn part_slot_colour(m: &PolyMesh) -> String {
    hex(part_color(m))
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

const NS: &str = r#"xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:BambuStudio="http://schemas.bambulab.com/package/2021" xmlns:p="http://schemas.microsoft.com/3dmanufacturing/production/2015/06""#;

/// Writes the project zip and returns short notes: slot colours (with the first part using each)
/// and, if any, objects wider than a 256 mm bed.
pub fn bambu_3mf(parts: &[BambuPart], unit: Unit, changes: &[LayerChange]) -> Result<(Vec<u8>, Vec<String>), String> {
    bambu_3mf_with(parts, unit, changes, None)
}

/// Like [`bambu_3mf`], placing objects by an `arrange()` layout: one slicer plate per bed (see
/// the module docs). `None` centres everything on plate 1 of a 256 mm bed.
pub fn bambu_3mf_with(parts: &[BambuPart], unit: Unit, changes: &[LayerChange], layout: Option<&crate::arrange::Layout>) -> Result<(Vec<u8>, Vec<String>), String> {
    bambu_3mf_full(parts, unit, changes, layout, None)
}

/// Like [`bambu_3mf_with`], with `layer_colors()` filament swaps by height
/// ([`crate::fab::layer_colors`]): every part on one filament, the swaps written as the slicers'
/// own layer changes.
pub fn bambu_3mf_full(
    parts: &[BambuPart],
    unit: Unit,
    changes: &[LayerChange],
    layout: Option<&crate::arrange::Layout>,
    layer_colors: Option<&crate::fab::layer_colors::LayerColors>,
) -> Result<(Vec<u8>, Vec<String>), String> {
    if parts.is_empty() {
        return Err("bambu 3mf: no parts".into());
    }
    let mm = unit.meters_per_unit() * 1000.0;
    // filament slots by colour, in the order parts are given (creation order)
    let mut colours: Vec<String> = Vec::new();
    let mut slot_names: Vec<String> = Vec::new();
    let slot_of: Vec<usize> = parts
        .iter()
        .map(|p| {
            let h = hex(part_color(p.mesh));
            match colours.iter().position(|c| *c == h) {
                Some(i) => i + 1,
                None => {
                    colours.push(h);
                    slot_names.push(p.name.to_string());
                    colours.len()
                }
            }
        })
        .collect();
    if colours.len() > 16 {
        return Err(format!("bambu 3mf: {} colours, Bambu supports at most 16 filaments", colours.len()));
    }
    // layer_colors(): the plate's one filament swapped by height; slots are its colours
    let layer_plan = match layer_colors {
        Some(lc) => {
            if !changes.is_empty() {
                return Err("bambu 3mf: use layer_colors() or color_change(), not both".into());
            }
            if colours.len() > 1 {
                return Err(format!(
                    "bambu 3mf: layer_colors() swaps the filament for the whole plate, but the parts have {} colours ({}): give them one colour, or swap per part with color_change(z, slot)",
                    colours.len(),
                    colours.join(" ")
                ));
            }
            let layers: Vec<f64> = parts.iter().filter_map(|p| p.settings.and_then(|s| s.layer)).collect();
            let plan = lc.plan(&layers).map_err(|e| format!("bambu 3mf: layer_colors: {e}"))?;
            let (pal, of) = plan.slots(&colours[0]);
            if pal.len() > 16 {
                return Err(format!("bambu 3mf: layer_colors() uses {} colours, Bambu supports at most 16 filaments", pal.len()));
            }
            slot_names.resize(pal.len(), "layer_colors".into());
            colours = pal;
            Some((plan, of))
        }
        None => None,
    };
    // layer colour changes: split each part at those heights into stacked pieces, one filament per
    // piece. Every slicer then swaps filament at exactly that layer (Bambu's own per-layer swaps are
    // only honoured on single-filament plates of its own projects).
    let mut changes: Vec<LayerChange> = changes.to_vec();
    changes.sort_by(|a, b| a.z.total_cmp(&b.z));
    for c in &changes {
        while colours.len() < c.slot {
            // placeholder gold for slots only named by color_change; kept distinct from the others
            // because slicers that read colours merge equal ones into one filament
            let mut g = 0x37u8;
            while colours.contains(&format!("#D4A4{g:02X}")) {
                g = g.wrapping_add(1);
            }
            colours.push(format!("#D4A4{g:02X}"));
            slot_names.push("color_change".into());
        }
    }
    struct Piece<'s> {
        name: String,
        mesh: PolyMesh,
        slot: usize,
        key: String,
        settings: Option<&'s ObjectSettings>,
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
            pieces.push(Piece { name: if k == 0 { p.name.to_string() } else { format!("{}_{k}", p.name) }, mesh: below, slot, key: key.clone(), settings: p.settings });
            k += 1;
            cur = above;
            slot = c.slot;
        }
        pieces.push(Piece { name: if k == 0 { p.name.to_string() } else { format!("{}_{k}", p.name) }, mesh: cur, slot, key, settings: p.settings });
    }
    // objects: group name (or the part's own name) -> piece indices, in first-seen order
    let mut objects: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, p) in pieces.iter().enumerate() {
        match objects.iter_mut().find(|o| o.0 == p.key) {
            Some(o) => o.1.push(i),
            None => objects.push((p.key.clone(), vec![i])),
        }
    }
    // bounds (mm) of every object and of the whole scene
    let bounds = |idxs: &[usize]| {
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for &i in idxs {
            for v in &pieces[i].mesh.verts {
                for (k, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[k] = lo[k].min(c * mm);
                    hi[k] = hi[k].max(c * mm);
                }
            }
        }
        (lo, hi)
    };
    let obj_bounds: Vec<([f64; 3], [f64; 3])> = objects.iter().map(|(_, idxs)| bounds(idxs)).collect();
    let (lo, hi) = bounds(&(0..pieces.len()).collect::<Vec<_>>());
    // plate of every object and the shift (mm) from scene to slicer coordinates: the whole scene
    // centred on a 256 mm bed, or each object kept on its bed at its plate's grid offset
    let bed = layout.map_or((256.0, 256.0), |l| l.bed);
    let plate_of: Vec<usize> = obj_bounds.iter().map(|(a, b)| layout.map_or(1, |l| l.plate_of((a[0] + b[0]) / 2.0))).collect();
    let plates = plate_of.iter().copied().max().unwrap_or(1);
    let shifts: Vec<[f64; 3]> = plate_of
        .iter()
        .map(|&n| match layout {
            Some(l) => {
                let (ox, oy) = crate::arrange::plate_origin(n, plates, l.bed);
                [ox + l.bed.0 / 2.0 - l.plate_centre_x(n), oy + l.bed.1 / 2.0, -lo[2]]
            }
            None => [128.0 - (lo[0] + hi[0]) / 2.0, 128.0 - (lo[1] + hi[1]) / 2.0, -lo[2]],
        })
        .collect();
    // resource ids: 1..=n = one basematerials group per slot (Bambu Studio numbers filaments by
    // colour group id, so this matches the slots), then piece meshes, then objects
    let mut res = String::new();
    for (i, c) in colours.iter().enumerate() {
        res.push_str(&format!("  <basematerials id=\"{}\">\n   <base name=\"filament {0}\" displaycolor=\"{c}FF\"/>\n  </basematerials>\n", i + 1));
    }
    let (mut items, mut cfg, mut prusa) = (String::new(), String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<config>\n"), String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<config>\n"));
    let mut prusa_pieces = String::new();
    // `<model_instance>` entries of each plate
    let mut plate_items = vec![String::new(); plates];
    let mut pid = colours.len();
    let mut wide = Vec::new();
    for (oi, (oname, idxs)) in objects.iter().enumerate() {
        let mid = colours.len() + pieces.len() + 1 + oi;
        let shift = shifts[oi];
        // object origin: centre of its parts (x, y), bottom (z)
        let (b0, b1) = obj_bounds[oi];
        let olo: [f64; 3] = std::array::from_fn(|k| b0[k] + shift[k]);
        let ohi: [f64; 3] = std::array::from_fn(|k| b1[k] + shift[k]);
        let org = [(olo[0] + ohi[0]) / 2.0, (olo[1] + ohi[1]) / 2.0, olo[2]];
        // object settings: every part's, later parts win
        let mut settings = ObjectSettings::default();
        for &i in idxs {
            if let Some(s) = pieces[i].settings {
                settings.merge(s);
            }
        }
        let (mut comps, mut part_cfg, mut vols) = (String::new(), String::new(), String::new());
        let mut tri0 = 0usize;
        for &i in idxs {
            let pc = &pieces[i];
            let t = pc.mesh.triangulated();
            if t.faces.is_empty() {
                continue;
            }
            pid += 1;
            let name = xml(&pc.name);
            res.push_str(&format!(
                "  <object id=\"{pid}\" p:UUID=\"{}\" type=\"model\" name=\"{name}\" pid=\"{}\" pindex=\"0\">\n   <mesh>\n    <vertices>\n",
                uuid(1, pid),
                pc.slot
            ));
            for v in &t.verts {
                res.push_str(&format!(
                    "     <vertex x=\"{:.4}\" y=\"{:.4}\" z=\"{:.4}\"/>\n",
                    v.x * mm + shift[0] - org[0],
                    v.y * mm + shift[1] - org[1],
                    v.z * mm + shift[2] - org[2]
                ));
            }
            res.push_str("    </vertices>\n    <triangles>\n");
            for f in &t.faces {
                res.push_str(&format!("     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>\n", f.verts[0], f.verts[1], f.verts[2]));
            }
            res.push_str("    </triangles>\n   </mesh>\n  </object>\n");
            comps.push_str(&format!("    <component objectid=\"{pid}\" p:UUID=\"{}\" transform=\"1 0 0 0 1 0 0 0 1 0 0 0\"/>\n", uuid(2, pid)));
            part_cfg.push_str(&format!(
                "    <part id=\"{pid}\" subtype=\"normal_part\">\n      <metadata key=\"name\" value=\"{name}\"/>\n      <metadata key=\"matrix\" value=\"1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1\"/>\n      <metadata key=\"extruder\" value=\"{}\"/>\n    </part>\n",
                pc.slot
            ));
            // PrusaSlicer: volumes are triangle ranges of the (flattened) object; it may also load
            // each component mesh as its own object, so every mesh gets an entry of its own too
            let n = t.faces.len();
            let vol = |a: usize, b: usize| {
                format!(
                    "  <volume firstid=\"{a}\" lastid=\"{b}\">\n   <metadata type=\"volume\" key=\"name\" value=\"{name}\"/>\n   <metadata type=\"volume\" key=\"volume_type\" value=\"ModelPart\"/>\n   <metadata type=\"volume\" key=\"extruder\" value=\"{}\"/>\n  </volume>\n",
                    pc.slot
                )
            };
            vols.push_str(&vol(tri0, tri0 + n - 1));
            prusa_pieces.push_str(&format!(" <object id=\"{pid}\" instances_count=\"1\">\n  <metadata type=\"object\" key=\"name\" value=\"{name}\"/>\n{} </object>\n", vol(0, n - 1)));
            tri0 += n;
        }
        res.push_str(&format!("  <object id=\"{mid}\" p:UUID=\"{}\" type=\"model\" name=\"{}\">\n   <components>\n{comps}   </components>\n  </object>\n", uuid(3, mid), xml(oname)));
        items.push_str(&format!("  <item objectid=\"{mid}\" p:UUID=\"{}\" transform=\"1 0 0 0 1 0 0 0 1 {:.3} {:.3} {:.3}\" printable=\"1\"/>\n", uuid(4, mid), org[0], org[1], org[2]));
        let obj_keys: String = settings.bambu_keys().iter().map(|(k, v)| format!("    <metadata key=\"{k}\" value=\"{}\"/>\n", xml(v))).collect();
        let prusa_keys: String = settings.prusa_keys().iter().map(|(k, v)| format!("  <metadata type=\"object\" key=\"{k}\" value=\"{}\"/>\n", xml(v))).collect();
        cfg.push_str(&format!(
            "  <object id=\"{mid}\">\n    <metadata key=\"name\" value=\"{}\"/>\n    <metadata key=\"extruder\" value=\"{}\"/>\n{obj_keys}{part_cfg}  </object>\n",
            xml(oname),
            pieces[idxs[0]].slot
        ));
        prusa.push_str(&format!(" <object id=\"{mid}\" instances_count=\"1\">\n  <metadata type=\"object\" key=\"name\" value=\"{}\"/>\n{prusa_keys}{vols} </object>\n", xml(oname)));
        plate_items[plate_of[oi] - 1].push_str(&format!(
            "    <model_instance>\n      <metadata key=\"object_id\" value=\"{mid}\"/>\n      <metadata key=\"instance_id\" value=\"0\"/>\n      <metadata key=\"identify_id\" value=\"{}\"/>\n    </model_instance>\n",
            mid + 500
        ));
        let (w, d) = (ohi[0] - olo[0], ohi[1] - olo[1]);
        if w > bed.0 + 1e-6 || d > bed.1 + 1e-6 {
            wide.push(format!("'{oname}' {w:.0}x{d:.0}"));
        }
    }
    for (i, items) in plate_items.iter().enumerate() {
        cfg.push_str(&format!(
            "  <plate>\n    <metadata key=\"plater_id\" value=\"{}\"/>\n    <metadata key=\"plater_name\" value=\"\"/>\n    <metadata key=\"locked\" value=\"false\"/>\n{items}  </plate>\n",
            i + 1
        ));
    }
    cfg.push_str("</config>\n");
    prusa.push_str(&prusa_pieces);
    prusa.push_str("</config>\n");
    let model = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<model unit=\"millimeter\" xml:lang=\"en-US\" {NS}>\n <metadata name=\"Application\">CodeSculpt</metadata>\n <metadata name=\"Title\">CodeSculpt model</metadata>\n <resources>\n{res} </resources>\n <build>\n{items} </build>\n</model>\n"
    );
    let per_layer = match &layer_plan {
        Some((plan, slots)) => plan.bambu_xml(slots, plates),
        None => "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<custom_gcodes_per_layer>\n</custom_gcodes_per_layer>\n".to_string(),
    };
    let prusa_layers = layer_plan.as_ref().map(|(plan, _)| plan.prusa_xml());
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n <Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\n <Default Extension=\"png\" ContentType=\"image/png\"/>\n <Default Extension=\"gcode\" ContentType=\"text/x.gcode\"/>\n</Types>";
    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n <Relationship Target=\"/3D/3dmodel.model\" Id=\"rel-1\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\n</Relationships>";
    let layout_cfg = layout.map(|l| l.to_config(plates));
    let mut all: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("3D/3dmodel.model", model.as_bytes()),
        ("Metadata/model_settings.config", cfg.as_bytes()),
        ("Metadata/Slic3r_PE_model.config", prusa.as_bytes()),
        ("Metadata/custom_gcode_per_layer.xml", per_layer.as_bytes()),
    ];
    if let Some(c) = &layout_cfg {
        all.push((crate::arrange::LAYOUT_CONFIG, c.as_bytes()));
    }
    if let Some(x) = &prusa_layers {
        all.push(("Metadata/Prusa_Slicer_custom_gcode_per_print_z.xml", x.as_bytes()));
    }
    let mut notes = vec![format!(
        "bambu slots: {}",
        colours.iter().zip(&slot_names).enumerate().map(|(i, (c, n))| format!("{}={c} ({n})", i + 1)).collect::<Vec<_>>().join(" ")
    )];
    if let Some(l) = layout.filter(|_| plates > 1) {
        notes.push(format!("bambu: {plates} plates ({})", l.label()));
    }
    if !wide.is_empty() {
        let size = if bed.0 == bed.1 { num(bed.0) } else { format!("{}x{}", num(bed.0), num(bed.1)) };
        notes.push(format!("bambu: wider than a {size} mm bed (mm): {}", wide.join(", ")));
    }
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
            BambuPart { name: "base", mesh: &a, group: Some("tile"), settings: None },
            BambuPart { name: "inlay", mesh: &b, group: Some("tile"), settings: None },
            BambuPart { name: "cube", mesh: &c, group: None, settings: None },
        ];
        let (zip, notes) = bambu_3mf(&parts, Unit::Millimeter, &[LayerChange { z: 0.5, slot: 2 }]).unwrap();
        let s = String::from_utf8_lossy(&zip);
        assert!(s.contains("<metadata key=\"extruder\" value=\"2\"/>"), "inlay gets slot 2");
        assert_eq!(notes[0], "bambu slots: 1=#FF0000 (base) 2=#D4A338 (inlay) 3=#CCCCCC (cube)");
        assert_eq!(notes.len(), 1, "fits the bed: {notes:?}");
        assert_eq!(s.matches("<model_instance>").count(), 2, "tile + cube");
        // the base (2 mm) is split at z = 1: its top half prints in slot 2 as part "base_1"
        assert!(s.contains("value=\"base_1\""), "{s}");
        // one model file, no external objects; colours as core basematerials
        assert!(!s.contains("3D/Objects/") && !s.contains("requiredextensions"), "{s}");
        assert!(s.contains("<basematerials id=\"2\">\n   <base name=\"filament 2\" displaycolor=\"#D4A338FF\"/>"), "{s}");
        assert!(s.contains("name=\"inlay\" pid=\"2\" pindex=\"0\""), "{s}");
        // PrusaSlicer: per-volume extruders, triangle ranges of the flattened object (12 + 12 + 12)
        assert!(s.contains("Metadata/Slic3r_PE_model.config"));
        let pe = &s[s.find("<config>\n <object id=\"9\"").expect("prusa config, tile = object 9 (3 slots + 5 pieces + 1)")..];
        let inlay = pe.find("value=\"inlay\"").unwrap();
        let first: usize = pe[..inlay].rsplit("firstid=\"").next().unwrap().split('"').next().unwrap().parse().unwrap();
        assert!(first > 0 && pe[inlay..].starts_with("value=\"inlay\"/>\n   <metadata type=\"volume\" key=\"volume_type\" value=\"ModelPart\"/>\n   <metadata type=\"volume\" key=\"extruder\" value=\"2\"/>"), "{pe}");
        // base, base_1, inlay, cube, cube_1: each in its object and as an object of its own
        assert_eq!(pe.matches("value=\"ModelPart\"").count(), 10, "{pe}");
    }

    #[test]
    fn slots_follow_creation_order_and_wide_objects_are_noted() {
        let mut red = make_box(10.0, 10.0, 2.0, 1);
        red.materials = vec![Material { color: [1.0, 0.0, 0.0, 1.0], ..Material::default() }];
        let mut blue = make_box(300.0, 10.0, 2.0, 1);
        blue.materials = vec![Material { color: [0.0, 0.0, 1.0, 1.0], ..Material::default() }];
        let mut sc = crate::scene::Scene::new();
        sc.unit = Unit::Millimeter;
        sc.set_part("zz", red).unwrap();
        sc.set_part("aa", blue).unwrap();
        // reassigning keeps a part's place
        sc.set_part("zz", sc.get_part("zz").unwrap().as_ref().clone()).unwrap();
        let (zip, notes) = sc.export_bambu_3mf(true, None).unwrap();
        assert_eq!(notes[0], "bambu slots: 1=#FF0000 (zz) 2=#0000FF (aa)");
        assert_eq!(notes[1], "bambu: wider than a 256 mm bed (mm): 'aa' 300x10");
        let s = String::from_utf8_lossy(&zip);
        let (z, a) = (s.find("<metadata key=\"name\" value=\"zz\"/>").unwrap(), s.find("<metadata key=\"name\" value=\"aa\"/>").unwrap());
        assert!(z < a, "zz is the first object");
        assert!(s.contains("<metadata key=\"name\" value=\"aa\"/>\n    <metadata key=\"extruder\" value=\"2\"/>"), "{s}");
        assert_eq!(sc.export_bambu_3mf_bytes(true, None).unwrap(), zip.clone());
    }
}
