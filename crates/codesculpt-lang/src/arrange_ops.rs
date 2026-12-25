//! Print plate calls: `arrange(...)`, `copies(part, n)` and per-object slicer settings
//! `| print(layer=0.12, ...)` / `print(part, ...)` (see `codesculpt_core::arrange`).

use crate::pipeline::{whole_count, Val};
use codesculpt_core::arrange::{self, ArrangeOpts};
use codesculpt_core::bambu::ObjectSettings;
use codesculpt_core::{Scene, SceneError};
use std::collections::HashMap;
use std::sync::Arc;

/// Keywords of `arrange()`.
pub(crate) const ARRANGE_KW: &[&str] = &["parts", "bed", "printer", "gap", "plate", "rotate", "tower"];
/// Keywords of `copies()`.
pub(crate) const COPIES_KW: &[&str] = &["part", "n", "count", "gap"];
/// Keywords of `| print()` (the call form also takes `part`).
pub(crate) const PRINT_KW: &[&str] = &["part", "layer", "infill", "walls", "top", "bottom", "ironing", "support", "brim", "pattern"];

fn text(v: &Val) -> Option<&str> {
    match v {
        Val::Str(s) | Val::BareAxis(s) => Some(s),
        _ => None,
    }
}

fn scene_err(ctx: &str, e: SceneError, prefix: &str) -> String {
    let m = match e {
        SceneError::OpFailed(m) => m,
        other => other.to_string(),
    };
    format!("{ctx}: {}", m.strip_prefix(prefix).unwrap_or(&m))
}

/// Name of a part (or group) argument: a string, or a scene part given by its variable.
pub(crate) fn part_name(scene: &Scene, v: &Val, arg_name: Option<&str>, ctx: &str) -> Result<String, String> {
    if let Some(s) = text(v) {
        return Ok(s.to_string());
    }
    if let Val::Mesh(m) = v {
        if let Some(n) = arg_name.filter(|n| scene.get_part(n).is_ok()) {
            return Ok(n.to_string());
        }
        if let Some(n) = scene.part_names().into_iter().find(|n| scene.get_part(n).is_ok_and(|p| Arc::ptr_eq(p, m))) {
            return Ok(n);
        }
        return Err(format!("{ctx}: that mesh is not a scene part (name it first: `tile = ...`)"));
    }
    Err(format!("{ctx}: expected a part or a part/group name"))
}

/// `arrange(parts=all, bed=, printer="a1", gap=5, plate=1, rotate=true, tower=auto)`: returns the
/// number of the last plate used and adds the one-line report to the scene notes.
pub(crate) fn eval_arrange(scene: &mut Scene, pos: &[Val], kw: &HashMap<String, Val>, first_arg: Option<&str>, ctx: &str) -> Result<Val, String> {
    let mut o = ArrangeOpts::default();
    // later calls keep the bed and gap of an earlier arrange()
    if let Some(l) = &scene.slicer.layout {
        o.bed = l.bed;
        o.printer = l.printer.clone();
        o.gap = l.gap;
    }
    match (kw.get("bed"), kw.get("printer")) {
        (Some(_), Some(_)) => return Err(format!("{ctx}: give bed= or printer=, not both")),
        (Some(b), None) => {
            o.bed = match b {
                Val::List(v) if v.len() == 2 => (v[0].as_num(ctx)?, v[1].as_num(ctx)?),
                Val::List(_) => return Err(format!("{ctx}: bed= is a size in mm: 256 or (256, 256)")),
                v => {
                    let s = v.as_num(ctx)?;
                    (s, s)
                }
            };
            o.printer = None;
        }
        (None, Some(p)) => {
            let name = text(p).ok_or_else(|| format!("{ctx}: printer= is a name such as \"a1\""))?;
            let (id, w, d) = arrange::printer_bed(name).ok_or_else(|| format!("{ctx}: unknown printer '{name}' (known: {}; or give bed=(w, d) in mm)", arrange::printer_names()))?;
            o.bed = (w, d);
            o.printer = Some(id.to_string());
        }
        (None, None) => {}
    }
    if let Some(g) = kw.get("gap") {
        o.gap = g.as_num(ctx)?;
    }
    if let Some(p) = kw.get("plate") {
        o.first_plate = whole_count(p.as_num(ctx)?, ctx)?;
    }
    if let Some(r) = kw.get("rotate") {
        o.rotate = r.as_bool(ctx)?;
    }
    if let Some(t) = kw.get("tower") {
        o.tower = Some(t.as_bool(ctx)?);
    }
    let (parts, name) = match kw.get("parts") {
        Some(v) => (Some(v), None),
        None => (pos.first(), first_arg),
    };
    if let Some(v) = parts {
        let names = match v {
            Val::List(items) => items.iter().map(|it| part_name(scene, it, None, ctx)).collect::<Result<Vec<_>, _>>()?,
            other => vec![part_name(scene, other, name, ctx)?],
        };
        o.only = Some(names);
    }
    let rep = arrange::arrange(scene, &o).map_err(|e| scene_err(ctx, e, "arrange: "))?;
    scene.push_note(rep.line);
    Ok(Val::Num(rep.last_plate as f64))
}

/// `copies(part, n, gap=5)`: print `part` (or its group) `n` times in all; returns `n`.
pub(crate) fn eval_copies(scene: &mut Scene, pos: &[Val], kw: &HashMap<String, Val>, first_arg: Option<&str>, ctx: &str) -> Result<Val, String> {
    let (v, name) = match kw.get("part") {
        Some(v) => (v, None),
        None => (pos.first().ok_or_else(|| format!("{ctx}: missing part (copies(tile, 12))"))?, first_arg),
    };
    let part = part_name(scene, v, name, ctx)?;
    let n = kw.get("n").or_else(|| kw.get("count")).or_else(|| pos.get(1)).ok_or_else(|| format!("{ctx}: missing n, the number of prints"))?;
    let n = whole_count(n.as_num(ctx)?, ctx)?;
    let gap = match kw.get("gap") {
        Some(g) => g.as_num(ctx)?,
        None => scene.slicer.layout.as_ref().map_or(arrange::DEFAULT_GAP_MM, |l| l.gap),
    };
    if !gap.is_finite() || gap < 0.0 {
        return Err(format!("{ctx}: gap must be 0 mm or more"));
    }
    arrange::copies(scene, &part, n, gap).map_err(|e| scene_err(ctx, e, "copies: "))?;
    Ok(Val::Num(n as f64))
}

/// Settings named in `| print(...)` / `print(part, ...)`.
pub(crate) fn print_settings(kw: &HashMap<String, Val>, ctx: &str) -> Result<ObjectSettings, String> {
    let n = |k: &str| kw.get(k).map(|v| v.as_num(ctx)).transpose();
    let count = |k: &str| -> Result<Option<u32>, String> {
        kw.get(k).map(|v| whole_count(v.as_num(ctx)?, ctx).map(|c| u32::try_from(c).unwrap_or(u32::MAX))).transpose()
    };
    let flag = |k: &str| kw.get(k).map(|v| v.as_bool(ctx)).transpose();
    let s = ObjectSettings {
        layer: n("layer")?,
        infill: n("infill")?,
        walls: count("walls")?,
        top: count("top")?,
        bottom: count("bottom")?,
        ironing: flag("ironing")?,
        support: flag("support")?,
        brim: n("brim")?,
        pattern: kw.get("pattern").map(|v| text(v).map(str::to_ascii_lowercase).ok_or_else(|| format!("{ctx}: pattern= is a name such as \"gyroid\""))).transpose()?,
    };
    s.validate().map_err(|e| format!("{ctx}: {e}"))?;
    if s.is_empty() {
        return Err(format!("{ctx}: name a setting: layer=, infill=, walls=, top=, bottom=, ironing=, support=, brim=, pattern="));
    }
    Ok(s)
}

/// `print(part, layer=0.12, ...)`: per-object slicer settings for a part (or every part of a
/// group), as `part = part | print(...)` would set them.
pub(crate) fn eval_print_call(scene: &mut Scene, pos: &[Val], kw: &HashMap<String, Val>, first_arg: Option<&str>, ctx: &str) -> Result<Val, String> {
    let (v, name) = match kw.get("part") {
        Some(v) => (v, None),
        None => (pos.first().ok_or_else(|| format!("{ctx}: missing part: print(tile, layer=0.12) or tile = tile | print(layer=0.12)"))?, first_arg),
    };
    let part = part_name(scene, v, name, ctx)?;
    let s = print_settings(kw, ctx)?;
    let targets: Vec<String> = if scene.get_part(&part).is_ok() {
        vec![part.clone()]
    } else {
        scene.part_names().into_iter().filter(|p| scene.part_group(p) == Some(part.as_str())).collect()
    };
    if targets.is_empty() {
        return Err(format!("{ctx}: no part or group '{part}'"));
    }
    for t in targets {
        scene.slicer.settings.entry(t).or_default().merge(&s);
    }
    Ok(Val::Bool(true))
}
