//! Geometry calls ported from upstream Sculta 0.5 (kept out of `pipeline.rs` so the parser stays
//! small): `ellipsoid()`, `capsule()`, `merge()`, `| offset()`, `conform()` and the
//! data readers `heightfield()`, `load_csv()` and `load_json()`; from 0.5's polish commit the
//! seeded `noise()`, `scatter()`, `deform("noise")` and `| intent()`.

use crate::pipeline::{warn_if_clamped, whole_count, Val};
use codesculpt_core::mesh::PolyMesh;
use codesculpt_core::Scene;
use std::collections::HashMap;

/// Calls this module evaluates (listed with the built-in names for suggestions and part names).
pub(crate) const CALLS: &[&str] =
    &["ellipsoid", "capsule", "merge", "conform", "heightfield", "load_csv", "load_json", "noise", "scatter"];
/// Pipe ops this module evaluates.
pub(crate) const PIPE_OPS: &[&str] = &["merge", "offset", "intent"];

/// Keywords of `ellipsoid()`.
pub(crate) const ELLIPSOID_KW: &[&str] = &["rx", "ry", "rz", "segs", "segments", "rings", "rot", "rotate", "at", "center", "z0"];
/// Keywords of `capsule()`.
pub(crate) const CAPSULE_KW: &[&str] = &["r", "radius", "h", "height", "len", "length", "segs", "segments", "axis", "rot", "rotate", "at", "center", "z0"];
/// Keywords of `merge()`.
pub(crate) const MERGE_KW: &[&str] = &["parts", "rot", "rotate", "at", "center", "z0"];
/// Keywords of `noise()`.
pub(crate) const NOISE_KW: &[&str] = &["x", "y", "z", "seed"];
/// Keywords of `scatter()`.
pub(crate) const SCATTER_KW: &[&str] = &["part", "n", "count", "seed", "faces"];
/// What the positional arguments of `deform("noise", ...)` fill.
pub(crate) const DEFORM_NOISE_SLOTS: &[&str] = &["mode", "amount", "scale", "octaves", "seed"];
/// Keywords only `deform("noise")` takes.
const NOISE_ONLY_KW: &[&str] = &["amount", "amp", "scale", "octaves", "seed"];
/// Keywords of `| offset()`.
pub(crate) const OFFSET_KW: &[&str] = &["d", "dist", "distance"];
/// Keywords of `conform()`.
pub(crate) const CONFORM_KW: &[&str] = &["profile", "points", "onto", "t", "thickness", "dir", "offset", "rot", "rotate", "at", "center", "z0"];
/// Keywords of `heightfield()`.
pub(crate) const HEIGHTFIELD_KW: &[&str] = &["source", "path", "file", "grid", "cell", "cell_x", "cell_y", "base", "z_scale", "rot", "rotate", "at", "center", "z0"];
/// Keywords of `load_csv()`.
pub(crate) const LOAD_CSV_KW: &[&str] = &["path", "file", "header", "sep"];
/// Keywords of `load_json()`.
pub(crate) const LOAD_JSON_KW: &[&str] = &["path", "file", "key"];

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

/// `| offset(d)`: grow (d > 0) or shrink (d < 0) the part by `d` on every side.
pub(crate) fn pipe_offset(mesh: &PolyMesh, pos: &[Val], kw: &HashMap<String, Val>, op_id: u32, ctx: &str) -> Result<PolyMesh, String> {
    let d = num(pos, kw, 0, &["d", "dist", "distance"], None, ctx)?;
    codesculpt_core::ops::offset_mesh(mesh, d, op_id).map_err(|e| format!("{ctx}: {e}"))
}

fn vec3(v: &Val, ctx: &str) -> Result<codesculpt_core::math::Vec3, String> {
    match v {
        Val::List(p) if p.len() == 3 => Ok(codesculpt_core::math::Vec3::new(p[0].as_num(ctx)?, p[1].as_num(ctx)?, p[2].as_num(ctx)?)),
        _ => Err(format!("{ctx}: dir= is a direction (x, y, z)")),
    }
}

/// `conform(profile2d, onto=part, t=0.05, dir=(0,0,-1), offset=0)`: a raised patch of the outline
/// laid onto the part's surface (badges and labels on curved parts).
pub(crate) fn eval_conform(pos: &[Val], kw: &HashMap<String, Val>, op_id: u32, ctx: &str) -> Result<PolyMesh, String> {
    let prof = kw
        .get("profile")
        .or_else(|| kw.get("points"))
        .or_else(|| pos.first())
        .ok_or_else(|| format!("{ctx}: missing 2D outline: conform([(x, y), ...], onto=part)"))?
        .as_vec2_list(ctx)?;
    let target = match kw.get("onto").or_else(|| pos.get(1)) {
        Some(Val::Mesh(m)) => std::sync::Arc::clone(m),
        Some(_) => return Err(format!("{ctx}: onto= is the part to lay the outline on")),
        None => return Err(format!("{ctx}: missing onto=part")),
    };
    let t = num(pos, kw, 2, &["t", "thickness"], Some(0.05), ctx)?;
    let dir = match kw.get("dir").or_else(|| pos.get(3)) {
        Some(v) => vec3(v, ctx)?,
        None => codesculpt_core::math::Vec3::new(0.0, 0.0, -1.0),
    };
    let offset = num(pos, kw, 4, &["offset"], Some(0.0), ctx)?;
    codesculpt_core::ops::conform_profile_onto_mesh(&prof, &target, dir, t, offset, op_id).map_err(|e| format!("{ctx}: {e}"))
}

/// The file a data reader names (`path=`, `file=` or the first argument).
fn data_path<'a>(pos: &'a [Val], kw: &'a HashMap<String, Val>, what: &str, ctx: &str) -> Result<&'a str, String> {
    let v = kw.get("path").or_else(|| kw.get("file")).or_else(|| pos.first()).ok_or_else(|| format!("{ctx}: missing {what} file name"))?;
    text(v).ok_or_else(|| format!("{ctx}: the {what} file name is a string"))
}

fn read_data(scene: &Scene, path: &str, ctx: &str) -> Result<String, String> {
    let bytes = scene.load_asset_bytes_max(path, codesculpt_core::data_import::MAX_DATA_BYTES).map_err(|e| format!("{ctx}: {e}"))?;
    String::from_utf8(bytes).map_err(|_| format!("{ctx}: '{path}' is not UTF-8 text"))
}

fn data_val(v: codesculpt_core::data_import::DataValue) -> Val {
    use codesculpt_core::data_import::DataValue;
    match v {
        DataValue::Num(n) => Val::Num(n),
        DataValue::Bool(b) => Val::Bool(b),
        DataValue::Str(s) => Val::Str(s),
        DataValue::List(items) => Val::List(items.into_iter().map(data_val).collect()),
    }
}

/// `load_csv("t.csv", header=false, sep=",")`: the table as a list of rows (numbers stay numbers).
pub(crate) fn eval_load_csv(scene: &Scene, pos: &[Val], kw: &HashMap<String, Val>, ctx: &str) -> Result<Val, String> {
    let path = data_path(pos, kw, "CSV", ctx)?;
    let header = match kw.get("header").or_else(|| pos.get(1)) {
        Some(v) => v.as_bool(ctx)?,
        None => false,
    };
    let sep = match kw.get("sep").or_else(|| pos.get(2)) {
        Some(v) => {
            let s = text(v).ok_or_else(|| format!("{ctx}: sep= is one character, such as \",\" or \"\\t\""))?;
            let mut chars = s.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => c,
                _ => return Err(format!("{ctx}: sep= is one character (got \"{s}\")")),
            }
        }
        None => ',',
    };
    let text = read_data(scene, path, ctx)?;
    let rows = codesculpt_core::data_import::parse_csv(&text, sep, header).map_err(|e| format!("{ctx}: {e}"))?;
    Ok(Val::List(rows.into_iter().map(|r| Val::List(r.into_iter().map(data_val).collect())).collect()))
}

/// `load_json("cfg.json", key="box.w")`: a value of a JSON file (objects as `[key, value]` pairs).
pub(crate) fn eval_load_json(scene: &Scene, pos: &[Val], kw: &HashMap<String, Val>, ctx: &str) -> Result<Val, String> {
    let path = data_path(pos, kw, "JSON", ctx)?;
    let key = match kw.get("key").or_else(|| pos.get(1)) {
        Some(v) => Some(text(v).ok_or_else(|| format!("{ctx}: key= is a dotted path string, such as \"box.w\" or \"holes.0\""))?),
        None => None,
    };
    let bytes = scene.load_asset_bytes_max(path, codesculpt_core::data_import::MAX_DATA_BYTES).map_err(|e| format!("{ctx}: {e}"))?;
    let v = codesculpt_core::data_import::parse_json(&bytes, key).map_err(|e| format!("{ctx}: {e} (in '{path}')"))?;
    Ok(data_val(v))
}

/// `heightfield("dem.asc" | "grid.csv" | [[z, ...], ...], cell=1, base=0, z_scale=1)`: a relief
/// block from a grid of heights.
pub(crate) fn eval_heightfield(scene: &Scene, pos: &[Val], kw: &HashMap<String, Val>, op_id: u32, ctx: &str) -> Result<PolyMesh, String> {
    use codesculpt_core::primitives::{make_heightfield_from_grid, parse_esri_ascii_grid, parse_height_rows};
    let src = ["source", "path", "file", "grid"]
        .iter()
        .find_map(|k| kw.get(*k))
        .or_else(|| pos.first())
        .ok_or_else(|| format!("{ctx}: missing heights: heightfield(\"dem.asc\") or heightfield([[z, ...], ...])"))?;
    let (grid, file_cell) = match src {
        Val::Str(path) => {
            let text = read_data(scene, path, ctx)?;
            if text.lines().take(8).any(|l| l.trim_start().to_ascii_lowercase().starts_with("ncols")) {
                let (g, c) = parse_esri_ascii_grid(&text).map_err(|e| format!("{ctx}: {e}"))?;
                (g, Some(c))
            } else {
                (parse_height_rows(&text).map_err(|e| format!("{ctx}: {e}"))?, None)
            }
        }
        Val::List(rows) => {
            let mut grid = Vec::with_capacity(rows.len());
            for (r, row) in rows.iter().enumerate() {
                match row {
                    Val::List(cols) => grid.push(cols.iter().map(|v| v.as_num(ctx)).collect::<Result<Vec<f64>, String>>()?),
                    _ => return Err(format!("{ctx}: row {r} of the grid is not a list of heights (grid = [[z, ...], ...])")),
                }
            }
            (grid, None)
        }
        _ => return Err(format!("{ctx}: heights are a file name or a 2D list [[z, ...], ...]")),
    };
    let cell = match kw.get("cell").or_else(|| pos.get(1)) {
        Some(v) => Some(v.as_num(ctx)?),
        None => None,
    };
    let base = num(pos, kw, 2, &["base"], Some(0.0), ctx)?;
    let z_scale = num(pos, kw, 3, &["z_scale"], Some(1.0), ctx)?;
    let pick = |k: &str| -> Result<f64, String> {
        match kw.get(k) {
            Some(v) => v.as_num(ctx),
            None => Ok(cell.or(file_cell).unwrap_or(1.0)),
        }
    };
    make_heightfield_from_grid(&grid, pick("cell_x")?, pick("cell_y")?, base, z_scale, op_id).map_err(|e| format!("{ctx}: {e}"))
}

/// A seed for the noise and scatter calls: a whole number up to 2^32, as for `rand()`; a negative
/// seed maps onto its own bit pattern.
fn seed_arg(pos: &[Val], kw: &HashMap<String, Val>, idx: usize, ctx: &str) -> Result<u64, String> {
    let v = num(pos, kw, idx, &["seed"], Some(0.0), ctx)?;
    Ok(crate::pipeline::rand_arg(v, "seed", ctx)? as i64 as u64)
}

/// `noise(x, y=0, z=0, seed=0)`: smooth seeded noise in [0, 1], one bump per unit.
pub(crate) fn eval_noise(pos: &[Val], kw: &HashMap<String, Val>, ctx: &str) -> Result<Val, String> {
    let x = num(pos, kw, 0, &["x"], None, ctx)?;
    let y = num(pos, kw, 1, &["y"], Some(0.0), ctx)?;
    let z = num(pos, kw, 2, &["z"], Some(0.0), ctx)?;
    if !(x.is_finite() && y.is_finite() && z.is_finite()) {
        return Err(format!("{ctx}: noise() needs finite x, y, z"));
    }
    let seed = seed_arg(pos, kw, 3, ctx)?;
    Ok(Val::Num(codesculpt_core::deform::noise3(x, y, z, seed)))
}

/// `scatter(part, n, seed=0, faces=)`: `n` seeded points on the part's surface (or the faces a
/// selector picks), even per area, as `(x, y, z)` for `inst(..., at=)`.
pub(crate) fn eval_scatter(pos: &[Val], kw: &HashMap<String, Val>, ctx: &str) -> Result<Val, String> {
    let mesh = match kw.get("part").or_else(|| pos.first()) {
        Some(Val::Mesh(m)) => std::sync::Arc::clone(m),
        Some(_) => return Err(format!("{ctx}: the first argument is the part to scatter on: scatter(part, 20, seed=1)")),
        None => return Err(format!("{ctx}: missing part: scatter(part, 20, seed=1)")),
    };
    let n = whole_count(num(pos, kw, 1, &["n", "count"], None, ctx)?, ctx)?;
    if n > crate::pipeline::MAX_BATCH_POINTS {
        return Err(format!("{ctx}: {n} points is over the limit of {}", crate::pipeline::MAX_BATCH_POINTS));
    }
    let seed = seed_arg(pos, kw, 2, ctx)?;
    let sel = match kw.get("faces").or_else(|| pos.get(3)) {
        Some(v) => {
            let s = text(v).ok_or_else(|| format!("{ctx}: faces= is a face selector string, such as \"top\" or \">z\""))?;
            Some(codesculpt_core::FaceSelector::parse_simple(s).map_err(|e| format!("{ctx}: {e}"))?)
        }
        None => None,
    };
    let pts = codesculpt_core::ops::scatter_points(&mesh, n, seed, sel.as_ref()).map_err(|e| format!("{ctx}: {e}"))?;
    Ok(Val::List(pts.into_iter().map(|p| Val::List(vec![Val::Num(p.x), Val::Num(p.y), Val::Num(p.z)])).collect()))
}

/// Refuse the noise keywords on the other deform modes (they would be ignored).
pub(crate) fn check_deform_noise_kwargs(mode: &str, kw: &HashMap<String, Val>, ctx: &str) -> Result<(), String> {
    if mode.eq_ignore_ascii_case("noise") {
        for k in ["axis", "dir", "path", "corners", "angle", "factor", "subdivs"] {
            if kw.contains_key(k) {
                return Err(format!("{ctx}: deform(\"noise\") takes amount=, scale=, octaves=, seed= (not {k}=)"));
            }
        }
    } else if let Some(k) = NOISE_ONLY_KW.iter().find(|k| kw.contains_key(**k)) {
        return Err(format!("{ctx}: {k}= is for deform(\"noise\") only"));
    }
    Ok(())
}

/// `| deform("noise", amount, scale=1, octaves=4, seed=0)`: seeded bumps along the normals.
pub(crate) fn deform_noise(mesh: &PolyMesh, pos: &[Val], kw: &HashMap<String, Val>, ctx: &str) -> Result<PolyMesh, String> {
    if !kw.contains_key("amount") && !kw.contains_key("amp") && pos.len() < 2 {
        return Err(format!("{ctx}: deform(\"noise\") needs amount= (how far the surface moves, in model units)"));
    }
    let amount = num(pos, kw, 1, &["amount", "amp"], None, ctx)?;
    let scale = num(pos, kw, 2, &["scale"], Some(1.0), ctx)?;
    let octaves = whole_count(num(pos, kw, 3, &["octaves"], Some(4.0), ctx)?, ctx)?;
    let seed = seed_arg(pos, kw, 4, ctx)?;
    codesculpt_core::deform::deform_noise(mesh, amount, scale, octaves, seed).map_err(|e| format!("{ctx}: {e}"))
}

/// `| intent("seated" | "reveal" | "display" | "sheet", ...)`: tell lint a finding is meant.
pub(crate) fn pipe_intent(mut mesh: PolyMesh, pos: &[Val], kw: &HashMap<String, Val>, ctx: &str) -> Result<PolyMesh, String> {
    let mut names: Vec<&str> = Vec::new();
    for v in pos.iter().chain(kw.get("kind")) {
        match v {
            Val::List(items) => {
                for item in items {
                    names.push(text(item).ok_or_else(|| format!("{ctx}: intents are strings such as \"seated\""))?);
                }
            }
            other => names.push(text(other).ok_or_else(|| format!("{ctx}: intents are strings such as \"seated\""))?),
        }
    }
    if names.is_empty() {
        return Err(format!("{ctx}: missing intent: \"seated\", \"reveal\", \"display\" or \"sheet\""));
    }
    for name in names {
        mesh.add_intent(name).map_err(|e| format!("{ctx}: {e}"))?;
    }
    Ok(mesh)
}
