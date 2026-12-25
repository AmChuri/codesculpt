//! `expect(part, key=value, ...)`: requirements written into the script, measured in the same run.
//!
//! An agent states what the part must be (`size=`, `fits=`, `min_wall=`, `holes=`, `printable=` ...)
//! and the run reports `EXPECT: 5/5 ok`, or one `EXPECT FAIL line N: ...` line per failed check with
//! the measured value, the wanted value and how to fix it. The check runs where the line stands, on
//! the parts as they are at that point: put expects at the end to check the final parts, or right
//! after an assembly step to check a fit before the parts are laid out for printing.
//!
//! Measuring reuses the scene's per-part caches (invariants, wall thickness, features), and a script
//! without `expect()` never reaches this module.

use crate::pipeline::Val;
use codesculpt_core::features::{extract_features, wall_thickness_only, MeshFeatures};
use codesculpt_core::{MeshInvariants, PolyMesh, Scene, WallThicknessReport};
use std::cell::OnceCell;
use std::collections::HashMap;
use std::sync::Arc;

/// The print checker `printable=` calls: `(scene, "a1/petg") -> (ok, "PRINT a1/petg: ...")`.
/// codesculpt-print provides it; the CLI and the MCP server pass it in through `EvalOptions`.
pub type PrintCheck = fn(&Scene, &str) -> Result<(bool, String), String>;

/// Every key `expect()` accepts (checks and the modifiers `tol`, `clearance`, `axis`, `density`).
pub const EXPECT_KEYS: &[&str] = &[
    "size", "min_size", "max_size", "tol", "fits", "clearance", "axis", "touches", "no_overlap", "min_wall", "volume",
    "mass", "density", "watertight", "bodies", "on_bed", "centered", "holes", "hole", "printable",
];

/// Default length tolerance: 0.1 mm.
const TOL_MM: f64 = 0.1;
/// Default tolerance of a clearance given as one number or a fit name: 0.05 mm.
const CLEARANCE_TOL_MM: f64 = 0.05;
/// `fits=` without `clearance=`: anything from fit("press") to fit("loose").
const FIT_RANGE_MM: (f64, f64) = (0.10, 0.40);
/// Parts closer than this touch (the print check's limit for fusing).
const TOUCH_MM: f64 = 0.05;
/// PLA, g/cm^3.
const DEFAULT_DENSITY: f64 = 1.24;
/// Levels sampled across the shared height of `fits=` parts.
const FIT_LEVELS: usize = 9;

/// One measured requirement.
#[derive(Debug, Clone, PartialEq)]
pub struct ExpectCheck {
    /// Script line of the `expect()`.
    pub line: usize,
    /// The part as named in the script (`plate` for a whole-plate `printable=`).
    pub part: String,
    /// The key that was checked (`size`, `fits`, `holes` ...).
    pub check: &'static str,
    pub ok: bool,
    /// Not measured here (`printable=` without a print checker); counts neither way.
    pub skipped: bool,
    /// Measured value, and for a failure the wanted value and the fix.
    pub text: String,
}

/// All `expect()` results of one run, in script order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExpectReport {
    pub checks: Vec<ExpectCheck>,
}

impl ExpectReport {
    pub fn is_empty(&self) -> bool {
        self.checks.is_empty()
    }
    /// Checks that were measured (skipped ones left out).
    pub fn total(&self) -> usize {
        self.checks.iter().filter(|c| !c.skipped).count()
    }
    pub fn passed(&self) -> usize {
        self.checks.iter().filter(|c| c.ok && !c.skipped).count()
    }
    pub fn failed(&self) -> usize {
        self.total() - self.passed()
    }
    pub fn all_ok(&self) -> bool {
        self.failed() == 0
    }

    /// `EXPECT: 5/5 ok`, then one line per failed or skipped check.
    pub fn lines(&self) -> Vec<String> {
        let skipped = self.checks.iter().filter(|c| c.skipped).count();
        let mut head = format!("EXPECT: {}/{} ok", self.passed(), self.total());
        if skipped > 0 {
            head.push_str(&format!(", {skipped} skipped"));
        }
        let mut out = vec![head];
        for c in &self.checks {
            if c.skipped {
                out.push(format!("EXPECT SKIP line {}: {}", c.line, c.text));
            } else if !c.ok {
                out.push(format!("EXPECT FAIL line {}: {}", c.line, c.text));
            }
        }
        out
    }

    pub fn text(&self) -> String {
        self.lines().join("\n")
    }

    /// Error text when a failed check fails the run (`--strict-expect`, MCP `strict_expect`).
    pub fn strict_error(&self) -> String {
        let mut lines = self.lines();
        lines[0] = format!(
            "expect: {} of {} checks failed (strict: script rolled back)",
            self.failed(),
            self.total()
        );
        lines.join("\n")
    }
}

/// Wanted value: a number with a tolerance, or a range.
#[derive(Debug, Clone, Copy)]
enum Want {
    About(f64, f64),
    Range(f64, f64),
}

impl Want {
    fn lo(self) -> f64 {
        match self {
            Want::About(v, t) => v - t,
            Want::Range(lo, _) => lo,
        }
    }
    fn hi(self) -> f64 {
        match self {
            Want::About(v, t) => v + t,
            Want::Range(_, hi) => hi,
        }
    }
    /// The value to aim for when fixing.
    fn target(self) -> f64 {
        match self {
            Want::About(v, _) => v,
            Want::Range(lo, hi) if hi.is_finite() => (lo + hi) / 2.0,
            Want::Range(lo, _) => lo,
        }
    }
    fn contains(self, v: f64) -> bool {
        // a hair of slack, so 0.15 - 0.05 is not refused for rounding
        let eps = 1e-9 * (1.0 + v.abs());
        v >= self.lo() - eps && v <= self.hi() + eps
    }
    fn describe(self, dec: usize) -> String {
        match self {
            Want::About(v, 0.0) => fmt(v, dec),
            Want::About(v, t) => format!("{}±{}", fmt(v, dec), fmt(t, dec)),
            Want::Range(lo, hi) if hi.is_infinite() => format!(">= {}", fmt(lo, dec)),
            Want::Range(lo, hi) => format!("{}..{}", fmt(lo, dec), fmt(hi, dec)),
        }
    }
}

/// `v` with `dec` decimals, trailing zeros dropped (`0.250` -> `0.25`, `80.00` -> `80`).
fn fmt(v: f64, dec: usize) -> String {
    let s = format!("{v:.dec$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s == "-0" { "0".to_string() } else { s }
}

/// Decimals that resolve `tol`: 2 for 0.1, 3 for 0.05, 5 for 0.0001 (a metre scene).
fn decimals(tol: f64) -> usize {
    if !(tol > 0.0 && tol.is_finite()) {
        return 3;
    }
    ((-tol.log10()).floor() as i64 + 1).clamp(0, 9) as usize
}

/// `v` with four significant digits (volumes, masses).
fn sig4(v: f64) -> String {
    if v == 0.0 || !v.is_finite() {
        return fmt(v, 0);
    }
    let mag = v.abs().log10().floor() as i64;
    fmt(v, (3 - mag).clamp(0, 9) as usize)
}

/// A part `expect()` measures. The scene's cached results are used when the mesh is that part.
struct Part<'a> {
    scene: &'a Scene,
    mesh: &'a PolyMesh,
    label: String,
    cached: Option<&'a str>,
    inv: OnceCell<MeshInvariants>,
    feats: OnceCell<MeshFeatures>,
}

impl<'a> Part<'a> {
    fn new(scene: &'a Scene, mesh: &'a Arc<PolyMesh>, name: Option<&'a str>) -> Self {
        let cached = name.filter(|n| scene.get_part(n).is_ok_and(|m| Arc::ptr_eq(m, mesh)));
        Self {
            scene,
            mesh,
            label: name.unwrap_or("part").to_string(),
            cached,
            inv: OnceCell::new(),
            feats: OnceCell::new(),
        }
    }
    fn inv(&self) -> &MeshInvariants {
        if let Some(inv) = self.cached.and_then(|n| self.scene.get_invariants(n).ok()) {
            return inv;
        }
        self.inv.get_or_init(|| MeshInvariants::compute(self.mesh))
    }
    fn wall(&self) -> Option<WallThicknessReport> {
        if let Some(w) = self.cached.and_then(|n| self.scene.part_wall_thickness(n).ok()) {
            return w.cloned();
        }
        match self.feats.get() {
            Some(f) => f.wall_thickness.clone(),
            None => wall_thickness_only(self.mesh),
        }
    }
    fn features(&self) -> &MeshFeatures {
        if let Some((_, f)) = self.cached.and_then(|n| self.scene.features(Some(n)).ok()) {
            return f;
        }
        self.feats.get_or_init(|| extract_features(self.mesh))
    }
    fn sealed_cavities(&self) -> usize {
        if self.inv().components < 2 {
            return 0;
        }
        match self.cached.and_then(|n| self.scene.part_sealed_cavities(n).ok()) {
            Some(n) => n,
            None => codesculpt_core::boolean::count_sealed_cavities(self.mesh),
        }
    }
}

/// A part and the variable name it was passed as.
type PartRef<'a> = (&'a Arc<PolyMesh>, Option<&'a str>);

/// Inputs of one `expect(...)` call.
pub(crate) struct ExpectCall<'a> {
    pub part: Option<PartRef<'a>>,
    pub kw: &'a HashMap<String, Val>,
    pub kw_names: &'a HashMap<String, String>,
    pub line: usize,
    pub print_check: Option<PrintCheck>,
}

fn num(v: &Val, key: &str, ctx: &str) -> Result<f64, String> {
    match v {
        Val::Num(n) if n.is_finite() => Ok(*n),
        _ => Err(format!("{ctx}: {key}= expects a number")),
    }
}

fn positive(v: &Val, key: &str, ctx: &str) -> Result<f64, String> {
    let n = num(v, key, ctx)?;
    if n > 0.0 {
        Ok(n)
    } else {
        Err(format!("{ctx}: {key}= must be > 0 (got {n})"))
    }
}

fn boolean(v: &Val, key: &str, ctx: &str) -> Result<bool, String> {
    match v {
        Val::Bool(b) => Ok(*b),
        _ => Err(format!("{ctx}: {key}= expects true or false")),
    }
}

/// A number (with `tol`) or a `(lo, hi)` range.
fn want(v: &Val, tol: f64, key: &str, ctx: &str) -> Result<Want, String> {
    match v {
        Val::Num(n) if n.is_finite() => Ok(Want::About(*n, tol)),
        Val::List(xs) if xs.len() == 2 => {
            let lo = num(&xs[0], key, ctx)?;
            let hi = num(&xs[1], key, ctx)?;
            if lo > hi {
                return Err(format!("{ctx}: {key}=({lo}, {hi}): the low end is above the high end"));
            }
            Ok(Want::Range(lo, hi))
        }
        _ => Err(format!("{ctx}: {key}= expects a number or a (low, high) range")),
    }
}

fn whole(v: &Val, key: &str, ctx: &str) -> Result<Want, String> {
    let w = want(v, 0.0, key, ctx)?;
    let ok = |x: f64| x >= 0.0 && x.fract() == 0.0;
    if ok(w.lo()) && ok(w.hi()) {
        Ok(w)
    } else {
        Err(format!("{ctx}: {key}= expects a whole number or a (low, high) range of them"))
    }
}

fn vec3(v: &Val, key: &str, ctx: &str) -> Result<[f64; 3], String> {
    match v {
        Val::List(xs) if xs.len() == 3 => Ok([num(&xs[0], key, ctx)?, num(&xs[1], key, ctx)?, num(&xs[2], key, ctx)?]),
        _ => Err(format!("{ctx}: {key}= expects (x, y, z)")),
    }
}

fn other_part<'a>(call: &ExpectCall<'a>, key: &str, ctx: &str) -> Result<Option<PartRef<'a>>, String> {
    match call.kw.get(key) {
        None => Ok(None),
        Some(Val::Mesh(m)) => Ok(Some((m, call.kw_names.get(key).map(String::as_str)))),
        Some(_) => Err(format!("{ctx}: {key}= expects a part (e.g. {key}=box)")),
    }
}

/// Run every check of one `expect()` call. A malformed call is an error; a failed check is not.
pub(crate) fn eval_expect(scene: &Scene, call: &ExpectCall<'_>) -> Result<Vec<ExpectCheck>, String> {
    let ctx = format!("line {}: expect()", call.line);
    let kw = call.kw;
    let mm = 1e-3 / scene.unit.meters_per_unit(); // one millimetre in model units
    let tol = kw.get("tol").map(|v| positive(v, "tol", &ctx)).transpose()?;
    let len_tol = tol.unwrap_or(TOL_MM * mm);
    let dec = decimals(len_tol);
    for (modifier, needs, example) in [
        ("clearance", "fits", "expect(lid, fits=box, clearance=0.25)"),
        ("axis", "fits", "expect(pin, fits=block, axis=x)"),
        ("density", "mass", "expect(part, mass=12, density=1.24)"),
    ] {
        if kw.contains_key(modifier) && !kw.contains_key(needs) {
            return Err(format!("{ctx}: {modifier}= goes with {needs}= (e.g. {example})"));
        }
    }
    let checks_given = EXPECT_KEYS
        .iter()
        .filter(|k| !matches!(**k, "tol" | "clearance" | "axis" | "density"))
        .any(|k| kw.contains_key(*k));
    if !checks_given {
        return Err(format!(
            "{ctx}: needs a check, e.g. expect(lid, fits=box, clearance=\"slip\") or expect(part, size=(80, 60, 40)); keys: {}",
            EXPECT_KEYS.join(", ")
        ));
    }
    let part_owned = call.part.map(|(m, n)| Part::new(scene, m, n));
    let needs_part = |key: &str| -> Result<&Part<'_>, String> {
        part_owned.as_ref().ok_or_else(|| format!("{ctx}: {key}= needs a part first: expect(part, {key}=...)"))
    };
    let mut out = Vec::new();
    let mut push = |part: &str, check: &'static str, ok: bool, text: String| {
        out.push(ExpectCheck { line: call.line, part: part.to_string(), check, ok, skipped: false, text });
    };

    for key in ["size", "min_size", "max_size"] {
        let Some(v) = kw.get(key) else { continue };
        let p = needs_part(key)?;
        let w = vec3(v, key, &ctx)?;
        let s = p.inv().size;
        let mut bad = Vec::new();
        for (k, axis) in ["x", "y", "z"].iter().enumerate() {
            let d = s[k] - w[k];
            let wrong = match key {
                "size" => d.abs() > len_tol + 1e-9 * (1.0 + w[k].abs()),
                "min_size" => d < -1e-9 * (1.0 + w[k].abs()),
                _ => d > 1e-9 * (1.0 + w[k].abs()),
            };
            if wrong {
                bad.push(format!("{axis} {} {}", fmt(d.abs(), dec), if d > 0.0 { "over" } else { "under" }));
            }
        }
        let got = format!("{} x {} x {}", fmt(s[0], dec), fmt(s[1], dec), fmt(s[2], dec));
        let wanted = format!("{} x {} x {}", fmt(w[0], dec), fmt(w[1], dec), fmt(w[2], dec));
        let label = key.replace('_', " ");
        let text = if bad.is_empty() {
            format!("{} {label} {got}", p.label)
        } else {
            let want_txt = match key {
                "size" => format!("{wanted} ±{}", fmt(len_tol, dec)),
                "min_size" => format!("at least {wanted}"),
                _ => format!("at most {wanted}"),
            };
            format!("{} size {got}, want {want_txt}: {}", p.label, bad.join(", "))
        };
        push(&p.label, static_key(key), bad.is_empty(), text);
    }

    if let Some(v) = kw.get("fits") {
        let p = needs_part("fits")?;
        let Val::Mesh(other) = v else {
            return Err(format!("{ctx}: fits= expects a part (e.g. expect(lid, fits=box))"));
        };
        let other_name = call.kw_names.get("fits").map(String::as_str).unwrap_or("other");
        let ctol = tol.unwrap_or(CLEARANCE_TOL_MM * mm);
        let (wanted, fit_name) = match kw.get("clearance") {
            None => (Want::Range(FIT_RANGE_MM.0 * mm, FIT_RANGE_MM.1 * mm), None),
            Some(Val::Str(k)) => {
                let c = codesculpt_core::maker::fit(k).map_err(|e| format!("{ctx}: clearance=: {e}"))?;
                (Want::About(c * mm, ctol), Some(k.to_ascii_lowercase()))
            }
            Some(c) => (want(c, ctol, "clearance", &ctx)?, None),
        };
        let axis = match kw.get("axis") {
            None => 2,
            Some(Val::Str(s) | Val::BareAxis(s)) => match s.to_ascii_lowercase().as_str() {
                "x" => 0,
                "y" => 1,
                "z" => 2,
                _ => return Err(format!("{ctx}: axis= expects x, y or z")),
            },
            Some(_) => return Err(format!("{ctx}: axis= expects x, y or z")),
        };
        let cdec = decimals(ctol);
        let (ok, text) = check_fit(p, other, other_name, axis, wanted, fit_name.as_deref(), cdec);
        push(&p.label, "fits", ok, text);
    }

    for key in ["touches", "no_overlap"] {
        let Some((other, other_name)) = other_part(call, key, &ctx)? else { continue };
        let p = needs_part(key)?;
        let other_name = other_name.unwrap_or("other");
        let rep = codesculpt_core::spatial::clearance(p.mesh, other);
        let (ok, text) = if key == "touches" {
            let touching = rep.intersecting || rep.flush_contact || rep.min_distance <= TOUCH_MM * mm;
            if touching {
                (true, format!("{} touches {other_name}", p.label))
            } else {
                let d: Vec<String> = (0..3).map(|k| fmt(rep.closest_b[k] - rep.closest_a[k], dec)).collect();
                (
                    false,
                    format!(
                        "{} does not touch {other_name}: gap {}; move {} by ({}, {}, {})",
                        p.label,
                        fmt(rep.min_distance, dec),
                        p.label,
                        d[0],
                        d[1],
                        d[2]
                    ),
                )
            }
        } else if rep.intersecting {
            let (a, b) = (p.mesh.aabb(), other.aabb());
            let (amin, amax, bmin, bmax) = (a.min.to_array(), a.max.to_array(), b.min.to_array(), b.max.to_array());
            let (k, ov) = (0..3)
                .map(|k| (k, amax[k].min(bmax[k]) - amin[k].max(bmin[k])))
                .min_by(|x, y| x.1.total_cmp(&y.1))
                .unwrap_or((2, 0.0));
            let dir = if amin[k] + amax[k] >= bmin[k] + bmax[k] { 1.0 } else { -1.0 };
            let mut mv = [0.0; 3];
            mv[k] = dir * ov.max(0.0);
            (
                false,
                format!(
                    "{} overlaps {other_name}; separate them, e.g. move {} by ({}, {}, {}) (the smallest box overlap)",
                    p.label,
                    p.label,
                    fmt(mv[0], dec),
                    fmt(mv[1], dec),
                    fmt(mv[2], dec)
                ),
            )
        } else {
            (true, format!("{} does not overlap {other_name}", p.label))
        };
        push(&p.label, static_key(key), ok, text);
    }

    if let Some(v) = kw.get("min_wall") {
        let p = needs_part("min_wall")?;
        let want_t = positive(v, "min_wall", &ctx)?;
        let (ok, text) = match p.wall().filter(|w| w.p01.is_finite() && w.samples > 0) {
            Some(w) if w.p01 + 1e-9 >= want_t => (true, format!("{} wall {} (thinnest 1%)", p.label, fmt(w.p01, dec))),
            Some(w) => (
                false,
                format!(
                    "{} wall {} (thinnest 1%, median {}), want >= {}; thicken it by {}",
                    p.label,
                    fmt(w.p01, dec),
                    fmt(w.median, dec),
                    fmt(want_t, dec),
                    fmt(want_t - w.p01, dec)
                ),
            ),
            None if !p.inv().is_valid_solid() => {
                (false, format!("{} wall not measured: not a closed solid (fix it first)", p.label))
            }
            None => (false, format!("{} wall not measured: no opposite walls found", p.label)),
        };
        push(&p.label, "min_wall", ok, text);
    }

    if let Some(v) = kw.get("volume") {
        let p = needs_part("volume")?;
        let w = match v {
            Val::Num(n) => Want::About(*n, n.abs() * 0.01),
            other => want(other, 0.0, "volume", &ctx)?,
        };
        let vol = p.inv().volume;
        let ok = w.contains(vol);
        let mut text = format!("{} volume {}", p.label, sig4(vol));
        if !ok {
            text.push_str(&format!(", want {}", describe_sig(w)));
        }
        push(&p.label, "volume", ok, text);
    }

    if let Some(v) = kw.get("mass") {
        let p = needs_part("mass")?;
        let density = kw.get("density").map(|d| positive(d, "density", &ctx)).transpose()?.unwrap_or(DEFAULT_DENSITY);
        let w = match v {
            Val::Num(n) => Want::About(*n, n.abs() * 0.01),
            other => want(other, 0.0, "mass", &ctx)?,
        };
        let cm3 = p.inv().volume * (scene.unit.meters_per_unit() * 100.0).powi(3);
        let grams = cm3 * density;
        let ok = w.contains(grams);
        let mut text = format!("{} mass {} g (solid at {} g/cm3)", p.label, sig4(grams), fmt(density, 3));
        if !ok {
            text.push_str(&format!(", want {} g", describe_sig(w)));
        }
        push(&p.label, "mass", ok, text);
    }

    if let Some(v) = kw.get("watertight") {
        let p = needs_part("watertight")?;
        let want_wt = boolean(v, "watertight", &ctx)?;
        let inv = p.inv();
        let solid = inv.is_valid_solid();
        let text = if solid == want_wt {
            format!("{} watertight={solid}", p.label)
        } else if want_wt {
            format!(
                "{} is not a closed solid (WT={} B={} NM={}); fix the boolean that opened it or add | repair()",
                p.label, inv.watertight, inv.boundary_edges, inv.non_manifold_edges
            )
        } else {
            format!("{} is a closed solid, want watertight=false", p.label)
        };
        push(&p.label, "watertight", solid == want_wt, text);
    }

    if let Some(v) = kw.get("bodies") {
        let p = needs_part("bodies")?;
        let w = whole(v, "bodies", &ctx)?;
        let n = p.inv().components.saturating_sub(p.sealed_cavities());
        let ok = w.contains(n as f64);
        let text = if ok {
            format!("{} bodies {n}", p.label)
        } else if (n as f64) > w.hi() {
            format!(
                "{} has {n} separate bodies, want {}; join them (overlap them and add/union) or make them separate parts",
                p.label,
                w.describe(0)
            )
        } else {
            format!("{} has {n} separate bodies, want {}; pieces are fused, leave a gap between them", p.label, w.describe(0))
        };
        push(&p.label, "bodies", ok, text);
    }

    if let Some(v) = kw.get("on_bed") {
        let p = needs_part("on_bed")?;
        let want_bed = boolean(v, "on_bed", &ctx)?;
        let z = p.inv().bbox_min[2];
        let on = z.abs() <= len_tol;
        let text = match (on, want_bed) {
            (true, true) => format!("{} on the bed", p.label),
            (false, true) => format!("{} bottom at z={}, want 0; add | align_z0() (or | lay_flat())", p.label, fmt(z, dec)),
            (true, false) => format!("{} sits on the bed, want it off the bed", p.label),
            (false, false) => format!("{} bottom at z={}", p.label, fmt(z, dec)),
        };
        push(&p.label, "on_bed", on == want_bed, text);
    }

    if let Some(v) = kw.get("centered") {
        let p = needs_part("centered")?;
        let want_c = boolean(v, "centered", &ctx)?;
        let inv = p.inv();
        let c = [(inv.bbox_min[0] + inv.bbox_max[0]) / 2.0, (inv.bbox_min[1] + inv.bbox_max[1]) / 2.0];
        let centred = c[0].abs() <= len_tol && c[1].abs() <= len_tol;
        let at = format!("({}, {})", fmt(c[0], dec), fmt(c[1], dec));
        let text = match (centred, want_c) {
            (true, true) => format!("{} centred on x, y", p.label),
            (false, true) => format!(
                "{} centre at {at}, want (0, 0); add | move({}, {}, 0)",
                p.label,
                fmt(-c[0], dec),
                fmt(-c[1], dec)
            ),
            (true, false) => format!("{} is centred, want it off centre", p.label),
            (false, false) => format!("{} centre at {at}", p.label),
        };
        push(&p.label, "centered", centred == want_c, text);
    }

    if kw.contains_key("holes") || kw.contains_key("hole") {
        let p = needs_part(if kw.contains_key("holes") { "holes" } else { "hole" })?;
        let count = kw.get("holes").map(|v| whole(v, "holes", &ctx)).transpose()?;
        let dia = kw.get("hole").map(|v| want(v, len_tol, "hole", &ctx)).transpose()?;
        let feats = p.features();
        let bores: Vec<f64> = feats.cylinders.iter().filter(|c| c.kind == "bore").map(|c| c.diameter).collect();
        let matching = bores.iter().filter(|d| dia.is_none_or(|w| w.contains(**d))).count();
        let ok = match count {
            Some(c) => c.contains(matching as f64),
            None => matching > 0,
        };
        let sizes = diameter_list(&bores, dec);
        let want_txt = match (count, dia) {
            (Some(c), Some(d)) => format!("{} x d{}", c.describe(0), d.describe(dec)),
            (Some(c), None) => c.describe(0),
            (None, Some(d)) => format!("a d{} hole", d.describe(dec)),
            (None, None) => unreachable!(),
        };
        let text = if ok {
            format!("{} holes {}{sizes}", p.label, bores.len())
        } else {
            let mut t = format!("{} has {} round holes{sizes}, want {want_txt}", p.label, bores.len());
            if let Some(d) = dia {
                // one other size everywhere: say by how much to change it
                let others: Vec<f64> = bores.iter().copied().filter(|b| !d.contains(*b)).collect();
                if !others.is_empty() && others.iter().all(|b| (b - others[0]).abs() <= len_tol) {
                    let delta = d.target() - others[0];
                    t.push_str(&format!(
                        "; make the d{} holes {} {}",
                        fmt(others[0], dec),
                        fmt(delta.abs(), dec),
                        if delta > 0.0 { "wider" } else { "narrower" }
                    ));
                }
            }
            if feats.skipped.is_some() {
                t.push_str(" (feature search skipped: mesh over the face limit)");
            }
            t
        };
        push(&p.label, if count.is_some() { "holes" } else { "hole" }, ok, text);
    }

    if let Some(v) = kw.get("printable") {
        let spec = match v {
            Val::Str(s) => s.clone(),
            Val::Bool(true) => String::new(),
            _ => return Err(format!("{ctx}: printable= expects a printer, e.g. printable=\"a1\" or \"p1s/petg\" (true = a1/pla)")),
        };
        let label = part_owned.as_ref().map_or("plate".to_string(), |p| p.label.clone());
        match call.print_check {
            None => out.push(ExpectCheck {
                line: call.line,
                part: label.clone(),
                check: "printable",
                ok: false,
                skipped: true,
                text: format!("{label} printable: the print check is not in this build (use the codesculpt CLI or codesculpt-mcp)"),
            }),
            Some(check) => {
                let res = match &part_owned {
                    // one part: check it alone, as its own plate
                    Some(p) => {
                        let mut solo = Scene::new();
                        solo.unit = scene.unit;
                        solo.unit_set = scene.unit_set;
                        solo.max_faces_per_part = 0;
                        solo.set_part(p.label.clone(), p.mesh.clone())
                            .map_err(|e| format!("{ctx}: printable=: {e}"))?;
                        check(&solo, &spec)
                    }
                    None => check(scene, &spec),
                };
                let (ok, line) = res.map_err(|e| format!("{ctx}: printable=: {e}"))?;
                let body = line.strip_prefix("PRINT ").unwrap_or(&line);
                out.push(ExpectCheck {
                    line: call.line,
                    part: label.clone(),
                    check: "printable",
                    ok,
                    skipped: false,
                    text: format!("{label} printable {body}"),
                });
            }
        }
    }

    if tol.is_some() && !["size", "fits", "hole", "on_bed", "centered"].iter().any(|k| kw.contains_key(*k)) {
        return Err(format!("{ctx}: tol= sets the tolerance of size=, fits=, hole=, on_bed= and centered=; none is given"));
    }
    Ok(out)
}

fn static_key(key: &str) -> &'static str {
    EXPECT_KEYS.iter().copied().find(|k| *k == key).unwrap_or("check")
}

fn describe_sig(w: Want) -> String {
    match w {
        Want::About(v, t) => format!("{}±{}", sig4(v), sig4(t)),
        Want::Range(lo, hi) => format!("{}..{}", sig4(lo), sig4(hi)),
    }
}

/// ` (d3.2 x4, d5 x1)`: the bore diameters found, largest count first.
fn diameter_list(bores: &[f64], dec: usize) -> String {
    let mut groups: Vec<(String, usize)> = Vec::new();
    for d in bores {
        let s = fmt(*d, dec.min(2));
        match groups.iter_mut().find(|(k, _)| *k == s) {
            Some((_, n)) => *n += 1,
            None => groups.push((s, 1)),
        }
    }
    if groups.is_empty() {
        return String::new();
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.1));
    let shown: Vec<String> = groups.iter().take(4).map(|(d, n)| format!("d{d} x{n}")).collect();
    format!(" ({})", shown.join(", "))
}

// ---------------------------------------------------------------------------------------------
// fits=: per-side clearance in sections across the fitting axis
// ---------------------------------------------------------------------------------------------

type Seg = [f64; 4];

/// Segments where the plane `p[axis] = h` cuts `mesh`, in the two other coordinates.
fn section_segments(mesh: &PolyMesh, axis: usize, h: f64) -> Vec<Seg> {
    let (u, v) = match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    let mut out = Vec::new();
    for fi in 0..mesh.faces.len() {
        for tri in mesh.triangulate_face(fi) {
            let d = tri.map(|i| mesh.verts[i].to_array()[axis] - h);
            let above = d.map(|x| x >= 0.0);
            if above[0] == above[1] && above[1] == above[2] {
                continue;
            }
            let mut pts = Vec::with_capacity(2);
            for (i, j) in [(0, 1), (1, 2), (2, 0)] {
                if above[i] != above[j] {
                    // from the lower vertex index, so both faces of an edge get the same bits
                    // (an outline that does not close exactly breaks the inside test)
                    let (i, j) = if tri[i] < tri[j] { (i, j) } else { (j, i) };
                    let (a, b) = (mesh.verts[tri[i]].to_array(), mesh.verts[tri[j]].to_array());
                    let t = d[i] / (d[i] - d[j]);
                    pts.push((a[u] + t * (b[u] - a[u]), a[v] + t * (b[v] - a[v])));
                }
            }
            if let [a, b] = pts[..] {
                out.push([a.0, a.1, b.0, b.1]);
            }
        }
    }
    out
}

fn seg_bbox(segs: &[Seg]) -> [f64; 4] {
    let mut bb = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for s in segs {
        bb[0] = bb[0].min(s[0]).min(s[2]);
        bb[1] = bb[1].min(s[1]).min(s[3]);
        bb[2] = bb[2].max(s[0]).max(s[2]);
        bb[3] = bb[3].max(s[1]).max(s[3]);
    }
    bb
}

fn point_seg_dist(px: f64, py: f64, s: &Seg) -> f64 {
    let (dx, dy) = (s[2] - s[0], s[3] - s[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((px - s[0]) * dx + (py - s[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (qx, qy) = (s[0] + t * dx, s[1] + t * dy);
    ((px - qx).powi(2) + (py - qy).powi(2)).sqrt()
}

fn segs_cross(a: &Seg, b: &Seg) -> bool {
    let orient = |ax: f64, ay: f64, bx: f64, by: f64, cx: f64, cy: f64| (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
    let d1 = orient(b[0], b[1], b[2], b[3], a[0], a[1]);
    let d2 = orient(b[0], b[1], b[2], b[3], a[2], a[3]);
    let d3 = orient(a[0], a[1], a[2], a[3], b[0], b[1]);
    let d4 = orient(a[0], a[1], a[2], a[3], b[2], b[3]);
    (d1 > 0.0) != (d2 > 0.0) && (d3 > 0.0) != (d4 > 0.0) && d1 != 0.0 && d2 != 0.0 && d3 != 0.0 && d4 != 0.0
}

fn seg_dist(a: &Seg, b: &Seg) -> f64 {
    if segs_cross(a, b) {
        return 0.0;
    }
    point_seg_dist(a[0], a[1], b)
        .min(point_seg_dist(a[2], a[3], b))
        .min(point_seg_dist(b[0], b[1], a))
        .min(point_seg_dist(b[2], b[3], a))
}

/// Even-odd test: is `(px, py)` inside the region bounded by `segs`? Rays towards +x, -x and +y
/// vote, so a ray grazing a vertex of an outline that is not welded exactly cannot flip it.
fn inside(px: f64, py: f64, segs: &[Seg]) -> bool {
    let (mut right, mut left, mut up) = (false, false, false);
    for s in segs {
        if (s[1] > py) != (s[3] > py) {
            let x = s[0] + (py - s[1]) / (s[3] - s[1]) * (s[2] - s[0]);
            if x > px {
                right = !right;
            } else {
                left = !left;
            }
        }
        if (s[0] > px) != (s[2] > px) {
            let y = s[1] + (px - s[0]) / (s[2] - s[0]) * (s[3] - s[1]);
            if y > py {
                up = !up;
            }
        }
    }
    u8::from(right) + u8::from(left) + u8::from(up) >= 2
}

/// How deep the points of `a` reach into the region of `b` (0 when none is inside).
fn penetration(a: &[Seg], b: &[Seg]) -> f64 {
    let mut deepest: f64 = 0.0;
    for s in a {
        for (px, py) in [(s[0], s[1]), (s[2], s[3])] {
            if inside(px, py, b) {
                let d = b.iter().map(|t| point_seg_dist(px, py, t)).fold(f64::INFINITY, f64::min);
                deepest = deepest.max(d);
            }
        }
    }
    deepest
}

struct LevelFit {
    /// Height of the section along the axis.
    h: f64,
    /// Clearance per side; negative = interference depth.
    gap: f64,
    /// The section of `a` lies inside the bounds of `b` (a is the inner part), or the other way.
    a_inner: bool,
    nested: bool,
    /// Interference without crossing outlines: one section lies whole inside the other's material
    /// (a pin below the floor of its hole, a shaft longer than its bore).
    contained: bool,
}

fn fit_at_level(a: &PolyMesh, b: &PolyMesh, axis: usize, h: f64) -> Option<LevelFit> {
    let sa = section_segments(a, axis, h);
    let sb = section_segments(b, axis, h);
    if sa.is_empty() || sb.is_empty() {
        return None;
    }
    let (ba, bb) = (seg_bbox(&sa), seg_bbox(&sb));
    let within = |i: &[f64; 4], o: &[f64; 4]| i[0] >= o[0] && i[1] >= o[1] && i[2] <= o[2] && i[3] <= o[3];
    let (a_in_b, b_in_a) = (within(&ba, &bb), within(&bb, &ba));
    let mut min_d = f64::INFINITY;
    let mut crossing = false;
    for s in &sa {
        let sbb = [s[0].min(s[2]), s[1].min(s[3]), s[0].max(s[2]), s[1].max(s[3])];
        for t in &sb {
            // boxes further apart than the best distance so far cannot beat it
            let gx = (sbb[0] - t[0].max(t[2])).max(t[0].min(t[2]) - sbb[2]).max(0.0);
            let gy = (sbb[1] - t[1].max(t[3])).max(t[1].min(t[3]) - sbb[3]).max(0.0);
            if gx.max(gy) > min_d {
                continue;
            }
            if segs_cross(s, t) {
                crossing = true;
                min_d = 0.0;
                continue;
            }
            min_d = min_d.min(seg_dist(s, t));
        }
    }
    let pen = penetration(&sa, &sb).max(penetration(&sb, &sa));
    let gap = if crossing || pen > 0.0 { -pen } else { min_d };
    Some(LevelFit { h, gap, a_inner: a_in_b || !b_in_a, nested: a_in_b || b_in_a, contained: pen > 0.0 && !crossing })
}

/// Height between `ok_h` (sections clear) and `bad_h` (they collide) where the collision starts.
fn edge(a: &PolyMesh, b: &PolyMesh, axis: usize, mut ok_h: f64, mut bad_h: f64) -> f64 {
    for _ in 0..8 {
        let mid = (ok_h + bad_h) / 2.0;
        match fit_at_level(a, b, axis, mid) {
            Some(f) if f.gap < 0.0 => bad_h = mid,
            _ => ok_h = mid,
        }
    }
    (ok_h + bad_h) / 2.0
}

fn check_fit(
    p: &Part<'_>,
    other: &PolyMesh,
    other_name: &str,
    axis: usize,
    wanted: Want,
    fit_name: Option<&str>,
    dec: usize,
) -> (bool, String) {
    let a = p.mesh;
    let axis_name = ["x", "y", "z"][axis];
    let (ab, bb) = (a.aabb(), other.aabb());
    let lo = ab.min.to_array()[axis].max(bb.min.to_array()[axis]);
    let hi = ab.max.to_array()[axis].min(bb.max.to_array()[axis]);
    let head = format!("{} fits {other_name}", p.label);
    if hi.partial_cmp(&lo) != Some(std::cmp::Ordering::Greater) {
        return (
            false,
            format!(
                "{head}: they share no height along {axis_name}; check the fit with {} in place (before moving it to print), or set axis=",
                p.label
            ),
        );
    }
    let levels: Vec<LevelFit> = (0..FIT_LEVELS)
        .filter_map(|i| fit_at_level(a, other, axis, lo + (hi - lo) * (i as f64 + 0.5) / FIT_LEVELS as f64))
        .collect();
    let want_txt = match fit_name {
        Some(k) => format!("{} (fit(\"{k}\"))", wanted.describe(dec)),
        None => wanted.describe(dec),
    };
    let tightest = |fs: &mut dyn Iterator<Item = &LevelFit>| fs.min_by(|x, y| x.gap.total_cmp(&y.gap)).map(|f| f.gap);
    let Some(f) = levels.iter().min_by(|x, y| x.gap.total_cmp(&y.gap)) else {
        return (false, format!("{head}: no common section along {axis_name}; set axis= to the direction {} slides in", p.label));
    };
    // Part of the shared height fits and part does not: the parts collide at some heights only
    // (a shaft longer than its bore, a pin below the floor of its hole).
    if let Some(clear) = tightest(&mut levels.iter().filter(|l| l.gap >= 0.0)) {
        let bad: Vec<&LevelFit> = levels.iter().filter(|l| l.gap < 0.0).collect();
        if !bad.is_empty() {
            let at = |h: f64| format!("{axis_name}={}", fmt(h, dec.min(2)));
            let (h0, h1) = (bad.iter().map(|l| l.h).fold(f64::INFINITY, f64::min), bad.iter().map(|l| l.h).fold(f64::NEG_INFINITY, f64::max));
            let first_clear = levels.iter().filter(|l| l.gap >= 0.0).map(|l| l.h).fold(f64::INFINITY, f64::min);
            let last_clear = levels.iter().filter(|l| l.gap >= 0.0).map(|l| l.h).fold(f64::NEG_INFINITY, f64::max);
            let (where_txt, reach) = if h0 > last_clear {
                (format!("above {}", at(edge(a, other, axis, last_clear, h0))), Some(hi))
            } else if h1 < first_clear {
                (format!("below {}", at(edge(a, other, axis, first_clear, h1))), Some(lo))
            } else {
                (format!("at {}..{}", at(h0), fmt(h1, dec.min(2))), None)
            };
            let elsewhere = format!("clearance {} per side elsewhere", fmt(clear, dec));
            let text = if bad.iter().all(|l| l.contained) {
                let fix = match reach {
                    Some(r) => format!("shorten {} or make the hole reach {}", p.label, at(r)),
                    None => "a hole is too short or blocked there".to_string(),
                };
                format!("{head}: runs into solid {other_name} {where_txt} ({elsewhere}); {fix}")
            } else {
                let pen = bad.iter().map(|l| -l.gap).fold(0.0, f64::max);
                format!(
                    "{head}: overlaps by {} per side {where_txt} ({elsewhere}), want {want_txt}; make the parts {} narrower there",
                    fmt(pen, dec),
                    fmt(2.0 * (pen + wanted.target()), dec)
                )
            };
            return (false, text);
        }
    }
    if wanted.contains(f.gap) {
        return (true, format!("{head}: clearance {} per side", fmt(f.gap, dec)));
    }
    if !f.nested && f.gap > 0.0 {
        return (
            false,
            format!(
                "{head}: the parts are {} apart, not fitted together; check the fit with {} in place (before moving it to print)",
                fmt(f.gap, dec),
                p.label
            ),
        );
    }
    let per_side = wanted.target() - f.gap;
    let across = fmt(2.0 * per_side.abs(), dec);
    let side = fmt(per_side.abs(), dec);
    let fix = match (f.a_inner, per_side > 0.0) {
        (true, true) => format!("make {} {across} smaller across ({side} per side)", p.label),
        (true, false) => format!("make {} {across} bigger across ({side} per side)", p.label),
        (false, true) => format!("make the opening in {} {across} bigger ({side} per side)", p.label),
        (false, false) => format!("make the opening in {} {across} smaller ({side} per side)", p.label),
    };
    let measured = if f.gap < 0.0 && fmt(-f.gap, dec) != "0" {
        format!("overlaps by {}", fmt(-f.gap, dec))
    } else {
        format!("clearance {}", fmt(f.gap, dec))
    };
    let verdict = if f.gap < wanted.lo() { "too tight" } else { "too loose" };
    (false, format!("{head}: {measured} per side, want {want_txt}; {verdict}: {fix}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_formatting_follows_the_tolerance() {
        assert_eq!(fmt(0.250, 2), "0.25");
        assert_eq!(fmt(80.0, 2), "80");
        assert_eq!(fmt(-0.0001, 2), "0");
        assert_eq!(decimals(0.1), 2);
        assert_eq!(decimals(0.05), 2);
        assert_eq!(decimals(0.0001), 5);
        assert_eq!(sig4(19431.2), "19431");
        assert_eq!(sig4(14.937), "14.94");
    }

    #[test]
    fn report_lines() {
        let mut r = ExpectReport::default();
        let c = |ok, skipped, text: &str| ExpectCheck { line: 3, part: "a".into(), check: "size", ok, skipped, text: text.into() };
        r.checks = vec![c(true, false, "a"), c(false, false, "b bad"), c(false, true, "c skip")];
        assert_eq!(r.lines(), vec!["EXPECT: 1/2 ok, 1 skipped", "EXPECT FAIL line 3: b bad", "EXPECT SKIP line 3: c skip"]);
        assert!(r.strict_error().starts_with("expect: 1 of 2 checks failed (strict: script rolled back)\n"));
    }
}

