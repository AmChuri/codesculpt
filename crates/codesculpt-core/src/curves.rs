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

/// Ear clipping of `poly` (the outline with every hole joined in by a bridge), as positions in
/// `poly`. A triangle with two corners of one id (the two copies of a bridge end) is dropped.
///
/// A corner that is no ear keeps the point found in its triangle: clipping only removes points,
/// so while that point is left and the corner has the same neighbours it is still no ear, and
/// later passes skip it instead of testing every point again. The ears and their order are the
/// same as testing every corner afresh, which cost O(n^3) on fine curves with many holes.
fn ear_clip_2d(poly: &[(f64, f64)], ids: &[usize]) -> Vec<[usize; 3]> {
    let n = poly.len();
    let mut rem: Vec<usize> = (0..n).collect();
    let mut left = vec![true; n];
    // [prev, next, point inside] of a corner found to be no ear
    let mut blocked_by = vec![[usize::MAX; 3]; n];
    let mut tris = Vec::with_capacity(n.saturating_sub(2));
    let push = |tris: &mut Vec<[usize; 3]>, a: usize, b: usize, c: usize| {
        if ids[a] != ids[b] && ids[b] != ids[c] && ids[c] != ids[a] {
            tris.push([a, b, c]);
        }
    };
    let same = |p: (f64, f64), q: (f64, f64)| (p.0 - q.0).abs() < 1e-10 && (p.1 - q.1).abs() < 1e-10;
    let mut guard = n * n + 16;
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
            let [bp, bn, bk] = blocked_by[ic];
            if bp == ip && bn == inx && left[bk] {
                continue;
            }
            // Ignore bridge duplicate coordinates
            let inside = rem.iter().copied().find(|&k| {
                let pk = poly[k];
                k != ip && k != ic && k != inx && !same(pk, a) && !same(pk, b) && !same(pk, c) && pt_in_tri_2d(pk, a, b, c)
            });
            if let Some(k) = inside {
                blocked_by[ic] = [ip, inx, k];
                continue;
            }
            push(&mut tris, ip, ic, inx);
            rem.remove(i);
            left[ic] = false;
            clipped = true;
            break;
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
            push(&mut tris, rem[(best_i + m - 1) % m], rem[best_i], rem[(best_i + 1) % m]);
            left[rem[best_i]] = false;
            rem.remove(best_i);
        }
    }
    if rem.len() == 3 {
        push(&mut tris, rem[0], rem[1], rem[2]);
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
///
/// Vertices are tried closest first (ties by index), so the first one not blocked is the pick; on
/// a fine outline with many holes only a few of them need the edge tests.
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
    let blocked = |oi: usize, strict: bool| -> bool {
        let op = stitched[oi];
        let crosses = (0..sn).any(|ei| {
            let en = (ei + 1) % sn;
            ei != oi && en != oi && segs_properly_intersect(hp, op, stitched[ei], stitched[en])
        }) || (0..hn).any(|ei| {
            let en = (ei + 1) % hn;
            ei != h_start && en != h_start && segs_properly_intersect(hp, op, h_pts[ei], h_pts[en])
        });
        if crosses || !strict {
            return crosses;
        }
        // Enter each end through its material-side wedge: a vertex already used by an
        // earlier bridge appears twice, and only one copy faces this hole.
        let (sp, sn_) = (stitched[(oi + sn - 1) % sn], stitched[(oi + 1) % sn]);
        let (hp_prev, hp_next) = (h_pts[(h_start + hn - 1) % hn], h_pts[(h_start + 1) % hn]);
        if !locally_inside_2d(sp, op, sn_, hp) || !locally_inside_2d(hp_prev, hp, hp_next, op) {
            return true;
        }
        let mut loops = [stitched, h_pts].into_iter().chain(pending.iter().copied());
        if loops.any(|lp| {
            let n = lp.len();
            (0..n).any(|i| {
                let (e0, e1) = (lp[i], lp[(i + 1) % n]);
                segs_properly_intersect(hp, op, e0, e1) || (!same(e0, hp) && !same(e0, op) && pt_on_open_seg_2d(e0, hp, op))
            })
        }) {
            return true;
        }
        let mid = ((hp.0 + op.0) * 0.5, (hp.1 + op.1) * 0.5);
        !pt_in_poly_2d(mid, outer) || all_holes.iter().any(|h| pt_in_poly_2d(mid, h))
    };
    let mut order: Vec<(f64, usize)> = stitched
        .iter()
        .enumerate()
        .map(|(oi, op)| {
            let (dx, dy) = (op.0 - hp.0, op.1 - hp.1);
            let penalty = if dx < -1e-9 { 10.0 } else { 1.0 };
            ((dx * dx + dy * dy) * penalty, oi)
        })
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    for strict in [true, false] {
        if let Some(&(_, oi)) = order.iter().find(|&&(_, oi)| !blocked(oi, strict)) {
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
    let kept: Vec<&HoleLoop2d> = holes.iter().filter(|(pts, idx)| pts.len() >= 3 && pts.len() == idx.len()).collect();
    let rings: Vec<&[(f64, f64)]> = std::iter::once(outer_pts).chain(kept.iter().map(|(p, _)| p.as_slice())).collect();
    let ids: Vec<&[usize]> = std::iter::once(outer_idx).chain(kept.iter().map(|(_, i)| i.as_slice())).collect();
    let all_holes: Vec<&[(f64, f64)]> = holes.iter().map(|(p, _)| p.as_slice()).collect();
    triangulate_rings_2d(&rings, &ids, &all_holes)
}

/// Cap triangles of the region inside `rings[0]` (counter-clockwise) and outside the other rings
/// (clockwise holes), as triples of `ids` (`ids[r][i]` names point `i` of ring `r`). `all_holes`
/// are the holes a bridge must stay out of (every hole, also ones not in `rings`).
///
/// Each hole is bridged into the outline (rightmost hole first) and the joined loop is ear
/// clipped. The ear clipper's tolerances are absolute (1e-11 of area, 1e-10 of length), so on a
/// small part with fine curves (short edges, e.g. round holes in metres) convex corners can look
/// flat and points near a triangle look inside it; with no ear left it clips a corner blind and
/// the triangles overlap. Its triangles are therefore checked ([`tiles_rings`]); when they do not
/// tile the region, the caps come from the constrained Delaunay triangulation `trace()` uses,
/// which has no fixed tolerance and takes any number of holes. Valid ear clipping is kept as it
/// was, so existing caps do not change.
fn triangulate_rings_2d(rings: &[&[(f64, f64)]], ids: &[&[usize]], all_holes: &[&[(f64, f64)]]) -> Vec<[usize; 3]> {
    let (outer, holes) = (rings[0], &rings[1..]);
    let mut stitched_pts: Vec<(f64, f64)> = outer.to_vec();
    let mut stitched_ids: Vec<usize> = ids[0].to_vec();

    // Sort holes descending by rightmost X so earlier bridges never obstruct later holes.
    let mut hole_order: Vec<(usize, usize, f64)> = holes
        .iter()
        .enumerate()
        .filter_map(|(hi, pts)| {
            let (best_j, p) = pts.iter().enumerate().max_by(|a, b| a.1 .0.total_cmp(&b.1 .0))?;
            Some((hi, best_j, p.0))
        })
        .collect();
    hole_order.sort_by(cmp_hole_x_desc);

    let mut pending: Vec<usize> = hole_order.iter().map(|h| h.0).collect();
    for (hi, h_start, _) in hole_order {
        pending.retain(|&p| p != hi);
        let (h_pts, h_ids) = (holes[hi], ids[hi + 1]);
        let pend: Vec<&[(f64, f64)]> = pending.iter().map(|&p| holes[p]).collect();
        let best_oi = choose_hole_bridge(&stitched_pts, h_pts, h_start, &pend, outer, all_holes);
        // Splice the hole loop (from h_start round to it again) in after stitched[best_oi], then
        // that vertex again
        let (sn, hn) = (stitched_pts.len(), h_pts.len());
        let mut new_pts = Vec::with_capacity(sn + hn + 2);
        let mut new_ids = Vec::with_capacity(sn + hn + 2);
        new_pts.extend_from_slice(&stitched_pts[..=best_oi]);
        new_ids.extend_from_slice(&stitched_ids[..=best_oi]);
        for k in 0..=hn {
            new_pts.push(h_pts[(h_start + k) % hn]);
            new_ids.push(h_ids[(h_start + k) % hn]);
        }
        new_pts.extend_from_slice(&stitched_pts[best_oi..]);
        new_ids.extend_from_slice(&stitched_ids[best_oi..]);
        stitched_pts = new_pts;
        stitched_ids = new_ids;
    }

    let tris = ear_clip_2d(&stitched_pts, &stitched_ids);
    let named = |t: &[[usize; 3]]| -> Vec<[usize; 3]> { t.iter().map(|tri| tri.map(|p| stitched_ids[p])).collect() };
    let mut all_ids: Vec<usize> = ids.concat();
    all_ids.sort_unstable();
    let distinct = all_ids.windows(2).all(|w| w[0] != w[1]);
    // rings that share a point id (a pinch passed in by a caller) are left to the ear clipper
    if !distinct || tiles_rings(&tris, &stitched_pts, &stitched_ids, ids) {
        return named(&tris);
    }
    match crate::cdt::ring_caps(rings) {
        Some(cdt) => {
            let flat: Vec<usize> = ids.concat();
            cdt.into_iter().map(|t| t.map(|k| flat[k])).collect()
        }
        None => named(&tris),
    }
}

/// Cap triangles of the region inside `rings[0]` (counter-clockwise) and outside the other rings
/// (clockwise holes), as indices into the rings' points taken in order (see
/// [`triangulate_rings_2d`]).
pub(crate) fn ring_cap_triangles(rings: &[&[(f64, f64)]]) -> Vec<[usize; 3]> {
    let mut first = 0;
    let ids: Vec<Vec<usize>> = rings
        .iter()
        .map(|r| {
            first += r.len();
            (first - r.len()..first).collect()
        })
        .collect();
    let id_rings: Vec<&[usize]> = ids.iter().map(Vec::as_slice).collect();
    triangulate_rings_2d(rings, &id_rings, &rings[1..])
}

/// Whether triangles `tris` (positions in `pts`, whose point ids are `ids`) tile the region
/// bounded by `rings` (point ids, region on the left of each): every ring edge is used once and
/// never backwards, every other edge once each way, and no triangle is turned over (beyond
/// rounding). Then each point of the region is covered by exactly one triangle: the winding
/// number of the triangles' boundary, which is the rings, counts the triangles over a point.
fn tiles_rings(tris: &[[usize; 3]], pts: &[(f64, f64)], ids: &[usize], rings: &[&[usize]]) -> bool {
    let mut edges: Vec<(usize, usize)> = Vec::with_capacity(3 * tris.len());
    for &[a, b, c] in tris {
        let (pa, pb, pc) = (pts[a], pts[b], pts[c]);
        let d2 = |p: (f64, f64), q: (f64, f64)| (p.0 - q.0).powi(2) + (p.1 - q.1).powi(2);
        if cross2d(pa, pb, pc) < -1e-9 * d2(pa, pb).max(d2(pb, pc)).max(d2(pc, pa)) {
            return false;
        }
        let (a, b, c) = (ids[a], ids[b], ids[c]);
        edges.extend([(a, b), (b, c), (c, a)]);
    }
    let mut ring_edges: Vec<(usize, usize)> =
        rings.iter().flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()]))).collect();
    edges.sort_unstable();
    ring_edges.sort_unstable();
    if edges.windows(2).any(|w| w[0] == w[1]) {
        return false;
    }
    let has = |v: &[(usize, usize)], e: (usize, usize)| v.binary_search(&e).is_ok();
    ring_edges.iter().all(|&(u, v)| has(&edges, (u, v)) && !has(&edges, (v, u)))
        && edges.iter().all(|&(u, v)| has(&edges, (v, u)) || has(&ring_edges, (u, v)))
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
/// crosses or lies outside the outline, else the first two holes that touch, cross or nest, else
/// the first wall too thin to build. Loops closer than 1e-9 of the outline's size count as
/// touching. A wall under [`THIN_WALL`] of the part's largest size (`height` included) is too
/// thin: `--strict` would see its two faces as one face passing through the other. Edges of
/// different loops are paired by a bounding-box sweep, so long traced outlines stay fast.
fn check_extrude_holes(outer: &[(f64, f64)], holes: &[Vec<(f64, f64)>], height: f64) -> Result<(), String> {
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
    let thin = (THIN_WALL * (ob[2] - ob[0]).max(ob[3] - ob[1]).max(height.abs())).max(tol);
    let loops: Vec<&[(f64, f64)]> = std::iter::once(outer).chain(holes.iter().map(Vec::as_slice)).collect();
    let mut segs = Vec::new();
    let mut owner = Vec::new();
    for (li, lp) in loops.iter().enumerate() {
        for i in 0..lp.len() {
            segs.push((lp[i], lp[(i + 1) % lp.len()]));
            owner.push(li);
        }
    }
    // meet[a * nl + b] (a < b): some edge of loop a meets some edge of loop b (loop 0 = outline);
    // gap2[a * nl + b]: else the least squared distance of the edges paired (all within `thin`)
    let nl = loops.len();
    let mut meet = vec![false; nl * nl];
    let mut gap2 = vec![f64::INFINITY; nl * nl];
    crate::polyfill::sweep_segment_pairs(&segs, thin, |i, j| {
        let (a, b) = (owner[i].min(owner[j]), owner[i].max(owner[j]));
        if a == b || meet[a * nl + b] {
            return false;
        }
        let ((p, q), (r, t)) = (segs[i], segs[j]);
        if segs_meet_2d(p, q, r, t, tol) {
            meet[a * nl + b] = true;
        } else {
            // apart and not crossing: the closest pair includes an end of one segment
            let d2 = pt_seg_dist2_2d(p, r, t).min(pt_seg_dist2_2d(q, r, t)).min(pt_seg_dist2_2d(r, p, q)).min(pt_seg_dist2_2d(t, p, q));
            gap2[a * nl + b] = gap2[a * nl + b].min(d2);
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
    let keep = format!("keep holes at least {thin:.1e} from the outline and from each other");
    for hi in 0..holes.len() {
        if gap2[hi + 1] < thin * thin {
            let g = gap2[hi + 1].sqrt();
            return Err(format!("hole {hi} is {g:.1e} from the outline; the wall is too thin to build ({keep})"));
        }
    }
    for i in 0..holes.len() {
        for j in i + 1..holes.len() {
            let g2 = gap2[(i + 1) * nl + j + 1];
            if g2 < thin * thin {
                return Err(format!("holes {i} and {j} are {:.1e} apart; the wall is too thin to build ({keep})", g2.sqrt()));
            }
        }
    }
    Ok(())
}

/// Thinnest wall between `extrude2d` loops, as a fraction of the part's largest size. The strict
/// self-intersection check takes faces closer than 1e-7 of the part's size as touching, so a
/// thinner wall cannot be checked (and is far below anything printable: 0.1 um on a 100 mm part).
const THIN_WALL: f64 = 1e-6;

/// Extrude a 2D polygon with arbitrary inner holes along Z in `[z0, z1]` into a 100% watertight solid!
/// Uses mutual-visibility hole bridging (sorted by rightmost hole vertex) + ear-clipping triangulation,
/// checked, with a constrained Delaunay fallback (see `triangulate_rings_2d`).
/// Each hole must lie strictly inside the outline and apart from the other holes, with walls of at
/// least 1e-6 of the part's largest size (an error names the first that does not).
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
        check_extrude_holes(&outer, &holes, z_hi - z_lo)?;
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

    // Caps: number the points (the outline's, then each hole's) and triangulate once for both
    let rings: Vec<&[(f64, f64)]> = std::iter::once(outer.as_slice()).chain(holes.iter().map(Vec::as_slice)).collect();
    let mut first = 0;
    let ids: Vec<Vec<usize>> = rings
        .iter()
        .map(|r| {
            first += r.len();
            (first - r.len()..first).collect()
        })
        .collect();
    let id_rings: Vec<&[usize]> = ids.iter().map(Vec::as_slice).collect();
    let tris = triangulate_rings_2d(&rings, &id_rings, &rings[1..]);
    let (top_of, bot_of) = (top_loops.concat(), bot_loops.concat());

    // Top cap (CCW -> +Z) and bottom cap (CW -> -Z)
    let s_top = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, z_hi), Vec3::Z));
    let s_bot = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, z_lo), -Vec3::Z));
    let side_count = m.faces.len();
    for &[a, b, c] in &tris {
        let fi = m.add_face(smallvec![top_of[a], top_of[b], top_of[c]], op_id, Some("top"));
        m.faces[fi].surface = Some(SurfaceRef::new(s_top, true));
    }
    for &[a, b, c] in &tris {
        let fi = m.add_face(smallvec![bot_of[a], bot_of[c], bot_of[b]], op_id, Some("bottom"));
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

/// Ellipse outline with semi-axes `rx` (along X) and `ry` (along Y), `segs` points counter-clockwise
/// from `(rx, 0)`.
pub fn make_ellipse_2d(rx: f64, ry: f64, segs: usize) -> Result<Vec<(f64, f64)>, String> {
    if !rx.is_finite() || rx <= 1e-9 || !ry.is_finite() || ry <= 1e-9 {
        return Err(format!("ellipse: rx and ry must be finite and > 0 (got rx={rx}, ry={ry})"));
    }
    let n = segs.clamp(6, 256);
    Ok((0..n)
        .map(|i| {
            let (s, c) = (std::f64::consts::TAU * i as f64 / n as f64).sin_cos();
            (rx * c, ry * s)
        })
        .collect())
}

/// Superellipse outline `(|x|/a)^n + (|y|/b)^n = 1`, `segs` points counter-clockwise from `(a, 0)`:
/// `n = 2` is an ellipse, larger `n` a squarer "squircle", `n < 2` a pinched star-like diamond.
/// From upstream Sculta (#780).
pub fn make_superellipse_2d(a: f64, b: f64, exp_n: f64, segs: usize) -> Result<Vec<(f64, f64)>, String> {
    if !a.is_finite() || a <= 1e-9 || !b.is_finite() || b <= 1e-9 {
        return Err(format!("superellipse: semi-axes a and b must be finite and > 0 (got a={a}, b={b})"));
    }
    if !exp_n.is_finite() || exp_n <= 0.1 || exp_n > 64.0 {
        return Err(format!("superellipse: exponent n must be above 0.1 and at most 64 (got {exp_n})"));
    }
    let n = segs.clamp(8, 256);
    let p = 2.0 / exp_n;
    Ok((0..n)
        .map(|i| {
            let (s, c) = (std::f64::consts::TAU * i as f64 / n as f64).sin_cos();
            (a * c.signum() * c.abs().powf(p), b * s.signum() * s.abs().powf(p))
        })
        .collect())
}

/// Lens (almond / vesica) outline `a` long along X and `b` wide along Y, from two circular arcs
/// meeting in points at `(±a/2, 0)`; `segs` points in all, counter-clockwise. `b` may not exceed `a`
/// (`b == a` is a circle). From upstream Sculta (#780).
pub fn make_lens_2d(a: f64, b: f64, segs: usize) -> Result<Vec<(f64, f64)>, String> {
    if !a.is_finite() || a <= 1e-9 || !b.is_finite() || b <= 1e-9 {
        return Err(format!("lens: length a and width b must be finite and > 0 (got a={a}, b={b})"));
    }
    if b > a * (1.0 + 1e-9) {
        return Err(format!("lens: width b ({b}) may not exceed length a ({a}); swap them and turn the shape 90 degrees"));
    }
    let (hl, hw) = (a * 0.5, b.min(a) * 0.5);
    let half = (segs / 2).clamp(4, 128);
    // Arc through (-hl, 0), (0, hw), (hl, 0): radius r, centre (0, hw - r).
    let r = (hl * hl + hw * hw) / (2.0 * hw);
    let cy = hw - r;
    let theta = (hl / r).clamp(-1.0, 1.0).asin();
    let mut pts = Vec::with_capacity(half * 2);
    for i in 0..half {
        let ang = -theta + 2.0 * theta * (i as f64 / half as f64);
        pts.push((r * ang.sin(), -(r * ang.cos() + cy)));
    }
    for i in 0..half {
        let ang = theta - 2.0 * theta * (i as f64 / half as f64);
        pts.push((r * ang.sin(), r * ang.cos() + cy));
    }
    Ok(pts)
}
