//! `part | emboss("ADA", on="side", height=8, depth=0.6)` and `| deboss(...)`: raised or sunk
//! text that follows a curved surface.
//!
//! The text's outline (built-in font or a TrueType file) is extruded flat, its edges are split
//! until they are short enough to bend, and every vertex `(u, v, w)` (u along the text, v up the
//! letters, w out of the surface) is put onto the part by a ray:
//!
//! - `on="side"`: wrapped round the part's vertical axis (the z line through its bounding-box
//!   centre), like a label on a mug, a pot or a cone. `u` is arc length at the surface, so the
//!   letters keep their width. The ray runs outward from the axis at height `z`; the outermost hit
//!   is the surface.
//! - `on="front" | "back" | "left" | "right" | "top" | "bottom"`: projected onto that side of the
//!   part along the view axis (a dome's top, a sphere's front, a sloped lid). The first hit is the
//!   surface.
//!
//! The vertex lands at `hit + w * outward`, so the letters stand `depth` off the surface
//! everywhere, and they read left to right, the right way up, seen from outside. Raised text
//! reaches a little into the part and sunk text a little out of it, so the boolean union /
//! difference that joins them meets no coplanar faces; the result is watertight.

use super::num;
use crate::boolean::{boolean_op, BoolOp};
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

type Pt = (f64, f64);

/// Where the text goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    /// wrapped round the vertical axis
    Side,
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
}

impl On {
    pub fn parse(s: &str) -> Result<Self, String> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "side" | "sides" | "wrap" | "around" | "round" => Self::Side,
            "front" => Self::Front,
            "back" => Self::Back,
            "left" => Self::Left,
            "right" => Self::Right,
            "top" => Self::Top,
            "bottom" => Self::Bottom,
            other => return Err(format!("on= is \"side\" (wrap round the part) or \"front\", \"back\", \"left\", \"right\", \"top\", \"bottom\" (got \"{other}\")")),
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Side => "side",
            Self::Front => "front",
            Self::Back => "back",
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }

    /// Planar faces: (ray direction into the part, reading right, reading up).
    fn frame(self) -> (Vec3, Vec3, Vec3) {
        let v = Vec3::new;
        match self {
            Self::Front | Self::Side => (v(0.0, 1.0, 0.0), v(1.0, 0.0, 0.0), v(0.0, 0.0, 1.0)),
            Self::Back => (v(0.0, -1.0, 0.0), v(-1.0, 0.0, 0.0), v(0.0, 0.0, 1.0)),
            Self::Left => (v(1.0, 0.0, 0.0), v(0.0, -1.0, 0.0), v(0.0, 0.0, 1.0)),
            Self::Right => (v(-1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0)),
            Self::Top => (v(0.0, 0.0, -1.0), v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0)),
            Self::Bottom => (v(0.0, 0.0, 1.0), v(1.0, 0.0, 0.0), v(0.0, -1.0, 0.0)),
        }
    }
}

/// Where a text point `(u, v)` lands on the part: the surface point and the outward direction.
type Place<'a> = Box<dyn Fn(f64, f64) -> Option<(Vec3, Vec3)> + 'a>;

/// Options in model units (`mm` = model units per millimetre).
#[derive(Clone, Copy, Debug)]
pub struct EmbossOpts {
    pub on: On,
    /// side: (angle in degrees from the front, counter-clockwise seen from above; centre z).
    /// faces: the text centre in world coordinates: (x, z) on front/back, (y, z) on left/right,
    /// (x, y) on top/bottom.
    pub at: (Option<f64>, Option<f64>),
    /// capital letter height
    pub height: f64,
    /// relief: > 0 raised (emboss), < 0 sunk (deboss)
    pub depth: f64,
    pub mm: f64,
}

/// Möller-Trumbore: distance along `d` from `o` to the triangle, if hit.
fn ray_tri(o: Vec3, d: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f64> {
    let (e1, e2) = (b - a, c - a);
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-300 {
        return None;
    }
    let inv = 1.0 / det;
    let s = o - a;
    let u = s.dot(p) * inv;
    let tol = 1e-9;
    if !(-tol..=1.0 + tol).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = d.dot(q) * inv;
    if v < -tol || u + v > 1.0 + tol {
        return None;
    }
    Some(e2.dot(q) * inv)
}

/// Uniform 2D grid of triangle ids over a window of the ray parameter space.
struct Grid {
    lo: (f64, f64),
    cell: (f64, f64),
    n: usize,
    cells: Vec<Vec<u32>>,
}

impl Grid {
    fn new(lo: (f64, f64), hi: (f64, f64), n: usize) -> Self {
        let cell = (((hi.0 - lo.0) / n as f64).max(1e-12), ((hi.1 - lo.1) / n as f64).max(1e-12));
        Grid { lo, cell, n, cells: vec![Vec::new(); n * n] }
    }

    fn index(&self, v: f64, k: usize) -> usize {
        let (lo, c) = if k == 0 { (self.lo.0, self.cell.0) } else { (self.lo.1, self.cell.1) };
        ((v - lo) / c).floor().clamp(0.0, self.n as f64 - 1.0) as usize
    }

    /// Add `id` to every cell its box `a..b` touches (boxes outside the window are dropped).
    fn insert(&mut self, id: u32, a: (f64, f64), b: (f64, f64)) {
        let hi = (self.lo.0 + self.cell.0 * self.n as f64, self.lo.1 + self.cell.1 * self.n as f64);
        if a.0 > hi.0 || b.0 < self.lo.0 || a.1 > hi.1 || b.1 < self.lo.1 {
            return;
        }
        let (x0, x1, y0, y1) = (self.index(a.0, 0), self.index(b.0, 0), self.index(a.1, 1), self.index(b.1, 1));
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.cells[y * self.n + x].push(id);
            }
        }
    }

    fn at(&self, p: (f64, f64)) -> &[u32] {
        let x = ((p.0 - self.lo.0) / self.cell.0).floor();
        let y = ((p.1 - self.lo.1) / self.cell.1).floor();
        if x < 0.0 || y < 0.0 || x >= self.n as f64 || y >= self.n as f64 {
            return &[];
        }
        &self.cells[y as usize * self.n + x as usize]
    }
}

/// Wrap an angle to [-pi, pi).
fn wrap_pi(a: f64) -> f64 {
    (a + PI).rem_euclid(TAU) - PI
}

/// Split every edge longer than `edge` (shared midpoints, so no cracks) until none is, or the
/// face budget would be passed.
fn refine(m: &PolyMesh, edge: f64, max_faces: usize) -> PolyMesh {
    let t = m.triangulated();
    let mut verts = t.verts.clone();
    let mut tris: Vec<[usize; 3]> = t.faces.iter().map(|f| [f.verts[0], f.verts[1], f.verts[2]]).collect();
    loop {
        let base = verts.len();
        let mut split: HashMap<(usize, usize), usize> = HashMap::new();
        let mut order: Vec<(usize, usize)> = Vec::new();
        for tr in &tris {
            for k in 0..3 {
                let (a, b) = (tr[k], tr[(k + 1) % 3]);
                if (verts[a] - verts[b]).len() > edge {
                    let key = (a.min(b), a.max(b));
                    split.entry(key).or_insert_with(|| {
                        order.push(key);
                        base + order.len() - 1
                    });
                }
            }
        }
        if split.is_empty() || tris.len() + 3 * split.len() > max_faces {
            break;
        }
        for &(a, b) in &order {
            verts.push((verts[a] + verts[b]) * 0.5);
        }
        let mid = |a: usize, b: usize| split.get(&(a.min(b), a.max(b))).copied();
        let mut next = Vec::with_capacity(tris.len() * 2);
        for tr in &tris {
            let ms = [mid(tr[0], tr[1]), mid(tr[1], tr[2]), mid(tr[2], tr[0])];
            match ms.iter().filter(|m| m.is_some()).count() {
                0 => next.push(*tr),
                1 => {
                    let k = (0..3).find(|&k| ms[k].is_some()).unwrap_or(0);
                    let (v0, v1, v2, m) = (tr[k], tr[(k + 1) % 3], tr[(k + 2) % 3], ms[k].unwrap_or(0));
                    next.push([v0, m, v2]);
                    next.push([m, v1, v2]);
                }
                2 => {
                    let k = (0..3).find(|&k| ms[(k + 2) % 3].is_none()).unwrap_or(0);
                    let (v0, v1, v2) = (tr[k], tr[(k + 1) % 3], tr[(k + 2) % 3]);
                    let (m0, m1) = (ms[k].unwrap_or(0), ms[(k + 1) % 3].unwrap_or(0));
                    next.push([m0, v1, m1]);
                    next.push([v0, m0, m1]);
                    next.push([v0, m1, v2]);
                }
                _ => {
                    let (m0, m1, m2) = (ms[0].unwrap_or(0), ms[1].unwrap_or(0), ms[2].unwrap_or(0));
                    next.push([tr[0], m0, m2]);
                    next.push([m0, tr[1], m1]);
                    next.push([m2, m1, tr[2]]);
                    next.push([m0, m1, m2]);
                }
            }
        }
        tris = next;
    }
    let mut out = PolyMesh::new();
    out.verts = verts;
    for tr in tris {
        out.add_face(vec![tr[0], tr[1], tr[2]], 0, Some("text"));
    }
    out
}

/// Triangles' angular arcs round the axis `(ax, ay)`, relative to `theta0`, in a grid over
/// (angle, z). A triangle whose shadow covers the axis spans every angle.
fn side_grid(tri: &[[Vec3; 3]], ax: f64, ay: f64, theta0: f64, zr: (f64, f64), rmin: f64) -> Grid {
    let mut grid = Grid::new((-PI, zr.0), (PI, zr.1), 160);
    for (id, t) in tri.iter().enumerate() {
        let (zlo, zhi) = (t[0].z.min(t[1].z).min(t[2].z), t[0].z.max(t[1].z).max(t[2].z));
        let rel: Vec<(f64, f64)> = t.iter().map(|p| (p.x - ax, p.y - ay)).collect();
        let s = |i: usize, j: usize| rel[i].0 * rel[j].1 - rel[i].1 * rel[j].0;
        let (a, b, c) = (s(0, 1), s(1, 2), s(2, 0));
        let covers = (a >= 0.0 && b >= 0.0 && c >= 0.0) || (a <= 0.0 && b <= 0.0 && c <= 0.0);
        if covers || rel.iter().any(|&(x, y)| x.hypot(y) < rmin) {
            grid.insert(id as u32, (-PI, zlo), (PI, zhi));
            continue;
        }
        let mut ang: Vec<f64> = rel.iter().map(|&(x, y)| wrap_pi(y.atan2(x) - theta0)).collect();
        ang.sort_by(f64::total_cmp);
        let gaps = [ang[1] - ang[0], ang[2] - ang[1], ang[0] + TAU - ang[2]];
        let big = (0..3).max_by(|&i, &j| gaps[i].total_cmp(&gaps[j])).unwrap_or(2);
        let e = 1e-6;
        if big == 2 {
            grid.insert(id as u32, (ang[0] - e, zlo), (ang[2] + e, zhi));
        } else {
            // the arc runs through +-pi: two pieces
            grid.insert(id as u32, (ang[big + 1] - e, zlo), (PI, zhi));
            grid.insert(id as u32, (-PI, zlo), (ang[big] + e, zhi));
        }
    }
    grid
}

/// Raised (`depth > 0`) or sunk text on `part`: the part with the text joined to it, and a short
/// note on where the text went.
pub fn emboss(part: &PolyMesh, rings: &[Vec<Pt>], o: &EmbossOpts, op_id: u32) -> Result<(PolyMesh, String), String> {
    let verb = if o.depth >= 0.0 { "emboss" } else { "deboss" };
    if !(o.depth.is_finite() && o.depth.abs() > 1e-12 && o.height > 0.0) {
        return Err(format!("{verb}: need height > 0 and depth != 0"));
    }
    let bb = part.aabb();
    if !bb.is_valid() || part.faces.is_empty() {
        return Err(format!("{verb}: the part is empty"));
    }
    let diag = (bb.max - bb.min).len();
    // text extent (local u, v)
    let (mut ulo, mut uhi, mut vlo, mut vhi) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for &(x, y) in rings.iter().flatten() {
        ulo = ulo.min(x);
        uhi = uhi.max(x);
        vlo = vlo.min(y);
        vhi = vhi.max(y);
    }
    if ulo > uhi {
        return Err(format!("{verb}: no text to place"));
    }
    // raised text roots this far into the part, sunk text's cutter stands this far out of it
    let embed = (0.5 * o.depth.abs()).clamp(0.2 * o.mm, 0.5 * o.mm);
    let (w0, w1) = if o.depth > 0.0 { (-embed, o.depth) } else { (o.depth, embed) };
    let tri: Vec<[Vec3; 3]> = {
        let t = part.triangulated();
        t.faces.iter().map(|f| [t.verts[f.verts[0]], t.verts[f.verts[1]], t.verts[f.verts[2]]]).collect()
    };
    let centre = (bb.min + bb.max) * 0.5;
    let pad = 0.05 * diag + o.depth.abs() + embed;
    let size = format!("text {}x{} mm", num((uhi - ulo) / o.mm), num((vhi - vlo) / o.mm));
    // per-vertex placement: the surface point under (u, v) and the outward direction there
    let place: Place<'_>;
    let note;
    // the longest edge that still bends smoothly
    let edge;
    if o.on == On::Side {
        let theta0 = -FRAC_PI_2 + o.at.0.unwrap_or(0.0).to_radians();
        let zc = o.at.1.unwrap_or(centre.z);
        // the axis: the part's box centre, leaving out text added by an earlier emboss()
        let (ax, ay) = {
            let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
            for f in part.faces.iter().filter(|f| !f.tags.iter().any(|t| t.as_str() == "text")) {
                for &i in &f.verts {
                    let p = part.verts[i];
                    lo = (lo.0.min(p.x), lo.1.min(p.y));
                    hi = (hi.0.max(p.x), hi.1.max(p.y));
                }
            }
            if lo.0 <= hi.0 {
                ((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0)
            } else {
                (centre.x, centre.y)
            }
        };
        let grid = side_grid(&tri, ax, ay, theta0, (bb.min.z - pad, bb.max.z + pad), 1e-9 * diag);
        let tri = &tri;
        let cast = move |phi: f64, z: f64| -> Option<(Vec3, Vec3)> {
            let th = theta0 + phi;
            let d = Vec3::new(th.cos(), th.sin(), 0.0);
            let org = Vec3::new(ax, ay, z);
            let mut best: Option<f64> = None;
            for &id in grid.at((wrap_pi(phi), z)) {
                let t = &tri[id as usize];
                if let Some(s) = ray_tri(org, d, t[0], t[1], t[2]) {
                    if s > 0.0 && best.is_none_or(|b| s > b) {
                        best = Some(s);
                    }
                }
            }
            best.map(|s| (org + d * s, d))
        };
        let r0 = cast(0.0, zc)
            .map(|(p, _)| (p - Vec3::new(ax, ay, zc)).len())
            .ok_or_else(|| format!("{verb}: no side to wrap round at z={} (at=(angle, z): z must be within the part's height)", num(zc / o.mm)))?;
        if r0 < 1e-6 * diag {
            return Err(format!("{verb}: the side is on the axis at z={}", num(zc / o.mm)));
        }
        if (uhi - ulo) / r0 > 0.97 * TAU {
            return Err(format!(
                "{verb}: the text is {} mm long, more than the {} mm round the part: make height= smaller",
                num((uhi - ulo) / o.mm),
                num(TAU * r0 / o.mm)
            ));
        }
        // chord sag at most a third of the embedding, and short enough to follow the letters
        edge = (8.0 * r0 * embed / 3.0).sqrt().min(o.height / 3.0);
        note = format!("{verb}: {size} wrapped on the side (r {}) at {}deg, z={}", num(r0 / o.mm), num(o.at.0.unwrap_or(0.0)), num(zc / o.mm));
        place = Box::new(move |u, v| cast(u / r0, zc + v));
    } else {
        let (d, right, up) = o.on.frame();
        // `at` is in world coordinates along the face's axes; the frame may run against them
        let (sr, su) = (right.x + right.y + right.z, up.x + up.y + up.z);
        let (cu, cv) = (o.at.0.map_or(centre.dot(right), |a| a * sr), o.at.1.map_or(centre.dot(up), |b| b * su));
        // the part's box in (right, up) and how far back along the ray it starts
        let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
        let mut back = f64::MAX;
        for k in 0..8 {
            let p = Vec3::new(
                if k & 1 == 0 { bb.min.x } else { bb.max.x },
                if k & 2 == 0 { bb.min.y } else { bb.max.y },
                if k & 4 == 0 { bb.min.z } else { bb.max.z },
            );
            lo = (lo.0.min(p.dot(right)), lo.1.min(p.dot(up)));
            hi = (hi.0.max(p.dot(right)), hi.1.max(p.dot(up)));
            back = back.min(p.dot(d));
        }
        let mut grid = Grid::new((lo.0 - pad, lo.1 - pad), (hi.0 + pad, hi.1 + pad), 160);
        for (id, t) in tri.iter().enumerate() {
            let us = t.map(|p| p.dot(right));
            let vs = t.map(|p| p.dot(up));
            grid.insert(id as u32, (us[0].min(us[1]).min(us[2]), vs[0].min(vs[1]).min(vs[2])), (us[0].max(us[1]).max(us[2]), vs[0].max(vs[1]).max(vs[2])));
        }
        let start = back - pad;
        let tri = &tri;
        let cast = move |a: f64, b: f64| -> Option<(Vec3, Vec3)> {
            let org = right * a + up * b + d * start;
            let mut best: Option<f64> = None;
            for &id in grid.at((a, b)) {
                let t = &tri[id as usize];
                if let Some(s) = ray_tri(org, d, t[0], t[1], t[2]) {
                    if s > 0.0 && best.is_none_or(|b| s < b) {
                        best = Some(s);
                    }
                }
            }
            best.map(|s| (org + d * s, d * -1.0))
        };
        if cast(cu, cv).is_none() {
            return Err(format!(
                "{verb}: at=({}, {}) is off the part's {} ({}..{} x {}..{})",
                num(cu * sr / o.mm),
                num(cv * su / o.mm),
                o.on.name(),
                num((lo.0 * sr).min(hi.0 * sr) / o.mm),
                num((lo.0 * sr).max(hi.0 * sr) / o.mm),
                num((lo.1 * su).min(hi.1 * su) / o.mm),
                num((lo.1 * su).max(hi.1 * su) / o.mm)
            ));
        }
        edge = o.height / 6.0;
        note = format!("{verb}: {size} on the {} at ({}, {})", o.on.name(), num(cu * sr / o.mm), num(cv * su / o.mm));
        place = Box::new(move |u, v| cast(cu + u, cv + v));
    }
    // flat text solid, refined so it can bend, then laid onto the surface
    let flat = crate::svg_outline::extrude_nested(rings, w0, w1, op_id)?;
    let mut text = refine(&flat, edge.max(1e-6 * diag), 2_000_000);
    let mut missed: Option<(f64, f64)> = None;
    let mut cache: HashMap<(u64, u64), Option<(Vec3, Vec3)>> = HashMap::new();
    for v in text.verts.iter_mut() {
        let hit = *cache.entry((v.x.to_bits(), v.y.to_bits())).or_insert_with(|| place(v.x, v.y));
        match hit {
            Some((p, out)) => *v = p + out * v.z,
            None => {
                missed.get_or_insert((v.x, v.y));
            }
        }
    }
    if let Some((u, v)) = missed {
        return Err(format!(
            "{verb}: the text runs off the part ({} mm along, {} mm up from its centre): make height= smaller or move it with at=",
            num(u / o.mm),
            num(v / o.mm)
        ));
    }
    text.tag_all_faces("text");
    if text.signed_volume() <= 0.0 {
        return Err(format!("{verb}: the text folds over itself on this surface (a smaller height= or depth= may fit)"));
    }
    let out = boolean_op(part, &text, if o.depth > 0.0 { BoolOp::Union } else { BoolOp::Difference }, Some("text"), op_id)?;
    Ok((out, format!("{note}, {} {} mm", if o.depth > 0.0 { "raised" } else { "sunk" }, num(o.depth.abs() / o.mm))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::MeshInvariants;

    #[test]
    fn wraps_round_a_cylinder() {
        let cyl = crate::primitives::make_cylinder(20.0, 30.0, 64, 1);
        let rings = crate::ttf::builtin_text_rings("ADA", 8.0, 0.02).unwrap();
        let o = EmbossOpts { on: On::Side, at: (None, None), height: 8.0, depth: 0.6, mm: 1.0 };
        let (m, note) = emboss(&cyl, &rings, &o, 2).unwrap();
        let inv = MeshInvariants::compute(&m);
        assert!(inv.is_valid_solid(), "{inv:?}");
        assert!(m.signed_volume() > cyl.signed_volume(), "{note}");
    }
}
