//! Maker recipes: whole printable parts in one call, so an LLM writes `pot(h=60, d=70)` instead of
//! a page of profile maths. Every recipe returns a watertight solid in model units (mm in
//! practice), sitting on z = 0 and centred on the Z axis unless noted.
//!
//! Fit numbers come from measured prints on a Bambu Lab A1 with PLA (CodeSculpt's maker notes):
//! a small pocket prints ~0.09 mm per side tighter than drawn, horizontal holes ~0.3 mm small, and
//! sharp acute tips print long, so pockets and tiles get rounded corners.

use crate::boolean::{boolean_op, BoolOp};
use crate::curves::make_extrude_2d_with_holes;
use crate::mesh::PolyMesh;
use crate::primitives::{make_extrude_2d, make_revolve};

type Pt = (f64, f64);

/// Per-side clearance (mm) for a named fit, measured on FDM prints. Names are matched in any
/// case (`"Slip"`, `"PRESS"`) and without surrounding spaces.
pub fn fit(kind: &str) -> Result<f64, String> {
    Ok(match kind.trim().to_ascii_lowercase().as_str() {
        "press" | "tight" => 0.10,  // pressed in, holds without glue (saw-edged tiles)
        "snug" => 0.15,
        "slip" | "sliding" => 0.25, // slides in and out by hand
        "loose" | "free" => 0.40,   // moves freely (hinges, lids that lift off)
        "magnet" => 0.05,           // disc magnet pressed into a pocket
        "hole" => 0.15,             // vertical round hole around a pin (horizontal holes: use teardrop + 0.3)
        _ => return Err(format!("fit: unknown kind '{kind}' (press, snug, slip, loose, magnet, hole)")),
    })
}

/// Rounded rectangle outline (CCW), `w` x `d`, corner radius `r`, centred.
pub fn rrect(w: f64, d: f64, r: f64, segs: usize) -> Result<Vec<Pt>, String> {
    if !(w > 0.0 && d > 0.0) {
        return Err("rrect: w and d must be > 0".into());
    }
    let r = r.clamp(0.0, w.min(d) / 2.0 - 1e-6).max(0.0);
    if r < 1e-6 {
        return Ok(vec![(-w / 2.0, -d / 2.0), (w / 2.0, -d / 2.0), (w / 2.0, d / 2.0), (-w / 2.0, d / 2.0)]);
    }
    let n = segs.max(2);
    let mut pts = Vec::with_capacity(4 * (n + 1));
    let corners = [(w / 2.0 - r, -d / 2.0 + r, -90.0), (w / 2.0 - r, d / 2.0 - r, 0.0), (-w / 2.0 + r, d / 2.0 - r, 90.0), (-w / 2.0 + r, -d / 2.0 + r, 180.0)];
    for (cx, cy, a0) in corners {
        for k in 0..=n {
            let a = (a0 + 90.0 * k as f64 / n as f64).to_radians();
            pts.push((cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    Ok(pts)
}

/// Smooth pot / vase / matki: `h` tall, widest `d` at `belly` (share of `h`), standing on a
/// `base` diameter, closing to a `neck` diameter with a `lip` flare at the top. `wall` > 0 hollows
/// it (open at the top, floor = wall thick); `wall` = 0 gives a solid (e.g. for vase-mode printing).
/// `rim` > 0 rounds the top edge(s) of the lip with that radius, up to half the lip's width (a full
/// bullnose); larger values are clamped to that.
pub struct PotOpts {
    pub h: f64,
    pub d: f64,
    pub base: f64,
    pub neck: f64,
    pub lip: f64,
    pub belly: f64,
    pub wall: f64,
    pub segs: usize,
    pub rim: f64,
}

/// x of an (r, z) polyline at height `z`, searching from its end at `from_top` (the top end).
fn x_at(poly: &[Pt], z: f64, from_top: bool) -> Option<f64> {
    let n = poly.len();
    let idx: Vec<usize> = if from_top { (1..n).rev().collect() } else { (1..n).collect() };
    for i in idx {
        let (a, b) = if from_top { (poly[i], poly[i - 1]) } else { (poly[i - 1], poly[i]) };
        let (lo, hi) = (a.1.min(b.1), a.1.max(b.1));
        if z >= lo - 1e-12 && z <= hi + 1e-12 {
            if (b.1 - a.1).abs() < 1e-12 {
                return Some(a.0);
            }
            return Some(a.0 + (b.0 - a.0) * (z - a.1) / (b.1 - a.1));
        }
    }
    None
}

/// Replace the top of an (r, z) pot profile with a rounded rim of radius `rim`: a quarter round
/// on the outer wall and, when `inner` is given (it runs from the top down), one on the inner
/// wall. Each round follows its wall (offset sideways from it), so it stays tangent to a
/// flaring lip. Returns the outer part (bottom up, ending at the top) and the inner part (top down).
fn round_pot_rim(outer: &[Pt], inner: Option<&[Pt]>, h: f64, rim: f64) -> Option<(Vec<Pt>, Vec<Pt>)> {
    let zc = h - rim;
    let n_arc = 12;
    let mut out: Vec<Pt> = outer.iter().copied().filter(|p| p.1 < zc - 1e-9).collect();
    for k in 0..=n_arc {
        let a = k as f64 / n_arc as f64 * std::f64::consts::FRAC_PI_2;
        let z = zc + rim * a.sin();
        out.push((x_at(outer, z, true)? - rim * (1.0 - a.cos()), z));
    }
    let mut inn: Vec<Pt> = Vec::new();
    if let Some(inner) = inner {
        for k in (0..=n_arc).rev() {
            let a = k as f64 / n_arc as f64 * std::f64::consts::FRAC_PI_2;
            let z = zc + rim * a.sin();
            let p = (x_at(inner, z, false)? + rim * (1.0 - a.cos()), z);
            // a full bullnose: both rounds meet at the apex
            if k == n_arc && out.last().is_some_and(|q| (q.0 - p.0).abs() < 1e-9) {
                continue;
            }
            inn.push(p);
        }
        inn.extend(inner.iter().copied().filter(|p| p.1 < zc - 1e-9));
    }
    Some((out, inn))
}

fn hermite(p0: f64, m0: f64, p1: f64, m1: f64, t: f64) -> f64 {
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * p0 + (t3 - 2.0 * t2 + t) * m0 + (-2.0 * t3 + 3.0 * t2) * p1 + (t3 - t2) * m1
}

pub fn pot(o: &PotOpts, op_id: u32) -> Result<PolyMesh, String> {
    if !(o.h > 0.0 && o.d > 0.0 && o.base > 0.0 && o.neck > 0.0) {
        return Err("pot: h, d, base and neck must be > 0".into());
    }
    if o.wall < 0.0 || o.wall * 2.5 >= o.neck.min(o.base) {
        return Err("pot: wall must be >= 0 and well under the neck and base widths".into());
    }
    let belly = o.belly.clamp(0.15, 0.85);
    let lip_h = (o.h * 0.06).max(o.wall * 1.5).min(o.h * 0.2);
    let neck_z = o.h - lip_h;
    let zb = belly * o.h;
    let (rb, rm, rn) = (o.base / 2.0, o.d / 2.0, o.neck / 2.0);
    let n = 48usize;
    let mut outer: Vec<Pt> = Vec::new();
    // base to belly, belly to neck (zero slope at the belly), then the lip flare
    for k in 0..=n {
        let t = k as f64 / n as f64;
        outer.push((hermite(rb, (rm - rb) * 1.4, rm, 0.0, t), zb * t));
    }
    for k in 1..=n {
        let t = k as f64 / n as f64;
        outer.push((hermite(rm, 0.0, rn, (rn - rm) * 0.6, t), zb + (neck_z - zb) * t));
    }
    let lip_r = rn + o.lip;
    for k in 1..=12 {
        let t = k as f64 / 12.0;
        outer.push((rn + (lip_r - rn) * (1.0 - (1.0 - t) * (1.0 - t)), neck_z + lip_h * t));
    }
    let mut profile: Vec<Pt> = vec![(0.0, 0.0)];
    let rim = o.rim.max(0.0);
    if rim > 0.0 && o.wall == 0.0 {
        let top = outer.last().map_or(0.0, |p| p.0);
        let rim = rim.min(top * 0.9).min(o.h * 0.5);
        let (out, _) = round_pot_rim(&outer, None, o.h, rim).ok_or("pot: cannot round this rim")?;
        profile.extend(out);
        profile.push((0.0, o.h));
        return make_revolve(&profile, o.segs.clamp(16, 128), op_id);
    }
    if rim == 0.0 {
        profile.extend(outer.iter().copied());
    }
    if o.wall > 0.0 {
        // inner wall: offset along the profile normal, down to a floor `wall` thick
        let w = o.wall;
        let mut inner: Vec<Pt> = Vec::new();
        for i in (0..outer.len()).rev() {
            let (r, z) = outer[i];
            if z < w + 1e-9 {
                break;
            }
            let (a, b) = (outer[i.saturating_sub(1)], outer[(i + 1).min(outer.len() - 1)]);
            let (tr, tz) = (b.0 - a.0, b.1 - a.1);
            let l = tr.hypot(tz).max(1e-12);
            let (nr, nz) = (tz / l, -tr / l); // outward normal of an upward profile
            let p = (r - w * nr, z - w * nz);
            if p.1 > w && p.0 > 0.0 && p.1 <= o.h {
                inner.push(p);
            }
        }
        if rim > 0.0 {
            // the inner wall from the top of the rim down, then round both edges of the lip
            let r_top = inner.first().ok_or("pot: wall too thick for this shape")?.0;
            let mut inner_full = vec![(r_top, o.h)];
            inner_full.extend(inner.iter().copied());
            let top_w = outer.last().map_or(0.0, |p| p.0) - r_top;
            let rim = rim.min(top_w * 0.5).min((o.h - w) * 0.5);
            let (out, inn) = round_pot_rim(&outer, Some(&inner_full), o.h, rim).ok_or("pot: cannot round this rim")?;
            profile.extend(out);
            inner = inn;
        } else if let Some(&(r_top, _)) = inner.first() {
            // flat rim: from the outer top straight across to the inner wall
            profile.push((r_top, o.h));
        }
        profile.extend(inner.iter().copied());
        let r_floor = inner.last().map_or(rb - w, |p| p.0);
        profile.push((r_floor, w));
        profile.push((0.0, w));
    } else {
        profile.push((0.0, o.h));
    }
    make_revolve(&profile, o.segs.clamp(16, 128), op_id)
}

/// Round the top rim of an open hollow part (both edges of every wall) with radius `rim`, at most
/// half the wall: `rim = wall / 2` gives a full bullnose. `rim = 0` leaves it sharp.
pub fn round_rim(m: PolyMesh, rim: f64, op_id: u32) -> Result<PolyMesh, String> {
    if rim == 0.0 {
        return Ok(m);
    }
    if !(rim > 0.0 && rim.is_finite()) {
        return Err(format!("rim must be >= 0 (got {rim})"));
    }
    let segs = ((rim / 0.2).ceil() as usize).clamp(4, 12);
    let (out, used) = crate::ops::round_top_rims(&m, rim, segs, op_id)?;
    if let Some(u) = used {
        return Err(format!("rim={rim} does not fit: a rim takes at most half the wall here (rim <= {:.2})", u / 0.99));
    }
    Ok(out)
}

/// Open tray / dish: rounded-rect footprint `w` x `d`, `h` tall, walls `wall`, floor `floor`,
/// top rim rounded by `rim` (0 = sharp, `wall / 2` = bullnose).
#[expect(clippy::too_many_arguments, reason = "mirrors the recipe parameters")]
pub fn tray(w: f64, d: f64, h: f64, wall: f64, r: f64, floor: f64, rim: f64, op_id: u32) -> Result<PolyMesh, String> {
    if !(h > floor && floor > 0.0 && wall > 0.0 && 2.0 * wall < w.min(d)) {
        return Err("tray: need h > floor > 0 and 0 < 2*wall < min(w, d)".into());
    }
    let outer = rrect(w, d, r, 8)?;
    let inner = rrect(w - 2.0 * wall, d - 2.0 * wall, (r - wall).max(0.0), 8)?;
    let base = make_extrude_2d(&outer, 0.0, floor, op_id)?;
    let walls = make_extrude_2d_with_holes(&outer, &[inner], floor - 0.01, h, op_id)?;
    let t = boolean_op(&base, &walls, BoolOp::Union, None, op_id)?;
    round_rim(t, rim, op_id).map_err(|e| format!("tray: {e}"))
}

/// Box and lid. The lid is a plate with a plug ring that sits inside the box walls with `fit`
/// clearance per side. `print = true` lays the lid upside down next to the box, ready for the
/// plate; otherwise it sits on the box. `rim` rounds the box's top rim (0 = sharp, up to
/// `wall / 2`). Returns `[box, lid]`.
#[expect(clippy::too_many_arguments, reason = "mirrors the recipe parameters")]
pub fn lidbox(w: f64, d: f64, h: f64, wall: f64, r: f64, lid: f64, fitc: f64, print: bool, rim: f64, op_id: u32) -> Result<(PolyMesh, PolyMesh), String> {
    let floor = wall.max(1.2);
    let bx = tray(w, d, h, wall, r, floor, rim, op_id).map_err(|e| e.replace("tray:", "lidbox:"))?;
    let plate_t = wall.max(1.6);
    let plug = (lid - plate_t).max(2.0);
    let ri = (r - wall).max(0.0);
    let (pw, pd) = (w - 2.0 * wall - 2.0 * fitc, d - 2.0 * wall - 2.0 * fitc);
    let plate = make_extrude_2d(&rrect(w, d, r, 8)?, 0.0, plate_t, op_id)?;
    let ring = make_extrude_2d_with_holes(
        &rrect(pw, pd, (ri - fitc).max(0.0), 8)?,
        &[rrect(pw - 2.0 * wall, pd - 2.0 * wall, (ri - fitc - wall).max(0.0), 8)?],
        plate_t - 0.01,
        plate_t + plug,
        op_id,
    )?;
    let mut lid_m = boolean_op(&plate, &ring, BoolOp::Union, None, op_id)?;
    if print {
        // upside down = plate on the bed already (plate at z 0, ring up); put it beside the box
        lid_m.translate(crate::math::Vec3::new(w + 6.0, 0.0, 0.0));
    } else {
        // flip onto the box: plate on top at z = h, ring hanging inside
        lid_m.scale(crate::math::Vec3::new(1.0, -1.0, -1.0));
        lid_m.translate(crate::math::Vec3::new(0.0, 0.0, h + plate_t));
    }
    Ok((bx, lid_m))
}

/// Flat plaque / tag: rounded-rect `w` x `d`, `t` thick, optional raised `border` (width) of
/// height `border_h` (0 = none).
pub fn plaque(w: f64, d: f64, t: f64, r: f64, border: f64, border_h: f64, op_id: u32) -> Result<PolyMesh, String> {
    let out = rrect(w, d, r, 8)?;
    let base = make_extrude_2d(&out, 0.0, t, op_id)?;
    if border <= 0.0 || border_h <= 0.0 {
        return Ok(base);
    }
    let inner = rrect(w - 2.0 * border, d - 2.0 * border, (r - border).max(0.0), 8)?;
    let rim = make_extrude_2d_with_holes(&out, &[inner], t - 0.01, t + border_h, op_id)?;
    boolean_op(&base, &rim, BoolOp::Union, None, op_id)
}

/// Star prism: `points` points, outer radius `r`, inner radius `r * inner`, `h` tall, top point up.
pub fn star(points: usize, r: f64, inner: f64, h: f64, op_id: u32) -> Result<PolyMesh, String> {
    let n = points.clamp(3, 64);
    let pts: Vec<Pt> = (0..2 * n)
        .map(|i| {
            let rr = if i % 2 == 0 { r } else { r * inner };
            let a = std::f64::consts::FRAC_PI_2 + i as f64 * std::f64::consts::PI / n as f64;
            (rr * a.cos(), rr * a.sin())
        })
        .collect();
    make_extrude_2d(&pts, 0.0, h, op_id)
}

/// Horizontal hole cutter that prints without support: a circle `d` plus a 45 deg roof (point up),
/// running along +Y for `len` from y = 0, centred at z = 0. Add ~0.3 mm to `d` for a slip fit.
pub fn teardrop(d: f64, len: f64, op_id: u32) -> Result<PolyMesh, String> {
    let r = d / 2.0;
    let n = 48;
    let mut pts: Vec<Pt> = Vec::new();
    // circle from 45 deg (upper right) clockwise round the bottom to 135 deg (upper left), then the apex
    for k in 0..=n {
        let a = (45.0 - 270.0 * k as f64 / n as f64).to_radians();
        pts.push((r * a.cos(), r * a.sin()));
    }
    pts.push((0.0, r * std::f64::consts::SQRT_2));
    // rot(-90) about x maps 2D +y to -z, so mirror the outline first: the point must end up at +z
    for p in &mut pts {
        p.1 = -p.1;
    }
    // extrude along z, then turn so the length runs along +y and the point is up (+z)
    let mut m = make_extrude_2d(&pts, 0.0, len, op_id)?;
    m.rotate_deg(-90.0, 0.0, 0.0);
    Ok(m)
}

/// Peg and its hole: returns `(peg, hole_cutter)`. The peg (diameter `d`, `h` tall, 0.4 chamfer at
/// the tip) stands on z = 0; the cutter is `d + 2*fit` wide and reaches from z = 0.01 down to
/// -(h + 0.4) with a 0.4 entry chamfer, so `part | cut(hole | move(x, y, top))` drills it.
pub fn peg(d: f64, h: f64, fitc: f64, op_id: u32) -> Result<(PolyMesh, PolyMesh), String> {
    if !(d > 0.0 && h > 0.6) {
        return Err("peg: need d > 0 and h > 0.6".into());
    }
    let (r, ch) = (d / 2.0, 0.4f64.min(d / 4.0));
    let peg = make_revolve(&[(0.0, 0.0), (r, 0.0), (r, h - ch), (r - ch, h), (0.0, h)], 48, op_id)?;
    let rc = r + fitc;
    let hole = make_revolve(&[(0.0, -(h + 0.4)), (rc, -(h + 0.4)), (rc, -ch), (rc + ch, 0.01), (0.0, 0.01)], 48, op_id)?;
    Ok((peg, hole))
}

/// Dovetail key and socket: returns `(tail, socket_cutter)`. Trapezoid `w` wide at the root
/// (z = 0), widening by `angle` degrees each side up to `h`, running `len` along +y from y = 0.
/// The socket cutter is the same outline grown by `fit` per side, a little longer and deeper.
pub fn dovetail(w: f64, h: f64, len: f64, angle: f64, fitc: f64, op_id: u32) -> Result<(PolyMesh, PolyMesh), String> {
    if !(w > 0.0 && h > 0.0 && len > 0.0) || !(0.0..60.0).contains(&angle) {
        return Err("dovetail: need w, h, len > 0 and 0 <= angle < 60".into());
    }
    let s = h * angle.to_radians().tan();
    let prof = |g: f64, z0: f64, z1: f64| -> Vec<Pt> {
        vec![(-w / 2.0 - g, z0), (w / 2.0 + g, z0), (w / 2.0 + s + g, z1), (-w / 2.0 - s - g, z1)]
    };
    let place = |m: &mut PolyMesh, y0: f64| {
        // profile drawn in x-z: extruded along z, turned so the extrusion runs along +y
        m.rotate_deg(-90.0, 0.0, 0.0);
        m.translate(crate::math::Vec3::new(0.0, y0, 0.0));
    };
    // rot(-90) about x maps 2D y to -z: mirror the profile so z grows upward
    let flip = |v: Vec<Pt>| -> Vec<Pt> { v.into_iter().map(|(x, z)| (x, -z)).collect() };
    let mut tail = make_extrude_2d(&flip(prof(0.0, 0.0, h)), 0.0, len, op_id)?;
    place(&mut tail, 0.0);
    let mut sock = make_extrude_2d(&flip(prof(fitc, -0.01, h + fitc)), 0.0, len + 0.4, op_id)?;
    place(&mut sock, -0.2);
    Ok((tail, sock))
}

/// Cantilever snap hook standing on z = 0: a beam `w` wide (x), `t` thick (y), `len` tall, with a
/// bead of height `bead` on its +y face near the tip: 30 deg lead-in on top (easy to push in),
/// 45 deg catch underneath (holds, still prints without support). The matching ledge is a
/// `bead` deep step in the mating wall, `fit("slip")` below the bead's catch.
pub fn snap_hook(w: f64, t: f64, len: f64, bead: f64, op_id: u32) -> Result<PolyMesh, String> {
    if !(w > 0.0 && t > 0.0 && len > bead * 4.0 && bead > 0.0) {
        return Err("snap_hook: need w, t, bead > 0 and len > 4 * bead".into());
    }
    let lead = bead / 30f64.to_radians().tan();
    let catch = bead; // 45 deg
    let top = len - 0.3;
    // profile in y-z (beam thickness y, height z), extruded along x
    let pts: Vec<Pt> = vec![
        (0.0, 0.0),
        (t, 0.0),
        (t, top - lead - catch),
        (t + bead, top - lead),
        (t, top),
        (t, len),
        (0.0, len),
    ];
    let mut m = make_extrude_2d(&pts, -w / 2.0, w / 2.0, op_id)?;
    // extruded along z: turn so x(2D) = y, y(2D) = z, extrusion = x
    m.rotate_deg(90.0, 0.0, 90.0);
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MeshInvariants;

    fn ok(m: &PolyMesh) -> MeshInvariants {
        assert_eq!(crate::boolean::check_overlapping_components(m), crate::boolean::OverlapCheck::Clear);
        let inv = MeshInvariants::compute(m);
        assert!(inv.watertight && inv.non_manifold_edges == 0 && inv.volume > 0.0, "{inv:?}");
        inv
    }

    #[test]
    fn pot_hollow_and_solid() {
        let o = PotOpts { h: 60.0, d: 70.0, base: 40.0, neck: 45.0, lip: 2.0, belly: 0.45, wall: 2.0, segs: 64, rim: 0.0 };
        let hollow = ok(&pot(&o, 1).unwrap());
        let solid = ok(&pot(&PotOpts { wall: 0.0, ..o }, 1).unwrap());
        assert!(hollow.volume < solid.volume * 0.35, "{} vs {}", hollow.volume, solid.volume);
        assert!((hollow.size[2] - 60.0).abs() < 1e-6);
    }

    #[test]
    fn tray_lidbox_plaque_star_teardrop() {
        ok(&tray(60.0, 40.0, 20.0, 2.0, 5.0, 1.6, 0.0, 1).unwrap());
        let (b, l) = lidbox(50.0, 50.0, 16.0, 2.0, 4.0, 6.0, 0.25, true, 0.0, 1).unwrap();
        ok(&b);
        ok(&l);
        ok(&plaque(80.0, 30.0, 2.0, 3.0, 2.0, 1.0, 1).unwrap());
        ok(&star(5, 10.0, 0.382, 4.0, 1).unwrap());
        let t = ok(&teardrop(4.3, 10.0, 1).unwrap());
        assert!((t.size[1] - 10.0).abs() < 1e-6 && t.size[2] > 4.3);
        // point up: the top of the bounding box is the apex (r * sqrt 2), the bottom the circle
        let bb = teardrop(4.3, 10.0, 1).unwrap().aabb();
        assert!((bb.max.z - 2.15 * std::f64::consts::SQRT_2).abs() < 1e-6 && (bb.min.z + 2.15).abs() < 1e-3, "{bb:?}");
        assert!(bb.min.y.abs() < 1e-9 && (bb.max.y - 10.0).abs() < 1e-9);
        assert!(fit("slip").unwrap() > fit("press").unwrap());
        let (p, h) = peg(5.0, 8.0, 0.15, 1).unwrap();
        ok(&p);
        ok(&h);
        let (t, s) = dovetail(10.0, 5.0, 20.0, 15.0, 0.2, 1).unwrap();
        let (ti, si) = (ok(&t), ok(&s));
        assert!(si.volume > ti.volume && t.aabb().min.z.abs() < 1e-9 && (t.aabb().max.z - 5.0).abs() < 1e-9);
        let hk = snap_hook(6.0, 1.2, 8.0, 0.5, 1).unwrap();
        let hi = ok(&hk);
        assert!((hi.size[2] - 8.0).abs() < 1e-9 && (hi.size[0] - 6.0).abs() < 1e-9, "{hi:?}");
    }
}
