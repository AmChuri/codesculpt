//! Curves & 2D Sketch Extrusion with Holes:
//! - Bezier & clamped uniform B-Spline / NURBS 3D curve evaluators (Cox-de Boor)
//! - 2D polygon extrusion with arbitrary inner holes (mutual-visibility bridge + ear-clipping)
//! - Variable-scale & twist 3D rail sweep (`make_sweep_advanced`)

use crate::analytic::{AnalyticSurface, SurfaceRef};
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::{smallvec, SmallVec};

/// Evaluate a Bezier curve (De Casteljau) across `segs` segments.
pub fn eval_bezier_3d(ctrl: &[Vec3], segs: usize) -> Result<Vec<Vec3>, String> {
    if ctrl.len() < 2 {
        return Err("bezier requires at least 2 control points".into());
    }
    if ctrl.len() > 64 {
        return Err("bezier exceeds 64 control points".into());
    }
    let segs = segs.clamp(4, 128);
    let mut out = Vec::with_capacity(segs + 1);
    let mut work = Vec::with_capacity(ctrl.len());
    for i in 0..=segs {
        let t = (i as f64) / (segs as f64);
        work.clear();
        work.extend_from_slice(ctrl);
        let mut n = work.len();
        while n > 1 {
            for j in 0..(n - 1) {
                work[j] = work[j] * (1.0 - t) + work[j + 1] * t;
            }
            n -= 1;
        }
        out.push(work[0]);
    }
    Ok(out)
}

/// Evaluate a clamped uniform B-Spline / NURBS curve (Cox-de Boor) of `degree` (1..=5).
pub fn eval_nurbs_3d(ctrl: &[Vec3], weights: Option<&[f64]>, degree: usize, segs: usize) -> Result<Vec<Vec3>, String> {
    let n = ctrl.len();
    if n < 2 {
        return Err("nurbs requires at least 2 control points".into());
    }
    if n > 128 {
        return Err("nurbs exceeds 128 control points".into());
    }
    let p = degree.clamp(1, (n - 1).min(5));
    let segs = segs.clamp(4, 128);

    // Clamped uniform knot vector of length n + p + 1
    let m = n + p;
    let mut knots = vec![0.0f64; m + 1];
    let internal = m - 2 * p;
    for (i, knot) in knots.iter_mut().enumerate().take(m + 1) {
        if i <= p {
            *knot = 0.0;
        } else if i >= m - p {
            *knot = 1.0;
        } else {
            *knot = ((i - p) as f64) / (internal.max(1) as f64);
        }
    }

    let mut out = Vec::with_capacity(segs + 1);
    for s in 0..=segs {
        let u = if s == segs { 1.0 - 1e-12 } else { (s as f64) / (segs as f64) };
        // Cox-de Boor basis evaluation
        let mut basis = vec![0.0f64; n];
        for i in 0..n {
            if u >= knots[i] && u < knots[i + 1] {
                basis[i] = 1.0;
            }
        }
        for d in 1..=p {
            let mut next = vec![0.0f64; n];
            for i in 0..n {
                let d1 = knots[i + d] - knots[i];
                let t1 = if d1.abs() > 1e-12 { ((u - knots[i]) / d1) * basis[i] } else { 0.0 };
                let t2 = if i + 1 < n {
                    let d2 = knots[i + d + 1] - knots[i + 1];
                    if d2.abs() > 1e-12 { ((knots[i + d + 1] - u) / d2) * basis[i + 1] } else { 0.0 }
                } else {
                    0.0
                };
                next[i] = t1 + t2;
            }
            basis = next;
        }
        let mut num = Vec3::ZERO;
        let mut den = 0.0f64;
        for i in 0..n {
            let w = weights.and_then(|ws| ws.get(i).copied()).unwrap_or(1.0).max(1e-6);
            let bw = basis[i] * w;
            num += ctrl[i] * bw;
            den += bw;
        }
        out.push(if den.abs() > 1e-12 { num / den } else { ctrl[n - 1] });
    }
    if let Some(last) = out.last_mut() {
        *last = ctrl[n - 1];
    }
    Ok(out)
}

/// A smooth curve through every point of `pts` (centripetal Catmull-Rom, which does not loop or
/// overshoot on uneven spacing), sampled with about `segs` pieces in all: each span between two
/// points gets `ceil(segs / spans)` pieces and every input point is an output point. The ends
/// are extended by mirroring the neighbouring point. B-splines and NURBS only pass through the
/// end points; this is `spline(..., interp=true)`.
pub fn eval_catmull_rom_3d(pts: &[Vec3], segs: usize) -> Result<Vec<Vec3>, String> {
    let n = pts.len();
    if n < 2 {
        return Err("spline requires at least 2 points".into());
    }
    if n > 128 {
        return Err("spline exceeds 128 points".into());
    }
    if pts.iter().any(|p| !p.is_finite()) {
        return Err("spline points must be finite".into());
    }
    if pts.windows(2).any(|w| (w[1] - w[0]).len() <= 1e-12) {
        return Err("spline interp=true needs distinct consecutive points".into());
    }
    let per = segs.clamp(4, 128).div_ceil(n - 1).max(1);
    let at = |i: isize| -> Vec3 {
        if i < 0 {
            pts[0] * 2.0 - pts[1]
        } else if i as usize >= n {
            pts[n - 1] * 2.0 - pts[n - 2]
        } else {
            pts[i as usize]
        }
    };
    let mut out = Vec::with_capacity((n - 1) * per + 1);
    for i in 0..n - 1 {
        let p = [at(i as isize - 1), pts[i], pts[i + 1], at(i as isize + 2)];
        // centripetal knots: t_{k+1} = t_k + |p_{k+1} - p_k|^0.5
        let mut t = [0.0f64; 4];
        for k in 1..4 {
            t[k] = t[k - 1] + (p[k] - p[k - 1]).len().sqrt().max(1e-12);
        }
        let lerp = |a: Vec3, b: Vec3, ta: f64, tb: f64, u: f64| a * ((tb - u) / (tb - ta)) + b * ((u - ta) / (tb - ta));
        for j in 0..per {
            if j == 0 {
                out.push(pts[i]);
                continue;
            }
            let u = t[1] + (t[2] - t[1]) * (j as f64 / per as f64);
            let a1 = lerp(p[0], p[1], t[0], t[1], u);
            let a2 = lerp(p[1], p[2], t[1], t[2], u);
            let a3 = lerp(p[2], p[3], t[2], t[3], u);
            let b1 = lerp(a1, a2, t[0], t[2], u);
            let b2 = lerp(a2, a3, t[1], t[3], u);
            out.push(lerp(b1, b2, t[1], t[2], u));
        }
    }
    out.push(pts[n - 1]);
    Ok(out)
}

pub(crate) fn poly_area_2d(pts: &[(f64, f64)]) -> f64 {
    let n = pts.len();
    let mut a = 0.0;
    for i in 0..n {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % n];
        a += x0 * y1 - x1 * y0;
    }
    0.5 * a
}

fn cross2d(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

fn pt_in_tri_2d(p: (f64, f64), a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> bool {
    let c1 = cross2d(a, b, p);
    let c2 = cross2d(b, c, p);
    let c3 = cross2d(c, a, p);
    c1 >= -1e-11 && c2 >= -1e-11 && c3 >= -1e-11
}

pub(crate) fn segs_properly_intersect(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    let d1 = cross2d(a, b, c);
    let d2 = cross2d(a, b, d);
    let d3 = cross2d(c, d, a);
    let d4 = cross2d(c, d, b);
    ((d1 > 1e-11 && d2 < -1e-11) || (d1 < -1e-11 && d2 > 1e-11))
        && ((d3 > 1e-11 && d4 < -1e-11) || (d3 < -1e-11 && d4 > 1e-11))
}

fn ear_clip_2d(poly: &[(f64, f64)], indices: &[usize]) -> Vec<[usize; 3]> {
    let mut rem: Vec<usize> = (0..poly.len()).collect();
    let mut tris = Vec::with_capacity(poly.len().saturating_sub(2));
    let mut guard = poly.len() * poly.len() + 16;
    while rem.len() > 3 && guard > 0 {
        guard -= 1;
        let m = rem.len();
        let mut clipped = false;
        for i in 0..m {
            let ip = rem[(i + m - 1) % m];
            let ic = rem[i];
            let inx = rem[(i + 1) % m];
            let a = poly[ip];
            let b = poly[ic];
            let c = poly[inx];
            if cross2d(a, b, c) <= 1e-11 {
                continue;
            }
            let mut has_inside = false;
            for &k in &rem {
                if k == ip || k == ic || k == inx { continue; }
                let pk = poly[k];
                // Ignore bridge duplicate coordinates
                if (pk.0 - a.0).abs() < 1e-10 && (pk.1 - a.1).abs() < 1e-10 { continue; }
                if (pk.0 - b.0).abs() < 1e-10 && (pk.1 - b.1).abs() < 1e-10 { continue; }
                if (pk.0 - c.0).abs() < 1e-10 && (pk.1 - c.1).abs() < 1e-10 { continue; }
                if pt_in_tri_2d(pk, a, b, c) {
                    has_inside = true;
                    break;
                }
            }
            if !has_inside {
                if indices[ip] != indices[ic] && indices[ic] != indices[inx] && indices[inx] != indices[ip] {
                    tris.push([indices[ip], indices[ic], indices[inx]]);
                }
                rem.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            // Degenerate/collinear fallback: clip best positive-area corner
            let mut best_i = 0usize;
            let mut best_a = -1e30;
            for i in 0..m {
                let a = cross2d(poly[rem[(i + m - 1) % m]], poly[rem[i]], poly[rem[(i + 1) % m]]);
                if a > best_a {
                    best_a = a;
                    best_i = i;
                }
            }
            let ip = rem[(best_i + m - 1) % m];
            let ic = rem[best_i];
            let inx = rem[(best_i + 1) % m];
            if indices[ip] != indices[ic] && indices[ic] != indices[inx] && indices[inx] != indices[ip] {
                tris.push([indices[ip], indices[ic], indices[inx]]);
            }
            rem.remove(best_i);
        }
    }
    if rem.len() == 3 {
        let (a, b, c) = (indices[rem[0]], indices[rem[1]], indices[rem[2]]);
        if a != b && b != c && c != a {
            tris.push([a, b, c]);
        }
    }
    tris
}

/// Ray-casting point-in-polygon test in 2D (even-odd rule).
pub(crate) fn pt_in_poly_2d(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let n = poly.len();
    let mut inside = false;
    let mut j = n.saturating_sub(1);
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        let cond = (yi > p.1) != (yj > p.1);
        if cond {
            let x_int = (xj - xi) * (p.1 - yi) / (yj - yi) + xi;
            if p.0 < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

pub(crate) type HoleLoop2d = (Vec<(f64, f64)>, Vec<usize>);

/// Whether `p` lies on the open segment `a`-`b` (not at its ends), within a scale-relative tolerance.
fn pt_on_open_seg_2d(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-24 {
        return false;
    }
    let len = len2.sqrt();
    let tol = 1e-9 * len.max(1.0);
    if cross2d(a, b, p).abs() / len > tol {
        return false;
    }
    let t = ((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2;
    let end_eps = tol / len;
    t > end_eps && t < 1.0 - end_eps
}

/// Whether the direction from loop vertex `a` (between `prev` and `next`) toward `b` points into
/// the region on the loop's left (the material side of a CCW outer loop or a CW hole loop).
fn locally_inside_2d(prev: (f64, f64), a: (f64, f64), next: (f64, f64), b: (f64, f64)) -> bool {
    if cross2d(prev, a, next) > 0.0 {
        cross2d(a, next, b) > 0.0 && cross2d(prev, a, b) > 0.0
    } else {
        cross2d(a, next, b) > 0.0 || cross2d(prev, a, b) > 0.0
    }
}

/// Index of the vertex of `stitched` to bridge hole vertex `h_pts[h_start]` to.
///
/// Prefers the closest vertex (penalising ones to the left) whose bridge provably stays inside the
/// region: it crosses no edge, passes through no vertex of the stitched loop, this hole or any hole
/// still to be stitched, and its midpoint lies inside `outer` and outside every hole (#184: a bridge
/// that ran through its own hole produced overlapping triangles). If no such bridge exists (degenerate
/// input) it falls back to plain edge-crossing visibility, as before.
fn choose_hole_bridge(
    stitched: &[(f64, f64)],
    h_pts: &[(f64, f64)],
    h_start: usize,
    pending: &[&[(f64, f64)]],
    outer: &[(f64, f64)],
    all_holes: &[&[(f64, f64)]],
) -> usize {
    let hp = h_pts[h_start];
    let sn = stitched.len();
    let hn = h_pts.len();
    let same = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-10 && (a.1 - b.1).abs() < 1e-10;
    for strict in [true, false] {
        let mut best: Option<(usize, f64)> = None;
        for oi in 0..sn {
            let op = stitched[oi];
            let dx = op.0 - hp.0;
            let dy = op.1 - hp.1;
            let mut blocked = (0..sn).any(|ei| {
                let en = (ei + 1) % sn;
                ei != oi && en != oi && segs_properly_intersect(hp, op, stitched[ei], stitched[en])
            }) || (0..hn).any(|ei| {
                let en = (ei + 1) % hn;
                ei != h_start && en != h_start && segs_properly_intersect(hp, op, h_pts[ei], h_pts[en])
            });
            if !blocked && strict {
                // Enter each end through its material-side wedge: a vertex already used by an
                // earlier bridge appears twice, and only one copy faces this hole.
                let (sp, sn_) = (stitched[(oi + sn - 1) % sn], stitched[(oi + 1) % sn]);
                let (hp_prev, hp_next) = (h_pts[(h_start + hn - 1) % hn], h_pts[(h_start + 1) % hn]);
                if !locally_inside_2d(sp, op, sn_, hp) || !locally_inside_2d(hp_prev, hp, hp_next, op) {
                    blocked = true;
                }
            }
            if !blocked && strict {
                let loops = [stitched, h_pts].into_iter().chain(pending.iter().copied());
                for lp in loops {
                    let n = lp.len();
                    for i in 0..n {
                        let (e0, e1) = (lp[i], lp[(i + 1) % n]);
                        if segs_properly_intersect(hp, op, e0, e1)
                            || (!same(e0, hp) && !same(e0, op) && pt_on_open_seg_2d(e0, hp, op))
                        {
                            blocked = true;
                            break;
                        }
                    }
                    if blocked {
                        break;
                    }
                }
                let mid = ((hp.0 + op.0) * 0.5, (hp.1 + op.1) * 0.5);
                if !blocked && (!pt_in_poly_2d(mid, outer) || all_holes.iter().any(|h| pt_in_poly_2d(mid, h))) {
                    blocked = true;
                }
            }
            if !blocked {
                let penalty = if dx < -1e-9 { 10.0 } else { 1.0 };
                let score = (dx * dx + dy * dy) * penalty;
                if best.is_none_or(|(_, b)| score < b) {
                    best = Some((oi, score));
                }
            }
        }
        if let Some((oi, _)) = best {
            return oi;
        }
    }
    0
}

fn cmp_hole_x_desc(a: &(usize, usize, f64), b: &(usize, usize, f64)) -> std::cmp::Ordering {
    b.2.total_cmp(&a.2)
}

/// Triangulate a CCW 2D outer polygon with zero or more CW inner holes, returning
/// triangle index triples using the caller's mesh vertex indices.
pub(crate) fn triangulate_polygon_with_holes_2d(
    outer_pts: &[(f64, f64)],
    outer_idx: &[usize],
    holes: &[HoleLoop2d],
) -> Vec<[usize; 3]> {
    if outer_pts.len() < 3 || outer_pts.len() != outer_idx.len() {
        return Vec::new();
    }
    let mut stitched_pts: Vec<(f64, f64)> = outer_pts.to_vec();
    let mut stitched_idx: Vec<usize> = outer_idx.to_vec();

    // Sort holes descending by rightmost X so earlier bridges never obstruct later holes.
    let mut hole_order: Vec<(usize, usize, f64)> = holes
        .iter()
        .enumerate()
        .filter(|(_, (pts, idx))| pts.len() >= 3 && pts.len() == idx.len())
        .filter_map(|(hi, (pts, _))| {
            let (best_j, p) = pts
                .iter()
                .enumerate()
                .max_by(|a, b| a.1 .0.total_cmp(&b.1 .0))?;
            Some((hi, best_j, p.0))
        })
        .collect();
    hole_order.sort_by(cmp_hole_x_desc);

    let all_holes: Vec<&[(f64, f64)]> = holes.iter().map(|(p, _)| p.as_slice()).collect();
    let mut pending: Vec<usize> = hole_order.iter().map(|h| h.0).collect();
    for (hi, h_start, _) in hole_order {
        pending.retain(|&p| p != hi);
        let (h_pts, h_idx) = &holes[hi];
        let pend: Vec<&[(f64, f64)]> = pending.iter().map(|&p| holes[p].0.as_slice()).collect();
        let best_oi = choose_hole_bridge(&stitched_pts, h_pts, h_start, &pend, outer_pts, &all_holes);
        let sn = stitched_pts.len();
        let hn = h_pts.len();
        let mut new_pts = Vec::with_capacity(sn + hn + 2);
        let mut new_idx = Vec::with_capacity(sn + hn + 2);
        for i in 0..=best_oi {
            new_pts.push(stitched_pts[i]);
            new_idx.push(stitched_idx[i]);
        }
        for k in 0..=hn {
            let idx = (h_start + k) % hn;
            new_pts.push(h_pts[idx]);
            new_idx.push(h_idx[idx]);
        }
        for i in best_oi..sn {
            new_pts.push(stitched_pts[i]);
            new_idx.push(stitched_idx[i]);
        }
        stitched_pts = new_pts;
        stitched_idx = new_idx;
    }

    ear_clip_2d(&stitched_pts, &stitched_idx)
}

/// Squared distance from `p` to the closed segment `a`-`b`.
fn pt_seg_dist2_2d(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (ex, ey) = (a.0 + t * dx - p.0, a.1 + t * dy - p.1);
    ex * ex + ey * ey
}

/// Whether segments `a`-`b` and `c`-`d` cross, or come within `tol` of each other (a shared
/// vertex, a vertex on the other edge, or overlapping collinear edges).
fn segs_meet_2d(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64), tol: f64) -> bool {
    let t2 = tol * tol;
    if pt_seg_dist2_2d(c, a, b) <= t2
        || pt_seg_dist2_2d(d, a, b) <= t2
        || pt_seg_dist2_2d(a, c, d) <= t2
        || pt_seg_dist2_2d(b, c, d) <= t2
    {
        return true;
    }
    // every end is farther than `tol` from the other segment: a crossing has both ends of each
    // segment more than `tol` to either side of the other's line
    let side = |v: f64, len: f64| {
        if v > tol * len {
            1
        } else if v < -tol * len {
            -1
        } else {
            0
        }
    };
    let (lab, lcd) = ((b.0 - a.0).hypot(b.1 - a.1), (d.0 - c.0).hypot(d.1 - c.1));
    side(cross2d(a, b, c), lab) * side(cross2d(a, b, d), lab) < 0
        && side(cross2d(c, d, a), lcd) * side(cross2d(c, d, b), lcd) < 0
}

/// Holes [`make_extrude_2d_with_holes`] cannot cut: the first hole (by index) that touches,
/// crosses or lies outside the outline, else the first two holes that touch, cross or nest.
/// Loops closer than 1e-9 of the outline's size count as touching. Edges of different loops are
/// paired by a bounding-box sweep, so long traced outlines stay fast.
fn check_extrude_holes(outer: &[(f64, f64)], holes: &[Vec<(f64, f64)>]) -> Result<(), String> {
    if holes.is_empty() {
        return Ok(());
    }
    let bbox = |pts: &[(f64, f64)]| {
        pts.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, p| {
            [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]
        })
    };
    let ob = bbox(outer);
    let size = (ob[2] - ob[0]).max(ob[3] - ob[1]).max(ob.iter().fold(0.0, |m: f64, v| m.max(v.abs())));
    let tol = 1e-9 * size;
    let loops: Vec<&[(f64, f64)]> = std::iter::once(outer).chain(holes.iter().map(Vec::as_slice)).collect();
    let mut segs = Vec::new();
    let mut owner = Vec::new();
    for (li, lp) in loops.iter().enumerate() {
        for i in 0..lp.len() {
            segs.push((lp[i], lp[(i + 1) % lp.len()]));
            owner.push(li);
        }
    }
    // meet[a * nl + b] (a < b): some edge of loop a meets some edge of loop b (loop 0 = outline)
    let nl = loops.len();
    let mut meet = vec![false; nl * nl];
    crate::polyfill::sweep_segment_pairs(&segs, tol, |i, j| {
        let (a, b) = (owner[i].min(owner[j]), owner[i].max(owner[j]));
        if a != b && !meet[a * nl + b] && segs_meet_2d(segs[i].0, segs[i].1, segs[j].0, segs[j].1, tol) {
            meet[a * nl + b] = true;
        }
        false
    });
    // a hole that meets no edge of the outline is wholly inside or wholly outside it
    for (hi, h) in holes.iter().enumerate() {
        if meet[hi + 1] || !pt_in_poly_2d(h[0], outer) {
            return Err(format!(
                "hole {hi} must lie strictly inside the outline (it touches, crosses or lies outside it)"
            ));
        }
    }
    let boxes: Vec<[f64; 4]> = holes.iter().map(|h| bbox(h)).collect();
    let nested = |a: usize, b: usize| {
        let (ba, bb) = (boxes[a], boxes[b]);
        bb[0] >= ba[0] && bb[1] >= ba[1] && bb[2] <= ba[2] && bb[3] <= ba[3] && pt_in_poly_2d(holes[b][0], &holes[a])
    };
    for i in 0..holes.len() {
        for j in i + 1..holes.len() {
            if meet[(i + 1) * nl + j + 1] || nested(i, j) || nested(j, i) {
                return Err(format!("holes {i} and {j} overlap or touch; merge them into one hole or move them apart"));
            }
        }
    }
    Ok(())
}

/// Extrude a 2D polygon with arbitrary inner holes along Z in `[z0, z1]` into a 100% watertight solid!
/// Uses mutual-visibility hole bridging (sorted by rightmost hole vertex) + ear-clipping triangulation.
/// Each hole must lie strictly inside the outline and apart from the other holes (an error names
/// the first that does not).
pub fn make_extrude_2d_with_holes(
    outer_in: &[(f64, f64)],
    holes_in: &[Vec<(f64, f64)>],
    z0: f64,
    z1: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    extrude_2d_with_holes(outer_in, holes_in, z0, z1, op_id, true)
}

/// [`make_extrude_2d_with_holes`] without the hole check, for holes that come out of a polygon
/// union, a tracer or an offset that already keeps them inside and apart (a union may leave a
/// hole sharing one vertex with its outline, which builds).
pub(crate) fn make_extrude_2d_with_known_holes(
    outer_in: &[(f64, f64)],
    holes_in: &[Vec<(f64, f64)>],
    z0: f64,
    z1: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    extrude_2d_with_holes(outer_in, holes_in, z0, z1, op_id, false)
}

fn extrude_2d_with_holes(
    outer_in: &[(f64, f64)],
    holes_in: &[Vec<(f64, f64)>],
    z0: f64,
    z1: f64,
    op_id: u32,
    check_holes: bool,
) -> Result<PolyMesh, String> {
    if outer_in.len() < 3 {
        return Err("extrude2d requires at least 3 outer polygon points".into());
    }
    if holes_in.len() > 32 {
        return Err("extrude2d exceeds maximum of 32 holes".into());
    }
    let (z_lo, z_hi) = if z0 <= z1 { (z0, z1) } else { (z1, z0) };
    if (z_hi - z_lo).abs() < 1e-6 {
        return Err("extrude2d height must be non-zero".into());
    }

    let mut outer = outer_in.to_vec();
    if poly_area_2d(&outer) < 0.0 {
        outer.reverse(); // CCW
    }

    let mut holes: Vec<Vec<(f64, f64)>> = Vec::with_capacity(holes_in.len());
    for h in holes_in {
        if h.len() < 3 {
            return Err("each hole polygon must have >= 3 points".into());
        }
        let mut hv = h.clone();
        if poly_area_2d(&hv) > 0.0 {
            hv.reverse(); // CW for inner holes
        }
        holes.push(hv);
    }
    if check_holes {
        check_extrude_holes(&outer, &holes)?;
    }

    // Add all bottom and top vertices directly to PolyMesh
    let mut m = PolyMesh::new();
    let mut bot_loops: Vec<Vec<usize>> = Vec::with_capacity(1 + holes.len());
    let mut top_loops: Vec<Vec<usize>> = Vec::with_capacity(1 + holes.len());

    let mut add_loop = |pts: &[(f64, f64)]| -> (Vec<usize>, Vec<usize>) {
        let mut bl = Vec::with_capacity(pts.len());
        let mut tl = Vec::with_capacity(pts.len());
        for &(x, y) in pts {
            bl.push(m.add_vert(Vec3::new(x, y, z_lo)));
            tl.push(m.add_vert(Vec3::new(x, y, z_hi)));
        }
        (bl, tl)
    };
    let (ob, ot) = add_loop(&outer);
    bot_loops.push(ob);
    top_loops.push(ot);
    for h in &holes {
        let (hb, ht) = add_loop(h);
        bot_loops.push(hb);
        top_loops.push(ht);
    }

    // Build side walls: outer (CCW -> outward) and inner holes (CW -> inward toward hole cavity!)
    for (li, (bl, tl)) in bot_loops.iter().zip(top_loops.iter()).enumerate() {
        let k = bl.len();
        let tag = if li == 0 { "side" } else { "hole" };
        for i in 0..k {
            let ni = (i + 1) % k;
            m.add_face(smallvec![bl[i], bl[ni], tl[ni], tl[i]], op_id, Some(tag));
        }
    }

    // Bridge all holes into the outer polygon (sorted descending by max-X vertex of each hole)
    let mut hole_order: Vec<(usize, usize, f64)> = holes
        .iter()
        .enumerate()
        .filter_map(|(hi, h)| {
            let (best_j, p) = h
                .iter()
                .enumerate()
                .max_by(|a, b| a.1 .0.total_cmp(&b.1 .0))?;
            Some((hi, best_j, p.0))
        })
        .collect();
    hole_order.sort_by(cmp_hole_x_desc);

    let mut stitched_pts: Vec<(f64, f64)> = outer.clone();
    let mut stitched_top: Vec<usize> = top_loops[0].clone();
    let mut stitched_bot: Vec<usize> = bot_loops[0].clone();

    let all_holes: Vec<&[(f64, f64)]> = holes.iter().map(Vec::as_slice).collect();
    let mut pending: Vec<usize> = hole_order.iter().map(|h| h.0).collect();
    for (hi, h_start, _) in hole_order {
        pending.retain(|&p| p != hi);
        let h_pts = &holes[hi];
        let h_top = &top_loops[hi + 1];
        let h_bot = &bot_loops[hi + 1];
        let pend: Vec<&[(f64, f64)]> = pending.iter().map(|&p| holes[p].as_slice()).collect();
        let best_oi = choose_hole_bridge(&stitched_pts, h_pts, h_start, &pend, &outer, &all_holes);
        let sn = stitched_pts.len();

        // Splice hole loop (starting at h_start) into stitched polygon at best_oi
        let hn = h_pts.len();
        let mut new_pts = Vec::with_capacity(sn + hn + 2);
        let mut new_top = Vec::with_capacity(sn + hn + 2);
        let mut new_bot = Vec::with_capacity(sn + hn + 2);

        for i in 0..=best_oi {
            new_pts.push(stitched_pts[i]);
            new_top.push(stitched_top[i]);
            new_bot.push(stitched_bot[i]);
        }
        for k in 0..=hn {
            let idx = (h_start + k) % hn;
            new_pts.push(h_pts[idx]);
            new_top.push(h_top[idx]);
            new_bot.push(h_bot[idx]);
        }
        for i in best_oi..sn {
            new_pts.push(stitched_pts[i]);
            new_top.push(stitched_top[i]);
            new_bot.push(stitched_bot[i]);
        }
        stitched_pts = new_pts;
        stitched_top = new_top;
        stitched_bot = new_bot;
    }

    // Triangulate top cap (CCW -> +Z) and bottom cap (CW -> -Z)
    let top_tris = ear_clip_2d(&stitched_pts, &stitched_top);
    let bot_tris = ear_clip_2d(&stitched_pts, &stitched_bot);
    let s_top = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, z_hi), Vec3::Z));
    let s_bot = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, z_lo), -Vec3::Z));
    let side_count = m.faces.len();
    for [a, b, c] in top_tris {
        let fi = m.add_face(smallvec![a, b, c], op_id, Some("top"));
        m.faces[fi].surface = Some(SurfaceRef::new(s_top, true));
    }
    for [a, b, c] in bot_tris {
        let fi = m.add_face(smallvec![a, c, b], op_id, Some("bottom"));
        m.faces[fi].surface = Some(SurfaceRef::new(s_bot, true));
    }
    m.ensure_outward_winding();
    for fi in 0..side_count {
        let n = m.face_normal(fi);
        if n.len_sq() > 0.5 {
            let p0 = m.verts[m.faces[fi].verts[0]];
            let sid = m.add_surface(AnalyticSurface::plane(p0, n));
            m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    }
    Ok(m)
}

/// Advanced 3D rail sweep supporting linear taper (`scale_end`) and progressive twist (`twist_deg`).
pub fn make_sweep_advanced(
    profile_2d: &[(f64, f64)],
    path: &[Vec3],
    scale_end: f64,
    twist_deg: f64,
    closed: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if profile_2d.len() < 3 {
        return Err("sweep requires >= 3 profile points".into());
    }
    if path.len() < 2 {
        return Err("sweep requires >= 2 path points".into());
    }
    if path.len() > 256 {
        return Err("sweep path exceeds 256 points".into());
    }
    let mut prof = profile_2d.to_vec();
    if poly_area_2d(&prof) < 0.0 {
        prof.reverse();
    }
    let (path, closed) = crate::primitives::weld_loop_end(path, closed, &prof);
    let path = path.as_slice();
    let n = path.len();
    let mut m = PolyMesh::new();
    let twist_rad = twist_deg.to_radians();
    let sc_end = scale_end.clamp(0.05, 10.0);
    // A closed loop's last ring is one step before the first, so `twist=360` turns evenly all round.
    let steps = if closed { n } else { n - 1 };
    let rings = crate::primitives::add_sweep_rings(&mut m, path, closed, Vec3::Z, "sweep", &|i| {
        let u = (i as f64) / (steps.max(1) as f64);
        let sc = 1.0 + (sc_end - 1.0) * u;
        let (st, ct) = (twist_rad * u).sin_cos();
        prof.iter().map(|&(px, py)| ((px * ct - py * st) * sc, (px * st + py * ct) * sc)).collect()
    })?;

    let seg_count = if closed { n } else { n - 1 };
    let np = prof.len();
    for i in 0..seg_count {
        let ni = (i + 1) % n;
        for j in 0..np {
            let nj = (j + 1) % np;
            m.add_face(smallvec![rings[i][j], rings[ni][j], rings[ni][nj], rings[i][nj]], op_id, Some("sweep"));
        }
    }
    if !closed {
        let start_cap: SmallVec<[usize; 4]> = rings[0].iter().copied().collect();
        m.add_face(start_cap, op_id, Some("cap_start"));
        let end_cap: SmallVec<[usize; 4]> = rings[n - 1].iter().rev().copied().collect();
        m.add_face(end_cap, op_id, Some("cap_end"));
    }
    m.ensure_outward_winding();
    Ok(m)
}
