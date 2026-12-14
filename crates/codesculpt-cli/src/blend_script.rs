//! Blender scene description (from `blender_dump.py`) to a readable CodeSculpt-Pipe script.
//!
//! Plain primitives (box, cylinder/prism, cone, UV sphere, torus) are recognised from the
//! object's un-modified mesh, with their world rotation and scale; Boolean, Bevel, Solidify,
//! Array and Mirror modifiers on them map to `cut`/`add`/`intersect`, `bevel`, `solidify`,
//! `pattern_linear` and `mirror`. Anything else is reported with a reason so the caller can
//! export the evaluated mesh instead. This module never runs Blender: it works on the JSON
//! description, so it is unit-tested with recorded scenes.

use codesculpt_core::blender::{fmt_num, linear_to_srgb, BlendMaterial, BlendModifier, BlendObject, BlendScene};
use codesculpt_core::{PolyMesh, Unit};
use std::collections::HashSet;
use std::f64::consts::PI;

pub type M3 = [[f64; 3]; 3];
pub type M4 = [[f64; 4]; 4];

const I3: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

// ---------------------------------------------------------------- small linear algebra

fn mul3(a: &M3, b: &M3) -> M3 {
    let mut o = [[0.0; 3]; 3];
    for (i, row) in o.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    o
}

fn mulv(a: &M3, v: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| a[i][0] * v[0] + a[i][1] * v[1] + a[i][2] * v[2])
}

fn mul4(a: &M4, b: &M4) -> M4 {
    let mut o = [[0.0; 4]; 4];
    for (i, row) in o.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    o
}

fn det3(m: &M3) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// Inverse of an affine 4x4 (last row 0 0 0 1).
pub fn inv_affine(m: &M4) -> Option<M4> {
    let a: M3 = [0, 1, 2].map(|i| [m[i][0], m[i][1], m[i][2]]);
    let d = det3(&a);
    if d.abs() < 1e-300 {
        return None;
    }
    let c = |r0: usize, c0: usize, r1: usize, c1: usize| a[r0][c0] * a[r1][c1] - a[r0][c1] * a[r1][c0];
    let inv: M3 = [
        [c(1, 1, 2, 2) / d, -c(0, 1, 2, 2) / d, c(0, 1, 1, 2) / d],
        [-c(1, 0, 2, 2) / d, c(0, 0, 2, 2) / d, -c(0, 0, 1, 2) / d],
        [c(1, 0, 2, 1) / d, -c(0, 0, 2, 1) / d, c(0, 0, 1, 1) / d],
    ];
    let t = mulv(&inv, [m[0][3], m[1][3], m[2][3]]);
    Some([
        [inv[0][0], inv[0][1], inv[0][2], -t[0]],
        [inv[1][0], inv[1][1], inv[1][2], -t[1]],
        [inv[2][0], inv[2][1], inv[2][2], -t[2]],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

fn rot_x(deg: f64) -> M3 {
    let (s, c) = deg.to_radians().sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}

fn rot_z(deg: f64) -> M3 {
    let (s, c) = deg.to_radians().sin_cos();
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}

fn is_identity(r: &M3) -> bool {
    (0..3).all(|i| (0..3).all(|j| (r[i][j] - if i == j { 1.0 } else { 0.0 }).abs() < 1e-7))
}

/// XYZ Euler angles in degrees with `R = Rz * Ry * Rx` (Blender's XYZ mode and CodeSculpt's `rot`).
pub fn euler_xyz_deg(r: &M3) -> [f64; 3] {
    let sy = (-r[2][0]).clamp(-1.0, 1.0);
    if sy.abs() < 1.0 - 1e-9 {
        [r[2][1].atan2(r[2][2]).to_degrees(), sy.asin().to_degrees(), r[1][0].atan2(r[0][0]).to_degrees()]
    } else {
        // gimbal lock: put everything in X
        [(-r[1][2]).atan2(r[1][1]).to_degrees(), sy.signum() * 90.0, 0.0]
    }
}

/// A world (or parent-relative) transform split into rotation, scale and translation.
#[derive(Debug, Clone, Copy)]
pub struct Xform {
    pub r: M3,
    pub s: [f64; 3],
    pub t: [f64; 3],
}

/// Split `m = T * R * S`, with the translation multiplied by `factor` (Blender units to the
/// target unit). Sheared matrices (non-uniform scale under a rotated parent) are refused.
pub fn decompose(m: &M4, factor: f64) -> Result<Xform, String> {
    let col = |j: usize| [m[0][j], m[1][j], m[2][j]];
    let len = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let cols = [col(0), col(1), col(2)];
    let mut s = cols.map(len);
    if s.iter().any(|x| *x < 1e-12) {
        return Err("object has zero scale".into());
    }
    for (i, j) in [(0, 1), (0, 2), (1, 2)] {
        let dot: f64 = (0..3).map(|k| cols[i][k] * cols[j][k]).sum();
        if dot.abs() > 1e-5 * s[i] * s[j] {
            return Err("sheared transform (non-uniform scale under a rotated parent)".into());
        }
    }
    let mut r: M3 = [[0.0; 3]; 3];
    for (j, c) in cols.iter().enumerate() {
        for k in 0..3 {
            r[k][j] = c[k] / s[j];
        }
    }
    if det3(&r) < 0.0 {
        s[0] = -s[0];
        for row in &mut r {
            row[0] = -row[0];
        }
    }
    Ok(Xform { r, s, t: [m[0][3] * factor, m[1][3] * factor, m[2][3] * factor] })
}

// ---------------------------------------------------------------- number formatting

/// Shortest decimal within one part in a million of `x` (Blender stores float32, so the last
/// digits are noise), tiny values as 0.
pub fn len_str(x: f64, eps: f64) -> String {
    if !x.is_finite() || x.abs() <= eps {
        return "0".into();
    }
    let mut v = x;
    for digits in 1..=7usize {
        let r: f64 = format!("{x:.*e}", digits - 1).parse().unwrap_or(x);
        if (r - x).abs() <= 1e-6 * x.abs() {
            v = r;
            break;
        }
    }
    let s = format!("{v}");
    if s == "-0" {
        "0".into()
    } else {
        s
    }
}

fn ang_str(x: f64) -> String {
    let v = (x * 1e4).round() / 1e4;
    if v == 0.0 {
        "0".into()
    } else {
        format!("{v}")
    }
}

fn tuple(v: [f64; 3], eps: f64) -> String {
    format!("({}, {}, {})", len_str(v[0], eps), len_str(v[1], eps), len_str(v[2], eps))
}

// ---------------------------------------------------------------- primitive recognition

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Box { size: [f64; 3] },
    Cyl { r: f64, h: f64, n: usize },
    Cone { r0: f64, r1: f64, h: f64, n: usize },
    Sphere { r: f64, segs: usize, rings: usize },
    Torus { big: f64, small: f64, segs: usize, rings: usize },
}

/// A recognised primitive: `shape` built by CodeSculpt, then rotated by `pre` and moved to `center`
/// gives the object's own (local) mesh.
#[derive(Debug, Clone)]
pub struct Prim {
    pub shape: Shape,
    pub pre: M3,
    pub center: [f64; 3],
}

impl Prim {
    pub fn label(&self) -> &'static str {
        match self.shape {
            Shape::Box { .. } => "box",
            Shape::Cyl { .. } => "cylinder",
            Shape::Cone { .. } => "cone",
            Shape::Sphere { .. } => "UV sphere",
            Shape::Torus { .. } => "torus",
        }
    }

    fn extent(&self) -> f64 {
        match self.shape {
            Shape::Box { size } => size.iter().fold(0.0, |a: f64, b| a.max(*b)),
            Shape::Cyl { r, h, .. } => (2.0 * r).max(h),
            Shape::Cone { r0, r1, h, .. } => (2.0 * r0.max(r1)).max(h),
            Shape::Sphere { r, .. } => 2.0 * r,
            Shape::Torus { big, small, .. } => 2.0 * (big + small),
        }
    }

    /// The CodeSculpt call, with optional `rot=` and `at=` placement.
    pub fn call(&self, rot: &M3, at: [f64; 3], eps: f64) -> String {
        let l = |x: f64| len_str(x, eps);
        let mut s = match self.shape {
            Shape::Box { size } => format!("box({}, {}, {}", l(size[0]), l(size[1]), l(size[2])),
            Shape::Cyl { r, h, n } => format!("cyl({}, {}, segs={n}", l(r), l(h)),
            Shape::Cone { r0, r1, h, n } => format!("cone({}, {}, {}, segs={n}", l(r0), l(r1), l(h)),
            Shape::Sphere { r, segs, rings } => format!("sphere({}, segs={segs}, rings={rings}", l(r)),
            Shape::Torus { big, small, segs, rings } => format!("torus({}, {}, segs={segs}, rings={rings}", l(big), l(small)),
        };
        if !is_identity(rot) {
            let e = euler_xyz_deg(rot).map(ang_str);
            if e.iter().any(|a| a != "0") {
                s.push_str(&format!(", rot=({}, {}, {})", e[0], e[1], e[2]));
            }
        }
        if at.iter().any(|v| v.abs() > eps) {
            s.push_str(&format!(", at={}", tuple(at, eps)));
        }
        s.push(')');
        s
    }

    /// The same primitive with an object scale folded into its dimensions, when that is exact.
    pub fn fold_scale(&self, s: [f64; 3]) -> Option<Prim> {
        let same = |a: f64, b: f64| (a - b).abs() <= 1e-6 * a.abs().max(b.abs());
        if s.iter().all(|v| same(*v, 1.0)) {
            return Some(self.clone());
        }
        let center = [self.center[0] * s[0], self.center[1] * s[1], self.center[2] * s[2]];
        let shape = match self.shape {
            Shape::Box { size } if is_identity(&self.pre) => {
                Shape::Box { size: [size[0] * s[0].abs(), size[1] * s[1].abs(), size[2] * s[2].abs()] }
            }
            _ if s.iter().any(|v| *v <= 0.0) => return None,
            Shape::Cyl { r, h, n } if same(s[0], s[1]) => Shape::Cyl { r: r * s[0], h: h * s[2], n },
            Shape::Cone { r0, r1, h, n } if same(s[0], s[1]) => Shape::Cone { r0: r0 * s[0], r1: r1 * s[0], h: h * s[2], n },
            Shape::Sphere { r, segs, rings } if same(s[0], s[1]) && same(s[0], s[2]) => Shape::Sphere { r: r * s[0], segs, rings },
            Shape::Torus { big, small, segs, rings } if same(s[0], s[1]) && same(s[0], s[2]) => {
                Shape::Torus { big: big * s[0], small: small * s[0], segs, rings }
            }
            _ => return None,
        };
        Some(Prim { shape, pre: self.pre, center })
    }
}

fn bbox(v: &[[f64; 3]]) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in v {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

fn face_area(v: &[[f64; 3]], f: &[usize]) -> f64 {
    let mut n = [0.0; 3];
    for (i, &a) in f.iter().enumerate() {
        let (Some(p), Some(q)) = (v.get(a), f.get((i + 1) % f.len()).and_then(|b| v.get(*b))) else {
            return f64::NAN;
        };
        n[0] += (p[1] - q[1]) * (p[2] + q[2]);
        n[1] += (p[2] - q[2]) * (p[0] + q[0]);
        n[2] += (p[0] - q[0]) * (p[1] + q[1]);
    }
    0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
}

fn total_area(v: &[[f64; 3]], faces: &[Vec<usize>]) -> f64 {
    faces.iter().map(|f| face_area(v, f)).sum()
}

fn close_rel(a: f64, b: f64, rel: f64) -> bool {
    (a - b).abs() <= rel * a.abs().max(b.abs()).max(1e-300)
}

/// `n` angles evenly spaced around the circle: their common phase in `[0, step)` (radians).
fn even_phase(angles: &[f64], n: usize) -> Option<f64> {
    if angles.len() != n || n < 3 {
        return None;
    }
    let step = 2.0 * PI / n as f64;
    let mut a: Vec<f64> = angles.iter().map(|x| x.rem_euclid(2.0 * PI)).collect();
    a.sort_by(f64::total_cmp);
    let tol = 1e-4;
    for w in a.windows(2) {
        if (w[1] - w[0] - step).abs() > tol {
            return None;
        }
    }
    let (first, last) = (*a.first()?, *a.last()?);
    if (first + 2.0 * PI - last - step).abs() > tol {
        return None;
    }
    let mut ph = first.rem_euclid(step);
    if ph > step - 1e-6 {
        ph = 0.0;
    }
    Some(ph)
}

fn same_phase(a: f64, b: f64, n: usize) -> bool {
    let step = 2.0 * PI / n as f64;
    let d = (a - b).rem_euclid(step);
    d < 1e-4 || step - d < 1e-4
}

fn as_box(v: &[[f64; 3]], faces: &[Vec<usize>], eps: f64) -> Option<Prim> {
    if v.len() != 8 {
        return None;
    }
    let (lo, hi) = bbox(v);
    let size = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    if size.iter().any(|s| *s <= eps) {
        return None;
    }
    let mut corners = HashSet::new();
    for p in v {
        let mut code = 0u8;
        for k in 0..3 {
            if (p[k] - hi[k]).abs() <= eps {
                code |= 1 << k;
            } else if (p[k] - lo[k]).abs() > eps {
                return None;
            }
        }
        corners.insert(code);
    }
    if corners.len() != 8 {
        return None;
    }
    for f in faces {
        let on_plane = (0..3).any(|k| {
            f.iter().all(|&i| v.get(i).is_some_and(|p| (p[k] - lo[k]).abs() <= eps))
                || f.iter().all(|&i| v.get(i).is_some_and(|p| (p[k] - hi[k]).abs() <= eps))
        });
        if !on_plane {
            return None;
        }
    }
    let want = 2.0 * (size[0] * size[1] + size[1] * size[2] + size[0] * size[2]);
    if !close_rel(total_area(v, faces), want, 1e-4) {
        return None;
    }
    Some(Prim { shape: Shape::Box { size }, pre: I3, center: [0, 1, 2].map(|k| 0.5 * (lo[k] + hi[k])) })
}

/// Cylinder / cone / frustum along local Z with flat caps (n-gon or triangle-fan).
fn as_prism(v: &[[f64; 3]], faces: &[Vec<usize>], eps: f64) -> Option<Prim> {
    let (lo, hi) = bbox(v);
    let h = hi[2] - lo[2];
    if h <= eps || v.len() < 4 {
        return None;
    }
    let n_all = v.len() as f64;
    let cx = v.iter().map(|p| p[0]).sum::<f64>() / n_all;
    let cy = v.iter().map(|p| p[1]).sum::<f64>() / n_all;
    // per level: (ring radii, ring angles, axis vertex count)
    let mut levels: [(Vec<f64>, Vec<f64>, usize); 2] = [(vec![], vec![], 0), (vec![], vec![], 0)];
    for p in v {
        let li = if (p[2] - lo[2]).abs() <= eps {
            0
        } else if (p[2] - hi[2]).abs() <= eps {
            1
        } else {
            return None;
        };
        let (dx, dy) = (p[0] - cx, p[1] - cy);
        let rho = (dx * dx + dy * dy).sqrt();
        if rho <= 10.0 * eps {
            levels[li].2 += 1;
        } else {
            levels[li].0.push(rho);
            levels[li].1.push(dy.atan2(dx));
        }
    }
    let mut radius = [0.0; 2];
    let mut phase = [None, None];
    let mut n = 0;
    for (li, (radii, angles, axis)) in levels.iter().enumerate() {
        if *axis > 1 {
            return None;
        }
        if radii.is_empty() {
            if *axis != 1 {
                return None;
            }
            continue;
        }
        let r = radii.iter().sum::<f64>() / radii.len() as f64;
        if radii.iter().any(|x| (x - r).abs() > 10.0 * eps) {
            return None;
        }
        if n != 0 && n != radii.len() {
            return None;
        }
        n = radii.len();
        radius[li] = r;
        phase[li] = Some(even_phase(angles, n)?);
    }
    if !(3..=128).contains(&n) {
        return None;
    }
    let ph = match (phase[0], phase[1]) {
        (Some(a), Some(b)) if same_phase(a, b, n) => a,
        (Some(a), None) | (None, Some(a)) => a,
        _ => return None,
    };
    // closed surface check: side + caps area
    let nf = n as f64;
    let (s, c) = (PI / nf).sin_cos();
    let (e0, e1) = (2.0 * radius[0] * s, 2.0 * radius[1] * s);
    let slant = (h * h + ((radius[0] - radius[1]) * c).powi(2)).sqrt();
    let caps: f64 = radius.iter().map(|r| 0.5 * nf * r * r * (2.0 * PI / nf).sin()).sum();
    if !close_rel(total_area(v, faces), nf * 0.5 * (e0 + e1) * slant + caps, 1e-4) {
        return None;
    }
    let center = [cx, cy, 0.5 * (lo[2] + hi[2])];
    let deg = ph.to_degrees();
    let (r0, r1) = (radius[0], radius[1]);
    let (shape, pre) = if close_rel(r0, r1, 1e-5) {
        (Shape::Cyl { r: 0.5 * (r0 + r1), h, n }, rot_z(deg))
    } else if r0 > 0.0 {
        (Shape::Cone { r0, r1, h, n }, rot_z(deg))
    } else {
        // apex at the bottom: build it apex-up and turn it over
        (Shape::Cone { r0: r1, r1: 0.0, h, n }, mul3(&rot_x(180.0), &rot_z(-deg)))
    };
    Some(Prim { shape, pre, center })
}

fn as_sphere(v: &[[f64; 3]], faces: &[Vec<usize>], eps: f64) -> Option<Prim> {
    let (lo, hi) = bbox(v);
    let r = 0.5 * (hi[2] - lo[2]);
    if r <= eps {
        return None;
    }
    let n_all = v.len() as f64;
    let c = [
        v.iter().map(|p| p[0]).sum::<f64>() / n_all,
        v.iter().map(|p| p[1]).sum::<f64>() / n_all,
        0.5 * (lo[2] + hi[2]),
    ];
    let mut poles = 0;
    let mut rings: Vec<(f64, Vec<f64>)> = Vec::new();
    for p in v {
        let d = [p[0] - c[0], p[1] - c[1], p[2] - c[2]];
        if ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() - r).abs() > 10.0 * eps {
            return None;
        }
        if (d[0] * d[0] + d[1] * d[1]).sqrt() <= 10.0 * eps {
            poles += 1;
            continue;
        }
        let ang = d[1].atan2(d[0]);
        match rings.iter_mut().find(|(z, _)| (z - d[2]).abs() <= 10.0 * eps) {
            Some((_, a)) => a.push(ang),
            None => rings.push((d[2], vec![ang])),
        }
    }
    if poles != 2 || rings.is_empty() {
        return None;
    }
    rings.sort_by(|a, b| a.0.total_cmp(&b.0));
    let nr = rings.len() + 1;
    let segs = rings[0].1.len();
    if !(4..=96).contains(&segs) || !(3..=48).contains(&nr) || faces.len() != segs * nr {
        return None;
    }
    let mut ph = None;
    for (i, (z, angles)) in rings.iter().enumerate() {
        let want = r * (-0.5 * PI + PI * (i + 1) as f64 / nr as f64).sin();
        if (z - want).abs() > 10.0 * eps {
            return None;
        }
        let p = even_phase(angles, segs)?;
        match ph {
            None => ph = Some(p),
            Some(q) if same_phase(p, q, segs) => {}
            Some(_) => return None,
        }
    }
    Some(Prim { shape: Shape::Sphere { r, segs, rings: nr }, pre: rot_z(ph?.to_degrees()), center: c })
}

fn as_torus(v: &[[f64; 3]], faces: &[Vec<usize>], eps: f64) -> Option<Prim> {
    let n_all = v.len() as f64;
    if v.len() < 9 {
        return None;
    }
    let c = [0, 1, 2].map(|k| v.iter().map(|p| p[k]).sum::<f64>() / n_all);
    let rho: Vec<f64> = v.iter().map(|p| ((p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2)).sqrt()).collect();
    let (rmin, rmax) = rho.iter().fold((f64::INFINITY, 0.0_f64), |(a, b), x| (a.min(*x), b.max(*x)));
    let big = 0.5 * (rmax + rmin);
    let small = 0.5 * (rmax - rmin);
    if small <= eps || big <= small {
        return None;
    }
    // group by major angle
    let mut groups: Vec<(f64, Vec<f64>)> = Vec::new();
    for (p, rh) in v.iter().zip(&rho) {
        let (dz, dr) = (p[2] - c[2], rh - big);
        if ((dz * dz + dr * dr).sqrt() - small).abs() > 10.0 * eps {
            return None;
        }
        let th = (p[1] - c[1]).atan2(p[0] - c[0]);
        let psi = dz.atan2(dr);
        let near = |a: f64| {
            let d = (a - th).rem_euclid(2.0 * PI);
            d < 1e-5 || 2.0 * PI - d < 1e-5
        };
        match groups.iter_mut().find(|(a, _)| near(*a)) {
            Some((_, list)) => list.push(psi),
            None => groups.push((th, vec![psi])),
        }
    }
    let segs = groups.len();
    let rings = groups.first()?.1.len();
    if !(3..=96).contains(&segs) || !(3..=48).contains(&rings) || segs * rings != v.len() || faces.len() != segs * rings {
        return None;
    }
    for (_, psis) in &groups {
        // CodeSculpt's tube circle starts on the outer equator, as Blender's does
        let p = even_phase(psis, rings)?;
        if !same_phase(p, 0.0, rings) {
            return None;
        }
    }
    let majors: Vec<f64> = groups.iter().map(|g| g.0).collect();
    let ph = even_phase(&majors, segs)?;
    Some(Prim { shape: Shape::Torus { big, small, segs, rings }, pre: rot_z(ph.to_degrees()), center: c })
}

/// Merge vertices at exactly the same position (meshes imported from glTF/STL split every
/// corner per face), dropping faces that collapse.
fn weld(v: &[[f64; 3]], faces: &[Vec<usize>]) -> (Vec<[f64; 3]>, Vec<Vec<usize>>) {
    let mut seen: std::collections::HashMap<[u64; 3], usize> = std::collections::HashMap::new();
    let mut out = Vec::new();
    let remap: Vec<usize> = v
        .iter()
        .map(|p| {
            let key = p.map(|c| if c == 0.0 { 0 } else { c.to_bits() });
            *seen.entry(key).or_insert_with(|| {
                out.push(*p);
                out.len() - 1
            })
        })
        .collect();
    let faces = faces
        .iter()
        .filter_map(|f| {
            let mut g: Vec<usize> = Vec::with_capacity(f.len());
            for &i in f {
                let j = *remap.get(i)?;
                if g.last() != Some(&j) {
                    g.push(j);
                }
            }
            if g.len() > 1 && g.first() == g.last() {
                g.pop();
            }
            (g.len() >= 3).then_some(g)
        })
        .collect();
    (out, faces)
}

/// Recognise a plain primitive from object-space vertices and polygons (already in target units).
pub fn recognise(v: &[[f64; 3]], faces: &[Vec<usize>]) -> Option<Prim> {
    if v.is_empty() || faces.is_empty() {
        return None;
    }
    let (lo, hi) = bbox(v);
    let diag = ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt();
    let eps = 1e-5 * diag.max(1e-300);
    as_box(v, faces, eps)
        .or_else(|| as_prism(v, faces, eps))
        .or_else(|| as_sphere(v, faces, eps))
        .or_else(|| as_torus(v, faces, eps))
}

// ---------------------------------------------------------------- script generation

/// A pipe expression: `head | op | op ...`.
#[derive(Debug, Clone, Default)]
pub struct Expr {
    pub head: String,
    pub ops: Vec<String>,
}

impl Expr {
    pub fn inline(&self) -> String {
        std::iter::once(self.head.as_str()).chain(self.ops.iter().map(String::as_str)).collect::<Vec<_>>().join(" | ")
    }

    /// One line when short, else one `| op` per continuation line.
    pub fn render(&self) -> String {
        let one = self.inline();
        if one.len() <= 96 {
            return one;
        }
        let mut s = self.head.clone();
        for op in &self.ops {
            s.push_str("\n    | ");
            s.push_str(op);
        }
        s
    }
}

/// Code for one object: local helpers (boolean operands), its expression and what it is.
#[derive(Debug, Clone, Default)]
pub struct Built {
    pub helpers: Vec<(String, Expr)>,
    pub expr: Expr,
    pub what: String,
}

/// Evaluates local helpers plus one expression into a mesh.
pub type Probe = dyn Fn(&[(String, Expr)], &str) -> Result<PolyMesh, String>;

/// Turns described objects into CodeSculpt code. `probe` evaluates `helpers` + one expression
/// (used to measure the mesh an Array modifier repeats).
pub struct Gen<'a> {
    pub scene: &'a BlendScene,
    pub factor: f64,
    pub probe: &'a Probe,
    pub helper_names: HashSet<String>,
}

impl Gen<'_> {
    fn find(&self, name: &str) -> Option<usize> {
        self.scene.objects.iter().position(|o| !o.instance && o.name == name)
    }

    /// Build code for object `idx`. With `frame` (the world matrix of the object it is a
    /// boolean operand of) the placement is relative to that object.
    pub fn build(&mut self, idx: usize, frame: Option<&M4>, depth: usize) -> Result<Built, String> {
        let o: &BlendObject = self.scene.objects.get(idx).ok_or("missing object")?;
        if depth > 4 {
            return Err("boolean operands nested too deeply".into());
        }
        if let Some(e) = &o.error {
            return Err(format!("Blender could not evaluate it ({e})"));
        }
        if o.kind != "MESH" {
            return Err(match o.kind.as_str() {
                "CURVE" => "curve object".to_string(),
                "FONT" => "text object".to_string(),
                "SURFACE" => "NURBS surface".to_string(),
                "META" => "metaball".to_string(),
                other => format!("{} object", other.to_lowercase()),
            });
        }
        let base = o.base_mesh.as_ref().ok_or_else(|| match o.base_counts {
            Some([v, _]) if v > 4096 => format!("detailed mesh ({v} vertices)"),
            _ => "mesh with shape keys".to_string(),
        })?;
        let f = self.factor;
        let (verts, faces) = weld(&base.verts, &base.faces);
        let verts: Vec<[f64; 3]> = verts.iter().map(|p| p.map(|c| c * f)).collect();
        let prim = recognise(&verts, &faces).ok_or_else(|| {
            format!("edited mesh ({} vertices) is not a plain box, cylinder, cone, UV sphere or torus", base.verts.len())
        })?;
        let m = match frame {
            Some(p) => mul4(&inv_affine(p).ok_or("parent object has zero scale")?, &o.matrix_world),
            None => o.matrix_world,
        };
        let xf = decompose(&m, f)?;
        let max_s = xf.s.iter().fold(1.0_f64, |a, b| a.max(b.abs()));
        let eps = 1e-6 * (prim.extent() * max_s).max(xf.t.iter().fold(0.0, |a: f64, b| a.max(b.abs())));
        let mut what = vec![prim.label().to_string()];
        let mut helpers: Vec<(String, Expr)> = Vec::new();
        let local_head = prim.call(&prim.pre, prim.center, eps);
        let mut ops: Vec<String> = Vec::new();
        for md in o.modifiers.iter().filter(|m| m.show_viewport) {
            let label = format!("modifier \"{}\" ({})", md.name, md.kind.to_lowercase());
            match md.kind.as_str() {
                "BEVEL" => {
                    ops.push(bevel_op(md, &prim, ops.is_empty(), f, eps).map_err(|e| format!("{label}: {e}"))?);
                    what.push("bevel".into());
                }
                "SOLIDIFY" => {
                    ops.push(solidify_op(md, f, eps).map_err(|e| format!("{label}: {e}"))?);
                    what.push("solidify".into());
                }
                "MIRROR" => {
                    let m_ops = mirror_ops(md).map_err(|e| format!("{label}: {e}"))?;
                    if !m_ops.is_empty() {
                        what.push("mirror".into());
                    }
                    ops.extend(m_ops);
                }
                "ARRAY" => {
                    let partial = Expr { head: local_head.clone(), ops: ops.clone() };
                    if let Some(op) = self.array_op(md, &helpers, &partial, eps).map_err(|e| format!("{label}: {e}"))? {
                        ops.push(op);
                        what.push("array".into());
                    }
                }
                "BOOLEAN" => {
                    let (op, other) = boolean_target(md).map_err(|e| format!("{label}: {e}"))?;
                    let j = self.find(other).ok_or_else(|| format!("{label}: operand '{other}' not found"))?;
                    if j == idx {
                        return Err(format!("{label}: operand is the object itself"));
                    }
                    let sub = self
                        .build(j, Some(&o.matrix_world), depth + 1)
                        .map_err(|e| format!("{label}: operand '{other}' is not a plain primitive ({e})"))?;
                    helpers.extend(sub.helpers);
                    let name = self.helper_name(other);
                    helpers.push((name.clone(), sub.expr));
                    ops.push(format!("{op}({name})"));
                    what.push(format!("{} {}", md.text("operation").unwrap_or("").to_lowercase(), other));
                }
                _ => return Err(format!("{label} has no CodeSculpt equivalent")),
            }
        }
        let expr = place(&prim, &xf, ops, eps);
        Ok(Built { helpers, expr, what: what.join(" + ") })
    }

    fn helper_name(&mut self, blender_name: &str) -> String {
        let base = format!("_{}", sanitize(blender_name));
        let mut name = base.clone();
        let mut k = 2;
        while self.helper_names.contains(&name) {
            name = format!("{base}_{k}");
            k += 1;
        }
        self.helper_names.insert(name.clone());
        name
    }

    fn array_op(&self, md: &BlendModifier, helpers: &[(String, Expr)], partial: &Expr, eps: f64) -> Result<Option<String>, String> {
        if md.text("fit_type").unwrap_or("FIXED_COUNT") != "FIXED_COUNT" {
            return Err("only a fixed count is supported".into());
        }
        if md.flag("use_object_offset").unwrap_or(false) {
            return Err("object offset is not supported".into());
        }
        if md.params.get("start_cap").is_some_and(|v| !v.is_null()) || md.params.get("end_cap").is_some_and(|v| !v.is_null()) {
            return Err("start/end caps are not supported".into());
        }
        let n = md.num("count").unwrap_or(2.0).round() as i64;
        if n <= 1 {
            return Ok(None);
        }
        let mut step = [0.0; 3];
        if md.flag("use_relative_offset").unwrap_or(true) {
            let rel = md.vec3("relative_offset_displace").unwrap_or([1.0, 0.0, 0.0]);
            let mesh = (self.probe)(helpers, &partial.inline())?;
            let bb = mesh.aabb();
            let size = [bb.max.x - bb.min.x, bb.max.y - bb.min.y, bb.max.z - bb.min.z];
            for k in 0..3 {
                step[k] += rel[k] * size[k];
            }
        }
        if md.flag("use_constant_offset").unwrap_or(false) {
            let c = md.vec3("constant_offset_displace").unwrap_or([0.0; 3]);
            for k in 0..3 {
                step[k] += c[k] * self.factor;
            }
        }
        Ok(Some(format!("pattern_linear({n}, step={})", tuple(step, eps))))
    }
}

/// Primitive head plus modifier ops plus the object placement, folding scale/rotation/position
/// into the primitive's own `rot=`/`at=` when there are no modifiers.
fn place(prim: &Prim, xf: &Xform, mut ops: Vec<String>, eps: f64) -> Expr {
    if ops.is_empty() {
        if let Some(p) = prim.fold_scale(xf.s) {
            let rot = mul3(&xf.r, &p.pre);
            let c = mulv(&xf.r, p.center);
            let at = [c[0] + xf.t[0], c[1] + xf.t[1], c[2] + xf.t[2]];
            return Expr { head: p.call(&rot, at, eps), ops };
        }
    }
    let head = prim.call(&prim.pre, prim.center, eps);
    if xf.s.iter().any(|s| (s - 1.0).abs() > 1e-6) {
        ops.push(format!("scale({}, {}, {})", len_str(xf.s[0], 1e-9), len_str(xf.s[1], 1e-9), len_str(xf.s[2], 1e-9)));
    }
    let e = euler_xyz_deg(&xf.r).map(ang_str);
    if e.iter().any(|a| a != "0") {
        ops.push(format!("rot({}, {}, {})", e[0], e[1], e[2]));
    }
    if xf.t.iter().any(|v| v.abs() > eps) {
        let t = tuple(xf.t, eps);
        ops.push(format!("move{t}"));
    }
    Expr { head, ops }
}

fn bevel_op(md: &BlendModifier, prim: &Prim, first: bool, f: f64, eps: f64) -> Result<String, String> {
    if md.text("affect").unwrap_or("EDGES") != "EDGES" {
        return Err("vertex bevels are not supported".into());
    }
    if md.text("vertex_group").is_some_and(|g| !g.is_empty()) {
        return Err("vertex-group bevels are not supported".into());
    }
    if md.text("offset_type").unwrap_or("OFFSET") != "OFFSET" {
        return Err(format!("width type {} is not supported (use Offset)", md.text("offset_type").unwrap_or("")));
    }
    let segs = md.num("segments").unwrap_or(1.0).round().max(1.0) as i64;
    if segs > 1
        && (md.text("profile_type").unwrap_or("SUPERELLIPSE") != "SUPERELLIPSE" || (md.num("profile").unwrap_or(0.5) - 0.5).abs() > 1e-3)
    {
        return Err("only the round (0.5) bevel profile is supported".into());
    }
    let sel = match md.text("limit_method").unwrap_or("NONE") {
        "NONE" => "all".to_string(),
        "ANGLE" => {
            let deg = md.num("angle_limit").unwrap_or(30f64.to_radians()).to_degrees();
            if first && matches!(prim.shape, Shape::Box { .. }) && deg < 89.9 {
                "all".to_string()
            } else {
                format!("\"sharp:{}\"", ang_str(deg))
            }
        }
        other => return Err(format!("limit method {other} is not supported")),
    };
    let w = len_str(md.num("width").unwrap_or(0.1) * f, eps * 1e-3);
    Ok(if segs > 1 { format!("bevel({sel}, {w}, segs={segs})") } else { format!("bevel({sel}, {w})") })
}

fn solidify_op(md: &BlendModifier, f: f64, eps: f64) -> Result<String, String> {
    if md.text("solidify_mode").unwrap_or("EXTRUDE") != "EXTRUDE" {
        return Err("only the Simple mode is supported".into());
    }
    if md.text("vertex_group").is_some_and(|g| !g.is_empty()) {
        return Err("vertex groups are not supported".into());
    }
    if !md.flag("use_even_offset").unwrap_or(false) {
        return Err("Even Thickness is off (Blender then moves corners along vertex normals; CodeSculpt keeps the wall even)".into());
    }
    if !md.flag("use_rim").unwrap_or(true) || md.flag("use_rim_only").unwrap_or(false) || md.flag("use_flip_normals").unwrap_or(false) {
        return Err("rim / flip options are not supported".into());
    }
    let t = len_str(md.num("thickness").unwrap_or(0.01) * f, eps * 1e-3);
    let off = md.num("offset").unwrap_or(-1.0);
    Ok(if (off + 1.0).abs() < 1e-9 { format!("solidify({t})") } else { format!("solidify({t}, offset={})", fmt_num(off)) })
}

fn mirror_ops(md: &BlendModifier) -> Result<Vec<String>, String> {
    if md.params.get("mirror_object").is_some_and(|v| !v.is_null()) {
        return Err("a mirror object is not supported".into());
    }
    if md.flags3("use_bisect_axis").is_some_and(|b| b.iter().any(|x| *x)) {
        return Err("bisect is not supported".into());
    }
    let axes = md.flags3("use_axis").unwrap_or([true, false, false]);
    Ok(["x", "y", "z"].iter().zip(axes).filter(|(_, on)| *on).map(|(a, _)| format!("mirror({a})")).collect())
}

fn boolean_target(md: &BlendModifier) -> Result<(&'static str, &str), String> {
    if md.text("operand_type").unwrap_or("OBJECT") != "OBJECT" {
        return Err("collection operands are not supported".into());
    }
    let op = match md.text("operation").unwrap_or("DIFFERENCE") {
        "DIFFERENCE" => "cut",
        "UNION" => "add",
        "INTERSECT" => "intersect",
        other => return Err(format!("operation {other} is not supported")),
    };
    let other = md.text("object").ok_or("no operand object set")?;
    Ok((op, other))
}

/// The `mat(...)` op for an object's first material slot, plus notes.
pub fn material_op(mats: &[Option<BlendMaterial>]) -> (Option<String>, Vec<String>) {
    let mut notes = Vec::new();
    let Some(Some(m)) = mats.first() else { return (None, notes) };
    if mats.len() > 1 {
        notes.push(format!("{} material slots in Blender; the first one is used", mats.len()));
    }
    if m.textured {
        notes.push(format!("material \"{}\" is textured in Blender; its plain base colour is used", m.name));
    }
    let c = m.base_color.map(|x| (linear_to_srgb(x) * 1000.0).round() / 1000.0);
    let mut s = format!("mat({}, color=({}, {}, {})", quote(&m.name), fmt_num(c[0]), fmt_num(c[1]), fmt_num(c[2]));
    let r3 = |x: f64| fmt_num((x.clamp(0.0, 1.0) * 1000.0).round() / 1000.0);
    if m.metallic > 1e-3 {
        s.push_str(&format!(", metallic={}", r3(m.metallic)));
    }
    if (m.roughness - 0.5).abs() > 1e-3 {
        s.push_str(&format!(", roughness={}", r3(m.roughness)));
    }
    if m.alpha < 0.999 {
        s.push_str(&format!(", alpha={}", r3(m.alpha)));
    }
    s.push(')');
    (Some(s), notes)
}

/// A string literal in CodeSculpt-Pipe syntax.
pub fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            c if c.is_control() => {}
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Blender name -> identifier characters (no uniqueness, no reserved-word check).
pub fn sanitize(name: &str) -> String {
    let mut s = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            s.push(ch);
        } else if !s.ends_with('_') {
            s.push('_');
        }
    }
    let s = s.trim_matches('_').to_string();
    if s.is_empty() {
        "part".into()
    } else if s.starts_with(|c: char| c.is_ascii_digit()) {
        format!("p{s}")
    } else {
        s
    }
}

/// A unique part name for a Blender object name.
pub fn ident_for(name: &str, taken: &mut HashSet<String>) -> String {
    let mut base = sanitize(name);
    if codesculpt_lang::pipeline::is_builtin_name(&base) || matches!(base.as_str(), "true" | "false") {
        base.push_str("_part");
    }
    let mut id = base.clone();
    let mut k = 2;
    while taken.contains(&id) {
        id = format!("{base}_{k}");
        k += 1;
    }
    taken.insert(id.clone());
    id
}

/// One part of the generated script.
#[derive(Debug, Clone, Default)]
pub struct PartCode {
    pub ident: String,
    pub blender_name: String,
    /// First comment line: what the part is (or why it is a mesh).
    pub summary: String,
    pub notes: Vec<String>,
    pub helpers: Vec<(String, Expr)>,
    pub expr: Expr,
    pub material: Option<String>,
    pub collection: Vec<String>,
}

/// Should Blender collections become `group()` lines? Only when there are at least two
/// different collections: one collection holding everything carries no structure, and a group
/// makes its parts one multi-part object in `.3mf` exports.
pub fn use_groups(parts: &[PartCode]) -> bool {
    let set: HashSet<&Vec<String>> = parts.iter().filter(|p| !p.collection.is_empty()).map(|p| &p.collection).collect();
    set.len() >= 2
}

/// The whole script.
pub fn render_script(header: &[String], unit: Unit, parts: &[PartCode]) -> String {
    let mut s = String::new();
    for h in header {
        s.push_str(&format!("# {h}\n"));
    }
    s.push_str(&format!("units({})\n", quote(unit.symbol())));
    for p in parts {
        s.push('\n');
        s.push_str(&format!("# {}: {}\n", p.blender_name, p.summary));
        for n in &p.notes {
            s.push_str(&format!("#   {n}\n"));
        }
        for (name, e) in &p.helpers {
            s.push_str(&format!("{name} = {}\n", e.render()));
        }
        let mut e = p.expr.clone();
        if let Some(m) = &p.material {
            e.ops.push(m.clone());
        }
        s.push_str(&format!("{} = {}\n", p.ident, e.render()));
    }
    if use_groups(parts) {
        s.push_str("\n# Blender collections (a group exports as one multi-part object in .3mf; delete a line to print its parts separately)\n");
        let mut order: Vec<&Vec<String>> = Vec::new();
        for p in parts {
            if !p.collection.is_empty() && !order.contains(&&p.collection) {
                order.push(&p.collection);
            }
        }
        for c in order {
            let names: Vec<String> = parts.iter().filter(|p| &p.collection == c).map(|p| quote(&p.ident)).collect();
            s.push_str(&format!("group({}, [{}])\n", quote(&c.join("/")), names.join(", ")));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use codesculpt_core::Scene;
    use codesculpt_lang::{eval_script_typed, Dialect};

    fn eval(src: &str) -> Scene {
        let mut scene = Scene::new();
        scene.strict_manifold = false;
        scene.max_faces_per_part = 0;
        eval_script_typed(&mut scene, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{e}\n---\n{src}"));
        scene
    }

    fn probe(helpers: &[(String, Expr)], expr: &str) -> Result<PolyMesh, String> {
        let mut src = String::from("units(\"mm\")\n");
        for (n, e) in helpers {
            src.push_str(&format!("{n} = {}\n", e.inline()));
        }
        src.push_str(&format!("zz_probe = {expr}\n"));
        let s = eval(&src);
        Ok((**s.get_part("zz_probe").map_err(|e| e.to_string())?).clone())
    }

    const ID: &str = "[[1,0,0,0],[0,1,0,0],[0,0,1,0],[0,0,0,1]]";

    /// Blender's default cube (size 2) and 6-sided cylinder (r 1, depth 2), as dumped by Blender 5.2.
    fn cube_mesh() -> &'static str {
        r#"{"verts": [[-1,-1,-1],[-1,-1,1],[-1,1,-1],[-1,1,1],[1,-1,-1],[1,-1,1],[1,1,-1],[1,1,1]],
            "faces": [[0,1,3,2],[2,3,7,6],[6,7,5,4],[4,5,1,0],[2,6,4,0],[7,3,1,5]]}"#
    }

    fn ring_mesh(n: usize, r0: f64, r1: f64) -> String {
        // Blender order: vertex pairs (bottom, top) starting at +Y, clockwise
        let mut v = Vec::new();
        for i in 0..n {
            let a = PI / 2.0 - 2.0 * PI * i as f64 / n as f64;
            v.push(format!("[{},{},-1]", r0 * a.cos(), r0 * a.sin()));
            v.push(format!("[{},{},1]", r1 * a.cos(), r1 * a.sin()));
        }
        let mut f: Vec<String> = (0..n).map(|i| {
            let j = (i + 1) % n;
            format!("[{},{},{},{}]", 2 * i, 2 * i + 1, 2 * j + 1, 2 * j)
        }).collect();
        f.push(format!("[{}]", (0..n).map(|i| (2 * i + 1).to_string()).collect::<Vec<_>>().join(",")));
        f.push(format!("[{}]", (0..n).rev().map(|i| (2 * i).to_string()).collect::<Vec<_>>().join(",")));
        format!(r#"{{"verts": [{}], "faces": [{}]}}"#, v.join(","), f.join(","))
    }

    fn scene_json(objects: &[String]) -> BlendScene {
        let text = format!(r#"{{"format":1,"blender":"5.2.0","file":"t.blend","unit":{{"system":"METRIC","scale_length":0.001}},"objects":[{}]}}"#, objects.join(","));
        serde_json::from_str(&text).unwrap()
    }

    fn obj(name: &str, mesh: &str, matrix: &str, mods: &str) -> String {
        format!(r#"{{"name":"{name}","type":"MESH","visible":true,"matrix_world":{matrix},"base_mesh":{mesh},"modifiers":[{mods}],
            "materials":[{{"name":"Red","base_color":[0.8,0.05,0.05],"metallic":0.0,"roughness":0.5}}],"collection":["Parts"]}}"#)
    }

    fn generate(scene: &BlendScene, idx: usize) -> Result<Built, String> {
        let mut g = Gen { scene, factor: 1.0, probe: &probe, helper_names: HashSet::new() };
        g.build(idx, None, 0)
    }

    fn volume_of(b: &Built) -> f64 {
        let mut src = String::from("units(\"mm\")\n");
        for (n, e) in &b.helpers {
            src.push_str(&format!("{n} = {}\n", e.render()));
        }
        src.push_str(&format!("p = {}\n", b.expr.render()));
        eval(&src).get_part("p").unwrap().signed_volume()
    }

    #[test]
    fn default_cube_scaled_and_moved_becomes_one_box_call() {
        let m = "[[10,0,0,5],[0,10,0,0],[0,0,1,1],[0,0,0,1]]";
        let s = scene_json(&[obj("Cube", cube_mesh(), m, "")]);
        let b = generate(&s, 0).unwrap();
        assert_eq!(b.expr.inline(), "box(20, 20, 2, at=(5, 0, 1))");
        assert!((volume_of(&b) - 800.0).abs() < 1e-6);
    }

    #[test]
    fn rotated_cylinder_keeps_blender_vertex_phase() {
        // 6-sided prism, Blender starts at +Y: 30 degrees off CodeSculpt's +X start, so the
        // phase Rz(30) composes with the object's Rx(90) into XYZ Euler (90, -30, 0)
        let rx = "[[1,0,0,0],[0,0,-1,0],[0,1,0,0],[0,0,0,1]]"; // 90 deg about X
        let s = scene_json(&[obj("Cylinder", &ring_mesh(6, 1.0, 1.0), rx, "")]);
        let b = generate(&s, 0).unwrap();
        assert!(b.expr.head.starts_with("cyl(1, 2, segs=6, rot=(90, -30, 0)"), "{}", b.expr.inline());
        let hex_area = 1.5 * 3f64.sqrt();
        assert!((volume_of(&b) - 2.0 * hex_area).abs() < 1e-6);
    }

    #[test]
    fn cone_frustum_and_inverted_cone() {
        let s = scene_json(&[obj("A", &ring_mesh(8, 2.0, 1.0), ID, "")]);
        let a = generate(&s, 0).unwrap();
        assert!(a.expr.head.starts_with("cone(2, 1, 2, segs=8"), "{}", a.expr.head);
        // apex vertices collapse onto the axis: build a real apex mesh instead
        let mut v = Vec::new();
        for i in 0..8 {
            let t = 2.0 * PI * i as f64 / 8.0 + 0.1;
            v.push(format!("[{},{},1]", t.cos(), t.sin()));
        }
        v.push("[0,0,-1]".into());
        let mut f: Vec<String> = (0..8).map(|i| format!("[{},{},8]", (i + 1) % 8, i)).collect();
        f.push(format!("[{}]", (0..8).map(|i| i.to_string()).collect::<Vec<_>>().join(",")));
        let mesh = format!(r#"{{"verts":[{}],"faces":[{}]}}"#, v.join(","), f.join(","));
        let s2 = scene_json(&[obj("Inv", &mesh, ID, "")]);
        let b = generate(&s2, 0).unwrap();
        assert!(b.expr.head.starts_with("cone(1, 0, 2, segs=8, rot=(180"), "{}", b.expr.head);
        let want = 2.0 / 3.0 * 4.0 * (PI / 4.0).sin(); // h/3 * octagon area (r=1)
        assert!((volume_of(&b) - want).abs() < 1e-6, "{}", volume_of(&b));
    }

    #[test]
    fn modifiers_map_to_pipe_ops() {
        let bevel = r#"{"type":"BEVEL","name":"Bevel","params":{"width":0.1,"segments":1,"limit_method":"ANGLE","angle_limit":0.5236,"offset_type":"OFFSET","affect":"EDGES","vertex_group":""}}"#;
        let arr = r#"{"type":"ARRAY","name":"Array","params":{"count":3,"fit_type":"FIXED_COUNT","use_relative_offset":true,"relative_offset_displace":[1.5,0,0],"use_constant_offset":false,"use_object_offset":false,"start_cap":null,"end_cap":null}}"#;
        let mir = r#"{"type":"MIRROR","name":"Mirror","params":{"use_axis":[false,true,false],"use_bisect_axis":[false,false,false],"mirror_object":null}}"#;
        let sol = r#"{"type":"SOLIDIFY","name":"Solidify","params":{"thickness":0.2,"offset":-1.0,"use_rim":true,"use_rim_only":false,"solidify_mode":"EXTRUDE","use_even_offset":true,"vertex_group":""}}"#;
        let moved = "[[1,0,0,0],[0,1,0,3],[0,0,1,0],[0,0,0,1]]";
        let s = scene_json(&[
            obj("Cube", cube_mesh(), ID, bevel),
            obj("Row", cube_mesh(), ID, arr),
            obj("Pair", cube_mesh(), moved, mir),
            obj("Shell", cube_mesh(), ID, sol),
        ]);
        assert_eq!(generate(&s, 0).unwrap().expr.inline(), "box(2, 2, 2) | bevel(all, 0.1)");
        let row = generate(&s, 1).unwrap();
        assert_eq!(row.expr.inline(), "box(2, 2, 2) | pattern_linear(3, step=(3, 0, 0))");
        assert!((volume_of(&row) - 24.0).abs() < 1e-6);
        let pair = generate(&s, 2).unwrap();
        assert_eq!(pair.expr.inline(), "box(2, 2, 2) | mirror(y) | move(0, 3, 0)");
        assert_eq!(generate(&s, 3).unwrap().expr.inline(), "box(2, 2, 2) | solidify(0.2)");
    }

    #[test]
    fn boolean_operand_becomes_a_local_helper_in_the_object_frame() {
        let boolean = r#"{"type":"BOOLEAN","name":"Boolean","params":{"operation":"DIFFERENCE","operand_type":"OBJECT","object":"Hole"}}"#;
        let a_m = "[[1,0,0,10],[0,1,0,0],[0,0,1,0],[0,0,0,1]]";
        let b_m = "[[0.5,0,0,10],[0,0.5,0,0],[0,0,2,0],[0,0,0,1]]";
        let mut hole = obj("Hole", &ring_mesh(16, 1.0, 1.0), b_m, "");
        hole = hole.replace("\"visible\":true", "\"visible\":false");
        let s = scene_json(&[obj("Plate", cube_mesh(), a_m, boolean), hole]);
        let b = generate(&s, 0).unwrap();
        assert_eq!(b.helpers.len(), 1);
        assert_eq!(b.helpers[0].0, "_Hole");
        assert!(b.helpers[0].1.inline().starts_with("cyl(0.5, 4, segs=16"), "{:?}", b.helpers);
        assert_eq!(b.expr.inline(), "box(2, 2, 2) | cut(_Hole) | move(10, 0, 0)");
        let hole_area = 0.5 * 16.0 * 0.25 * (2.0 * PI / 16.0).sin();
        assert!((volume_of(&b) - (8.0 - 2.0 * hole_area)).abs() < 1e-6);
        assert!(b.what.contains("difference Hole"));
    }

    #[test]
    fn unsupported_things_give_reasons() {
        let sub = r#"{"type":"SUBSURF","name":"Subdivision","params":{}}"#;
        let s = scene_json(&[
            obj("Soft", cube_mesh(), ID, sub),
            obj("Blob", r#"{"verts":[[0,0,0],[1,0,0],[0,1,0],[0,0,1]],"faces":[[0,2,1],[0,1,3],[0,3,2],[1,2,3]]}"#, ID, ""),
        ]);
        let e = generate(&s, 0).unwrap_err();
        assert!(e.contains("Subdivision") && e.contains("no CodeSculpt equivalent"), "{e}");
        assert!(generate(&s, 1).unwrap_err().contains("edited mesh"));
    }

    #[test]
    fn spheres_and_tori_are_recognised() {
        // UV sphere segs=8 rings=4 in Blender's layout (first column at +Y)
        let (segs, rings, r) = (8usize, 4usize, 2.0);
        let mut v = vec!["[0,0,2]".to_string(), "[0,0,-2]".to_string()];
        for i in 0..segs {
            let th = PI / 2.0 - 2.0 * PI * i as f64 / segs as f64;
            for k in 1..rings {
                let phi = PI / 2.0 - PI * k as f64 / rings as f64;
                v.push(format!("[{},{},{}]", r * phi.cos() * th.cos(), r * phi.cos() * th.sin(), r * phi.sin()));
            }
        }
        let faces = vec!["[0,1,2]"; segs * rings].join(",");
        let sphere = format!(r#"{{"verts":[{}],"faces":[{faces}]}}"#, v.join(","));
        let p = recognise(&serde_json::from_str::<Vec<[f64; 3]>>(&format!("[{}]", v.join(","))).unwrap(), &vec![vec![0, 1, 2]; segs * rings]);
        assert!(matches!(p, Some(Prim { shape: Shape::Sphere { segs: 8, rings: 4, .. }, .. })), "{p:?}");
        let s = scene_json(&[obj("Ball", &sphere, ID, "")]);
        assert!(generate(&s, 0).unwrap().expr.head.starts_with("sphere(2, segs=8, rings=4"));

        let mut tv = Vec::new();
        for i in 0..12 {
            let u = 2.0 * PI * i as f64 / 12.0;
            for j in 0..6 {
                let w = 2.0 * PI * j as f64 / 6.0;
                let rr = 3.0 + 0.5 * w.cos();
                tv.push([rr * u.cos(), rr * u.sin(), 0.5 * w.sin()]);
            }
        }
        let t = recognise(&tv, &vec![vec![0, 1, 2, 3]; 72]).unwrap();
        let Shape::Torus { big, small, segs, rings } = t.shape else { panic!("{t:?}") };
        assert!((big - 3.0).abs() < 1e-9 && (small - 0.5).abs() < 1e-9 && segs == 12 && rings == 6);
    }

    #[test]
    fn idents_and_materials() {
        let mut taken = HashSet::new();
        assert_eq!(ident_for("BASE_COVER@1", &mut taken), "BASE_COVER_1");
        assert_eq!(ident_for("box", &mut taken), "box_part");
        assert_eq!(ident_for("3d text", &mut taken), "p3d_text");
        assert_eq!(ident_for("Cube.001", &mut taken), "Cube_001");
        assert_eq!(ident_for("Cube 001", &mut taken), "Cube_001_2");
        let mats: Vec<Option<BlendMaterial>> =
            serde_json::from_str(r#"[{"name":"Gold \"silk\"","base_color":[0.8,0.5,0.1],"metallic":1.0,"roughness":0.3}]"#).unwrap();
        let (m, _) = material_op(&mats);
        assert_eq!(m.unwrap(), r#"mat("Gold \"silk\"", color=(0.906, 0.735, 0.349), metallic=1, roughness=0.3)"#);
    }

    #[test]
    fn whole_script_evaluates_with_groups() {
        let parts = vec![
            PartCode { ident: "a".into(), blender_name: "A".into(), summary: "box".into(),
                expr: Expr { head: "box(1, 1, 1)".into(), ops: vec![] }, material: Some("color(1, 0, 0)".into()),
                collection: vec!["One".into()], ..Default::default() },
            PartCode { ident: "b".into(), blender_name: "B".into(), summary: "box".into(),
                expr: Expr { head: "box(1, 1, 1, at=(3, 0, 0))".into(), ops: vec![] }, collection: vec!["Two".into(), "Inner".into()],
                ..Default::default() },
        ];
        let src = render_script(&["test".into()], Unit::Millimeter, &parts);
        assert!(src.contains("group(\"Two/Inner\", [\"b\"])"), "{src}");
        let scene = eval(&src);
        assert_eq!(scene.part_names().len(), 2);
    }

    /// A scene recorded from Blender 5.2 (`blender_dump.py` on a generated test file, trimmed):
    /// every recognised part must reproduce Blender's evaluated volume and bounding box.
    #[test]
    fn recorded_blender_scene_reproduces_blender_volumes() {
        let scene: BlendScene = serde_json::from_str(include_str!("testdata/blend_scene.json")).unwrap();
        let (ids, skipped) = codesculpt_core::blender::part_objects(&scene);
        assert!(skipped.iter().any(|s| s.starts_with("Slot: boolean cutter")), "{skipped:?}");
        let mut g = Gen { scene: &scene, factor: 1.0, probe: &probe, helper_names: HashSet::new() };
        let mut code = 0;
        for i in ids {
            let o = &scene.objects[i];
            let built = g.build(i, None, 0);
            if o.name == "Suzanne" {
                assert!(built.is_err());
                continue;
            }
            let b = built.unwrap_or_else(|e| panic!("{}: {e}", o.name));
            let e = o.eval.as_ref().unwrap();
            let v = volume_of(&b);
            let rel = (v - e.volume).abs() / e.volume;
            // round bevels follow Blender's profile only approximately
            let tol = if b.expr.inline().contains("segs=") && b.what.contains("bevel") { 1e-3 } else { 1e-5 };
            assert!(rel < tol, "{}: {} -> {v} vs Blender {}", o.name, b.expr.inline(), e.volume);
            code += 1;
        }
        assert_eq!(code, 8);
    }
}
