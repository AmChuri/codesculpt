//! Polygon overlay by winding numbers: the boolean of two ring sets, or the clean-up of one.
//!
//! The edges of both operands are split wherever they cross or touch (an end lying on another
//! edge, or collinear edges running over each other), and points closer than a small tolerance
//! (1e-10 of the drawing's size) become one point. Each split edge then has the same neighbours
//! along its whole length, so the winding number of each operand just left and just right of
//! it is the same everywhere on it: one ray cast from its midpoint, across it, gives the side the
//! ray leaves into, and the edges lying on it give the step to the other side. An edge is kept
//! (turned so the filled side is on its left) when the boolean is true on exactly one side, and
//! the kept edges chain into rings. No probe point near the edge is needed, so thin slivers and
//! touching shapes classify like any other.

use super::{area, cross, dist, scale_of, Pt, Sketch};
use std::collections::HashMap;

/// How winding numbers fill a set of rings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    /// Filled where the winding number is not zero (fonts, most editors).
    NonZero,
    /// Filled where a ray crosses the outline an odd number of times (nested rings alternate).
    EvenOdd,
    /// Filled where the winding number is above zero (offset outlines, unions of sketches).
    Positive,
}

impl Fill {
    fn inside(self, w: i32) -> bool {
        match self {
            Fill::NonZero => w != 0,
            Fill::EvenOdd => w % 2 != 0,
            Fill::Positive => w > 0,
        }
    }
}

/// 2D boolean operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoolOp2 {
    Union,
    Difference,
    Intersection,
}

impl BoolOp2 {
    fn apply(self, a: bool, b: bool) -> bool {
        match self {
            BoolOp2::Union => a || b,
            BoolOp2::Difference => a && !b,
            BoolOp2::Intersection => a && b,
        }
    }
}

/// The region `rings` fill under `rule`, as a sketch.
pub fn fill(rings: &[Vec<Pt>], rule: Fill) -> Sketch {
    overlay(rings, rule, &[], Fill::NonZero, &|a, _| a)
}

/// `a op b` for two sketches (rings filled by winding number > 0).
pub fn boolean(a: &[Vec<Pt>], b: &[Vec<Pt>], op: BoolOp2) -> Sketch {
    overlay(a, Fill::Positive, b, Fill::Positive, &|x, y| op.apply(x, y))
}

/// Points closer than `eps` share one id (grid of cells `2 * eps` wide, 3 x 3 neighbourhood).
struct Pool {
    pts: Vec<Pt>,
    grid: HashMap<(i64, i64), Vec<u32>>,
    cell: f64,
    eps2: f64,
}

impl Pool {
    fn new(eps: f64) -> Self {
        Pool { pts: Vec::new(), grid: HashMap::new(), cell: 2.0 * eps, eps2: eps * eps }
    }

    fn key(&self, p: Pt) -> (i64, i64) {
        ((p.0 / self.cell).floor() as i64, (p.1 / self.cell).floor() as i64)
    }

    fn id(&mut self, p: Pt) -> u32 {
        let (kx, ky) = self.key(p);
        let mut best: Option<(f64, u32)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(ids) = self.grid.get(&(kx + dx, ky + dy)) {
                    for &i in ids {
                        let q = self.pts[i as usize];
                        let d2 = (q.0 - p.0).powi(2) + (q.1 - p.1).powi(2);
                        if d2 <= self.eps2 && best.is_none_or(|b| d2 < b.0) {
                            best = Some((d2, i));
                        }
                    }
                }
            }
        }
        if let Some((_, i)) = best {
            return i;
        }
        let i = self.pts.len() as u32;
        self.pts.push(p);
        self.grid.entry((kx, ky)).or_default().push(i);
        i
    }
}

/// Parameter of `e` along `a`-`b` when it lies within `eps` of the segment, away from its ends.
fn on_interior(e: Pt, a: Pt, b: Pt, eps: f64) -> Option<f64> {
    let len = dist(a, b);
    if len <= eps {
        return None;
    }
    let t = ((e.0 - a.0) * (b.0 - a.0) + (e.1 - a.1) * (b.1 - a.1)) / (len * len);
    if t * len <= eps || (1.0 - t) * len <= eps {
        return None;
    }
    (cross(a, b, e).abs() / len <= eps).then_some(t)
}

/// Proper crossing of `p`-`q` and `r`-`s` (every end farther than `eps` from the other line):
/// the parameters along each and the point.
fn crossing(p: Pt, q: Pt, r: Pt, s: Pt, eps: f64) -> Option<(f64, f64, Pt)> {
    let (lpq, lrs) = (dist(p, q), dist(r, s));
    if lpq <= eps || lrs <= eps {
        return None;
    }
    let (d1, d2) = (cross(p, q, r) / lpq, cross(p, q, s) / lpq);
    let (d3, d4) = (cross(r, s, p) / lrs, cross(r, s, q) / lrs);
    let apart = |a: f64, b: f64| (a > eps && b < -eps) || (a < -eps && b > eps);
    if !(apart(d1, d2) && apart(d3, d4)) {
        return None;
    }
    let u = d1 / (d1 - d2);
    let t = d3 / (d3 - d4);
    Some((t, u, (r.0 + (s.0 - r.0) * u, r.1 + (s.1 - r.1) * u)))
}

/// One undirected split edge (`u < v`) and how many operand edges run along it each way.
struct Edge {
    u: u32,
    v: u32,
    fwd: [i32; 2],
    bwd: [i32; 2],
}

impl Edge {
    /// Winding step of each operand across the edge, from its right side to its left (u -> v).
    fn net(&self) -> [i32; 2] {
        [self.fwd[0] - self.bwd[0], self.fwd[1] - self.bwd[1]]
    }
}

/// Edges sorted into strips across one axis, for ray casts along the other.
struct Strips {
    lo: f64,
    inv_h: f64,
    cells: Vec<Vec<u32>>,
}

impl Strips {
    fn new(ranges: &[(f64, f64)]) -> Self {
        let lo = ranges.iter().map(|r| r.0).fold(f64::INFINITY, f64::min);
        let hi = ranges.iter().map(|r| r.1).fold(f64::NEG_INFINITY, f64::max);
        let n = (ranges.len() / 4).clamp(1, 1 << 16);
        let span = hi - lo;
        let inv_h = if span > 0.0 && span.is_finite() { n as f64 / span } else { 0.0 };
        let mut s = Strips { lo, inv_h, cells: vec![Vec::new(); n] };
        for (i, r) in ranges.iter().enumerate() {
            let (a, b) = (s.cell(r.0), s.cell(r.1));
            for c in &mut s.cells[a..=b] {
                c.push(i as u32);
            }
        }
        s
    }

    fn cell(&self, x: f64) -> usize {
        let k = ((x - self.lo) * self.inv_h).floor();
        if k.is_nan() || k < 0.0 {
            0
        } else {
            (k as usize).min(self.cells.len() - 1)
        }
    }
}

/// The overlay of operand A (`a`, filled by `fa`) and B (`b`, by `fb`): the region where
/// `keep(inside A, inside B)`.
pub(crate) fn overlay(a: &[Vec<Pt>], fa: Fill, b: &[Vec<Pt>], fb: Fill, keep: &dyn Fn(bool, bool) -> bool) -> Sketch {
    let all = a.iter().chain(b.iter()).flatten();
    let scale = scale_of(all);
    let eps = scale * 1e-10;

    // operand edges
    let mut segs: Vec<(Pt, Pt)> = Vec::new();
    let mut owner: Vec<u8> = Vec::new();
    for (k, rings) in [a, b].into_iter().enumerate() {
        for r in rings {
            let n = r.len();
            if n < 2 {
                continue;
            }
            for i in 0..n {
                let (p, q) = (r[i], r[(i + 1) % n]);
                if p != q {
                    segs.push((p, q));
                    owner.push(k as u8);
                }
            }
        }
    }

    // where each edge is cut
    let mut cuts: Vec<Vec<(f64, Pt)>> = vec![Vec::new(); segs.len()];
    crate::polyfill::sweep_segment_pairs(&segs, eps, |i, j| {
        let ((p, q), (r, s)) = (segs[i], segs[j]);
        for (e, (x, y), target) in [(r, (p, q), i), (s, (p, q), i), (p, (r, s), j), (q, (r, s), j)] {
            if let Some(t) = on_interior(e, x, y, eps) {
                cuts[target].push((t, e));
            }
        }
        if let Some((t, u, x)) = crossing(p, q, r, s, eps) {
            cuts[i].push((t, x));
            cuts[j].push((u, x));
        }
        false
    });

    // split edges on merged points, grouped by their two ends
    let mut pool = Pool::new(eps);
    let mut index: HashMap<(u32, u32), usize> = HashMap::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut add = |u: u32, v: u32, o: usize, edges: &mut Vec<Edge>| {
        let (lo, hi) = if u < v { (u, v) } else { (v, u) };
        let k = *index.entry((lo, hi)).or_insert_with(|| {
            edges.push(Edge { u: lo, v: hi, fwd: [0; 2], bwd: [0; 2] });
            edges.len() - 1
        });
        if u < v {
            edges[k].fwd[o] += 1;
        } else {
            edges[k].bwd[o] += 1;
        }
    };
    for (k, &(p, q)) in segs.iter().enumerate() {
        cuts[k].sort_by(|x, y| x.0.total_cmp(&y.0));
        let o = owner[k] as usize;
        let mut prev = pool.id(p);
        for &(_, x) in &cuts[k] {
            let id = pool.id(x);
            if id != prev {
                add(prev, id, o, &mut edges);
                prev = id;
            }
        }
        let end = pool.id(q);
        if end != prev {
            add(prev, end, o, &mut edges);
        }
    }
    let pts = pool.pts;
    // edges that change no winding number (a ring running back over itself) bound nothing
    edges.retain(|e| e.net() != [0, 0]);

    // winding numbers each side of every edge
    let x_ranges: Vec<(f64, f64)> = edges.iter().map(|e| minmax(pts[e.u as usize].0, pts[e.v as usize].0)).collect();
    let y_ranges: Vec<(f64, f64)> = edges.iter().map(|e| minmax(pts[e.u as usize].1, pts[e.v as usize].1)).collect();
    let by_y = Strips::new(&y_ranges);
    let by_x = Strips::new(&x_ranges);
    let mut kept: Vec<(u32, u32, u8)> = Vec::new();
    for (ei, e) in edges.iter().enumerate() {
        let (p, q) = (pts[e.u as usize], pts[e.v as usize]);
        let m = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        // cast along +x for an edge closer to vertical, else along +y; `w0` is the winding on the
        // side the ray leaves into
        let along_x = dy.abs() >= dx.abs();
        let mut w0 = [0i32; 2];
        let strips = if along_x { &by_y } else { &by_x };
        let cell = &strips.cells[strips.cell(if along_x { m.1 } else { m.0 })];
        for &fi in cell {
            let fi = fi as usize;
            if fi == ei {
                continue;
            }
            let f = &edges[fi];
            let (a, b) = (pts[f.u as usize], pts[f.v as usize]);
            let net = f.net();
            let dir = if along_x {
                if (a.1 > m.1) == (b.1 > m.1) {
                    continue;
                }
                let xi = a.0 + (m.1 - a.1) * (b.0 - a.0) / (b.1 - a.1);
                if xi <= m.0 {
                    continue;
                }
                if b.1 > a.1 { 1 } else { -1 }
            } else {
                if (a.0 > m.0) == (b.0 > m.0) {
                    continue;
                }
                let yi = a.1 + (m.0 - a.0) * (b.1 - a.1) / (b.0 - a.0);
                if yi <= m.1 {
                    continue;
                }
                if b.0 < a.0 { 1 } else { -1 }
            };
            w0[0] += dir * net[0];
            w0[1] += dir * net[1];
        }
        // the left normal (-dy, dx) points the way the ray goes: w0 is the left side
        let left_is_ray_side = if along_x { -dy > 0.0 } else { dx > 0.0 };
        let net = e.net();
        let (wl, wr) = if left_is_ray_side {
            (w0, [w0[0] - net[0], w0[1] - net[1]])
        } else {
            ([w0[0] + net[0], w0[1] + net[1]], w0)
        };
        let in_l = keep(fa.inside(wl[0]), fb.inside(wl[1]));
        let in_r = keep(fa.inside(wr[0]), fb.inside(wr[1]));
        if in_l == in_r {
            continue;
        }
        let bits = u8::from(e.fwd[0] + e.bwd[0] > 0) | (u8::from(e.fwd[1] + e.bwd[1] > 0) << 1);
        if in_l {
            kept.push((e.u, e.v, bits));
        } else {
            kept.push((e.v, e.u, bits));
        }
    }
    chain(&pts, &kept, scale, eps)
}

fn minmax(a: f64, b: f64) -> (f64, f64) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// Kept edges (filled side on the left) into rings. Where several edges leave one point, the
/// sharpest right turn is taken; a ring that still passes a point twice is split there, so
/// shapes touching at a corner become separate rings.
fn chain(pts: &[Pt], kept: &[(u32, u32, u8)], scale: f64, eps: f64) -> Sketch {
    let mut out_of: HashMap<u32, Vec<usize>> = HashMap::new();
    for (i, e) in kept.iter().enumerate() {
        out_of.entry(e.0).or_default().push(i);
    }
    let mut used = vec![false; kept.len()];
    let mut sk = Sketch::default();
    let min_area = scale * scale * 1e-12;
    for start in 0..kept.len() {
        if used[start] {
            continue;
        }
        let mut ring: Vec<usize> = Vec::new();
        let mut cur = start;
        let closed = loop {
            used[cur] = true;
            ring.push(cur);
            let (a, b, _) = kept[cur];
            if b == kept[start].0 {
                break true;
            }
            let pa = pts[a as usize];
            let pb = pts[b as usize];
            let din = (pb.0 - pa.0, pb.1 - pa.1);
            let next = out_of.get(&b).and_then(|c| {
                c.iter().copied().filter(|&k| !used[k]).min_by(|&x, &y| {
                    let ang = |k: usize| {
                        let q = pts[kept[k].1 as usize];
                        let d = (q.0 - pb.0, q.1 - pb.1);
                        (din.0 * d.1 - din.1 * d.0).atan2(din.0 * d.0 + din.1 * d.1)
                    };
                    ang(x).total_cmp(&ang(y)).then(x.cmp(&y))
                })
            });
            match next {
                Some(k) => cur = k,
                None => break false,
            }
        };
        if !closed {
            continue;
        }
        for ring in split_pinches(&ring, kept) {
            let n = ring.len();
            if n < 3 {
                continue;
            }
            let pts_r: Vec<Pt> = ring.iter().map(|&k| pts[kept[k].0 as usize]).collect();
            // a corner where the boundary passes from one operand's edges to the other's
            let seam: Vec<bool> = (0..n).map(|i| kept[ring[(i + n - 1) % n]].2 & kept[ring[i]].2 == 0).collect();
            let (r, s) = simplify(pts_r, seam, eps);
            if r.len() >= 3 && area(&r).abs() > min_area {
                sk.rings.push(r);
                sk.seams.push(s);
            }
        }
    }
    sk
}

/// A ring of edges that passes one point twice (shapes touching at a corner) as simple rings.
fn split_pinches(ring: &[usize], kept: &[(u32, u32, u8)]) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    let mut stack: Vec<usize> = Vec::with_capacity(ring.len());
    let mut at: HashMap<u32, usize> = HashMap::new();
    for &e in ring {
        let v = kept[e].0;
        if let Some(&p) = at.get(&v) {
            let sub = stack.split_off(p);
            for &k in &sub {
                at.remove(&kept[k].0);
            }
            out.push(sub);
        }
        at.insert(v, stack.len());
        stack.push(e);
    }
    out.push(stack);
    out
}

/// Points dropped where the ring runs straight on (or doubles back) within `eps`.
fn simplify(pts: Vec<Pt>, seam: Vec<bool>, eps: f64) -> (Vec<Pt>, Vec<bool>) {
    let flat = |a: Pt, v: Pt, b: Pt| dist(a, v) <= eps || dist(v, b) <= eps || cross(a, v, b).abs() <= eps * dist(a, b).max(eps);
    let mut out: Vec<(Pt, bool)> = Vec::with_capacity(pts.len());
    for (p, s) in pts.into_iter().zip(seam) {
        out.push((p, s));
        while out.len() >= 3 && flat(out[out.len() - 3].0, out[out.len() - 2].0, out[out.len() - 1].0) {
            let last = out.pop().expect("three points");
            out.pop();
            out.push(last);
        }
    }
    // the wrap-around corners
    loop {
        let n = out.len();
        if n < 3 {
            break;
        }
        if flat(out[n - 2].0, out[n - 1].0, out[0].0) {
            out.pop();
        } else if flat(out[n - 1].0, out[0].0, out[1].0) {
            out.remove(0);
        } else {
            break;
        }
    }
    out.into_iter().unzip()
}

/// Two edges, each as (ring, edge index), that cross at a point.
pub(crate) type Crossing = ((usize, usize), (usize, usize), Pt);

/// The first two edges of `rings` that cross or touch (other than neighbours meeting at their
/// shared point): `((ring, edge), (ring, edge), point)`.
pub(crate) fn first_crossing(rings: &[Vec<Pt>]) -> Option<Crossing> {
    let mut segs = Vec::new();
    let mut who = Vec::new();
    for (ri, r) in rings.iter().enumerate() {
        let n = r.len();
        for i in 0..n {
            segs.push((r[i], r[(i + 1) % n]));
            who.push((ri, i));
        }
    }
    let eps = scale_of(rings.iter().flatten()) * 1e-10;
    let mut found = None;
    crate::polyfill::sweep_segment_pairs(&segs, eps, |i, j| {
        let ((ri, ei), (rj, ej)) = (who[i], who[j]);
        let n = rings[ri].len();
        let ((p, q), (r, s)) = (segs[i], segs[j]);
        let hit = if ri == rj && (ei + 1) % n == ej {
            // q == r: a problem only when they fold back over each other
            on_interior(s, p, q, eps).map(|_| s).or_else(|| on_interior(p, r, s, eps).map(|_| p))
        } else if ri == rj && (ej + 1) % n == ei {
            on_interior(r, p, q, eps).map(|_| r).or_else(|| on_interior(q, r, s, eps).map(|_| q))
        } else {
            crossing(p, q, r, s, eps).map(|c| c.2).or_else(|| {
                [(r, (p, q)), (s, (p, q)), (p, (r, s)), (q, (r, s))]
                    .into_iter()
                    .find(|&(e, (x, y))| on_interior(e, x, y, eps).is_some() || dist(e, x) <= eps || dist(e, y) <= eps)
                    .map(|(e, _)| e)
            })
        };
        if let Some(pt) = hit {
            found = Some((who[i], who[j], pt));
            return true;
        }
        false
    });
    found
}
