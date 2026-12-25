//! Geometry calls ported from upstream Sculta 0.5 (kept out of `pipeline.rs` so the parser stays
//! small): `ellipsoid()`, `capsule()`, `merge()` and `| box_uv()`.

use crate::pipeline::{warn_if_clamped, whole_count, Val};
use codesculpt_core::mesh::PolyMesh;
use codesculpt_core::Scene;
use std::collections::HashMap;

/// Calls this module evaluates (listed with the built-in names for suggestions and part names).
pub(crate) const CALLS: &[&str] = &["ellipsoid", "capsule", "merge"];
/// Pipe ops this module evaluates.
pub(crate) const PIPE_OPS: &[&str] = &["merge", "box_uv"];

/// Keywords of `ellipsoid()`.
pub(crate) const ELLIPSOID_KW: &[&str] = &["rx", "ry", "rz", "segs", "segments", "rings", "rot", "rotate", "at", "center", "z0"];
/// Keywords of `capsule()`.
pub(crate) const CAPSULE_KW: &[&str] = &["r", "radius", "h", "height", "len", "length", "segs", "segments", "axis", "rot", "rotate", "at", "center", "z0"];
/// Keywords of `merge()`.
pub(crate) const MERGE_KW: &[&str] = &["parts", "rot", "rotate", "at", "center", "z0"];
/// Keywords of `| box_uv()`.
pub(crate) const BOX_UV_KW: &[&str] = &["scale", "s"];

fn text(v: &Val) -> Option<&str> {
    match v {
        Val::Str(s) | Val::BareAxis(s) => Some(s),
        _ => None,
    }
}

/// The number at keyword `keys` (first match) or position `idx`, else `default`.
fn num(pos: &[Val], kw: &HashMap<String, Val>, idx: usize, keys: &[&str], default: Option<f64>, ctx: &str) -> Result<f64, String> {
    if let Some(v) = keys.iter().find_map(|k| kw.get(*k)) {
        return v.as_num(ctx);
    }
    match pos.get(idx) {
        Some(v) => v.as_num(ctx),
        None => default.ok_or_else(|| format!("{ctx}: missing argument '{}'", keys[0])),
    }
}

/// `ellipsoid(rx, ry=rx, rz=ry, segs=32, rings=)`: semi-axes along x, y and z.
pub(crate) fn eval_ellipsoid(scene: &mut Scene, pos: &[Val], kw: &HashMap<String, Val>, op_id: u32, ctx: &str) -> Result<PolyMesh, String> {
    let rx = num(pos, kw, 0, &["rx"], None, ctx)?;
    let ry = num(pos, kw, 1, &["ry"], Some(rx), ctx)?;
    let rz = num(pos, kw, 2, &["rz"], Some(ry), ctx)?;
    let segs = whole_count(num(pos, kw, 3, &["segs", "segments"], Some(32.0), ctx)?, ctx)?;
    warn_if_clamped(scene, "ellipsoid", "segs", segs, 4, 96);
    let rings = match kw.get("rings").or_else(|| pos.get(4)) {
        Some(v) => {
            let n = whole_count(v.as_num(ctx)?, ctx)?;
            warn_if_clamped(scene, "ellipsoid", "rings", n, 3, 48);
            n
        }
        None => (segs / 2).clamp(12, 48),
    };
    codesculpt_core::primitives::make_ellipsoid(rx, ry, rz, segs, rings, op_id).map_err(|e| format!("{ctx}: {e}"))
}

/// `capsule(r, h=1, segs=32, axis=z)`: `h` is the straight body; the whole length is `h + 2r`.
pub(crate) fn eval_capsule(scene: &mut Scene, pos: &[Val], kw: &HashMap<String, Val>, op_id: u32, ctx: &str) -> Result<PolyMesh, String> {
    let r = num(pos, kw, 0, &["r", "radius"], None, ctx)?;
    let h = num(pos, kw, 1, &["h", "height", "len", "length"], Some(1.0), ctx)?;
    let segs = whole_count(num(pos, kw, 2, &["segs", "segments"], Some(32.0), ctx)?, ctx)?;
    warn_if_clamped(scene, "capsule", "segs", segs, 6, 128);
    let axis = match kw.get("axis").or_else(|| pos.get(3)) {
        Some(v) => text(v).ok_or_else(|| format!("{ctx}: axis= is x, y or z"))?,
        None => "z",
    };
    let axis = match axis.to_ascii_lowercase().as_str() {
        a @ ("x" | "y" | "z") => a.chars().next().unwrap_or('z'),
        other => return Err(format!("{ctx}: axis must be x, y or z (got '{other}')")),
    };
    codesculpt_core::primitives::make_capsule(r, h, segs, axis, op_id).map_err(|e| format!("{ctx}: {e}"))
}

fn collect_meshes(v: &Val, out: &mut Vec<PolyMesh>, ctx: &str) -> Result<(), String> {
    match v {
        Val::Mesh(m) => {
            out.push((**m).clone());
            Ok(())
        }
        Val::List(items) => items.iter().try_for_each(|it| collect_meshes(it, out, ctx)),
        _ => Err(format!("{ctx}: merge() takes parts or lists of parts")),
    }
}

/// `merge([a, b, ...])`, `merge(a, b)`, `[a, b] | merge()` or `a | merge(b)`: the parts in one
/// mesh, each keeping its own faces and material (one glTF mesh with a primitive per material). No
/// boolean runs, so overlapping parts stay overlapping: `add()` / `union()` fuse them.
pub(crate) fn merge_parts(first: Option<&Val>, pos: &[Val], kw: &HashMap<String, Val>, ctx: &str) -> Result<PolyMesh, String> {
    let mut meshes = Vec::new();
    for v in first.into_iter().chain(kw.get("parts")).chain(pos.iter()) {
        collect_meshes(v, &mut meshes, ctx)?;
    }
    let mut it = meshes.into_iter();
    let mut out = it.next().ok_or_else(|| format!("{ctx}: merge() needs at least one part: merge([a, b])"))?;
    for m in it {
        out.append_mesh(&m);
    }
    Ok(out)
}

/// `| box_uv(scale=1)`: world-scale box UVs (`scale` UV units per model unit).
pub(crate) fn pipe_box_uv(mut mesh: PolyMesh, pos: &[Val], kw: &HashMap<String, Val>, ctx: &str) -> Result<PolyMesh, String> {
    let scale = num(pos, kw, 0, &["scale", "s"], Some(1.0), ctx)?;
    codesculpt_core::uv::box_uv_project(&mut mesh, scale).map_err(|e| format!("{ctx}: {e}"))?;
    Ok(mesh)
}
