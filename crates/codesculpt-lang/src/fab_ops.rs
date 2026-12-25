//! Maker calls for printing (see `codesculpt_core::fab`): `lithophane(...)`, `| emboss(...)` /
//! `| deboss(...)`, `split_for_bed(part, ...)` and `layer_colors([...])`.

use crate::pipeline::{whole_count, Val};
use codesculpt_core::fab::{emboss, layer_colors, lithophane, split};
use codesculpt_core::mesh::PolyMesh;
use codesculpt_core::Scene;
use std::collections::HashMap;

/// Keywords of `lithophane()`.
pub(crate) const LITHOPHANE_KW: &[&str] = &[
    "path", "file", "width", "height", "d", "t_min", "t_max", "shape", "angle", "border", "invert", "gamma", "stand", "res", "pitch", "rot", "rotate", "at", "z0",
];
/// Keywords of `| emboss()` / `| deboss()`.
pub(crate) const EMBOSS_KW: &[&str] = &["text", "on", "at", "height", "size", "h", "depth", "font", "index", "tol"];
/// Keywords of `split_for_bed()`.
pub(crate) const SPLIT_KW: &[&str] = &["part", "printer", "bed", "pegs", "clearance", "fit", "max_parts", "peg_d", "gap", "label"];
/// Keywords of `layer_colors()`.
pub(crate) const LAYER_COLORS_KW: &[&str] = &["changes", "colors", "layer", "first_layer"];

fn text(v: &Val) -> Option<&str> {
    match v {
        Val::Str(s) | Val::BareAxis(s) => Some(s),
        _ => None,
    }
}

fn kw_text<'a>(kw: &'a HashMap<String, Val>, k: &str, ctx: &str) -> Result<Option<&'a str>, String> {
    kw.get(k).map(|v| text(v).ok_or_else(|| format!("{ctx}: {k}= is a string"))).transpose()
}

fn kw_num(kw: &HashMap<String, Val>, keys: &[&str], ctx: &str) -> Result<Option<f64>, String> {
    keys.iter().find_map(|k| kw.get(*k)).map(|v| v.as_num(ctx)).transpose()
}

/// Model units per millimetre.
fn mm(scene: &Scene) -> f64 {
    0.001 / scene.unit.meters_per_unit()
}

/// `lithophane("photo.png", width=100, t_min=0.8, t_max=3, shape="flat"|"curved"|"cylinder",
/// angle=120, border=3, invert=false, gamma=0.7, stand=true, res=600, pitch=0.2, d=)`.
pub(crate) fn eval_lithophane(scene: &mut Scene, pos: &[Val], kw: &HashMap<String, Val>, op_id: u32, ctx: &str) -> Result<PolyMesh, String> {
    let path = kw
        .get("path")
        .or_else(|| kw.get("file"))
        .or_else(|| pos.first())
        .and_then(text)
        .ok_or_else(|| format!("{ctx}: missing picture: lithophane(\"photo.png\", width=100)"))?;
    let mm = mm(scene);
    let mut o = lithophane::LithoOpts::defaults(mm);
    if let Some(s) = kw_text(kw, "shape", ctx)? {
        o.shape = lithophane::LithoShape::parse(s).map_err(|e| format!("{ctx}: {e}"))?;
    }
    o.width = kw_num(kw, &["width"], ctx)?;
    o.height = kw_num(kw, &["height"], ctx)?;
    if let Some(d) = kw_num(kw, &["d"], ctx)? {
        if o.shape != lithophane::LithoShape::Cylinder || o.width.is_some() {
            return Err(format!("{ctx}: d= is the diameter of shape=\"cylinder\" (give width= or d=, not both)"));
        }
        o.width = Some(std::f64::consts::PI * d);
    }
    if let Some(v) = kw_num(kw, &["t_min"], ctx)? {
        o.t_min = v;
    }
    if let Some(v) = kw_num(kw, &["t_max"], ctx)? {
        o.t_max = v;
    }
    if let Some(v) = kw_num(kw, &["angle"], ctx)? {
        o.angle = v;
    }
    if let Some(v) = kw_num(kw, &["border"], ctx)? {
        o.border = v;
    }
    if let Some(v) = kw_num(kw, &["gamma"], ctx)? {
        o.gamma = v;
    }
    if let Some(v) = kw_num(kw, &["pitch"], ctx)? {
        o.pitch = v;
    }
    if let Some(v) = kw.get("res") {
        o.res = whole_count(v.as_num(ctx)?, ctx)?.clamp(8, 4000);
    }
    if let Some(v) = kw.get("invert") {
        o.invert = v.as_bool(ctx)?;
    }
    // two triangles a sample: stay inside the part face budget (walls and foot take the rest)
    o.max_cells = match scene.max_faces_per_part {
        0 => usize::MAX,
        n => (n * 9 / 20).max(64),
    };
    o.stand = match kw.get("stand") {
        Some(v) => v.as_bool(ctx)?,
        None => o.shape == lithophane::LithoShape::Flat,
    };
    if o.stand && o.shape != lithophane::LithoShape::Flat {
        return Err(format!("{ctx}: stand=true is for shape=\"flat\"; a {} lithophane stands on its own", o.shape.name()));
    }
    let bytes = scene.load_asset_bytes(path).map_err(|e| format!("{ctx}: {e}"))?;
    let img = codesculpt_core::image_io::decode(&bytes).map_err(|e| format!("{ctx}: {e}"))?;
    let (m, info) = lithophane::lithophane_mesh(&img, &o, op_id).map_err(|e| format!("{ctx}: {e}"))?;
    scene.push_note(info.note(&o));
    Ok(m)
}

/// `part | emboss("ADA", on="side", at=, height=, depth=0.6, font=)`; `deboss` sinks the text.
pub(crate) fn eval_emboss(scene: &mut Scene, mesh: &PolyMesh, op_name: &str, pos: &[Val], kw: &HashMap<String, Val>, op_id: u32, ctx: &str) -> Result<PolyMesh, String> {
    let txt = kw
        .get("text")
        .or_else(|| pos.first())
        .and_then(text)
        .ok_or_else(|| format!("{ctx}: missing text: part | {op_name}(\"ADA\", on=\"side\", height=8)"))?;
    let mm = mm(scene);
    let on = emboss::On::parse(kw_text(kw, "on", ctx)?.unwrap_or("side")).map_err(|e| format!("{ctx}: {e}"))?;
    let bb = mesh.aabb();
    // letters: a third of the face's height, 4 to 10 mm, unless given
    let tall = if matches!(on, emboss::On::Top | emboss::On::Bottom) { (bb.max.y - bb.min.y).min(bb.max.x - bb.min.x) } else { bb.max.z - bb.min.z };
    let height = match kw_num(kw, &["height", "size", "h"], ctx)? {
        Some(h) => h,
        None => (tall / 3.0).clamp(4.0 * mm, 10.0 * mm),
    };
    let depth = kw_num(kw, &["depth"], ctx)?.unwrap_or(0.6 * mm);
    let depth = if op_name == "deboss" { -depth.abs() } else { depth };
    let at = match kw.get("at") {
        None => (None, None),
        Some(Val::List(v)) if v.len() == 2 => (Some(v[0].as_num(ctx)?), Some(v[1].as_num(ctx)?)),
        Some(Val::List(v)) if v.len() == 3 && on != emboss::On::Side => {
            // a point: keep the two coordinates across the face
            let p = [v[0].as_num(ctx)?, v[1].as_num(ctx)?, v[2].as_num(ctx)?];
            match on {
                emboss::On::Front | emboss::On::Back => (Some(p[0]), Some(p[2])),
                emboss::On::Left | emboss::On::Right => (Some(p[1]), Some(p[2])),
                _ => (Some(p[0]), Some(p[1])),
            }
        }
        Some(v) if on == emboss::On::Side => (Some(v.as_num(ctx).map_err(|_| format!("{ctx}: on the side, at=(angle, z) or at=angle (degrees from the front, 90 = right)"))?), None),
        Some(_) => return Err(format!("{ctx}: at= is the text centre: (x, z) on front/back, (y, z) on left/right, (x, y) on top/bottom, or a point (x, y, z)")),
    };
    let tol = kw_num(kw, &["tol"], ctx)?.unwrap_or(0.02 * mm);
    let rings = match kw_text(kw, "font", ctx)? {
        Some("pixel") => return Err(format!("{ctx}: font=\"pixel\" is a block font without outlines; use the default font or a .ttf file")),
        Some(path) => {
            let bytes = scene.load_asset_bytes(path).map_err(|e| format!("{ctx}: {e}"))?;
            let index = whole_count(kw_num(kw, &["index"], ctx)?.unwrap_or(0.0), ctx)?;
            codesculpt_core::ttf::text_rings(&bytes, index, txt, height, tol)
        }
        None => codesculpt_core::ttf::builtin_text_rings(txt, height, tol),
    }
    .map_err(|e| format!("{ctx}: {e}"))?;
    let o = emboss::EmbossOpts { on, at, height, depth, mm };
    let (out, note) = emboss::emboss(mesh, &rings, &o, op_id).map_err(|e| format!("{ctx}: {e}"))?;
    scene.push_note(note);
    Ok(out)
}

/// `split_for_bed(part, printer="a1", pegs=true, clearance=fit("slip"), max_parts=, peg_d=5)`:
/// replaces the part with pieces that fit the bed (and dowel pins), arranged onto plates.
/// Returns the number of pieces and the names of the new parts.
pub(crate) fn eval_split_for_bed(scene: &mut Scene, pos: &[Val], kw: &HashMap<String, Val>, first_arg: Option<&str>, ctx: &str) -> Result<(Val, String, Vec<String>), String> {
    let (v, arg) = match kw.get("part") {
        Some(v) => (v, None),
        None => (pos.first().ok_or_else(|| format!("{ctx}: missing part: split_for_bed(big, printer=\"a1\")"))?, first_arg),
    };
    let name = crate::arrange_ops::part_name(scene, v, arg, ctx)?;
    let mm = mm(scene);
    let mut o = split::SplitOpts::defaults(mm);
    match (kw.get("bed"), kw.get("printer")) {
        (Some(_), Some(_)) => return Err(format!("{ctx}: give bed= or printer=, not both")),
        (Some(b), None) => {
            o.bed = match b {
                Val::List(v) if v.len() == 2 => (v[0].as_num(ctx)?, v[1].as_num(ctx)?, f64::INFINITY),
                Val::List(v) if v.len() == 3 => (v[0].as_num(ctx)?, v[1].as_num(ctx)?, v[2].as_num(ctx)?),
                v => {
                    let s = v.as_num(ctx)?;
                    (s, s, f64::INFINITY)
                }
            };
            o.printer = None;
        }
        (None, Some(p)) => {
            let n = text(p).ok_or_else(|| format!("{ctx}: printer= is a name such as \"a1\""))?;
            let (id, w, d, h) = split::printer_volume(n).ok_or_else(|| format!("{ctx}: unknown printer '{n}' (known: {}; or give bed=(w, d, h) in mm)", codesculpt_core::arrange::printer_names()))?;
            o.bed = (w, d, h);
            o.printer = Some(id.to_string());
        }
        (None, None) => {}
    }
    if let Some(p) = kw.get("pegs") {
        o.pegs = p.as_bool(ctx)?;
    }
    if let Some(c) = kw.get("clearance").or_else(|| kw.get("fit")) {
        o.clearance = match c {
            Val::Str(k) => codesculpt_core::maker::fit(k).map_err(|e| format!("{ctx}: {e}"))?,
            v => v.as_num(ctx)? / mm,
        };
    }
    if let Some(n) = kw.get("max_parts") {
        o.max_parts = Some(whole_count(n.as_num(ctx)?, ctx)?);
    }
    if let Some(d) = kw_num(kw, &["peg_d"], ctx)? {
        o.peg_d = d / mm;
    }
    if let Some(g) = kw_num(kw, &["gap"], ctx)? {
        o.gap = g / mm;
    }
    if let Some(l) = kw.get("label") {
        o.label = l.as_bool(ctx)?;
    }
    let rep = split::split_for_bed(scene, &name, &o).map_err(|e| format!("{ctx}: {e}"))?;
    scene.push_note(rep.line.clone());
    Ok((Val::Num(rep.pieces as f64), name, rep.parts))
}

/// `layer_colors([(0, "white"), (3.2, "red"), (6, "black")], layer=0.2)`: filament swaps by height
/// for the whole plate.
pub(crate) fn eval_layer_colors(scene: &mut Scene, pos: &[Val], kw: &HashMap<String, Val>, ctx: &str) -> Result<Val, String> {
    let list = kw
        .get("changes")
        .or_else(|| kw.get("colors"))
        .or_else(|| pos.first())
        .ok_or_else(|| format!("{ctx}: missing list: layer_colors([(0, \"white\"), (3.2, \"red\")])"))?;
    let Val::List(items) = list else {
        return Err(format!("{ctx}: expected a list of (z, colour) pairs: layer_colors([(0, \"white\"), (3.2, \"red\")])"));
    };
    let mut entries = Vec::with_capacity(items.len());
    for it in items {
        let Val::List(pair) = it else {
            return Err(format!("{ctx}: each change is (z, colour), e.g. (3.2, \"red\")"));
        };
        if pair.len() != 2 {
            return Err(format!("{ctx}: each change is (z, colour), e.g. (3.2, \"red\") or (3.2, (1, 0, 0))"));
        }
        let z = pair[0].as_num(ctx)?;
        let colour = match &pair[1] {
            Val::Str(s) | Val::BareAxis(s) => layer_colors::parse_colour(s).map_err(|e| format!("{ctx}: {e}"))?,
            Val::List(c) if c.len() == 3 || c.len() == 4 => [c[0].as_num(ctx)?, c[1].as_num(ctx)?, c[2].as_num(ctx)?],
            _ => return Err(format!("{ctx}: a colour is a name (\"red\"), \"#RRGGBB\" or (r, g, b) in 0..1")),
        };
        entries.push((z / mm(scene), colour));
    }
    let layer = kw_num(kw, &["layer"], ctx)?;
    let first = kw_num(kw, &["first_layer"], ctx)?;
    let plan = layer_colors::LayerColors::new(&entries, layer, first).map_err(|e| format!("{ctx}: {e}"))?;
    let layers: Vec<f64> = scene.slicer.settings.values().filter_map(|s| s.layer).collect();
    plan.plan(&layers).map_err(|e| format!("{ctx}: {e}"))?;
    let note = plan.note(&layers);
    scene.slicer.layer_colors = Some(plan);
    scene.push_note(note);
    Ok(Val::Bool(true))
}
