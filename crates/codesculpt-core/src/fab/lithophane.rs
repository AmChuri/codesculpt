//! `lithophane("photo.png", width=100, t_min=0.8, t_max=3.0, shape="flat")`: a picture that shows
//! when light shines through it. Dark pixels are thick (`t_max`), bright pixels thin (`t_min`).
//!
//! Brightness to thickness: light through PLA falls off exponentially with thickness, so a straight
//! line from brightness to thickness prints the mid-tones too dark. The brightness `v` (0..1, the
//! picture's luminance; transparent pixels count as white) is raised to `gamma` (default 0.7, which
//! keeps the mid-tones even for white PLA between 0.8 and 3 mm) and the thickness is
//! `t_max - (t_max - t_min) * v^gamma`.
//!
//! Sampling: one sample every `pitch` (0.2 mm: finer than a 0.4 mm nozzle prints is wasted), never
//! finer than the picture's own pixels and at most `res` samples along the longer side. Each
//! sample is the area mean of the pixels it covers (shrinking) or the bilinear value between pixel
//! centres (enlarging), so the relief has no stair steps.
//!
//! The part stands up as it prints (the picture's top is +z): the smooth face looks at -y (the
//! front, where the viewer stands), the relief is on the +y side (towards the lamp). `curved` bends
//! the panel round the z axis (convex side to the front), `cylinder` closes it into a ring (a lamp
//! shade; `width` is the circumference). `border` frames the picture at `t_max` (top and bottom
//! only on a cylinder); `stand` adds a foot under a flat panel so it stands on a shelf. The mesh
//! is built in one piece (no booleans) and is watertight.

use super::{num, quad_facing, tri_facing};
use crate::image_io::Gray;
use crate::math::Vec3;
use crate::mesh::PolyMesh;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LithoShape {
    Flat,
    Curved,
    Cylinder,
}

impl LithoShape {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "flat" | "panel" | "plane" => Ok(Self::Flat),
            "curved" | "curve" | "arc" => Ok(Self::Curved),
            "cylinder" | "cyl" | "ring" | "lamp" => Ok(Self::Cylinder),
            other => Err(format!("lithophane: shape is \"flat\", \"curved\" or \"cylinder\" (got \"{other}\")")),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Curved => "curved",
            Self::Cylinder => "cylinder",
        }
    }
}

/// Options in model units; `mm` is model units per millimetre (1 in a `units("mm")` script).
#[derive(Clone, Copy, Debug)]
pub struct LithoOpts {
    /// overall width (with the border); for a cylinder the circumference
    pub width: Option<f64>,
    /// overall height (with the border); default from the picture's aspect ratio
    pub height: Option<f64>,
    pub t_min: f64,
    pub t_max: f64,
    pub shape: LithoShape,
    /// arc of a `curved` panel in degrees
    pub angle: f64,
    pub border: f64,
    pub invert: bool,
    pub gamma: f64,
    pub stand: bool,
    /// finest sample spacing
    pub pitch: f64,
    /// most samples along the longer side
    pub res: usize,
    /// most samples in all (two triangles each: keeps the part under the scene's face budget)
    pub max_cells: usize,
    pub mm: f64,
}

impl LithoOpts {
    /// Defaults for a script in `mm` model units per millimetre.
    pub fn defaults(mm: f64) -> Self {
        LithoOpts {
            width: None,
            height: None,
            t_min: 0.8 * mm,
            t_max: 3.0 * mm,
            shape: LithoShape::Flat,
            angle: 120.0,
            border: 3.0 * mm,
            invert: false,
            gamma: 0.7,
            stand: true,
            pitch: 0.2 * mm,
            res: 600,
            max_cells: 90_000,
            mm,
        }
    }
}

/// What was built, for the one-line note.
#[derive(Clone, Debug)]
pub struct LithoInfo {
    pub cols: usize,
    pub rows: usize,
    pub pitch: f64,
    pub width: f64,
    pub height: f64,
    pub radius: Option<f64>,
}

impl LithoInfo {
    /// `lithophane: 100x75 mm flat, 497x373 samples (0.2 mm), 0.8-3 mm thick; print it standing ...`
    pub fn note(&self, o: &LithoOpts) -> String {
        let mm = |v: f64| num(v / o.mm);
        let shape = match (o.shape, self.radius) {
            (LithoShape::Curved, Some(r)) => format!("curved {}deg r{}", num(o.angle), mm(r)),
            (LithoShape::Cylinder, Some(r)) => format!("cylinder d{}", mm(2.0 * r)),
            (s, _) => s.name().to_string(),
        };
        format!(
            "lithophane: {}x{} mm {shape}, {}x{} samples ({} mm), {}-{} mm thick; print it standing as placed, layer 0.12, infill 100% (`| print(layer=0.12, infill=100)`), white PLA, light behind",
            mm(self.width),
            mm(self.height),
            self.cols,
            self.rows,
            mm(self.pitch),
            mm(o.t_min),
            mm(o.t_max)
        )
    }
}

/// Picture brightness lookup: alpha composited over white, summed-area table for box means.
struct Sampler {
    w: usize,
    h: usize,
    v: Vec<f64>,
    sat: Vec<f64>,
    wrap: bool,
}

impl Sampler {
    fn new(img: &Gray, wrap: bool) -> Self {
        let (w, h) = (img.w, img.h);
        let v: Vec<f64> = (0..w * h)
            .map(|k| {
                let a = img.alpha.as_ref().map_or(1.0, |al| al[k].clamp(0.0, 1.0));
                (img.v[k] * a + (1.0 - a)).clamp(0.0, 1.0)
            })
            .collect();
        let mut sat = vec![0.0; (w + 1) * (h + 1)];
        for y in 0..h {
            let mut row = 0.0;
            for x in 0..w {
                row += v[y * w + x];
                sat[(y + 1) * (w + 1) + x + 1] = sat[y * (w + 1) + x + 1] + row;
            }
        }
        Sampler { w, h, v, sat, wrap }
    }

    fn px(&self, x: i64, y: i64) -> f64 {
        let w = self.w as i64;
        let x = if self.wrap { x.rem_euclid(w) } else { x.clamp(0, w - 1) };
        let y = y.clamp(0, self.h as i64 - 1);
        self.v[y as usize * self.w + x as usize]
    }

    /// Brightness around pixel coordinates `(u, v)` (pixel centres at `k + 0.5`) for a sample that
    /// covers `su` x `sv` pixels.
    fn at(&self, u: f64, v: f64, su: f64, sv: f64) -> f64 {
        if su <= 1.5 && sv <= 1.5 {
            let (fx, fy) = (u - 0.5, v - 0.5);
            let (x0, y0) = (fx.floor(), fy.floor());
            let (tx, ty) = (fx - x0, fy - y0);
            let (x0, y0) = (x0 as i64, y0 as i64);
            let top = self.px(x0, y0) * (1.0 - tx) + self.px(x0 + 1, y0) * tx;
            let bot = self.px(x0, y0 + 1) * (1.0 - tx) + self.px(x0 + 1, y0 + 1) * tx;
            return top * (1.0 - ty) + bot * ty;
        }
        let span = |c: f64, s: f64, n: usize| -> (usize, usize) {
            let a = ((c - s / 2.0).floor().max(0.0) as usize).min(n - 1);
            let b = ((c + s / 2.0).ceil().max(0.0) as usize).clamp(a + 1, n);
            (a, b)
        };
        let ((x0, x1), (y0, y1)) = (span(u, su, self.w), span(v, sv, self.h));
        let w1 = self.w + 1;
        let s = self.sat[y1 * w1 + x1] - self.sat[y0 * w1 + x1] - self.sat[y1 * w1 + x0] + self.sat[y0 * w1 + x0];
        s / ((x1 - x0) * (y1 - y0)) as f64
    }
}

/// Build the lithophane (see the module docs). Returns the part and what was built.
pub fn lithophane_mesh(img: &Gray, o: &LithoOpts, op_id: u32) -> Result<(PolyMesh, LithoInfo), String> {
    if img.w == 0 || img.h == 0 {
        return Err("lithophane: the picture is empty".into());
    }
    if !(o.t_min > 0.0 && o.t_max > o.t_min && o.t_max.is_finite()) {
        return Err(format!("lithophane: need 0 < t_min < t_max (got t_min={}, t_max={})", num(o.t_min / o.mm), num(o.t_max / o.mm)));
    }
    if !(o.gamma > 0.0 && o.gamma.is_finite()) {
        return Err("lithophane: gamma must be > 0 (1 = straight line, 0.7 = default)".into());
    }
    if !(o.border >= 0.0 && o.border.is_finite()) {
        return Err("lithophane: border must be 0 or more".into());
    }
    let wrap = o.shape == LithoShape::Cylinder;
    // the border runs all round, except down the seam of a cylinder
    let (bx, bz) = (if wrap { 0.0 } else { o.border }, o.border);
    let aspect = img.h as f64 / img.w as f64;
    let (w, h) = match (o.width, o.height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, (w - 2.0 * bx) * aspect + 2.0 * bz),
        (None, Some(h)) => ((h - 2.0 * bz) / aspect + 2.0 * bx, h),
        (None, None) => return Err("lithophane: give width= (mm; the circumference for shape=\"cylinder\") or height=".into()),
    };
    let (pw, ph) = (w - 2.0 * bx, h - 2.0 * bz);
    if !(pw > 0.0 && ph > 0.0 && w.is_finite() && h.is_finite()) {
        return Err(format!("lithophane: border={} leaves no room for the picture in {}x{} mm", num(o.border / o.mm), num(w / o.mm), num(h / o.mm)));
    }
    // sample spacing: the nozzle's useful detail, the picture's own pixels, the sample caps
    let pitch = o
        .pitch
        .max(pw / img.w as f64)
        .max(ph / img.h as f64)
        .max(w.max(h) / (o.res.max(8) - 1) as f64)
        .max((w * h / o.max_cells.max(64) as f64).sqrt());
    // spans per side (a hair under a whole number counts as that number)
    let spans = |len: f64| ((len / pitch - 1e-6).ceil() as usize).max(1);
    let cols = if wrap { spans(w).max(12) } else { spans(w) + 1 };
    let rows = spans(h) + 1;
    let dx = if wrap { w / cols as f64 } else { w / (cols - 1) as f64 };
    let dz = h / (rows - 1) as f64;
    // columns of vertices: a cylinder repeats column 0 at x = w (welded below)
    let ncol = if wrap { cols + 1 } else { cols };
    let xs: Vec<f64> = (0..ncol).map(|i| i as f64 * dx).collect();
    let zs: Vec<f64> = (0..rows).map(|j| j as f64 * dz).collect();
    let sampler = Sampler::new(img, wrap);
    let (su, sv) = (dx / pw * img.w as f64, dz / ph * img.h as f64);
    let eps = 1e-9 * w.max(h);
    let thick = |x: f64, z: f64| -> f64 {
        if x < bx - eps || x > w - bx + eps || z < bz - eps || z > h - bz + eps {
            return o.t_max;
        }
        let u = (x - bx) / pw * img.w as f64;
        let v = (h - bz - z) / ph * img.h as f64;
        let mut b = sampler.at(u, v, su, sv);
        if o.invert {
            b = 1.0 - b;
        }
        o.t_max - (o.t_max - o.t_min) * b.clamp(0.0, 1.0).powf(o.gamma)
    };
    let t: Vec<f64> = (0..ncol * rows)
        .map(|k| {
            let i = if wrap { (k / rows) % cols } else { k / rows };
            thick(xs[i], zs[k % rows])
        })
        .collect();

    let stand = o.stand && o.shape == LithoShape::Flat;
    let foot_h = 3.0 * o.mm;
    let z0 = if stand { foot_h } else { 0.0 };
    let mut m = PolyMesh::new();
    // vertices in flat space (x along the picture, y = thickness, z up), mapped at the end
    let add = |m: &mut PolyMesh, q: Vec3| -> usize { m.add_vert(q) };
    let back: Vec<usize> = (0..ncol * rows).map(|k| add(&mut m, Vec3::new(xs[k / rows], t[k], z0 + zs[k % rows]))).collect();
    let bk = |i: usize, j: usize| back[i * rows + j];
    // front: full columns at the two ends (they meet the end walls), bottom + top elsewhere
    let mut fcol: Vec<Vec<usize>> = Vec::with_capacity(ncol);
    for (i, &x) in xs.iter().enumerate() {
        let full = !wrap && (i == 0 || i == ncol - 1);
        let js: Vec<usize> = if full { (0..rows).collect() } else { vec![0, rows - 1] };
        fcol.push(js.iter().map(|&j| add(&mut m, Vec3::new(x, 0.0, z0 + zs[j]))).collect());
    }
    let fb = |i: usize| fcol[i][0];
    let ft = |i: usize| *fcol[i].last().unwrap_or(&fcol[i][0]);
    let (ux, uy, uz) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
    let neg = |v: Vec3| Vec3::new(-v.x, -v.y, -v.z);

    // relief (+y), each cell split along the diagonal whose ends are closer in thickness
    for i in 0..ncol - 1 {
        for j in 0..rows - 1 {
            let (a, b, c, d) = (bk(i, j), bk(i + 1, j), bk(i + 1, j + 1), bk(i, j + 1));
            if (t[i * rows + j] - t[(i + 1) * rows + j + 1]).abs() <= (t[(i + 1) * rows + j] - t[i * rows + j + 1]).abs() {
                tri_facing(&mut m, [a, b, c], uy, op_id, "litho");
                tri_facing(&mut m, [a, c, d], uy, op_id, "litho");
            } else {
                tri_facing(&mut m, [a, b, d], uy, op_id, "litho");
                tri_facing(&mut m, [b, c, d], uy, op_id, "litho");
            }
        }
    }
    // smooth front (-y): strips between neighbouring columns, zipped by height
    for i in 0..ncol - 1 {
        let (l, r) = (&fcol[i], &fcol[i + 1]);
        let (mut a, mut b) = (0, 0);
        while a + 1 < l.len() || b + 1 < r.len() {
            if b + 1 >= r.len() || (a + 1 < l.len() && m.verts[l[a + 1]].z <= m.verts[r[b + 1]].z) {
                tri_facing(&mut m, [l[a], r[b], l[a + 1]], neg(uy), op_id, "front");
                a += 1;
            } else {
                tri_facing(&mut m, [l[a], r[b], r[b + 1]], neg(uy), op_id, "front");
                b += 1;
            }
        }
    }
    // top edge, and the bottom edge unless the stand takes its place
    for i in 0..ncol - 1 {
        quad_facing(&mut m, [ft(i), ft(i + 1), bk(i + 1, rows - 1), bk(i, rows - 1)], uz, op_id, "side");
        if !stand {
            quad_facing(&mut m, [fb(i), fb(i + 1), bk(i + 1, 0), bk(i, 0)], neg(uz), op_id, "side");
        }
    }
    if !wrap {
        let last = ncol - 1;
        for j in 0..rows - 1 {
            quad_facing(&mut m, [fcol[0][j], fcol[0][j + 1], bk(0, j + 1), bk(0, j)], neg(ux), op_id, "side");
            quad_facing(&mut m, [fcol[last][j], fcol[last][j + 1], bk(last, j + 1), bk(last, j)], ux, op_id, "side");
        }
    }
    if stand {
        // foot under the panel, centred on it: its top meets the panel's bottom edge
        let depth = (10.0 * o.mm).max(4.0 * o.t_max);
        let (ya, yb) = (o.t_max / 2.0 - depth / 2.0, o.t_max / 2.0 + depth / 2.0);
        let dfront: Vec<usize> = xs.iter().map(|&x| add(&mut m, Vec3::new(x, ya, z0))).collect();
        let dback: Vec<usize> = xs.iter().map(|&x| add(&mut m, Vec3::new(x, yb, z0))).collect();
        let last = ncol - 1;
        let e = [
            add(&mut m, Vec3::new(0.0, ya, 0.0)),
            add(&mut m, Vec3::new(w, ya, 0.0)),
            add(&mut m, Vec3::new(w, yb, 0.0)),
            add(&mut m, Vec3::new(0.0, yb, 0.0)),
        ];
        for i in 0..last {
            quad_facing(&mut m, [fb(i), fb(i + 1), dfront[i + 1], dfront[i]], uz, op_id, "stand");
            quad_facing(&mut m, [bk(i, 0), bk(i + 1, 0), dback[i + 1], dback[i]], uz, op_id, "stand");
            // foot front and back walls: fans from a bottom corner
            tri_facing(&mut m, [e[0], dfront[i + 1], dfront[i]], neg(uy), op_id, "stand");
            tri_facing(&mut m, [e[3], dback[i + 1], dback[i]], uy, op_id, "stand");
        }
        tri_facing(&mut m, [e[0], e[1], dfront[last]], neg(uy), op_id, "stand");
        tri_facing(&mut m, [e[3], e[2], dback[last]], uy, op_id, "stand");
        quad_facing(&mut m, [e[0], e[1], e[2], e[3]], neg(uz), op_id, "stand");
        // the two ends: the foot's section with the panel's edge on top
        for (k, (ea, eb, dir)) in [(e[0], e[3], neg(ux)), (e[1], e[2], ux)].into_iter().enumerate() {
            let i = if k == 0 { 0 } else { last };
            let ring = [ea, eb, dback[i], bk(i, 0), fb(i), dfront[i]];
            for s in 1..ring.len() - 1 {
                tri_facing(&mut m, [ring[0], ring[s], ring[s + 1]], dir, op_id, "stand");
            }
        }
    }
    // a cylinder's last column is its first one again
    if wrap {
        let mut remap: Vec<usize> = (0..m.verts.len()).collect();
        for j in 0..rows {
            remap[bk(cols, j)] = bk(0, j);
        }
        remap[fb(cols)] = fb(0);
        remap[ft(cols)] = ft(0);
        for f in &mut m.faces {
            for v in f.verts.iter_mut() {
                *v = remap[*v];
            }
        }
    }
    // flat space -> the part: centred panel, or bent round the z axis with the front outside
    let radius = match o.shape {
        LithoShape::Flat => None,
        LithoShape::Curved => {
            if !(10.0..=350.0).contains(&o.angle) {
                return Err("lithophane: angle= is the arc of a curved panel, 10 to 350 degrees (use shape=\"cylinder\" for a full ring)".into());
            }
            Some(w / o.angle.to_radians())
        }
        LithoShape::Cylinder => Some(w / std::f64::consts::TAU),
    };
    if let Some(r) = radius {
        if r <= o.t_max * 1.5 {
            return Err(format!("lithophane: radius {} mm is too small for t_max={} mm (make it wider)", num(r / o.mm), num(o.t_max / o.mm)));
        }
    }
    for v in m.verts.iter_mut() {
        *v = match radius {
            None => Vec3::new(v.x - w / 2.0, v.y - o.t_max / 2.0, v.z),
            Some(r) => {
                let a = -std::f64::consts::FRAC_PI_2 + (v.x - w / 2.0) / r;
                let rr = r - v.y;
                Vec3::new(rr * a.cos(), rr * a.sin(), v.z)
            }
        };
    }
    if wrap {
        m.compact_unused_verts();
    } else if radius.is_some() {
        // centre the arc on the origin like the other recipes
        let bb = m.aabb();
        let c = Vec3::new((bb.min.x + bb.max.x) / 2.0, (bb.min.y + bb.max.y) / 2.0, 0.0);
        m.translate(Vec3::new(-c.x, -c.y, 0.0));
    }
    m.ensure_outward_winding();
    Ok((m, LithoInfo { cols, rows, pitch: dx.max(dz), width: w, height: h + z0, radius }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(n: usize) -> Gray {
        // black picture with a white square in the middle
        let v = (0..n * n).map(|k| if (n / 4..3 * n / 4).contains(&(k % n)) && (n / 4..3 * n / 4).contains(&(k / n)) { 1.0 } else { 0.0 }).collect();
        Gray { w: n, h: n, v, alpha: None }
    }

    #[test]
    fn shapes_are_closed_and_positive() {
        for shape in [LithoShape::Flat, LithoShape::Curved, LithoShape::Cylinder] {
            for stand in [false, true] {
                let mut o = LithoOpts::defaults(1.0);
                o.width = Some(60.0);
                o.shape = shape;
                o.stand = stand;
                let (m, _) = lithophane_mesh(&square(40), &o, 1).unwrap();
                let inv = crate::invariants::MeshInvariants::compute(&m);
                assert!(inv.is_valid_solid() && inv.degenerate_faces == 0, "{shape:?} stand={stand}: {inv:?}");
                assert!(m.signed_volume() > 0.0);
            }
        }
    }
}
