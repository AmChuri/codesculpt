//! `heightmap("img.png", width=, depth=, base=)`: a raised relief from a picture (bright = high).
//!
//! The image is resampled to at most `res` samples along its longer side (area average), optionally
//! box-blurred `smooth` times, and turned into a closed solid: the relief on top at
//! `z = base + depth * value`, a flat bottom at `z = 0`, vertical walls. Row 0 of the image is the
//! +Y edge, so the relief reads as the picture when seen from +Z.

use crate::image_io::Gray;
use crate::math::Vec3;
use crate::mesh::PolyMesh;

#[derive(Clone, Copy, Debug)]
pub struct HeightmapOpts {
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub depth: f64,
    pub base: f64,
    pub invert: bool,
    pub res: usize,
    pub smooth: usize,
    pub center: bool,
}

fn resample(img: &Gray, cols: usize, rows: usize) -> Vec<f64> {
    let mut out = vec![0.0; cols * rows];
    for r in 0..rows {
        let y0 = r * img.h / rows;
        let y1 = ((r + 1) * img.h / rows).max(y0 + 1).min(img.h);
        for c in 0..cols {
            let x0 = c * img.w / cols;
            let x1 = ((c + 1) * img.w / cols).max(x0 + 1).min(img.w);
            let mut s = 0.0;
            for y in y0..y1 {
                for x in x0..x1 {
                    s += img.v[y * img.w + x];
                }
            }
            out[r * cols + c] = s / ((y1 - y0) * (x1 - x0)) as f64;
        }
    }
    out
}

fn blur(v: &mut [f64], cols: usize, rows: usize) {
    let src = v.to_vec();
    for r in 0..rows {
        for c in 0..cols {
            let (mut s, mut n) = (0.0, 0.0);
            for dr in -1i64..=1 {
                for dc in -1i64..=1 {
                    let (rr, cc) = (r as i64 + dr, c as i64 + dc);
                    if rr >= 0 && cc >= 0 && (rr as usize) < rows && (cc as usize) < cols {
                        s += src[rr as usize * cols + cc as usize];
                        n += 1.0;
                    }
                }
            }
            v[r * cols + c] = s / n;
        }
    }
}

pub fn heightmap_mesh(img: &Gray, o: &HeightmapOpts, op_id: u32) -> Result<PolyMesh, String> {
    if !(o.depth.is_finite() && o.base.is_finite()) || o.base < 0.0 || o.base + o.depth.min(0.0) <= 0.0 {
        return Err("heightmap: base must be > 0 (and base + depth > 0)".into());
    }
    let aspect = img.h as f64 / img.w as f64;
    let (wd, ht) = match (o.width, o.height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, w * aspect),
        (None, Some(h)) => (h / aspect, h),
        (None, None) => return Err("heightmap: give width= or height= (model units)".into()),
    };
    if !(wd > 0.0 && ht > 0.0) {
        return Err("heightmap: width/height must be > 0".into());
    }
    let res = o.res.clamp(2, 1024);
    let (cols, rows) = if img.w >= img.h {
        let c = res.min(img.w).max(2);
        (c, ((c as f64 * img.h as f64 / img.w as f64).round() as usize).max(2))
    } else {
        let r = res.min(img.h).max(2);
        (((r as f64 * img.w as f64 / img.h as f64).round() as usize).max(2), r)
    };
    let mut v = resample(img, cols, rows);
    for _ in 0..o.smooth.min(32) {
        blur(&mut v, cols, rows);
    }
    if o.invert {
        v.iter_mut().for_each(|x| *x = 1.0 - *x);
    }
    let (dx, dy) = (wd / (cols - 1) as f64, ht / (rows - 1) as f64);
    let (x0, y0) = if o.center { (-wd / 2.0, ht / 2.0) } else { (0.0, ht) };
    let mut m = PolyMesh::new();
    let top: Vec<usize> = (0..rows * cols)
        .map(|k| {
            let (r, c) = (k / cols, k % cols);
            m.add_vert(Vec3::new(x0 + c as f64 * dx, y0 - r as f64 * dy, o.base + o.depth * v[k]))
        })
        .collect();
    // bottom: only the border (plus a centre point to fan from), not a full grid
    let mut bot = vec![usize::MAX; rows * cols];
    for (k, slot) in bot.iter_mut().enumerate() {
        let (r, c) = (k / cols, k % cols);
        if r == 0 || c == 0 || r == rows - 1 || c == cols - 1 {
            *slot = m.add_vert(Vec3::new(x0 + c as f64 * dx, y0 - r as f64 * dy, 0.0));
        }
    }
    let centre = m.add_vert(Vec3::new(x0 + wd / 2.0, y0 - ht / 2.0, 0.0));
    let at = |r: usize, c: usize| r * cols + c;
    for r in 0..rows - 1 {
        for c in 0..cols - 1 {
            // (r,c) top-left .. counter-clockwise seen from +Z: TL, BL, BR, TR
            let (tl, tr, bl, br) = (at(r, c), at(r, c + 1), at(r + 1, c), at(r + 1, c + 1));
            // split along the diagonal whose ends are closer in height (follows ridges)
            let d1 = (v[tl] - v[br]).abs();
            let d2 = (v[tr] - v[bl]).abs();
            if d1 <= d2 {
                m.add_face(vec![top[tl], top[bl], top[br]], op_id, Some("top"));
                m.add_face(vec![top[tl], top[br], top[tr]], op_id, Some("top"));
            } else {
                m.add_face(vec![top[tl], top[bl], top[tr]], op_id, Some("top"));
                m.add_face(vec![top[bl], top[br], top[tr]], op_id, Some("top"));
            }
        }
    }
    // border, counter-clockwise from +Z: down the left edge, along the bottom, up the right, back along the top
    let mut ring: Vec<usize> = Vec::with_capacity(2 * (rows + cols));
    ring.extend((0..rows).map(|r| at(r, 0)));
    ring.extend((1..cols).map(|c| at(rows - 1, c)));
    ring.extend((0..rows - 1).rev().map(|r| at(r, cols - 1)));
    ring.extend((1..cols - 1).rev().map(|c| at(0, c)));
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        m.add_face(vec![bot[a], bot[b], top[b], top[a]], op_id, Some("side"));
        // bottom fan, clockwise from +Z (faces down)
        m.add_face(vec![centre, bot[b], bot[a]], op_id, Some("bottom"));
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_image_is_a_box() {
        let img = Gray { w: 4, h: 2, v: vec![1.0; 8], alpha: None };
        let o = HeightmapOpts { width: Some(10.0), height: None, depth: 1.0, base: 1.0, invert: false, res: 64, smooth: 0, center: true };
        let m = heightmap_mesh(&img, &o, 0).unwrap();
        // 10 x 5 x (1 + 1)
        assert!((m.signed_volume() - 100.0).abs() < 1e-9, "vol {}", m.signed_volume());
    }

    #[test]
    fn ramp_volume() {
        // left column 0, right column 1: a wedge on a base
        let img = Gray { w: 2, h: 2, v: vec![0.0, 1.0, 0.0, 1.0], alpha: None };
        let o = HeightmapOpts { width: Some(2.0), height: Some(2.0), depth: 1.0, base: 0.5, invert: false, res: 64, smooth: 0, center: false };
        let m = heightmap_mesh(&img, &o, 0).unwrap();
        // 2 x 2 x 0.5 base + half of 2 x 2 x 1 wedge = 2 + 2
        assert!((m.signed_volume() - 4.0).abs() < 1e-9, "vol {}", m.signed_volume());
    }
}
