//! Offsets, fillets and chamfers of sketches.
//!
//! `offset` moves every edge out (or in) and joins the moved edges with arcs or mitres; the raw
//! rings it gives may cross themselves where the shape is thinner than the offset, and the
//! overlay keeps the region whose winding number is above zero, which is the true offset.
//!
//! `fillet` and `chamfer` work corner by corner, like a CAD sketch fillet. A corner is a point
//! where the outline turns more than [`SHARP_TURN`]; runs of gentler turns are curves (a circle
//! of 32 points). The fillet circle at a corner is tangent to the two curves leaving it: its
//! centre is where the curves moved inwards by `r` meet. Each corner may use at most half of each
//! curve to its neighbouring corners, so fillets never run into each other; where `r` does not
//! fit, the corner gets the largest radius that does (and the caller is told). Holes and thin
//! parts are kept, unlike rounding by offsetting in and out.

use super::overlay::{fill, Fill};
use super::{dist, Pt, Sketch};
use std::f64::consts::{PI, TAU};

/// Corners turning more than this (radians) are rounded by `fillet` and `chamfer`.
pub const SHARP_TURN: f64 = 20.0 * PI / 180.0;
/// A seam corner (where a boolean's operands meet) is rounded when it turns more than this.
const MIN_SEAM_TURN: f64 = 2.0 * PI / 180.0;

fn sub(a: Pt, b: Pt) -> Pt {
    (a.0 - b.0, a.1 - b.1)
}

fn unit(v: Pt) -> Pt {
    let l = v.0.hypot(v.1);
    if l > 0.0 {
        (v.0 / l, v.1 / l)
    } else {
        (0.0, 0.0)
    }
}

/// Signed turn at `b` going `a -> b -> c` (radians, left positive).
fn turn(a: Pt, b: Pt, c: Pt) -> f64 {
    let (e1, e2) = (sub(b, a), sub(c, b));
    (e1.0 * e2.1 - e1.1 * e2.0).atan2(e1.0 * e2.0 + e1.1 * e2.1)
}

fn rot(v: Pt, a: f64) -> Pt {
    let (s, c) = a.sin_cos();
    (v.0 * c - v.1 * s, v.0 * s + v.1 * c)
}

fn arc_steps(angle: f64, segs_per_turn: usize) -> usize {
    ((angle.abs() / TAU) * segs_per_turn as f64).ceil().max(1.0) as usize
}

/// Every edge moved `d` outwards (inwards when negative), corners joined by arcs (`round`) or
/// mitres (cut square past 4 x `d`), `segs_per_turn` points per full turn of an arc.
pub fn offset(sk: &Sketch, d: f64, round: bool, segs_per_turn: usize) -> Sketch {
    if d == 0.0 || sk.is_empty() {
        return Sketch { rings: sk.rings.clone(), seams: Vec::new() };
    }
    let raw: Vec<Vec<Pt>> = sk.rings.iter().map(|r| offset_ring(r, d, round, segs_per_turn)).collect();
    fill(&raw, Fill::Positive)
}

fn offset_ring(r: &[Pt], d: f64, round: bool, segs_per_turn: usize) -> Vec<Pt> {
    let n = r.len();
    let mut out = Vec::with_capacity(n * 2);
    // outward normal of the edge leaving point i (material is on the left)
    let normal = |i: usize| {
        let e = unit(sub(r[(i + 1) % n], r[i]));
        (e.1, -e.0)
    };
    for (i, &v) in r.iter().enumerate() {
        let (n_in, n_out) = (normal((i + n - 1) % n), normal(i));
        let p1 = (v.0 + d * n_in.0, v.1 + d * n_in.1);
        let p2 = (v.0 + d * n_out.0, v.1 + d * n_out.1);
        let t = n_in.0 * n_out.1 - n_in.1 * n_out.0;
        let c = n_in.0 * n_out.0 + n_in.1 * n_out.1;
        if t.abs() < 1e-12 && c > 0.0 {
            out.push(p1);
        } else if t * d > 0.0 {
            // the moved edges part: join them round the outside of the corner
            let phi = t.atan2(c);
            if round {
                let steps = arc_steps(phi, segs_per_turn);
                for k in 0..=steps {
                    let nk = rot(n_in, phi * k as f64 / steps as f64);
                    out.push((v.0 + d * nk.0, v.1 + d * nk.1));
                }
            } else {
                let m = 1.0 + c;
                let q = (v.0 + d * (n_in.0 + n_out.0) / m, v.1 + d * (n_in.1 + n_out.1) / m);
                if m > 1e-9 && dist(q, v) <= 4.0 * d.abs() {
                    out.push(q);
                } else {
                    out.extend([p1, p2]);
                }
            }
        } else {
            // the moved edges overlap: a small loop through the corner, which the positive fill drops
            out.extend([p1, v, p2]);
        }
    }
    out
}

/// How a corner is cut.
#[derive(Clone, Copy)]
enum Cut {
    Fillet(f64),
    Chamfer(f64),
}

/// Corners that could not take the full size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CornerReport {
    /// Corners rounded or cut smaller than asked (the curves next to them are too short).
    pub reduced: usize,
    /// Corners left sharp (no fillet fits at all).
    pub skipped: usize,
    /// Corners rounded or cut.
    pub done: usize,
}

/// Round corners with radius `r`: every corner, or with `seams_only` the corners where a
/// boolean's two operands meet (as recorded in the sketch).
pub fn fillet(sk: &Sketch, r: f64, seams_only: bool, segs_per_turn: usize) -> (Sketch, CornerReport) {
    corners(sk, Cut::Fillet(r), seams_only, segs_per_turn)
}

/// Cut corners off `d` back along each side (see [`fillet`]).
pub fn chamfer(sk: &Sketch, d: f64, seams_only: bool) -> (Sketch, CornerReport) {
    corners(sk, Cut::Chamfer(d), seams_only, 4)
}

fn corners(sk: &Sketch, cut: Cut, seams_only: bool, segs_per_turn: usize) -> (Sketch, CornerReport) {
    let mut rep = CornerReport::default();
    let size = match cut {
        Cut::Fillet(r) | Cut::Chamfer(r) => r,
    };
    if size <= 0.0 || sk.is_empty() {
        return (Sketch { rings: sk.rings.clone(), seams: Vec::new() }, rep);
    }
    let mut changed = false;
    let rings: Vec<Vec<Pt>> = sk
        .rings
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let seam = if seams_only { Some(sk.seams.get(i).map(Vec::as_slice).unwrap_or(&[])) } else { None };
            let out = corner_ring(r, seam, cut, segs_per_turn, &mut rep);
            changed |= out.len() != r.len() || out != *r;
            out
        })
        .collect();
    if !changed {
        return (Sketch { rings: sk.rings.clone(), seams: Vec::new() }, rep);
    }
    (fill(&rings, Fill::Positive), rep)
}

/// One side of a corner: points from the corner along the ring (backwards or forwards), cut off
/// at `limit` arc length. `idx[k]` is the ring index of point `k` (the cut-off end has the index
/// of the ring point after it, which is not removed).
struct Run {
    pts: Vec<Pt>,
    idx: Vec<usize>,
}

fn run(r: &[Pt], c: usize, dir: isize, limit: f64) -> Run {
    let n = r.len() as isize;
    let mut pts = vec![r[c]];
    let mut idx = vec![c];
    let mut len = 0.0;
    let mut k = c as isize;
    for _ in 0..r.len() {
        let nk = (k + dir).rem_euclid(n);
        let (a, b) = (r[k as usize], r[nk as usize]);
        let l = dist(a, b);
        if len + l >= limit {
            let t = if l > 0.0 { (limit - len) / l } else { 0.0 };
            pts.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            idx.push(nk as usize);
            break;
        }
        len += l;
        pts.push(b);
        idx.push(nk as usize);
        k = nk;
    }
    Run { pts, idx }
}

/// The run moved `r` to the `side` (+1 left of the run's direction), as a polyline: arcs where
/// the moved segments part, mitre points where they overlap.
fn offset_run(p: &[Pt], side: f64, r: f64) -> Vec<Pt> {
    let m = p.len();
    let nrm = |i: usize| {
        let e = unit(sub(p[i + 1], p[i]));
        (-e.1 * side, e.0 * side)
    };
    let mut out = Vec::with_capacity(m * 2);
    let first = nrm(0);
    out.push((p[0].0 + r * first.0, p[0].1 + r * first.1));
    for (i, &v) in p.iter().enumerate().take(m - 1).skip(1) {
        let (a, b) = (nrm(i - 1), nrm(i));
        let t = a.0 * b.1 - a.1 * b.0;
        let c = a.0 * b.0 + a.1 * b.1;
        // the run turns away from the moved side: the moved segments part
        if t * side > 1e-12 {
            let phi = t.atan2(c);
            let steps = arc_steps(phi, 64);
            for k in 0..=steps {
                let nk = rot(a, phi * k as f64 / steps as f64);
                out.push((v.0 + r * nk.0, v.1 + r * nk.1));
            }
        } else {
            let mm = 1.0 + c;
            if mm > 1e-6 {
                out.push((v.0 + r * (a.0 + b.0) / mm, v.1 + r * (a.1 + b.1) / mm));
            } else {
                out.push((v.0 + r * a.0, v.1 + r * a.1));
            }
        }
    }
    let last = nrm(m - 2);
    out.push((p[m - 1].0 + r * last.0, p[m - 1].1 + r * last.1));
    out
}

/// Where polylines `a` and `b` first meet (least distance along both): the point.
fn first_meet(a: &[Pt], b: &[Pt]) -> Option<Pt> {
    let mut best: Option<(f64, Pt)> = None;
    let mut sa = 0.0;
    for i in 0..a.len().saturating_sub(1) {
        let (p, q) = (a[i], a[i + 1]);
        let la = dist(p, q);
        let mut sb = 0.0;
        for j in 0..b.len().saturating_sub(1) {
            let (r, s) = (b[j], b[j + 1]);
            let lb = dist(r, s);
            if best.is_some_and(|(d, _)| sa + sb >= d) {
                break;
            }
            let den = (q.0 - p.0) * (s.1 - r.1) - (q.1 - p.1) * (s.0 - r.0);
            if den.abs() > 1e-300 {
                let t = ((r.0 - p.0) * (s.1 - r.1) - (r.1 - p.1) * (s.0 - r.0)) / den;
                let u = ((r.0 - p.0) * (q.1 - p.1) - (r.1 - p.1) * (q.0 - p.0)) / den;
                let e = 1e-9;
                if (-e..=1.0 + e).contains(&t) && (-e..=1.0 + e).contains(&u) {
                    let key = sa + t.clamp(0.0, 1.0) * la + sb + u.clamp(0.0, 1.0) * lb;
                    if best.is_none_or(|(d, _)| key < d) {
                        best = Some((key, (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t)));
                    }
                }
            }
            sb += lb;
        }
        sa += la;
    }
    best.map(|b| b.1)
}

/// Closest point of the run to `c`: (segment, point).
fn foot(p: &[Pt], c: Pt) -> (usize, Pt) {
    let mut best = (f64::INFINITY, 0usize, p[0]);
    for i in 0..p.len() - 1 {
        let (a, b) = (p[i], p[i + 1]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 0.0 { (((c.0 - a.0) * dx + (c.1 - a.1) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
        let q = (a.0 + dx * t, a.1 + dy * t);
        let d = dist(q, c);
        // ties go to the segment nearer the corner
        if d < best.0 - 1e-12 * (1.0 + d) {
            best = (d, i, q);
        }
    }
    (best.1, best.2)
}

/// The point `s` along the run (clamped to its end): (segment, point).
fn along(p: &[Pt], s: f64) -> (usize, Pt) {
    let mut len = 0.0;
    for i in 0..p.len() - 1 {
        let l = dist(p[i], p[i + 1]);
        if len + l >= s {
            let t = if l > 0.0 { (s - len) / l } else { 0.0 };
            return (i, (p[i].0 + (p[i + 1].0 - p[i].0) * t, p[i].1 + (p[i + 1].1 - p[i].1) * t));
        }
        len += l;
    }
    (p.len() - 2, p[p.len() - 1])
}

/// One corner's replacement: ring points `first..=last` (cyclic) become `pts`.
struct Patch {
    first: usize,
    pts: Vec<Pt>,
    count: usize,
}

fn corner_ring(r: &[Pt], seam: Option<&[bool]>, cut: Cut, segs_per_turn: usize, rep: &mut CornerReport) -> Vec<Pt> {
    let n = r.len();
    if n < 3 {
        return r.to_vec();
    }
    let turns: Vec<f64> = (0..n).map(|i| turn(r[(i + n - 1) % n], r[i], r[(i + 1) % n])).collect();
    let is_seam = |i: usize| seam.is_some_and(|s| s.get(i).copied().unwrap_or(false)) && turns[i].abs() > MIN_SEAM_TURN;
    let breaks: Vec<usize> = (0..n).filter(|&i| turns[i].abs() > SHARP_TURN || is_seam(i)).collect();
    let targets: Vec<usize> = match seam {
        Some(_) => (0..n).filter(|&i| is_seam(i)).collect(),
        None => (0..n).filter(|&i| turns[i].abs() > SHARP_TURN).collect(),
    };
    if targets.is_empty() {
        return r.to_vec();
    }
    // arc length from point 0 to each point, and round the whole ring
    let mut s = vec![0.0; n + 1];
    for i in 0..n {
        s[i + 1] = s[i] + dist(r[i], r[(i + 1) % n]);
    }
    let perimeter = s[n];
    let span = |from: usize, to: usize| {
        let d = s[to] - s[from];
        if to == from {
            perimeter
        } else if d > 0.0 {
            d
        } else {
            d + perimeter
        }
    };
    let mut patches = Vec::new();
    for &c in &targets {
        let bi = breaks.binary_search(&c).unwrap_or(0);
        let prev = breaks[(bi + breaks.len() - 1) % breaks.len()];
        let next = breaks[(bi + 1) % breaks.len()];
        let back = run(r, c, -1, span(prev, c) / 2.0);
        let fwd = run(r, c, 1, span(c, next) / 2.0);
        if back.pts.len() < 2 || fwd.pts.len() < 2 {
            rep.skipped += 1;
            continue;
        }
        let side = turns[c].signum();
        let made = match cut {
            Cut::Fillet(radius) => fillet_corner(&back, &fwd, side, radius, segs_per_turn, rep),
            Cut::Chamfer(d) => {
                let lim = |p: &[Pt]| p.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>();
                let dd = d.min(lim(&back.pts)).min(lim(&fwd.pts));
                if dd < d * (1.0 - 1e-9) {
                    rep.reduced += 1;
                }
                let (ia, ta) = along(&back.pts, dd);
                let (ib, tb) = along(&fwd.pts, dd);
                Some((ia, ib, vec![ta, tb]))
            }
        };
        let Some((ia, ib, pts)) = made else {
            rep.skipped += 1;
            continue;
        };
        rep.done += 1;
        // segment k of a run lies between its points k and k + 1: points 0..=k go
        let first = back.idx[ia];
        patches.push(Patch { first, pts, count: ia + ib + 1 });
    }
    if patches.is_empty() {
        return r.to_vec();
    }
    // rebuild from the first patch's start so no patch wraps round the end of the walk
    let mut owner: Vec<Option<usize>> = vec![None; n];
    for (pi, p) in patches.iter().enumerate() {
        for k in 0..p.count {
            owner[(p.first + k) % n] = Some(pi);
        }
    }
    let start = patches[0].first;
    let mut out: Vec<Pt> = Vec::with_capacity(n + patches.iter().map(|p| p.pts.len()).sum::<usize>());
    for k in 0..n {
        let i = (start + k) % n;
        match owner[i] {
            Some(pi) if patches[pi].first == i => out.extend_from_slice(&patches[pi].pts),
            Some(_) => {}
            None => out.push(r[i]),
        }
    }
    // patches that meet leave doubled points
    let tol = super::scale_of(r) * 1e-12;
    out.dedup_by(|a, b| dist(*a, *b) <= tol);
    while out.len() > 1 && dist(out[0], out[out.len() - 1]) <= tol {
        out.pop();
    }
    out
}

/// The fillet at a corner between runs `back` and `fwd` (both start at the corner), turning to
/// `side`: (last segment of `back` used, last segment of `fwd` used, points from tangent to
/// tangent). The radius shrinks to fit when the runs are too short.
fn fillet_corner(back: &Run, fwd: &Run, side: f64, radius: f64, segs_per_turn: usize, rep: &mut CornerReport) -> Option<(usize, usize, Vec<Pt>)> {
    let try_r = |r: f64| -> Option<(usize, usize, Vec<Pt>)> {
        // the centre lies `r` to the turn's side of both runs; `back` runs against the ring
        let oa = offset_run(&back.pts, -side, r);
        let ob = offset_run(&fwd.pts, side, r);
        let c = first_meet(&oa, &ob)?;
        let (ia, ta) = foot(&back.pts, c);
        let (ib, tb) = foot(&fwd.pts, c);
        let (u, w) = (sub(ta, c), sub(tb, c));
        let mut phi = (u.0 * w.1 - u.1 * w.0).atan2(u.0 * w.0 + u.1 * w.1);
        if phi * side < 0.0 {
            phi += TAU * side;
        }
        let rad = u.0.hypot(u.1);
        if rad.is_nan() || rad <= 0.0 || (rad - r).abs() > r * 1e-3 + 1e-12 {
            return None;
        }
        let steps = arc_steps(phi, segs_per_turn);
        let mut pts = Vec::with_capacity(steps + 1);
        for k in 0..=steps {
            let v = rot(u, phi * k as f64 / steps as f64);
            pts.push((c.0 + v.0, c.1 + v.1));
        }
        // the ends exactly on the tangent points
        pts[0] = ta;
        pts[steps] = tb;
        Some((ia, ib, pts))
    };
    if let Some(f) = try_r(radius) {
        return Some(f);
    }
    // too big for the runs: the largest radius whose tangent points stay on them
    let theta = turn(back.pts[1], back.pts[0], fwd.pts[1]).abs();
    let len = |p: &[Pt]| p.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>();
    let reach = len(&back.pts).min(len(&fwd.pts));
    let mut r = radius.min(reach / (theta / 2.0).tan().max(1e-12)) * 0.999;
    for _ in 0..12 {
        if let Some(f) = try_r(r) {
            rep.reduced += 1;
            return Some(f);
        }
        r *= 0.7;
    }
    None
}
