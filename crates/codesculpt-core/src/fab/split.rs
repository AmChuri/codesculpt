//! `split_for_bed(big, printer="a1", pegs=true, clearance=fit("slip"))`: cut a part that is too big
//! for the printer into pieces that fit, with dowel holes to line them up, and lay them out on
//! plates.
//!
//! Cuts: the fewest straight cuts along x, y and z (equal pieces) so every piece fits the bed less
//! the arrange margin (`gap` from each edge) and the printer's height; the part may be turned 90
//! degrees on the bed when that needs fewer pieces (`arrange()` turns the pieces to match). Each
//! piece keeps the part's orientation, so it prints the way the part was drawn.
//!
//! Pegs: loose dowel pins (part `<name>_pin`, printed standing, ends chamfered) in holes drilled
//! into both faces of every cut, `clearance` wider per side than the pin. Holes across a vertical
//! cut are teardrops (point up) so they print without support. Two to four holes per face, where
//! the face has the most material round them (at least 2 mm of wall), as far apart as they fit;
//! thin faces get smaller pins (down to 3 mm) or none. Glue the pins in.
//!
//! Labels: each piece's number (`<name>_1`, `_2` ...) is sunk 0.6 mm into one of its cut faces,
//! where the pins leave room, so the pieces can be told apart and put back in order.

use super::emboss::{emboss, EmbossOpts, On};
use super::num;
use crate::arrange::{self, ArrangeOpts};
use crate::boolean::{boolean_op, BoolOp};
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use crate::remesh::bisect_mesh;
use crate::scene::Scene;

/// Printer heights (mm) for the beds `arrange::PRINTER_BEDS` knows; the same numbers as
/// `build_volume_mm[2]` in codesculpt-print's profiles.
const HEIGHTS: &[(&str, f64)] = &[
    ("a1", 256.0),
    ("a1_mini", 180.0),
    ("a2l", 325.0),
    ("p1s", 256.0),
    ("p1p", 256.0),
    ("x1c", 256.0),
    ("x1e", 256.0),
    ("h2d", 325.0),
    ("h2d_dual", 320.0),
    ("mk4s", 220.0),
    ("core_one", 270.0),
    ("xl", 360.0),
    ("k1c", 250.0),
    ("k2_plus", 350.0),
    ("kobra_3_v2", 260.0),
    ("voron_24_250", 250.0),
    ("voron_24_300", 300.0),
    ("voron_24_350", 350.0),
];

/// `(short name, width, depth, height)` in mm of a printer [`arrange::printer_bed`] knows.
pub fn printer_volume(name: &str) -> Option<(&'static str, f64, f64, f64)> {
    let (id, w, d) = arrange::printer_bed(name)?;
    let h = HEIGHTS.iter().find(|(n, _)| *n == id).map_or(w.min(d), |(_, h)| *h);
    Some((id, w, d, h))
}

/// Options; sizes in mm except where noted.
#[derive(Clone, Debug)]
pub struct SplitOpts {
    /// printable width, depth and height
    pub bed: (f64, f64, f64),
    pub printer: Option<String>,
    pub pegs: bool,
    /// per side, between pin and hole
    pub clearance: f64,
    pub max_parts: Option<usize>,
    /// dowel pin diameter
    pub peg_d: f64,
    /// arrange margin: from each bed edge and between pieces
    pub gap: f64,
    pub label: bool,
    /// model units per millimetre
    pub mm: f64,
}

impl SplitOpts {
    pub fn defaults(mm: f64) -> Self {
        let (id, w, d, h) = printer_volume(arrange::DEFAULT_PRINTER).unwrap_or(("a1", 256.0, 256.0, 256.0));
        SplitOpts {
            bed: (w, d, h),
            printer: Some(id.to_string()),
            pegs: true,
            clearance: crate::maker::fit("slip").unwrap_or(0.25),
            max_parts: None,
            peg_d: 5.0,
            gap: arrange::DEFAULT_GAP_MM,
            label: true,
            mm,
        }
    }
}

pub struct SplitReport {
    pub pieces: usize,
    /// names of the parts added (pieces, then the pin)
    pub parts: Vec<String>,
    /// one line for the user
    pub line: String,
}

fn comp(v: Vec3, a: usize) -> f64 {
    match a {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

fn unit(a: usize) -> Vec3 {
    match a {
        0 => Vec3::new(1.0, 0.0, 0.0),
        1 => Vec3::new(0.0, 1.0, 0.0),
        _ => Vec3::new(0.0, 0.0, 1.0),
    }
}

/// The two in-plane axes of a cut across axis `a`.
fn plane_axes(a: usize) -> (usize, usize) {
    match a {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

/// The part of `m` with `lo <= coordinate a <= hi`; `None` when nothing is left.
fn clip(m: &PolyMesh, a: usize, lo: Option<f64>, hi: Option<f64>, op_id: u32) -> Result<Option<PolyMesh>, String> {
    let mut cur = m.clone();
    let eps = 1e-9 * (m.aabb().max - m.aabb().min).len().max(1e-9);
    if let Some(h) = hi {
        let bb = cur.aabb();
        if comp(bb.min, a) >= h - eps {
            return Ok(None);
        }
        if comp(bb.max, a) > h + eps {
            cur = bisect_mesh(&cur, unit(a), h, false, op_id)?;
        }
    }
    if let Some(l) = lo {
        let bb = cur.aabb();
        if cur.faces.is_empty() || comp(bb.max, a) <= l + eps {
            return Ok(None);
        }
        if comp(bb.min, a) < l - eps {
            cur = bisect_mesh(&cur, unit(a), l, true, op_id)?;
        }
    }
    Ok((!cur.faces.is_empty()).then_some(cur))
}

/// A cut face of a piece: its flat triangles on the plane, in the plane's (s, t) coordinates.
struct Face {
    tris: Vec<[(f64, f64); 3]>,
    /// edges of the face's outline
    edges: Vec<((f64, f64), (f64, f64))>,
}

fn cut_face(piece: &PolyMesh, a: usize, c: f64, sign: f64) -> Face {
    let (sa, ta) = plane_axes(a);
    let t = piece.triangulated();
    let size = (piece.aabb().max - piece.aabb().min).len().max(1e-9);
    let eps = 1e-7 * size;
    let mut tris = Vec::new();
    let mut count: std::collections::HashMap<(usize, usize), (usize, (usize, usize))> = std::collections::HashMap::new();
    for f in &t.faces {
        let v = [t.verts[f.verts[0]], t.verts[f.verts[1]], t.verts[f.verts[2]]];
        if v.iter().any(|p| (comp(*p, a) - c).abs() > eps) {
            continue;
        }
        let n = (v[1] - v[0]).cross(v[2] - v[0]);
        if comp(n, a) * sign <= 0.0 {
            continue;
        }
        tris.push(v.map(|p| (comp(p, sa), comp(p, ta))));
        for k in 0..3 {
            let (i, j) = (f.verts[k], f.verts[(k + 1) % 3]);
            count.entry((i.min(j), i.max(j))).or_insert((0, (i, j))).0 += 1;
        }
    }
    let mut keys: Vec<_> = count.into_iter().filter(|(_, (n, _))| *n == 1).map(|(_, (_, e))| e).collect();
    keys.sort_unstable();
    let edges = keys.into_iter().map(|(i, j)| ((comp(t.verts[i], sa), comp(t.verts[i], ta)), (comp(t.verts[j], sa), comp(t.verts[j], ta)))).collect();
    Face { tris, edges }
}

fn in_tri(p: (f64, f64), t: &[(f64, f64); 3]) -> bool {
    let s = |a: (f64, f64), b: (f64, f64)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    let (d0, d1, d2) = (s(t[0], t[1]), s(t[1], t[2]), s(t[2], t[0]));
    (d0 >= 0.0 && d1 >= 0.0 && d2 >= 0.0) || (d0 <= 0.0 && d1 <= 0.0 && d2 <= 0.0)
}

fn seg_dist(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

impl Face {
    /// Points inside the face on a `step` grid with their distance to the outline, deepest first.
    fn spots(&self, step: f64) -> Vec<((f64, f64), f64)> {
        if self.tris.is_empty() {
            return Vec::new();
        }
        let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
        for p in self.tris.iter().flatten() {
            lo = (lo.0.min(p.0), lo.1.min(p.1));
            hi = (hi.0.max(p.0), hi.1.max(p.1));
        }
        let n0 = (((hi.0 - lo.0) / step).ceil() as usize).clamp(1, 400);
        let n1 = (((hi.1 - lo.1) / step).ceil() as usize).clamp(1, 400);
        let mut out = Vec::new();
        for i in 0..=n0 {
            for j in 0..=n1 {
                let p = (lo.0 + (hi.0 - lo.0) * i as f64 / n0 as f64, lo.1 + (hi.1 - lo.1) * j as f64 / n1 as f64);
                if !self.tris.iter().any(|t| in_tri(p, t)) {
                    continue;
                }
                let d = self.edges.iter().map(|&(a, b)| seg_dist(p, a, b)).fold(f64::MAX, f64::min);
                out.push((p, d));
            }
        }
        out.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0 .0.total_cmp(&b.0 .0)).then(a.0 .1.total_cmp(&b.0 .1)));
        out
    }
}

/// Farthest-point picks among `spots` deep enough for a hole of radius `need`: the deepest
/// first, then each farthest from those chosen, `min_gap` apart, at most `most`.
fn pick(spots: &[((f64, f64), f64)], need: f64, min_gap: f64, most: usize) -> Vec<(f64, f64)> {
    let ok: Vec<(f64, f64)> = spots.iter().filter(|s| s.1 >= need).map(|s| s.0).collect();
    let mut chosen: Vec<(f64, f64)> = Vec::new();
    if let Some(&first) = ok.first() {
        chosen.push(first);
    }
    while chosen.len() < most {
        let far = ok
            .iter()
            .map(|&p| (p, chosen.iter().map(|q| (p.0 - q.0).hypot(p.1 - q.1)).fold(f64::MAX, f64::min)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        match far {
            Some((p, d)) if d >= min_gap => chosen.push(p),
            _ => break,
        }
    }
    chosen
}

/// Distance from `o` along `d` to where the ray leaves the solid (first surface hit).
fn depth_inside(tris: &[[Vec3; 3]], o: Vec3, d: Vec3) -> f64 {
    let mut best = f64::MAX;
    for t in tris {
        let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
        let p = d.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-300 {
            continue;
        }
        let s = o - t[0];
        let u = s.dot(p) / det;
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let q = s.cross(e1);
        let v = d.dot(q) / det;
        if v < 0.0 || u + v > 1.0 {
            continue;
        }
        let k = e2.dot(q) / det;
        if k > 1e-9 && k < best {
            best = k;
        }
    }
    best
}

/// One planned dowel: the cut it crosses and where.
struct Dowel {
    axis: usize,
    c: f64,
    at: (f64, f64),
    d: f64,
    low: usize,
    high: usize,
}

fn tris_of(m: &PolyMesh) -> Vec<[Vec3; 3]> {
    let t = m.triangulated();
    t.faces.iter().map(|f| [t.verts[f.verts[0]], t.verts[f.verts[1]], t.verts[f.verts[2]]]).collect()
}

/// Hole cutter across the cut: a cylinder along z, a teardrop (point up) along x or y.
fn hole_cutter(w: &Dowel, depth: f64, clearance: f64, op_id: u32) -> Result<PolyMesh, String> {
    let r = w.d / 2.0 + clearance;
    let (sa, ta) = plane_axes(w.axis);
    let mut p = Vec3::new(0.0, 0.0, 0.0);
    let set = |p: &mut Vec3, a: usize, v: f64| match a {
        0 => p.x = v,
        1 => p.y = v,
        _ => p.z = v,
    };
    set(&mut p, sa, w.at.0);
    set(&mut p, ta, w.at.1);
    set(&mut p, w.axis, w.c - depth);
    let mut m = if w.axis == 2 {
        let mut c = crate::primitives::make_cylinder(r, 2.0 * depth, 48, op_id);
        c.translate(Vec3::new(0.0, 0.0, depth));
        c
    } else {
        let mut t = crate::maker::teardrop(2.0 * r, 2.0 * depth, op_id)?;
        if w.axis == 0 {
            t.rotate_deg(0.0, 0.0, -90.0);
        }
        t
    };
    m.translate(p);
    Ok(m)
}

/// Cut `name` into pieces that fit the bed (see the module docs), replace it in the scene with
/// the pieces and the dowel pin, and arrange the plates.
pub fn split_for_bed(scene: &mut Scene, name: &str, o: &SplitOpts) -> Result<SplitReport, String> {
    let mesh = (**scene.get_part(name).map_err(|_| format!("no part '{name}' (split_for_bed cuts one named part)"))?).clone();
    let mm = o.mm;
    let op_id = scene.next_op();
    let bb = mesh.aabb();
    if !bb.is_valid() || mesh.faces.is_empty() {
        return Err(format!("'{name}' is empty"));
    }
    let size = Vec3::new((bb.max.x - bb.min.x) / mm, (bb.max.y - bb.min.y) / mm, (bb.max.z - bb.min.z) / mm);
    let usable = (o.bed.0 - 2.0 * o.gap, o.bed.1 - 2.0 * o.gap, o.bed.2);
    if !(usable.0 > 10.0 && usable.1 > 10.0 && usable.2 > 1.0) {
        return Err(format!("bed {}x{} less gap={} each side leaves no room", num(o.bed.0), num(o.bed.1), num(o.gap)));
    }
    let bed_label = format!("{}{}x{}x{}", o.printer.as_ref().map_or(String::new(), |p| format!("{p} ")), num(o.bed.0), num(o.bed.1), num(o.bed.2));
    let cnt = |s: f64, u: f64| ((s / u) - 1e-9).ceil().max(1.0) as usize;
    let straight = (cnt(size.x, usable.0), cnt(size.y, usable.1));
    let turned = (cnt(size.x, usable.1), cnt(size.y, usable.0));
    let (nx, ny) = if turned.0 * turned.1 < straight.0 * straight.1 { turned } else { straight };
    let nz = cnt(size.z, usable.2);
    let n = [nx, ny, nz];
    let total = nx * ny * nz;
    let dims = format!("{}x{}x{} mm", num(size.x), num(size.y), num(size.z));
    if total == 1 {
        return Ok(SplitReport { pieces: 1, parts: vec![name.to_string()], line: format!("split_for_bed: '{name}' {dims} fits the {bed_label} bed as it is: nothing cut") });
    }
    if let Some(most) = o.max_parts {
        if total > most {
            return Err(format!("'{name}' {dims} needs {total} pieces ({nx}x{ny}x{nz}) for the {bed_label} bed, more than max_parts={most}: scale it down or allow more pieces"));
        }
    }
    if total > 64 {
        return Err(format!("'{name}' {dims} would need {total} pieces for the {bed_label} bed: scale it down (or use a bigger printer)"));
    }
    let taken = scene.part_names();
    for k in 1..=total {
        let p = format!("{name}_{k}");
        if taken.contains(&p) {
            return Err(format!("'{p}' already exists; rename it or the part"));
        }
    }
    // cut planes per axis (model units)
    let cuts: Vec<Vec<f64>> = (0..3).map(|a| (1..n[a]).map(|k| comp(bb.min, a) + (comp(bb.max, a) - comp(bb.min, a)) * k as f64 / n[a] as f64).collect()).collect();
    let lo_hi = |a: usize, i: usize| -> (Option<f64>, Option<f64>) { (i.checked_sub(1).map(|j| cuts[a][j]), cuts[a].get(i).copied()) };
    // pieces by cell, bottom layer first, then front to back, left to right
    let mut slabs: Vec<(usize, PolyMesh)> = Vec::new();
    for ix in 0..nx {
        let (l, h) = lo_hi(0, ix);
        if let Some(m) = clip(&mesh, 0, l, h, op_id)? {
            slabs.push((ix, m));
        }
    }
    let mut cells: Vec<([usize; 3], PolyMesh)> = Vec::new();
    for (ix, s) in &slabs {
        for iy in 0..ny {
            let (l, h) = lo_hi(1, iy);
            let Some(row) = clip(s, 1, l, h, op_id)? else { continue };
            for iz in 0..nz {
                let (l, h) = lo_hi(2, iz);
                if let Some(c) = clip(&row, 2, l, h, op_id)? {
                    cells.push(([*ix, iy, iz], c));
                }
            }
        }
    }
    cells.sort_by_key(|(c, _)| (c[2], c[1], c[0]));
    let index_of = |c: [usize; 3]| cells.iter().position(|(k, _)| *k == c);
    // holes reach up to 6 mm into a piece: a spot on one cut face keeps `margin` from the other
    // cuts, so holes (and labels) from two faces of a piece never run into each other
    let clear_of_cuts = |a: usize, p: (f64, f64), margin: f64| {
        let (sa, ta) = plane_axes(a);
        cuts[sa].iter().all(|c| (p.0 - c).abs() >= margin) && cuts[ta].iter().all(|c| (p.1 - c).abs() >= margin)
    };
    // dowels: every face two pieces share
    let mut dowels: Vec<Dowel> = Vec::new();
    let mut thin_faces = 0usize;
    let wall = 2.0 * mm;
    let mut faces_of: Vec<Vec<(usize, f64, f64)>> = vec![Vec::new(); cells.len()];
    for (i, (c, piece)) in cells.iter().enumerate() {
        for a in 0..3 {
            if c[a] + 1 >= n[a] {
                continue;
            }
            let mut nb = *c;
            nb[a] += 1;
            let Some(j) = index_of(nb) else { continue };
            let cut = cuts[a][c[a]];
            faces_of[i].push((a, cut, 1.0));
            faces_of[j].push((a, cut, -1.0));
            if !o.pegs {
                continue;
            }
            let face = cut_face(piece, a, cut, 1.0);
            let spots: Vec<_> = face.spots(1.0 * mm).into_iter().filter(|s| clear_of_cuts(a, s.0, (7.0 + o.peg_d / 2.0 + o.clearance) * mm + wall)).collect();
            let (lo, hi) = spots.iter().fold(((f64::MAX, f64::MAX), (f64::MIN, f64::MIN)), |(lo, hi), s| ((lo.0.min(s.0 .0), lo.1.min(s.0 .1)), (hi.0.max(s.0 .0), hi.1.max(s.0 .1))));
            let extent = (hi.0 - lo.0).max(hi.1 - lo.1).max(0.0);
            let most = (2 + (extent / (80.0 * mm)) as usize).min(4);
            // the pin size that fits: as asked, or smaller down to 3 mm
            let mut placed = false;
            for d in [o.peg_d, o.peg_d * 0.8, o.peg_d * 0.6].into_iter().filter(|d| *d >= 3.0 - 1e-9) {
                let need = (d / 2.0 + o.clearance) * mm + wall;
                let at = pick(&spots, need, 3.0 * d * mm, most);
                if !at.is_empty() {
                    dowels.extend(at.into_iter().map(|p| Dowel { axis: a, c: cut, at: p, d: d * mm, low: i, high: j }));
                    placed = true;
                    break;
                }
            }
            if !placed {
                thin_faces += 1;
            }
        }
    }
    // one pin size for every hole (the smallest a face needed), so every pin fits every hole
    let pin_d = dowels.iter().map(|w| w.d).fold(f64::MAX, f64::min);
    for w in dowels.iter_mut() {
        w.d = pin_d;
    }
    // one hole depth for every dowel (so all pins match): 6 mm, less where a piece is shallower
    let mut depth = 6.0 * mm;
    if !dowels.is_empty() {
        let tri: Vec<Vec<[Vec3; 3]>> = cells.iter().map(|(_, m)| tris_of(m)).collect();
        for w in &dowels {
            let (sa, ta) = plane_axes(w.axis);
            for (k, dir) in [(w.low, -1.0), (w.high, 1.0)] {
                let r = w.d / 2.0 + o.clearance * mm;
                for (ds, dt) in [(0.0, 0.0), (r, 0.0), (-r, 0.0), (0.0, r), (0.0, -r)] {
                    let mut p = Vec3::new(0.0, 0.0, 0.0);
                    let s = |p: &mut Vec3, a: usize, v: f64| match a {
                        0 => p.x = v,
                        1 => p.y = v,
                        _ => p.z = v,
                    };
                    s(&mut p, sa, w.at.0 + ds);
                    s(&mut p, ta, w.at.1 + dt);
                    s(&mut p, w.axis, w.c);
                    let inside = depth_inside(&tri[k], p, unit(w.axis) * dir);
                    depth = depth.min(inside - 1.0 * mm);
                }
            }
        }
        if depth < 3.0 * mm {
            return Err(format!("the pieces are too shallow behind the cuts for dowels ({} mm): use pegs=false and glue the faces", num(depth.max(0.0) / mm)));
        }
    }
    // drill
    let clear = o.clearance * mm;
    let mut drilled: Vec<PolyMesh> = cells.iter().map(|(_, m)| m.clone()).collect();
    for (k, piece) in drilled.iter_mut().enumerate() {
        let mut tool = PolyMesh::new();
        for w in dowels.iter().filter(|w| w.low == k || w.high == k) {
            tool.append_mesh(&hole_cutter(w, depth, clear, op_id)?);
        }
        if !tool.faces.is_empty() {
            tool.tag_all_faces("dowel");
            *piece = boolean_op(piece, &tool, BoolOp::Difference, Some("dowel"), op_id)?;
        }
    }
    // labels: the piece number sunk into a cut face, clear of the holes
    let mut unlabelled = 0usize;
    if o.label {
        for (k, piece) in drilled.iter_mut().enumerate() {
            let tag = format!("{}", k + 1);
            let mut done = false;
            for &(a, c, sign) in &faces_of[k] {
                let face = cut_face(&cells[k].1, a, c, sign);
                let spots = face.spots(1.0 * mm);
                let margin = if dowels.is_empty() { 0.0 } else { (7.0 + o.peg_d / 2.0 + o.clearance) * mm };
                let deepest = spots.first().map_or(0.0, |s| s.1);
                let h = (5.0 * mm).min(deepest * 0.8);
                if h < 2.5 * mm {
                    continue;
                }
                let half = 0.5 * (0.7 * h * tag.len() as f64).hypot(h) + 0.5 * mm;
                let holes: Vec<(f64, f64, f64)> = dowels.iter().filter(|w| w.axis == a && (w.c - c).abs() < 1e-9 && (w.low == k || w.high == k)).map(|w| (w.at.0, w.at.1, w.d / 2.0 + clear)).collect();
                let spot = spots.iter().find(|(p, d)| *d >= half && clear_of_cuts(a, *p, half + margin) && holes.iter().all(|h| (p.0 - h.0).hypot(p.1 - h.1) >= half + h.2 + 1.0 * mm));
                let Some(&(p, _)) = spot else { continue };
                let on = match (a, sign > 0.0) {
                    (0, true) => On::Right,
                    (0, false) => On::Left,
                    (1, true) => On::Back,
                    (1, false) => On::Front,
                    (_, true) => On::Top,
                    (_, false) => On::Bottom,
                };
                let rings = crate::ttf::builtin_text_rings(&tag, h, 0.02 * mm)?;
                let eo = EmbossOpts { on, at: (Some(p.0), Some(p.1)), height: h, depth: -0.6 * mm, mm };
                if let Ok((m, _)) = emboss(piece, &rings, &eo, op_id) {
                    *piece = m;
                    done = true;
                    break;
                }
            }
            if !done {
                unlabelled += 1;
            }
        }
    }
    // dowel pin: chamfered both ends, standing
    let pin = if dowels.is_empty() {
        None
    } else {
        let d = pin_d;
        let len = 2.0 * depth - 1.0 * mm;
        let (r, ch) = (d / 2.0, (0.4 * mm).min(d / 4.0));
        let m = crate::primitives::make_revolve(&[(0.0, 0.0), (r - ch, 0.0), (r, ch), (r, len - ch), (r - ch, len), (0.0, len)], 48, op_id)?;
        Some((m, d, len))
    };
    // the scene: pieces replace the part, the pin joins them, then plates
    let settings = scene.slicer.settings.get(name).cloned();
    scene.remove_part(name).map_err(|e| e.to_string())?;
    scene.slicer.settings.remove(name);
    let mut parts = Vec::new();
    for (k, piece) in drilled.into_iter().enumerate() {
        let pn = format!("{name}_{}", k + 1);
        scene.set_part(pn.clone(), piece).map_err(|e| e.to_string())?;
        if let Some(s) = &settings {
            scene.slicer.settings.insert(pn.clone(), s.clone());
        }
        parts.push(pn);
    }
    let pin_note = match &pin {
        Some((m, d, len)) => {
            let pn = format!("{name}_pin");
            let mut m = m.clone();
            m.translate(Vec3::new(bb.max.x + 10.0 * mm, bb.min.y, 0.0));
            scene.set_part(pn.clone(), m).map_err(|e| e.to_string())?;
            arrange::copies(scene, &pn, dowels.len(), o.gap).map_err(|e| e.to_string())?;
            parts.push(pn);
            format!(
                ", {} dowel pin{} d{}x{} (part {name}_pin; holes {} deep, {}/side clearance)",
                dowels.len(),
                if dowels.len() == 1 { "" } else { "s" },
                num(d / mm),
                num(len / mm),
                num(depth / mm),
                num(o.clearance)
            )
        }
        None if o.pegs => ", no pegs (faces too thin: glue them flat)".to_string(),
        None => String::new(),
    };
    let ao = ArrangeOpts { bed: (o.bed.0, o.bed.1), printer: o.printer.clone(), gap: o.gap, ..ArrangeOpts::default() };
    let rep = arrange::arrange(scene, &ao).map_err(|e| e.to_string())?;
    let mut line = format!("split_for_bed: '{name}' {dims} -> {} pieces ({nx}x{ny}x{nz}) {name}_1..{name}_{} for {bed_label}{pin_note}", cells.len(), cells.len());
    if o.label {
        line.push_str(if unlabelled == 0 { ", numbered on a cut face" } else { ", some too small to number" });
    }
    if thin_faces > 0 {
        line.push_str(&format!(", {thin_faces} face{} too thin for pins", if thin_faces == 1 { "" } else { "s" }));
    }
    line.push_str("; ");
    line.push_str(&rep.line);
    Ok(SplitReport { pieces: cells.len(), parts, line })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_known_bed_has_a_height() {
        for (id, ..) in arrange::PRINTER_BEDS {
            assert!(HEIGHTS.iter().any(|(n, _)| n == id), "{id}");
        }
    }
}
