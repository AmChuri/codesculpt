//! Flat sketches in CodeSculpt-Pipe: `rect2d`, `circle2d`, `poly2d`, `slot2d` and `text2d` make a
//! 2D region (a [`Val::Sketch`]); `union2d`, `cut2d`, `intersect2d`, `offset2d`, `fillet2d`,
//! `chamfer2d` and the 2D moves change it; `extrude2d`, `revolve`, `loft` and `sweep` turn it into
//! a solid with its holes. The geometry is `codesculpt_core::sketch`.
//!
//! An outline `[(x, y), ...]` (from `ellipse`, `rrect`, `bezier` ...) works wherever a sketch
//! does, and a list of sketches or outlines stands for their union.

use crate::pipeline::{check_allowed_kwargs, check_positional_count, circle_segs, whole_count, Val};
use codesculpt_core::math::Vec3;
use codesculpt_core::sketch::{self, round, solid, BoolOp2, Fill, Pt, Sketch};
use codesculpt_core::{PolyMesh, Scene};
use std::collections::HashMap;
use std::sync::Arc;

/// Calls that make a sketch.
const MAKERS: &[&str] = &["rect2d", "circle2d", "poly2d", "slot2d", "text2d"];

/// Ops that change a sketch: `s | op(...)` or `op(s, ...)`.
const OPS: &[&str] = &[
    "union2d", "add2d", "cut2d", "intersect2d", "offset2d", "fillet2d", "chamfer2d", "mirror2d", "move2d", "rot2d",
    "scale2d", "array2d", "radial2d",
];

/// Most operands, copies or placements one sketch op takes.
const MAX_COPIES: usize = 512;

/// Default points per full turn for round corners and arcs.
const DEFAULT_SEGS: f64 = 32.0;

pub(crate) fn is_call(name: &str) -> bool {
    MAKERS.contains(&name) || OPS.contains(&name)
}

pub(crate) fn is_op(name: &str) -> bool {
    OPS.contains(&name)
}

/// The keywords each sketch call or op takes.
pub(crate) fn allowed_kwargs(name: &str) -> &'static [&'static str] {
    match name {
        "rect2d" => &["w", "h", "at", "r", "segs"],
        "circle2d" => &["r", "d", "at", "segs"],
        "poly2d" => &["points", "pts", "fill"],
        "slot2d" => &["len", "w", "at", "angle", "segs"],
        "text2d" => &["text", "height", "font", "index", "tol", "at"],
        "union2d" | "add2d" => &["other", "at", "fillet", "chamfer", "segs"],
        "cut2d" => &["other", "at", "fillet", "chamfer", "segs"],
        "intersect2d" => &["other", "fillet", "chamfer", "segs"],
        "offset2d" => &["d", "round", "segs"],
        "fillet2d" => &["r", "segs"],
        "chamfer2d" => &["d"],
        "mirror2d" => &["axis", "union"],
        "move2d" => &["x", "y"],
        "rot2d" => &["deg", "at"],
        "scale2d" => &["sx", "sy"],
        "array2d" => &["n", "step"],
        "radial2d" => &["n", "r", "at"],
        _ => &[],
    }
}

/// Most positional arguments of each op after the sketch (and of each maker).
fn max_positional(name: &str) -> usize {
    match name {
        "union2d" | "add2d" | "cut2d" | "intersect2d" => MAX_COPIES,
        "rect2d" | "slot2d" | "text2d" | "offset2d" | "mirror2d" | "move2d" | "scale2d" | "array2d" | "radial2d" => 2,
        _ => 1,
    }
}

fn describe(v: &Val) -> String {
    match v {
        Val::Num(n) => format!("number {n}"),
        Val::Bool(b) => format!("bool {b}"),
        Val::Str(s) => format!("string \"{s}\""),
        Val::BareAxis(s) => format!("name '{s}'"),
        Val::List(_) => "a list".into(),
        Val::Mesh(_) => "a mesh (a solid; sketches are flat: rect2d, circle2d, poly2d ...)".into(),
        Val::Lambda(_) => "a function".into(),
        Val::Sketch(_) => "a sketch".into(),
    }
}

/// The message for a 2D sketch used where a solid is expected.
pub(crate) fn not_a_mesh(ctx: &str) -> String {
    format!("{ctx}: expected a mesh, got a 2D sketch: make it a solid first with extrude2d(s, z0, z1), revolve(s), loft or sweep (topic sketch)")
}

/// True when `items` reads as one outline `[(x, y), ...]`.
fn is_outline(items: &[Val]) -> bool {
    matches!(items.first(), Some(Val::List(p)) if p.len() == 2 && matches!(p[0], Val::Num(_)))
}

/// A sketch from a value: a sketch, an outline `[(x, y), ...]` that must not cross itself, or a
/// list of those (their union).
pub(crate) fn sketch_of(v: &Val, ctx: &str) -> Result<Arc<Sketch>, String> {
    match v {
        Val::Sketch(s) => Ok(Arc::clone(s)),
        Val::List(items) if is_outline(items) => {
            let pts = v.as_vec2_list(ctx)?;
            Sketch::from_outline(&pts).map(Arc::new).map_err(|e| format!("{ctx}: {e}"))
        }
        Val::List(items) if !items.is_empty() => {
            if items.len() > MAX_COPIES {
                return Err(format!("{ctx}: a list of {} sketches exceeds the limit ({MAX_COPIES})", items.len()));
            }
            let parts = items.iter().map(|it| sketch_of(it, ctx).map(|s| (*s).clone())).collect::<Result<Vec<_>, _>>()?;
            Ok(Arc::new(Sketch::union_all(&parts)))
        }
        Val::List(_) => Err(format!("{ctx}: expected a sketch, got an empty list")),
        other => Err(format!("{ctx}: expected a 2D sketch or an outline [(x, y), ...], got {}", describe(other))),
    }
}

fn arg<'a>(pos: &'a [Val], kw: &'a HashMap<String, Val>, idx: usize, key: &str) -> Option<&'a Val> {
    kw.get(key).or_else(|| pos.get(idx))
}

fn num(pos: &[Val], kw: &HashMap<String, Val>, idx: usize, key: &str, def: Option<f64>, ctx: &str) -> Result<f64, String> {
    match arg(pos, kw, idx, key) {
        Some(v) => {
            let x = v.as_num(ctx)?;
            if x.is_finite() {
                Ok(x)
            } else {
                Err(format!("{ctx}: {key} must be a finite number (got {x})"))
            }
        }
        None => def.ok_or_else(|| format!("{ctx}: missing argument '{key}'")),
    }
}

/// A 2D point `(x, y)`.
fn pt2(v: &Val, key: &str, ctx: &str) -> Result<Pt, String> {
    match v {
        Val::List(xy) if xy.len() == 2 => Ok((xy[0].as_num(ctx)?, xy[1].as_num(ctx)?)),
        _ => Err(format!("{ctx}: {key}= is a 2D point (x, y)")),
    }
}

/// One 2D point or a list of them.
fn pts2(v: &Val, key: &str, ctx: &str) -> Result<Vec<Pt>, String> {
    match v {
        Val::List(xy) if xy.len() == 2 && matches!(xy[0], Val::Num(_)) => Ok(vec![pt2(v, key, ctx)?]),
        Val::List(items) if !items.is_empty() && items.len() <= MAX_COPIES => items.iter().map(|p| pt2(p, key, ctx)).collect(),
        Val::List(items) if items.len() > MAX_COPIES => {
            Err(format!("{ctx}: {key}= has {} points, more than the limit ({MAX_COPIES})", items.len()))
        }
        _ => Err(format!("{ctx}: {key}= is a 2D point (x, y) or a list of them")),
    }
}

fn at(kw: &HashMap<String, Val>, ctx: &str) -> Result<Pt, String> {
    kw.get("at").map(|v| pt2(v, "at", ctx)).transpose().map(|p| p.unwrap_or((0.0, 0.0)))
}

/// Points per full turn for arcs of radius `r` (follows `chord_tol` when it is set).
fn segs(scene: &mut Scene, op: &str, kw: &HashMap<String, Val>, r: f64, ctx: &str) -> Result<usize, String> {
    let n = whole_count(kw.get("segs").map(|v| v.as_num(ctx)).transpose()?.unwrap_or(DEFAULT_SEGS), ctx)?;
    Ok(circle_segs(scene, op, r.abs(), n, 4, 512))
}

/// A result that exists and stays within the point limit.
fn checked(sk: Sketch, op: &str, ctx: &str) -> Result<Val, String> {
    if sk.is_empty() {
        let why = match op {
            "cut2d" => "the cut covers the whole sketch",
            "intersect2d" => "the shapes do not overlap",
            "offset2d" => "the inward offset is deeper than half the sketch is wide",
            _ => "the sketch has no area",
        };
        return Err(format!("{ctx}: nothing is left: {why}"));
    }
    if sk.point_count() > sketch::MAX_POINTS {
        return Err(format!(
            "{ctx}: the sketch has {} points, more than the limit ({}); use fewer copies or lower segs",
            sk.point_count(),
            sketch::MAX_POINTS
        ));
    }
    Ok(Val::Sketch(Arc::new(sk)))
}

/// Warn about corners that `fillet2d` / `chamfer2d` / `fillet=` could not cut at full size.
fn report_corners(scene: &mut Scene, line: usize, what: &str, rep: round::CornerReport, seams_only: bool) {
    if rep.reduced > 0 {
        scene.push_warning(format!(
            "line {line}: {what}: {} corner(s) made smaller than asked (the sides next to them are too short)",
            rep.reduced
        ));
    }
    if rep.skipped > 0 {
        scene.push_warning(format!("line {line}: {what}: {} corner(s) left sharp (no room for the cut)", rep.skipped));
    }
    if seams_only && rep.done == 0 && rep.skipped == 0 {
        scene.push_warning(format!("line {line}: {what}: no corners where the two shapes meet, nothing rounded"));
    }
}

/// `name(...)` for a sketch maker, or the call form `op(s, ...)` of a sketch op.
pub(crate) fn eval_call(
    scene: &mut Scene,
    name: &str,
    mut pos: Vec<Val>,
    kw: HashMap<String, Val>,
    line: usize,
) -> Result<Val, String> {
    let ctx = format!("line {line}: {name}()");
    if is_op(name) {
        if pos.is_empty() {
            return Err(format!("{ctx}: needs the sketch first: {name}(s, ...) or s | {name}(...)"));
        }
        let first = pos.remove(0);
        return apply(scene, &first, name, pos, kw, line, &ctx);
    }
    check_allowed_kwargs(&kw, allowed_kwargs(name), &ctx)?;
    check_positional_count(pos.len(), Some(max_positional(name)), Some(allowed_kwargs(name)), &ctx)?;
    let (cx, cy) = at(&kw, &ctx)?;
    let made = match name {
        "rect2d" => {
            let w = num(&pos, &kw, 0, "w", None, &ctx)?;
            let h = num(&pos, &kw, 1, "h", Some(w), &ctx)?;
            let r = num(&pos, &kw, 9, "r", Some(0.0), &ctx)?;
            let n = if r > 0.0 { segs(scene, name, &kw, r, &ctx)? } else { 4 };
            sketch::rect(w, h, cx, cy, r, n)
        }
        "circle2d" => {
            let r = match kw.get("d") {
                Some(d) if kw.contains_key("r") || !pos.is_empty() => {
                    let _ = d;
                    return Err(format!("{ctx}: give r or d, not both"));
                }
                Some(d) => d.as_num(&ctx)? / 2.0,
                None => num(&pos, &kw, 0, "r", None, &ctx)?,
            };
            let n = segs(scene, name, &kw, r, &ctx)?;
            sketch::circle(r, cx, cy, n.max(3))
        }
        "slot2d" => {
            let len = num(&pos, &kw, 0, "len", None, &ctx)?;
            let w = num(&pos, &kw, 1, "w", None, &ctx)?;
            let angle = num(&pos, &kw, 9, "angle", Some(0.0), &ctx)?;
            let n = segs(scene, name, &kw, w / 2.0, &ctx)?;
            sketch::slot(len, w, 0.0, 0.0, n).map(|s| s.rotated(angle, 0.0, 0.0).translated(cx, cy))
        }
        "poly2d" => {
            let v = kw
                .get("points")
                .or_else(|| kw.get("pts"))
                .or_else(|| pos.first())
                .ok_or_else(|| format!("{ctx}: missing points [(x, y), ...]"))?;
            let fill = kw.get("fill").map(|f| fill_rule(f, &ctx)).transpose()?;
            return poly(v, fill, &ctx);
        }
        "text2d" => {
            let text = arg(&pos, &kw, 0, "text").ok_or_else(|| format!("{ctx}: missing text"))?;
            let Val::Str(text) = text else {
                return Err(format!("{ctx}: text is a string, got {}", describe(text)));
            };
            let mpu = scene.unit.meters_per_unit();
            let height = num(&pos, &kw, 1, "height", Some(if mpu < 0.05 { 0.010 / mpu } else { 0.5 }), &ctx)?;
            if height <= 0.0 {
                return Err(format!("{ctx}: height must be > 0 (got {height})"));
            }
            let tol = num(&pos, &kw, 9, "tol", Some(2e-5 / mpu), &ctx)?;
            let rings = match kw.get("font") {
                Some(Val::Str(path)) => {
                    let bytes = scene.load_asset_bytes(path).map_err(|e| format!("{ctx}: {e}"))?;
                    let index = whole_count(num(&pos, &kw, 9, "index", Some(0.0), &ctx)?, &ctx)?;
                    codesculpt_core::ttf::text_rings(&bytes, index, text, height, tol)
                }
                Some(other) => return Err(format!("{ctx}: font= is a .ttf path, got {}", describe(other))),
                None => codesculpt_core::ttf::builtin_text_rings(text, height, tol),
            }
            .map_err(|e| format!("{ctx}: {e}"))?;
            Ok(Sketch::from_rings(&rings, Fill::NonZero).translated(cx, cy))
        }
        _ => return Err(format!("{ctx}: unknown sketch call")),
    }
    .map_err(|e| format!("{ctx}: {e}"))?;
    checked(made, name, &ctx)
}

fn fill_rule(v: &Val, ctx: &str) -> Result<Fill, String> {
    let s = match v {
        Val::Str(s) | Val::BareAxis(s) => s.to_ascii_lowercase(),
        other => return Err(format!("{ctx}: fill= is \"nonzero\" or \"evenodd\", got {}", describe(other))),
    };
    match s.replace(['-', '_'], "").as_str() {
        "nonzero" => Ok(Fill::NonZero),
        "evenodd" => Ok(Fill::EvenOdd),
        _ => Err(format!("{ctx}: fill= is \"nonzero\" or \"evenodd\", got \"{s}\"")),
    }
}

/// `poly2d(points, fill=)`: one outline (must not cross itself unless `fill=` says how to fill
/// it) or a list of rings (nested rings make holes: even-odd unless `fill=` says otherwise).
fn poly(v: &Val, fill: Option<Fill>, ctx: &str) -> Result<Val, String> {
    let Val::List(items) = v else {
        return Err(format!("{ctx}: points is a list [(x, y), ...] or a list of rings, got {}", describe(v)));
    };
    let rings: Vec<Vec<Pt>> = if is_outline(items) {
        vec![v.as_vec2_list(ctx)?]
    } else {
        items.iter().map(|r| r.as_vec2_list(ctx)).collect::<Result<_, _>>()?
    };
    if rings.iter().flatten().any(|p| !(p.0.is_finite() && p.1.is_finite())) {
        return Err(format!("{ctx}: a point is not a finite number"));
    }
    let sk = match (fill, rings.len()) {
        (None, 1) => Sketch::from_outline(&rings[0]).map_err(|e| format!("{ctx}: {e}"))?,
        (rule, _) => Sketch::from_rings(&rings, rule.unwrap_or(Fill::EvenOdd)),
    };
    if sk.is_empty() {
        return Err(format!("{ctx}: the points enclose no area"));
    }
    checked(sk, "poly2d", ctx)
}

/// `cur | op(...)` for a sketch op; `cur` is a sketch, an outline or a list of them.
pub(crate) fn eval_pipe(
    scene: &mut Scene,
    cur: &Val,
    op: &str,
    pos: Vec<Val>,
    kw: HashMap<String, Val>,
    line: usize,
) -> Result<Val, String> {
    let ctx = format!("line {line}: | {op}()");
    apply(scene, cur, op, pos, kw, line, &ctx)
}

fn apply(
    scene: &mut Scene,
    cur: &Val,
    op: &str,
    pos: Vec<Val>,
    kw: HashMap<String, Val>,
    line: usize,
    ctx: &str,
) -> Result<Val, String> {
    check_allowed_kwargs(&kw, allowed_kwargs(op), ctx)?;
    check_positional_count(pos.len(), Some(max_positional(op)), Some(allowed_kwargs(op)), ctx)?;
    let base = sketch_of(cur, ctx)?;
    let out = match op {
        "union2d" | "add2d" | "cut2d" | "intersect2d" => {
            let mut operands: Vec<&Val> = pos.iter().collect();
            operands.extend(kw.get("other"));
            if operands.is_empty() {
                if matches!(op, "union2d" | "add2d") {
                    // `[a, b] | union2d()`: the list's own union
                    return checked((*base).clone(), op, ctx);
                }
                return Err(format!("{ctx}: missing the other sketch: s | {op}(b)"));
            }
            let parts = operands.iter().map(|v| sketch_of(v, ctx).map(|s| (*s).clone())).collect::<Result<Vec<_>, _>>()?;
            let mut tool = if parts.len() == 1 { parts.into_iter().next().unwrap_or_default() } else { Sketch::union_all(&parts) };
            if let Some(v) = kw.get("at") {
                let copies: Vec<Sketch> = pts2(v, "at", ctx)?.into_iter().map(|(x, y)| tool.translated(x, y)).collect();
                tool = Sketch::union_all(&copies);
            }
            let kind = match op {
                "cut2d" => BoolOp2::Difference,
                "intersect2d" => BoolOp2::Intersection,
                _ => BoolOp2::Union,
            };
            let res = base.boolean(&tool, kind);
            if res.is_empty() {
                return checked(res, op, ctx);
            }
            let fillet = kw.get("fillet").map(|v| v.as_num(ctx)).transpose()?;
            let chamfer = kw.get("chamfer").map(|v| v.as_num(ctx)).transpose()?;
            match (fillet, chamfer) {
                (Some(_), Some(_)) => return Err(format!("{ctx}: give fillet= or chamfer=, not both")),
                (Some(r), None) if r > 0.0 => {
                    let n = segs(scene, op, &kw, r, ctx)?;
                    let (s, rep) = round::fillet(&res, r, true, n);
                    report_corners(scene, line, &format!("{op}(fillet={r})"), rep, true);
                    s
                }
                (None, Some(d)) if d > 0.0 => {
                    let (s, rep) = round::chamfer(&res, d, true);
                    report_corners(scene, line, &format!("{op}(chamfer={d})"), rep, true);
                    s
                }
                (Some(v), None) | (None, Some(v)) if v < 0.0 => return Err(format!("{ctx}: fillet= and chamfer= must be >= 0 (got {v})")),
                _ => res,
            }
        }
        "offset2d" => {
            let d = num(&pos, &kw, 0, "d", None, ctx)?;
            let rounded = arg(&pos, &kw, 1, "round").map(|v| v.as_bool(ctx)).transpose()?.unwrap_or(true);
            let n = segs(scene, op, &kw, d, ctx)?;
            round::offset(&base, d, rounded, n)
        }
        "fillet2d" => {
            let r = num(&pos, &kw, 0, "r", None, ctx)?;
            if r <= 0.0 {
                return Err(format!("{ctx}: r must be > 0 (got {r})"));
            }
            let n = segs(scene, op, &kw, r, ctx)?;
            let (s, rep) = round::fillet(&base, r, false, n);
            report_corners(scene, line, &format!("fillet2d({r})"), rep, false);
            s
        }
        "chamfer2d" => {
            let d = num(&pos, &kw, 0, "d", None, ctx)?;
            if d <= 0.0 {
                return Err(format!("{ctx}: d must be > 0 (got {d})"));
            }
            let (s, rep) = round::chamfer(&base, d, false);
            report_corners(scene, line, &format!("chamfer2d({d})"), rep, false);
            s
        }
        "mirror2d" => {
            let axis = match arg(&pos, &kw, 0, "axis") {
                Some(Val::Str(s) | Val::BareAxis(s)) => s.to_ascii_lowercase(),
                Some(other) => return Err(format!("{ctx}: axis is x or y, got {} (quote it if a variable has that name)", describe(other))),
                None => return Err(format!("{ctx}: missing axis: mirror2d(x) flips x, mirror2d(y) flips y")),
            };
            let keep = arg(&pos, &kw, 1, "union").map(|v| v.as_bool(ctx)).transpose()?.unwrap_or(true);
            let flipped = match axis.as_str() {
                "x" => base.scaled(-1.0, 1.0),
                "y" => base.scaled(1.0, -1.0),
                _ => return Err(format!("{ctx}: axis is x or y, got '{axis}'")),
            };
            if keep {
                base.boolean(&flipped, BoolOp2::Union)
            } else {
                flipped
            }
        }
        "move2d" => {
            let (dx, dy) = match pos.first() {
                Some(v @ Val::List(_)) if pos.len() == 1 && !kw.contains_key("x") => pt2(v, "x", ctx)?,
                _ => (num(&pos, &kw, 0, "x", Some(0.0), ctx)?, num(&pos, &kw, 1, "y", Some(0.0), ctx)?),
            };
            base.translated(dx, dy)
        }
        "rot2d" => {
            let deg = num(&pos, &kw, 0, "deg", None, ctx)?;
            let (cx, cy) = at(&kw, ctx)?;
            base.rotated(deg, cx, cy)
        }
        "scale2d" => {
            let sx = num(&pos, &kw, 0, "sx", None, ctx)?;
            let sy = num(&pos, &kw, 1, "sy", Some(sx), ctx)?;
            if sx == 0.0 || sy == 0.0 {
                return Err(format!("{ctx}: scale factors must not be 0 (got {sx}, {sy})"));
            }
            base.scaled(sx, sy)
        }
        "array2d" => {
            let n = count(&pos, &kw, ctx)?;
            let (dx, dy) = arg(&pos, &kw, 1, "step")
                .ok_or_else(|| format!("{ctx}: missing step (dx, dy)"))
                .and_then(|v| pt2(v, "step", ctx))?;
            let copies: Vec<Sketch> = (0..n).map(|i| base.translated(dx * i as f64, dy * i as f64)).collect();
            Sketch::union_all(&copies)
        }
        "radial2d" => {
            let n = count(&pos, &kw, ctx)?;
            let r = num(&pos, &kw, 1, "r", Some(0.0), ctx)?;
            let (cx, cy) = at(&kw, ctx)?;
            let first = base.translated(cx + r, cy);
            let copies: Vec<Sketch> = (0..n).map(|i| first.rotated(360.0 * i as f64 / n as f64, cx, cy)).collect();
            Sketch::union_all(&copies)
        }
        _ => return Err(format!("{ctx}: unknown sketch op")),
    };
    checked(out, op, ctx)
}

fn count(pos: &[Val], kw: &HashMap<String, Val>, ctx: &str) -> Result<usize, String> {
    let n = whole_count(num(pos, kw, 0, "n", None, ctx)?, ctx)?;
    if n == 0 || n > MAX_COPIES {
        return Err(format!("{ctx}: n must be 1 to {MAX_COPIES} (got {n})"));
    }
    Ok(n)
}

/// True when `extrude2d` / `revolve` / `loft` / `sweep` is given a sketch, so [`solid`] makes it.
pub(crate) fn takes_sketch(name: &str, pos: &[Val], kw: &HashMap<String, Val>) -> bool {
    let first = |keys: &[&str]| keys.iter().find_map(|k| kw.get(*k)).or_else(|| pos.first());
    match name {
        "extrude2d" => matches!(first(&["points", "pts"]), Some(Val::Sketch(_))),
        "revolve" => matches!(first(&["profile", "points", "pts"]), Some(Val::Sketch(_))),
        "sweep" => matches!(first(&["profile"]), Some(Val::Sketch(_))),
        "loft" => match first(&["sections", "profiles"]) {
            Some(Val::List(secs)) => secs.iter().any(|s| matches!(s, Val::List(p) if p.len() == 2 && matches!(p[1], Val::Sketch(_)))),
            _ => false,
        },
        _ => false,
    }
}

/// The solid `extrude2d`, `revolve`, `loft` or `sweep` makes from a sketch (holes kept).
pub(crate) fn solid(
    scene: &mut Scene,
    name: &str,
    pos: &[Val],
    kw: &HashMap<String, Val>,
    op_id: u32,
    ctx: &str,
) -> Result<PolyMesh, String> {
    let first = |keys: &[&str]| keys.iter().find_map(|k| kw.get(*k)).or_else(|| pos.first());
    let profile = || -> Result<Arc<Sketch>, String> {
        let v = first(&["profile", "points", "pts"]).ok_or_else(|| format!("{ctx}: missing sketch"))?;
        sketch_of(v, ctx)
    };
    match name {
        "extrude2d" => {
            let mut sk = profile()?;
            if let Some(h) = kw.get("holes") {
                let holes = sketch_of(h, ctx)?;
                sk = Arc::new(sk.boolean(&holes, BoolOp2::Difference));
            }
            let z0 = num(pos, kw, 1, "z0", Some(0.0), ctx)?;
            let z1 = num(pos, kw, 2, "z1", Some(1.0), ctx)?;
            solid::extrude(&sk, z0, z1, op_id).map_err(|e| format!("{ctx}: {e}; topic sketch"))
        }
        "revolve" => {
            let sk = profile()?;
            let n = whole_count(
                kw.get("segs").or_else(|| kw.get("segments")).or_else(|| pos.get(1)).map(|v| v.as_num(ctx)).transpose()?.unwrap_or(32.0),
                ctx,
            )?;
            let r_max = sk.bbox()[2].max(0.0);
            let n = circle_segs(scene, "revolve", r_max, n, 3, 128);
            solid::revolve(&sk, n, op_id).map_err(|e| format!("{ctx}: {e}; topic sketch"))
        }
        "sweep" => {
            let sk = profile()?;
            let path = kw
                .get("path")
                .or_else(|| pos.get(1))
                .ok_or_else(|| format!("{ctx}: missing 3D path"))?
                .as_vec3_list(ctx)?;
            let closed = kw.get("closed").map(|v| v.as_bool(ctx)).transpose()?.unwrap_or(false);
            let scale_end = kw.get("scale_end").or_else(|| kw.get("taper")).map(|v| v.as_num(ctx)).transpose()?.unwrap_or(1.0);
            let twist = kw.get("twist").or_else(|| kw.get("twist_deg")).map(|v| v.as_num(ctx)).transpose()?.unwrap_or(0.0);
            let path: Vec<Vec3> = path;
            solid::sweep(&sk, &path, closed, scale_end, twist, op_id).map_err(|e| format!("{ctx}: {e}; topic sketch"))
        }
        "loft" => {
            let Some(Val::List(secs)) = first(&["sections", "profiles"]) else {
                return Err(format!("{ctx}: sections must be a list [(z, sketch), ...]"));
            };
            if kw.keys().any(|k| matches!(k.as_str(), "thickness" | "t" | "wall")) {
                return Err(format!("{ctx}: t= (a hollow loft) takes point outlines, not sketches; offset2d the sketch and cut2d it for a wall"));
            }
            let mut sections = Vec::with_capacity(secs.len());
            for s in secs {
                match s {
                    Val::List(p) if p.len() == 2 => sections.push((p[0].as_num(ctx)?, (*sketch_of(&p[1], ctx)?).clone())),
                    _ => return Err(format!("{ctx}: each loft section is (z, sketch) or (z, [(x, y), ...])")),
                }
            }
            solid::loft(&sections, op_id).map_err(|e| format!("{ctx}: {e}; topic sketch"))
        }
        _ => Err(format!("{ctx}: does not take a sketch")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_sketch_name_is_a_builtin_with_a_usage_line() {
        for name in super::MAKERS.iter().chain(super::OPS) {
            assert!(crate::pipeline::is_builtin_name(name), "{name} missing from CALL_NAMES");
            let usage = crate::op_usage_hint(name).unwrap_or_else(|| panic!("{name} has no usage line"));
            assert!(usage.ends_with("topic sketch"), "{name}: {usage}");
        }
        for name in super::OPS {
            assert!(crate::pipeline::is_builtin_name(name), "{name} missing from PIPE_OP_NAMES");
        }
    }
}
