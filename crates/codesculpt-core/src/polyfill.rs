//! Nonzero-fill cleanup of 2D outlines: rings that cross themselves or each other (common in
//! fonts exported from variable sources, where strokes overlap) become simple rings, outer
//! boundaries counter-clockwise and holes clockwise.

type Pt = (f64, f64);

fn cross(o: Pt, a: Pt, b: Pt) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// Proper crossing of segments ab and cd: parameter along ab and the point.
fn seg_hit(a: Pt, b: Pt, c: Pt, d: Pt) -> Option<(f64, f64, Pt)> {
    let r = (b.0 - a.0, b.1 - a.1);
    let s = (d.0 - c.0, d.1 - c.1);
    let den = r.0 * s.1 - r.1 * s.0;
    if den.abs() < 1e-18 {
        return None;
    }
    let t = ((c.0 - a.0) * s.1 - (c.1 - a.1) * s.0) / den;
    let u = ((c.0 - a.0) * r.1 - (c.1 - a.1) * r.0) / den;
    let e = 1e-12;
    (t > e && t < 1.0 - e && u > e && u < 1.0 - e).then_some((t, u, (a.0 + r.0 * t, a.1 + r.1 * t)))
}

fn winding(rings: &[Vec<Pt>], p: Pt) -> i32 {
    let mut w = 0;
    for r in rings {
        let n = r.len();
        for i in 0..n {
            let (a, b) = (r[i], r[(i + 1) % n]);
            if a.1 <= p.1 {
                if b.1 > p.1 && cross(a, b, p) > 0.0 {
                    w += 1;
                }
            } else if b.1 <= p.1 && cross(a, b, p) < 0.0 {
                w -= 1;
            }
        }
    }
    w
}

fn key(p: Pt) -> (i64, i64) {
    ((p.0 * 1e7).round() as i64, (p.1 * 1e7).round() as i64)
}

fn edges(rings: &[Vec<Pt>]) -> Vec<(Pt, Pt)> {
    rings.iter().flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()]))).collect()
}

/// Calls `f(i, j)` (`i < j`) for every pair of segments whose bounding boxes, grown by `pad`,
/// overlap, found with a sweep over the segments' x ranges (traced outlines have thousands of
/// edges; testing all pairs is too slow). Stops when `f` returns true.
pub(crate) fn sweep_segment_pairs(segs: &[(Pt, Pt)], pad: f64, mut f: impl FnMut(usize, usize) -> bool) {
    let mut order: Vec<usize> = (0..segs.len()).collect();
    let lo = |k: usize| segs[k].0 .0.min(segs[k].1 .0);
    let hi = |k: usize| segs[k].0 .0.max(segs[k].1 .0);
    order.sort_by(|&a, &b| lo(a).total_cmp(&lo(b)));
    let mut active: Vec<usize> = Vec::new();
    for &i in &order {
        let x = lo(i) - pad;
        active.retain(|&k| hi(k) >= x);
        let (ylo, yhi) = (segs[i].0 .1.min(segs[i].1 .1) - pad, segs[i].0 .1.max(segs[i].1 .1) + pad);
        for &j in &active {
            if segs[j].0 .1.max(segs[j].1 .1) < ylo || segs[j].0 .1.min(segs[j].1 .1) > yhi {
                continue;
            }
            if f(i.min(j), i.max(j)) {
                return;
            }
        }
        active.push(i);
    }
}

/// Every proper crossing `(i, j, t_i, t_j, point)` between edges. With `first_only` it stops at
/// the first crossing.
fn crossings(segs: &[(Pt, Pt)], first_only: bool) -> Vec<(usize, usize, f64, f64, Pt)> {
    let mut out = Vec::new();
    sweep_segment_pairs(segs, 0.0, |a, b| {
        if let Some((t, u, p)) = seg_hit(segs[a].0, segs[a].1, segs[b].0, segs[b].1) {
            out.push((a, b, t, u, p));
            return first_only;
        }
        false
    });
    out
}

/// True when any two edges of the rings cross (a ring with itself or with another).
pub fn has_crossings(rings: &[Vec<Pt>]) -> bool {
    !crossings(&edges(rings), true).is_empty()
}

/// SVG / PostScript fill rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillRule {
    /// Filled where the winding number is not zero (fonts, most editors).
    NonZero,
    /// Filled where a ray crosses the outline an odd number of times.
    EvenOdd,
}

/// Boundary of the nonzero-filled region of `rings` (see [`fill_union`]).
pub fn nonzero_union(rings: &[Vec<Pt>]) -> Vec<Vec<Pt>> {
    fill_union(rings, FillRule::NonZero)
}

/// Boundary of the region `rings` fill under `rule`: filled side always on the left (outer
/// rings counter-clockwise, holes clockwise). When no edges cross (the cheap common case) the
/// rings are only re-oriented.
pub fn fill_union(rings: &[Vec<Pt>], rule: FillRule) -> Vec<Vec<Pt>> {
    let rings: Vec<Vec<Pt>> = rings.iter().filter(|r| r.len() >= 3).cloned().collect();
    let inside = |p: Pt| {
        let w = winding(&rings, p);
        match rule {
            FillRule::NonZero => w != 0,
            FillRule::EvenOdd => w % 2 != 0,
        }
    };
    if !has_crossings(&rings) {
        // no crossings: each ring is a boundary or lies wholly inside or outside the fill. Probe
        // both sides of its longest edge: filled left keeps it, filled right flips it, the same on
        // both sides drops it (e.g. an inner ring wound like its outer ring under nonzero)
        return rings
            .iter()
            .filter_map(|r| {
                let n = r.len();
                let i = (0..n)
                    .max_by(|&a, &b| {
                        let l = |k: usize| (r[(k + 1) % n].0 - r[k].0).hypot(r[(k + 1) % n].1 - r[k].1);
                        l(a).total_cmp(&l(b))
                    })
                    .unwrap_or(0);
                let (p, q) = (r[i], r[(i + 1) % n]);
                let len = (q.0 - p.0).hypot(q.1 - p.1).max(1e-12);
                let e = (len * 1e-3).min(1e-4);
                let mid = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
                let nrm = (-(q.1 - p.1) / len * e, (q.0 - p.0) / len * e);
                let left = inside((mid.0 + nrm.0, mid.1 + nrm.1));
                let right = inside((mid.0 - nrm.0, mid.1 - nrm.1));
                let mut r = r.clone();
                match (left, right) {
                    (true, false) => Some(r),
                    (false, true) => {
                        r.reverse();
                        Some(r)
                    }
                    _ => None,
                }
            })
            .collect();
    }
    // all edges, then every crossing point added to both edges it lies on
    let segs = edges(&rings);
    let mut cuts: Vec<Vec<(f64, Pt)>> = vec![Vec::new(); segs.len()];
    for (i, j, t, u, p) in crossings(&segs, false) {
        cuts[i].push((t, p));
        cuts[j].push((u, p));
    }
    // keep each piece with filled area on its left and empty space on its right
    let mut kept: Vec<(Pt, Pt)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (i, &(a, b)) in segs.iter().enumerate() {
        let mut pts = vec![(0.0, a)];
        cuts[i].sort_by(|x, y| x.0.total_cmp(&y.0));
        pts.extend(cuts[i].iter().copied());
        pts.push((1.0, b));
        for w in pts.windows(2) {
            let (p, q) = (w[0].1, w[1].1);
            let len = ((q.0 - p.0).powi(2) + (q.1 - p.1).powi(2)).sqrt();
            if len < 1e-9 {
                continue;
            }
            let m = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
            let e = (len * 1e-3).min(1e-4);
            let nrm = (-(q.1 - p.1) / len * e, (q.0 - p.0) / len * e);
            let left = inside((m.0 + nrm.0, m.1 + nrm.1));
            let right = inside((m.0 - nrm.0, m.1 - nrm.1));
            let (s, t) = match (left, right) {
                (true, false) => (p, q),
                (false, true) => (q, p),
                _ => continue,
            };
            if seen.insert((key(s), key(t))) {
                kept.push((s, t));
            }
        }
    }
    // chain the kept edges into loops; where several leave one point, take the sharpest
    // right turn so touching loops come apart instead of crossing
    let mut out_of: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for (i, e) in kept.iter().enumerate() {
        out_of.entry(key(e.0)).or_default().push(i);
    }
    let mut used = vec![false; kept.len()];
    let mut loops = Vec::new();
    for start in 0..kept.len() {
        if used[start] {
            continue;
        }
        let mut ring = Vec::new();
        let mut cur = start;
        loop {
            used[cur] = true;
            let (a, b) = kept[cur];
            ring.push(a);
            if key(b) == key(kept[start].0) {
                break;
            }
            let din = (b.0 - a.0, b.1 - a.1);
            let next = out_of.get(&key(b)).and_then(|c| {
                c.iter().copied().filter(|&k| !used[k]).min_by(|&x, &y| {
                    let ang = |k: usize| {
                        let d = (kept[k].1 .0 - kept[k].0 .0, kept[k].1 .1 - kept[k].0 .1);
                        (din.0 * d.1 - din.1 * d.0).atan2(din.0 * d.0 + din.1 * d.1)
                    };
                    ang(x).total_cmp(&ang(y))
                })
            });
            match next {
                Some(k) => cur = k,
                None => break,
            }
        }
        if ring.len() >= 3 {
            loops.push(ring);
        }
    }
    loops
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(r: &[Pt]) -> f64 {
        (0..r.len())
            .map(|i| r[i].0 * r[(i + 1) % r.len()].1 - r[(i + 1) % r.len()].0 * r[i].1)
            .sum::<f64>()
            / 2.0
    }

    #[test]
    fn simple_rings_pass_through() {
        let sq = vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        assert_eq!(nonzero_union(std::slice::from_ref(&sq)), vec![sq.clone()]);
        // a clockwise lone ring is turned counter-clockwise; a clockwise hole stays clockwise
        let mut cw = sq.clone();
        cw.reverse();
        assert!(area(&nonzero_union(&[cw])[0]) > 0.0);
        let outer = vec![(-1.0, -1.0), (-1.0, 2.0), (2.0, 2.0), (2.0, -1.0)];
        let u = nonzero_union(&[outer, sq]);
        assert!(area(&u[0]) > 0.0 && area(&u[1]) < 0.0);
    }

    #[test]
    fn overlapping_squares_union() {
        let a = vec![(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)];
        let b = vec![(1.0, 1.0), (3.0, 1.0), (3.0, 3.0), (1.0, 3.0)];
        let u = nonzero_union(&[a, b]);
        assert_eq!(u.len(), 1);
        assert!((area(&u[0]) - 7.0).abs() < 1e-9);
        assert!(!has_crossings(&u));
    }

    #[test]
    fn self_overlapping_loop_is_cleaned() {
        // a stroke that runs back over itself (as in variable-font exports): one ring, a small
        // loop folded over the main square
        let r = vec![
            (0.0, 0.0),
            (4.0, 0.0),
            (4.0, 4.0),
            (2.0, 4.0),
            (2.0, 3.0),
            (2.5, 3.0),
            (2.5, 5.0),
            (0.0, 5.0),
        ];
        assert!(has_crossings(std::slice::from_ref(&r)));
        let u = nonzero_union(&[r]);
        assert!(!has_crossings(&u));
        let total: f64 = u.iter().map(|r| area(r)).sum();
        assert!(total > 17.0 && total < 19.5, "area {total}");
    }

    #[test]
    fn even_odd_makes_same_winding_rings_a_ring() {
        // two concentric squares wound the same way: nonzero fills the disc, evenodd a ring
        let outer = vec![(0.0, 0.0), (6.0, 0.0), (6.0, 6.0), (0.0, 6.0)];
        let inner = vec![(2.0, 2.0), (4.0, 2.0), (4.0, 4.0), (2.0, 4.0)];
        let nz: f64 = fill_union(&[outer.clone(), inner.clone()], FillRule::NonZero).iter().map(|r| area(r)).sum();
        let eo: f64 = fill_union(&[outer, inner], FillRule::EvenOdd).iter().map(|r| area(r)).sum();
        assert!((nz - 36.0).abs() < 1e-9, "nonzero {nz}");
        assert!((eo - 32.0).abs() < 1e-9, "evenodd {eo}");
    }

    #[test]
    fn hole_stays_a_hole() {
        let outer = vec![(0.0, 0.0), (6.0, 0.0), (6.0, 6.0), (0.0, 6.0)];
        let hole = vec![(2.0, 2.0), (2.0, 4.0), (4.0, 4.0), (4.0, 2.0)];
        // a third ring crossing the outer edge forces the slow path
        let bump = vec![(5.0, 1.0), (7.0, 1.0), (7.0, 2.0), (5.0, 2.0)];
        let u = nonzero_union(&[outer, hole, bump]);
        let total: f64 = u.iter().map(|r| area(r)).sum();
        assert!((total - (36.0 - 4.0 + 1.0)).abs() < 1e-9, "area {total}");
        assert!(u.iter().any(|r| area(r) < 0.0), "hole kept clockwise");
    }
}
