//! Flat sketches: 2D regions with holes that a model draws, combines and rounds before turning
//! them into a solid (`extrude2d`, `revolve`, `loft`, `sweep`).
//!
//! A [`Sketch`] is a set of simple rings with the material on the left of every ring: outer
//! boundaries counter-clockwise, holes clockwise. Rings never cross; two may share a point. Every
//! operation returns a sketch in that form, so the next one can rely on it.
//!
//! - [`overlay`]: booleans (add, cut, intersect) and the clean-up of raw outlines, by winding
//!   numbers over the split edges of both operands.
//! - [`round`]: offsets, fillets and chamfers.
//! - [`solid`]: the solids made from sketches.

pub mod overlay;
pub mod round;
pub mod solid;

pub use overlay::{BoolOp2, Fill};

/// A 2D point `(x, y)`.
pub type Pt = (f64, f64);

/// A flat region: simple rings, outer boundaries counter-clockwise and holes clockwise.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sketch {
    pub rings: Vec<Vec<Pt>>,
    /// Per ring and point: the boundary passes from one boolean operand to the other there
    /// (the corners `fillet=` rounds). Empty when not known.
    pub seams: Vec<Vec<bool>>,
}

/// Most points a sketch may hold; a runaway pattern or offset fails instead of hanging.
pub const MAX_POINTS: usize = 400_000;

pub(crate) fn area(r: &[Pt]) -> f64 {
    let n = r.len();
    (0..n).map(|i| r[i].0 * r[(i + 1) % n].1 - r[(i + 1) % n].0 * r[i].1).sum::<f64>() / 2.0
}

pub(crate) fn cross(o: Pt, a: Pt, b: Pt) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

pub(crate) fn dist(a: Pt, b: Pt) -> f64 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

/// Bounding box `[xmin, ymin, xmax, ymax]` of the points (inverted when there are none).
pub(crate) fn bbox<'a>(pts: impl IntoIterator<Item = &'a Pt>) -> [f64; 4] {
    pts.into_iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, p| {
        [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]
    })
}

/// Even-odd point-in-ring test.
pub(crate) fn point_in_ring(r: &[Pt], p: Pt) -> bool {
    let n = r.len();
    let mut inside = false;
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (a, b) = (r[i], r[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Size of the coordinates in play: the largest extent or distance from the origin, never 0.
pub(crate) fn scale_of<'a>(pts: impl IntoIterator<Item = &'a Pt>) -> f64 {
    let b = bbox(pts);
    if !b[0].is_finite() {
        return 1.0;
    }
    let s = (b[2] - b[0]).max(b[3] - b[1]).max(b.iter().fold(0.0f64, |m, v| m.max(v.abs())));
    if s > 0.0 && s.is_finite() {
        s
    } else {
        1.0
    }
}

/// Reasons a sketch cannot be made, worded for the person writing the script.
pub fn crossing_error(rings: &[Vec<Pt>]) -> Option<String> {
    let (i, j, p) = overlay::first_crossing(rings)?;
    let what = if i.0 == j.0 { format!("ring {} crosses itself", i.0) } else { format!("rings {} and {} cross", i.0, j.0) };
    Some(format!(
        "{what} at ({}, {}) (edges {} and {}); a sketch outline must not cross itself: fix the points, or pass fill=\"nonzero\" or fill=\"evenodd\" to fill it like an SVG",
        fmt(p.0),
        fmt(p.1),
        i.1,
        j.1
    ))
}

/// A number for a message: short, no trailing zeros, no negative zero.
pub(crate) fn fmt(v: f64) -> String {
    let r = (v * 1e4).round() / 1e4;
    let r = if r == 0.0 { 0.0 } else { r };
    format!("{r}")
}

impl Sketch {
    /// A sketch from raw rings, filled by `rule` (crossings resolved, rings re-oriented).
    pub fn from_rings(rings: &[Vec<Pt>], rule: Fill) -> Sketch {
        let cleaned: Vec<Vec<Pt>> = rings.iter().filter_map(|r| clean_ring(r)).collect();
        overlay::fill(&cleaned, rule)
    }

    /// A sketch of one outline that must not cross itself (a clear error says where it does).
    pub fn from_outline(pts: &[Pt]) -> Result<Sketch, String> {
        if pts.iter().any(|p| !(p.0.is_finite() && p.1.is_finite())) {
            return Err("outline has a point that is not a finite number".into());
        }
        let ring = clean_ring(pts)
            .ok_or_else(|| format!("outline needs at least 3 distinct points (got {})", pts.len()))?;
        if let Some(e) = crossing_error(std::slice::from_ref(&ring)) {
            return Err(e);
        }
        let s = Sketch::from_rings(&[ring], Fill::NonZero);
        if s.is_empty() {
            return Err("outline encloses no area (its points lie on one line)".into());
        }
        Ok(s)
    }

    pub fn is_empty(&self) -> bool {
        self.rings.is_empty()
    }

    /// Filled area (holes subtracted).
    pub fn area(&self) -> f64 {
        self.rings.iter().map(|r| area(r)).sum()
    }

    pub fn point_count(&self) -> usize {
        self.rings.iter().map(Vec::len).sum()
    }

    /// `[xmin, ymin, xmax, ymax]`.
    pub fn bbox(&self) -> [f64; 4] {
        bbox(self.rings.iter().flatten())
    }

    /// The outer rings with the holes inside each: `(outer, holes)` ring indices.
    pub fn regions(&self) -> Vec<(usize, Vec<usize>)> {
        let outers: Vec<usize> = (0..self.rings.len()).filter(|&i| area(&self.rings[i]) > 0.0).collect();
        let mut out: Vec<(usize, Vec<usize>)> = outers.iter().map(|&o| (o, Vec::new())).collect();
        let boxes: Vec<[f64; 4]> = self.rings.iter().map(|r| bbox(r)).collect();
        for h in (0..self.rings.len()).filter(|&i| area(&self.rings[i]) < 0.0) {
            // a point just on the material side of the hole's longest edge lies in its outer ring
            let p = material_point(&self.rings[h]);
            let owner = (0..outers.len())
                .filter(|&k| {
                    let b = boxes[outers[k]];
                    p.0 >= b[0] && p.0 <= b[2] && p.1 >= b[1] && p.1 <= b[3] && point_in_ring(&self.rings[outers[k]], p)
                })
                .min_by(|&x, &y| area(&self.rings[outers[x]]).total_cmp(&area(&self.rings[outers[y]])));
            if let Some(k) = owner {
                out[k].1.push(h);
            }
        }
        out
    }

    /// Number of outer rings and of holes.
    pub fn counts(&self) -> (usize, usize) {
        let outer = self.rings.iter().filter(|r| area(r) > 0.0).count();
        (outer, self.rings.len() - outer)
    }

    /// Every point moved by `f` (an affine map); `flips` says whether it mirrors (rings are then
    /// reversed to keep the material on the left).
    pub fn mapped(&self, flips: bool, f: impl Fn(Pt) -> Pt) -> Sketch {
        let rings = self
            .rings
            .iter()
            .map(|r| {
                let mut m: Vec<Pt> = r.iter().map(|&p| f(p)).collect();
                if flips {
                    m.reverse();
                }
                m
            })
            .collect();
        let seams = self
            .seams
            .iter()
            .map(|s| {
                let mut s = s.clone();
                if flips {
                    s.reverse();
                }
                s
            })
            .collect();
        Sketch { rings, seams }
    }

    pub fn translated(&self, dx: f64, dy: f64) -> Sketch {
        self.mapped(false, |(x, y)| (x + dx, y + dy))
    }

    /// Turned `deg` degrees counter-clockwise about `(cx, cy)`.
    pub fn rotated(&self, deg: f64, cx: f64, cy: f64) -> Sketch {
        let (s, c) = deg.to_radians().sin_cos();
        self.mapped(false, |(x, y)| {
            let (u, v) = (x - cx, y - cy);
            (cx + u * c - v * s, cy + u * s + v * c)
        })
    }

    /// Scaled about the origin; a negative factor mirrors. Both factors must be non-zero.
    pub fn scaled(&self, sx: f64, sy: f64) -> Sketch {
        self.mapped(sx * sy < 0.0, |(x, y)| (x * sx, y * sy))
    }

    /// The union with other sketches (a list joined into one).
    pub fn union_all(parts: &[Sketch]) -> Sketch {
        let rings: Vec<Vec<Pt>> = parts.iter().flat_map(|s| s.rings.iter().cloned()).collect();
        overlay::fill(&rings, Fill::Positive)
    }

    /// Boolean with another sketch.
    pub fn boolean(&self, other: &Sketch, op: BoolOp2) -> Sketch {
        overlay::boolean(&self.rings, &other.rings, op)
    }
}

/// A point slightly to the left of the ring's longest edge (inside the material).
pub(crate) fn material_point(r: &[Pt]) -> Pt {
    let n = r.len();
    let i = (0..n).max_by(|&a, &b| dist(r[a], r[(a + 1) % n]).total_cmp(&dist(r[b], r[(b + 1) % n]))).unwrap_or(0);
    let (p, q) = (r[i], r[(i + 1) % n]);
    let len = dist(p, q).max(1e-300);
    let e = (len * 1e-4).min(scale_of(r) * 1e-7);
    ((p.0 + q.0) / 2.0 - (q.1 - p.1) / len * e, (p.1 + q.1) / 2.0 + (q.0 - p.0) / len * e)
}

/// Consecutive duplicate points dropped, the closing repeat dropped; `None` when fewer than 3
/// points remain, or a point is not finite.
pub(crate) fn clean_ring(pts: &[Pt]) -> Option<Vec<Pt>> {
    let tol = scale_of(pts) * 1e-12;
    let mut out: Vec<Pt> = Vec::with_capacity(pts.len());
    for &p in pts {
        if !(p.0.is_finite() && p.1.is_finite()) {
            return None;
        }
        if out.last().is_none_or(|&q| dist(q, p) > tol) {
            out.push(p);
        }
    }
    while out.len() > 1 && dist(out[0], out[out.len() - 1]) <= tol {
        out.pop();
    }
    (out.len() >= 3).then_some(out)
}

/// Rectangle `w` x `h` centred on `(cx, cy)`, corners rounded with radius `r` (`r = 0` sharp),
/// `segs` points per full turn of the rounding.
pub fn rect(w: f64, h: f64, cx: f64, cy: f64, r: f64, segs: usize) -> Result<Sketch, String> {
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return Err(format!("w and h must be > 0 (got w={}, h={})", fmt(w), fmt(h)));
    }
    if !(r.is_finite() && r >= 0.0) {
        return Err(format!("r must be >= 0 (got {})", fmt(r)));
    }
    let (hw, hh) = (w / 2.0, h / 2.0);
    let r = r.min(hw).min(hh);
    let mut pts = Vec::new();
    if r <= 0.0 {
        pts.extend([(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)]);
    } else {
        let steps = (segs / 4).max(1);
        let corners = [(hw - r, -hh + r, -90.0f64), (hw - r, hh - r, 0.0), (-hw + r, hh - r, 90.0), (-hw + r, -hh + r, 180.0)];
        for (x, y, a0) in corners {
            for k in 0..=steps {
                let a = (a0 + 90.0 * k as f64 / steps as f64).to_radians();
                pts.push((x + r * a.cos(), y + r * a.sin()));
            }
        }
    }
    let pts: Vec<Pt> = pts.into_iter().map(|(x, y)| (x + cx, y + cy)).collect();
    Ok(Sketch::from_rings(&[pts], Fill::NonZero))
}

/// Circle of radius `r` centred on `(cx, cy)` with `segs` points.
pub fn circle(r: f64, cx: f64, cy: f64, segs: usize) -> Result<Sketch, String> {
    if !(r.is_finite() && r > 0.0) {
        return Err(format!("r must be > 0 (got {})", fmt(r)));
    }
    let n = segs.max(3);
    let pts: Vec<Pt> = (0..n)
        .map(|i| {
            let (s, c) = (std::f64::consts::TAU * i as f64 / n as f64).sin_cos();
            (cx + r * c, cy + r * s)
        })
        .collect();
    Ok(Sketch { rings: vec![pts], seams: Vec::new() })
}

/// Slot (stadium): `len` long between the centres of its round ends, `w` wide, along x, centred
/// on `(cx, cy)`; `segs` points per full turn of the ends.
pub fn slot(len: f64, w: f64, cx: f64, cy: f64, segs: usize) -> Result<Sketch, String> {
    if !(len.is_finite() && w.is_finite() && len >= 0.0 && w > 0.0) {
        return Err(format!("len must be >= 0 and w > 0 (got len={}, w={})", fmt(len), fmt(w)));
    }
    let r = w / 2.0;
    if len <= 0.0 {
        return circle(r, cx, cy, segs);
    }
    let half = (segs / 2).max(2);
    let mut pts = Vec::with_capacity(2 * half + 2);
    for (x, a0) in [(len / 2.0, -90.0f64), (-len / 2.0, 90.0)] {
        for k in 0..=half {
            let a = (a0 + 180.0 * k as f64 / half as f64).to_radians();
            pts.push((cx + x + r * a.cos(), cy + r * a.sin()));
        }
    }
    Ok(Sketch::from_rings(&[pts], Fill::NonZero))
}

#[cfg(test)]
mod tests;
