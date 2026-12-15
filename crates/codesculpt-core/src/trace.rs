//! `trace("img.png", z0, z1, width=)`: the shapes in a picture (a drawing, logo, silhouette, line
//! art, or a photo of a paper cut-out), extruded into one watertight solid.
//!
//! 1. Shape value per pixel: dark = 1, light = 0 (`invert` swaps them), times alpha, so
//!    transparent pixels are background whatever their colour.
//! 2. Optional box blur (`smooth` passes, as in `heightmap`) for pixel steps and noisy edges.
//! 3. Level: a fixed brightness cut (`threshold`), or automatic: Otsu's split of the histogram,
//!    then the contour runs at the mean of the two classes, which is the 50% edge of an
//!    anti-aliased drawing.
//! 4. Marching squares with linear interpolation along the cell edges (sub-pixel outlines). A
//!    saddle cell that ties keeps the shape connected, so diagonal strokes stay one line.
//! 5. Specks (pieces and holes under `min_area`) are dropped, then each ring is simplified with
//!    Douglas-Peucker (`simplify`, model units). A ring whose simplified outline would cross
//!    another ring (or itself) is simplified less, down to the unsimplified contour, which never
//!    crosses: the rings stay simple and disjoint.
//! 6. Nesting: each outline with the holes directly inside it is one piece (a piece inside a hole
//!    is a piece again). Pieces never overlap, so they are extruded one by one and appended, with
//!    no boolean union. The caps come from a constrained Delaunay triangulation, so a stencil
//!    plate with hundreds of holes costs no booleans ([`extrude_nested`] is the fallback).
//!
//! `stroke`: line art. The drawing's line width is measured (area over perimeter of its
//! contours, solved for a band so line ends do not count), and every line is grown or thinned by
//! the difference: the outline is a level set of the signed distance to the cut mask's edge.
//! Lines drawn evenly come out `stroke` wide with their junctions and ends as drawn, so a pen or
//! pencil drawing becomes a printable stencil (the method of the hand-made rangoli stencil).

use crate::image_io::Gray;
use crate::mesh::PolyMesh;
use crate::svg_outline::extrude_nested;

type Pt = (f64, f64);

/// Pictures above this many pixels are box-averaged down by a whole factor first.
const MAX_PIXELS: usize = 8_000_000;
/// Largest distance grid for `stroke` (the picture plus the growth on every side).
const MAX_STROKE_SAMPLES: usize = 24_000_000;
/// Default speck size in pixels (a 2 x 2 dot traces to 3.5 px^2).
const DEFAULT_MIN_AREA_PX: f64 = 4.0;
/// Default simplification: a quarter pixel (or the caller's `default_tol`, if larger).
const DEFAULT_SIMPLIFY_PX: f64 = 0.25;

/// Options for [`trace_mesh`] / [`trace_rings`].
#[derive(Clone, Copy, Debug)]
pub struct TraceOpts {
    pub z0: f64,
    pub z1: f64,
    /// Fit the traced shapes' bounding box to this width (model units).
    pub width: Option<f64>,
    /// Fit the traced shapes' bounding box to this height (model units); `width` wins.
    pub height: Option<f64>,
    /// Model units per picture pixel, when neither `width` nor `height` is given.
    pub scale: Option<f64>,
    /// Brightness cut 0..1: darker pixels are the shape (lighter with `invert`). `None`: automatic.
    pub threshold: Option<f64>,
    /// Trace the light parts instead of the dark ones.
    pub invert: bool,
    /// Box-blur passes before the cut (up to 32).
    pub smooth: usize,
    /// Douglas-Peucker tolerance in model units. `None`: a quarter pixel, at least `default_tol`.
    pub simplify: Option<f64>,
    /// Smallest default simplification in model units (the caller's unit-aware floor).
    pub default_tol: f64,
    /// Drop pieces and holes smaller than this (model units^2). `None`: under 2 x 2 pixels.
    pub min_area: Option<f64>,
    /// Line art: grow or thin every line to this width (model units).
    pub stroke: Option<f64>,
    /// Keep holes (`false` fills them, and drops whatever sits inside them).
    pub holes: bool,
    /// Centre the traced shapes' bounding box on the origin; else the picture's bottom-left
    /// corner is the origin (traces of one picture at the same `scale` line up).
    pub center: bool,
}

impl Default for TraceOpts {
    fn default() -> Self {
        TraceOpts {
            z0: 0.0,
            z1: 1.0,
            width: None,
            height: None,
            scale: None,
            threshold: None,
            invert: false,
            smooth: 0,
            simplify: None,
            default_tol: 0.0,
            min_area: None,
            stroke: None,
            holes: true,
            center: true,
        }
    }
}

/// One traced piece: an outline (counter-clockwise) and the holes directly inside it (clockwise).
#[derive(Clone, Debug, Default)]
pub struct Piece {
    pub outline: Vec<Pt>,
    pub holes: Vec<Vec<Pt>>,
}

/// The result of [`trace_rings`]: pieces in model units (y up, the picture reads as drawn from +Z).
#[derive(Clone, Debug)]
pub struct Traced {
    pub pieces: Vec<Piece>,
    /// The brightness cut used (0..1; with `invert`, lighter pixels than this are the shape).
    pub threshold: f64,
    /// Whether `threshold` was found automatically.
    pub auto_threshold: bool,
    /// Model units per picture pixel.
    pub pixel: f64,
    /// Picture size in pixels.
    pub image: (usize, usize),
    /// Set when the result looks like the background was traced (`invert=` the other way).
    pub hint: Option<String>,
}

impl Traced {
    /// All rings, each outline followed by its holes (outlines counter-clockwise, holes clockwise).
    pub fn rings(&self) -> Vec<Vec<Pt>> {
        let mut out = Vec::new();
        for p in &self.pieces {
            out.push(p.outline.clone());
            out.extend(p.holes.iter().cloned());
        }
        out
    }

    pub fn hole_count(&self) -> usize {
        self.pieces.iter().map(|p| p.holes.len()).sum()
    }

    /// One-line summary for the eval output.
    pub fn summary(&self, name: &str) -> String {
        let (w, h) = self.image;
        format!(
            "trace(\"{name}\"): {w}x{h} px, threshold {:.2}{}, {} piece(s), {} hole(s), 1 px = {}",
            self.threshold,
            if self.auto_threshold { " (auto)" } else { "" },
            self.pieces.len(),
            self.hole_count(),
            fmt_num(self.pixel),
        )
    }
}

fn fmt_num(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        format!("{v:.3e}")
    } else {
        s.to_string()
    }
}

// ---------------------------------------------------------------- picture -> field

/// Shape value per pixel: 1 = shape, 0 = background.
fn shape_values(img: &Gray, invert: bool) -> Vec<f32> {
    img.v
        .iter()
        .enumerate()
        .map(|(i, &l)| {
            let a = img.alpha.as_ref().map_or(1.0, |al| al[i]);
            let s = if invert { l } else { 1.0 - l };
            (a * s).clamp(0.0, 1.0) as f32
        })
        .collect()
}

/// Box-average by a whole factor `f` (the last row / column average what they have).
fn shrink(v: &[f32], w: usize, h: usize, f: usize) -> (Vec<f32>, usize, usize) {
    let (nw, nh) = (w.div_ceil(f), h.div_ceil(f));
    let mut out = vec![0f32; nw * nh];
    let mut cnt = vec![0u32; nw * nh];
    for y in 0..h {
        let row = (y / f) * nw;
        for x in 0..w {
            out[row + x / f] += v[y * w + x];
            cnt[row + x / f] += 1;
        }
    }
    for (o, &c) in out.iter_mut().zip(&cnt) {
        *o /= c.max(1) as f32;
    }
    (out, nw, nh)
}

/// One 3 x 3 box-blur pass (border pixels average the neighbours they have), separable.
fn blur(v: &mut [f32], w: usize, h: usize) {
    let mut tmp = vec![0f32; w * h];
    for y in 0..h {
        let r = &v[y * w..(y + 1) * w];
        for x in 0..w {
            let (lo, hi) = (x.saturating_sub(1), (x + 1).min(w - 1));
            tmp[y * w + x] = r[lo..=hi].iter().sum::<f32>() / (hi - lo + 1) as f32;
        }
    }
    for y in 0..h {
        let (lo, hi) = (y.saturating_sub(1), (y + 1).min(h - 1));
        for x in 0..w {
            let s: f32 = (lo..=hi).map(|yy| tmp[yy * w + x]).sum();
            v[y * w + x] = s / (hi - lo + 1) as f32;
        }
    }
}

/// Automatic level: Otsu's split of a 256-bin histogram (the middle of the best plateau, so a
/// two-colour picture splits halfway), then the mean of the two classes' mean values.
fn auto_level(v: &[f32]) -> Option<f64> {
    let mut cnt = [0f64; 256];
    let mut sum = [0f64; 256];
    for &x in v {
        let b = ((x * 256.0) as usize).min(255);
        cnt[b] += 1.0;
        sum[b] += f64::from(x);
    }
    let (n, total) = (cnt.iter().sum::<f64>(), sum.iter().sum::<f64>());
    let mut var = [-1.0f64; 255];
    let (mut w0, mut s0, mut best) = (0.0, 0.0, 0.0f64);
    for k in 0..255 {
        w0 += cnt[k];
        s0 += sum[k];
        let w1 = n - w0;
        if w0 > 0.0 && w1 > 0.0 {
            let d = s0 / w0 - (total - s0) / w1;
            var[k] = w0 * w1 * d * d;
            best = best.max(var[k]);
        }
    }
    if best <= 1e-12 * n * n {
        return None;
    }
    let first = (0..255).find(|&k| var[k] >= best * (1.0 - 1e-9))?;
    let last = (0..255).rev().find(|&k| var[k] >= best * (1.0 - 1e-9))?;
    let k = (first + last) / 2;
    let (c0, s0): (f64, f64) = (cnt[..=k].iter().sum(), sum[..=k].iter().sum());
    let (c1, s1) = (n - c0, total - s0);
    if c0 <= 0.0 || c1 <= 0.0 {
        return None;
    }
    Some((s0 / c0 + s1 / c1) / 2.0)
}

// ---------------------------------------------------------------- marching squares

/// Closed contours of `v > level` on a `w x h` grid of samples (outside the grid: `pad`, which
/// must be below `level`). Sample `(x, y)` is at `(x, y)`; y grows downward like the picture.
/// Rings keep the shape on their left as seen with y up (outlines counter-clockwise after the
/// flip, holes clockwise). Every cell edge carries at most one crossing, and crossings are kept
/// a hair away from the samples, so different rings never touch.
fn march(v: &[f32], w: usize, h: usize, level: f32, pad: f32) -> Vec<Vec<Pt>> {
    const NONE: u32 = u32::MAX;
    let (pw, ph) = (w + 2, h + 2);
    let at = |x: usize, y: usize| -> f32 {
        if x == 0 || y == 0 || x > w || y > h {
            pad
        } else {
            v[(y - 1) * w + (x - 1)]
        }
    };
    let nh = (pw - 1) * ph; // horizontal edges (x,y)-(x+1,y); vertical ones follow
    let mut next = vec![NONE; nh + pw * (ph - 1)];
    for y in 0..ph - 1 {
        for x in 0..pw - 1 {
            let (a, b, c, d) = (at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1));
            let case = u8::from(a > level) | u8::from(b > level) << 1 | u8::from(c > level) << 2 | u8::from(d > level) << 3;
            if case == 0 || case == 15 {
                continue;
            }
            let top = (y * (pw - 1) + x) as u32;
            let bot = ((y + 1) * (pw - 1) + x) as u32;
            let left = (nh + y * pw + x) as u32;
            let right = left + 1;
            let mut link = |from: u32, to: u32| next[from as usize] = to;
            // a = top-left, b = top-right, c = bottom-right, d = bottom-left (as seen)
            match case {
                1 => link(left, top),
                2 => link(top, right),
                4 => link(right, bot),
                8 => link(bot, left),
                14 => link(top, left),
                13 => link(right, top),
                11 => link(bot, right),
                7 => link(left, bot),
                3 => link(left, right),
                6 => link(top, bot),
                12 => link(right, left),
                9 => link(bot, top),
                5 | 10 => {
                    let joined = (a + b + c + d) * 0.25 >= level;
                    match (case, joined) {
                        (5, true) => {
                            link(right, top);
                            link(left, bot);
                        }
                        (5, false) => {
                            link(left, top);
                            link(right, bot);
                        }
                        (_, true) => {
                            link(top, left);
                            link(bot, right);
                        }
                        (_, false) => {
                            link(top, right);
                            link(bot, left);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let point = |e: usize| -> Pt {
        let lerp = |va: f32, vb: f32| -> f64 { (f64::from(level - va) / f64::from(vb - va)).clamp(1e-4, 1.0 - 1e-4) };
        if e < nh {
            let (x, y) = (e % (pw - 1), e / (pw - 1));
            (x as f64 - 1.0 + lerp(at(x, y), at(x + 1, y)), y as f64 - 1.0)
        } else {
            let (x, y) = ((e - nh) % pw, (e - nh) / pw);
            (x as f64 - 1.0, y as f64 - 1.0 + lerp(at(x, y), at(x, y + 1)))
        }
    };
    let mut rings = Vec::new();
    for s in 0..next.len() {
        if next[s] == NONE {
            continue;
        }
        let mut ring = Vec::new();
        let mut e = s;
        while next[e] != NONE {
            let n = next[e] as usize;
            next[e] = NONE;
            ring.push(point(e));
            e = n;
        }
        if ring.len() >= 3 {
            rings.push(ring);
        }
    }
    rings
}

// ---------------------------------------------------------------- stroke: even lines

/// 1D squared distance transform of `f` (Felzenszwalb-Huttenlocher lower envelope); `INFINITY`
/// entries are not sources.
fn dt1(f: &[f64], out: &mut [f64], v: &mut Vec<usize>, z: &mut Vec<f64>) {
    v.clear();
    z.clear();
    for (q, &fq) in f.iter().enumerate() {
        if !fq.is_finite() {
            continue;
        }
        let gq = fq + (q * q) as f64;
        let mut s = f64::NEG_INFINITY;
        while let Some(&p) = v.last() {
            s = (gq - (f[p] + (p * p) as f64)) / (2.0 * (q - p) as f64);
            if s <= *z.last().unwrap_or(&f64::NEG_INFINITY) {
                v.pop();
                z.pop();
                s = f64::NEG_INFINITY;
            } else {
                break;
            }
        }
        v.push(q);
        z.push(s);
    }
    if v.is_empty() {
        out.fill(f64::INFINITY);
        return;
    }
    let mut k = 0;
    for (x, o) in out.iter_mut().enumerate() {
        while k + 1 < v.len() && z[k + 1] < x as f64 {
            k += 1;
        }
        let d = x as f64 - v[k] as f64;
        *o = d * d + f[v[k]];
    }
}

/// Exact Euclidean distance (in samples) from every sample to the nearest `src` sample.
fn distance(src: &[bool], w: usize, h: usize) -> Vec<f32> {
    let mut g = vec![0f64; w * h];
    let (mut v, mut z) = (Vec::new(), Vec::new());
    let mut col = vec![0f64; h];
    let mut out = vec![0f64; h.max(w)];
    for x in 0..w {
        for y in 0..h {
            col[y] = if src[y * w + x] { 0.0 } else { f64::INFINITY };
        }
        dt1(&col, &mut out[..h], &mut v, &mut z);
        for y in 0..h {
            g[y * w + x] = out[y];
        }
    }
    let mut row = vec![0f64; w];
    let mut res = vec![0f32; w * h];
    for y in 0..h {
        row.copy_from_slice(&g[y * w..(y + 1) * w]);
        dt1(&row, &mut out[..w], &mut v, &mut z);
        for x in 0..w {
            res[y * w + x] = out[x].sqrt() as f32;
        }
    }
    res
}

/// `mask` copied into a grid with `m` background samples on every side.
fn padded(mask: &[bool], w: usize, h: usize, m: usize) -> Vec<bool> {
    let gw = w + 2 * m;
    let mut g = vec![false; gw * (h + 2 * m)];
    for y in 0..h {
        g[(y + m) * gw + m..(y + m) * gw + m + w].copy_from_slice(&mask[y * w..(y + 1) * w]);
    }
    g
}

/// Half the line width of a drawing (pixels), from its sub-pixel contours: for a band, area over
/// perimeter is exactly half its width (a ring of any radius, a long stroke up to its two end
/// caps). Each piece (outline and holes) gives its own value; the median weighted by perimeter
/// keeps dots and blobs from pulling the lines' width down.
fn half_width(rings: &[Vec<Pt>]) -> f64 {
    let parent = parents(rings);
    let mut piece: Vec<(f64, f64)> = vec![(0.0, 0.0); rings.len()]; // (area, perimeter) per outline
    let depth = |mut i: usize| {
        let mut d = 0;
        while let Some(p) = parent[i] {
            d += 1;
            i = p;
        }
        d
    };
    for (i, r) in rings.iter().enumerate() {
        // holes (odd depth) add to the outline around them; islands in holes are pieces again
        let owner = if depth(i) % 2 == 1 { parent[i].unwrap_or(i) } else { i };
        // the perimeter of the outline simplified by half a pixel: pixel steps would add length
        let s = simplify_ring(r, 0.5);
        let perim: f64 = (0..s.len()).map(|k| (s[(k + 1) % s.len()].0 - s[k].0).hypot(s[(k + 1) % s.len()].1 - s[k].1)).sum();
        piece[owner].0 += area(r);
        piece[owner].1 += perim;
    }
    // a band of length l and width w has p = 2 (l + w) and a = l w, so w is the smaller root of
    // w^2 - (p/2) w + a = 0 (end caps counted; a ring gives its width too). Blobs have no root:
    // there 2a/p (a disc's radius, a square's half side).
    let band = |a: f64, p: f64| {
        let d = p * p - 16.0 * a;
        if d >= 0.0 {
            (p - d.sqrt()) / 8.0
        } else {
            2.0 * a / p
        }
    };
    let mut v: Vec<(f64, f64)> = piece.iter().filter(|p| p.1 > 0.0).map(|&(a, p)| (band(a.abs(), p), p)).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = v.iter().map(|x| x.1).sum();
    let mut acc = 0.0;
    for (hw, p) in &v {
        acc += p;
        if acc >= total / 2.0 {
            return hw.max(0.25);
        }
    }
    0.5
}

/// Outlines (in picture pixels) of `mask` grown by `grow` pixels (thinned where negative): the
/// level set of the signed distance to the mask's edge, so corners round and lines that come
/// closer than twice `grow` merge.
fn offset_rings(mask: &[bool], w: usize, h: usize, grow: f64) -> Result<Vec<Vec<Pt>>, String> {
    let m = grow.max(0.0).ceil() as usize + 2;
    let (gw, gh) = (w + 2 * m, h + 2 * m);
    if gw * gh > MAX_STROKE_SAMPLES {
        return Err(format!("stroke= grows the lines {grow:.0} px, too far for a {w}x{h} picture: use a thinner stroke"));
    }
    let inside = padded(mask, w, h, m);
    let outside: Vec<bool> = inside.iter().map(|&b| !b).collect();
    let (d_out, d_in) = (distance(&inside, gw, gh), distance(&outside, gw, gh));
    let g = grow as f32;
    let mut field: Vec<f32> = (0..gw * gh).map(|i| g - if inside[i] { 0.5 - d_in[i] } else { d_out[i] - 0.5 }).collect();
    // the distances step by whole pixels along slanted edges; a box blur keeps a straight edge's
    // linear distance exactly and smooths the steps (it rounds only where two lines' fields meet)
    for _ in 0..2 {
        blur(&mut field, gw, gh);
    }
    let mf = m as f64;
    Ok(march(&field, gw, gh, 0.0, -1.0)
        .into_iter()
        .map(|ring| ring.into_iter().map(|(sx, sy)| (sx + 0.5 - mf, sy + 0.5 - mf)).collect())
        .collect())
}

// ---------------------------------------------------------------- rings

fn area(r: &[Pt]) -> f64 {
    let n = r.len();
    (0..n).map(|i| r[i].0 * r[(i + 1) % n].1 - r[(i + 1) % n].0 * r[i].1).sum::<f64>() / 2.0
}

fn bbox(r: &[Pt]) -> [f64; 4] {
    r.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)])
}

fn point_in(r: &[Pt], p: Pt) -> bool {
    let mut inside = false;
    let n = r.len();
    let mut j = n - 1;
    for i in 0..n {
        let ((xi, yi), (xj, yj)) = (r[i], r[j]);
        if (yi > p.1) != (yj > p.1) && p.0 < (xj - xi) * (p.1 - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn seg_dist_sq(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let (qx, qy) = (a.0 + t * dx - p.0, a.1 + t * dy - p.1);
    qx * qx + qy * qy
}

/// Douglas-Peucker on a closed ring: no dropped point is farther than `tol` from the result.
fn simplify_ring(r: &[Pt], tol: f64) -> Vec<Pt> {
    let n = r.len();
    if n <= 4 || tol <= 0.0 {
        return r.to_vec();
    }
    let d0 = |i: usize| (r[i].0 - r[0].0).powi(2) + (r[i].1 - r[0].1).powi(2);
    let far = (1..n).max_by(|&a, &b| d0(a).total_cmp(&d0(b))).unwrap_or(n / 2);
    // anchors: the start, the point farthest from it, and the extreme points (the bounding box,
    // and so width=/height=, stay exact)
    let ext = |key: &dyn Fn(Pt) -> f64| (0..n).min_by(|&a, &b| key(r[a]).total_cmp(&key(r[b]))).unwrap_or(0);
    let mut anchors = vec![0, far, ext(&|p| p.0), ext(&|p| -p.0), ext(&|p| p.1), ext(&|p| -p.1)];
    anchors.sort_unstable();
    anchors.dedup();
    let mut keep = vec![false; n];
    for &a in &anchors {
        keep[a] = true;
    }
    let tol2 = tol * tol;
    let mut stack: Vec<(usize, usize)> = anchors.windows(2).map(|p| (p[0], p[1])).collect();
    stack.push((anchors[anchors.len() - 1], n));
    while let Some((i, j)) = stack.pop() {
        if j <= i + 1 {
            continue;
        }
        let (a, b) = (r[i], r[j % n]);
        let (mut best, mut bk) = (tol2, usize::MAX);
        for (k, &p) in r.iter().enumerate().take(j).skip(i + 1) {
            let d = seg_dist_sq(p, a, b);
            if d > best {
                best = d;
                bk = k;
            }
        }
        if bk != usize::MAX {
            keep[bk] = true;
            stack.push((i, bk));
            stack.push((bk, j));
        }
    }
    let out: Vec<Pt> = (0..n).filter(|&k| keep[k]).map(|k| r[k]).collect();
    if out.len() < 4 {
        r.to_vec()
    } else {
        out
    }
}

/// Proper crossing of segments ab and cd.
fn seg_cross(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let o = |p: Pt, q: Pt, s: Pt| (q.0 - p.0) * (s.1 - p.1) - (q.1 - p.1) * (s.0 - p.0);
    let (o1, o2, o3, o4) = (o(a, b, c), o(a, b, d), o(c, d, a), o(c, d, b));
    ((o1 > 0.0 && o2 < 0.0) || (o1 < 0.0 && o2 > 0.0)) && ((o3 > 0.0 && o4 < 0.0) || (o3 < 0.0 && o4 > 0.0))
}

/// Rings with an edge that crosses another edge (of any ring, itself included): a sweep over the
/// edges' x ranges.
fn crossing_rings(rings: &[Vec<Pt>]) -> Vec<usize> {
    let mut segs: Vec<(Pt, Pt, usize, usize)> = Vec::new(); // a, b, ring, index in ring
    for (ri, r) in rings.iter().enumerate() {
        for i in 0..r.len() {
            segs.push((r[i], r[(i + 1) % r.len()], ri, i));
        }
    }
    let lo = |s: &(Pt, Pt, usize, usize)| s.0 .0.min(s.1 .0);
    let hi = |s: &(Pt, Pt, usize, usize)| s.0 .0.max(s.1 .0);
    let mut order: Vec<usize> = (0..segs.len()).collect();
    order.sort_by(|&a, &b| lo(&segs[a]).total_cmp(&lo(&segs[b])));
    let mut bad = vec![false; rings.len()];
    let mut active: Vec<usize> = Vec::new();
    for &i in &order {
        let s = segs[i];
        let x = lo(&s);
        active.retain(|&k| hi(&segs[k]) >= x);
        let (ylo, yhi) = (s.0 .1.min(s.1 .1), s.0 .1.max(s.1 .1));
        for &k in &active {
            let t = segs[k];
            if t.0 .1.max(t.1 .1) < ylo || t.0 .1.min(t.1 .1) > yhi {
                continue;
            }
            if t.2 == s.2 {
                // neighbours in one ring share an end point
                let n = rings[s.2].len();
                if (t.3 + 1) % n == s.3 || (s.3 + 1) % n == t.3 {
                    continue;
                }
            }
            if seg_cross(s.0, s.1, t.0, t.1) {
                bad[s.2] = true;
                bad[t.2] = true;
            }
        }
        active.push(i);
    }
    (0..rings.len()).filter(|&i| bad[i]).collect()
}

/// Simplify every ring by `tol`, then simplify less any ring that would cross another, until no
/// two cross (the unsimplified contours never do).
fn simplify_all(orig: &[Vec<Pt>], tol: f64) -> Vec<Vec<Pt>> {
    let mut out: Vec<Vec<Pt>> = orig.iter().map(|r| simplify_ring(r, tol)).collect();
    if tol <= 0.0 {
        return out;
    }
    let mut tols = vec![tol; orig.len()];
    for _ in 0..8 {
        let bad = crossing_rings(&out);
        if bad.is_empty() {
            return out;
        }
        for i in bad {
            tols[i] /= 4.0;
            out[i] = if tols[i] < tol / 100.0 { orig[i].clone() } else { simplify_ring(&orig[i], tols[i]) };
        }
    }
    for i in crossing_rings(&out) {
        out[i] = orig[i].clone();
    }
    if !crossing_rings(&out).is_empty() {
        return orig.to_vec();
    }
    out
}

/// Parent of each ring: the smallest ring around it (rings are disjoint, so one point decides).
fn parents(rings: &[Vec<Pt>]) -> Vec<Option<usize>> {
    let areas: Vec<f64> = rings.iter().map(|r| area(r).abs()).collect();
    let boxes: Vec<[f64; 4]> = rings.iter().map(|r| bbox(r)).collect();
    let mut order: Vec<usize> = (0..rings.len()).collect();
    order.sort_by(|&a, &b| areas[a].total_cmp(&areas[b]));
    let mut rank = vec![0usize; rings.len()];
    for (k, &i) in order.iter().enumerate() {
        rank[i] = k;
    }
    (0..rings.len())
        .map(|i| {
            let (b, p) = (boxes[i], rings[i][0]);
            order[rank[i] + 1..].iter().copied().find(|&j| {
                let c = boxes[j];
                c[0] <= b[0] && c[1] <= b[1] && c[2] >= b[2] && c[3] >= b[3] && point_in(&rings[j], p)
            })
        })
        .collect()
}

// ---------------------------------------------------------------- public API

/// Trace `img` into pieces in model units (see the module docs).
pub fn trace_rings(img: &Gray, o: &TraceOpts) -> Result<Traced, String> {
    let bad = |v: Option<f64>| v.is_some_and(|x| !(x.is_finite() && x > 0.0));
    if bad(o.width) || bad(o.height) || bad(o.scale) {
        return Err("width=, height= and scale= must be > 0".into());
    }
    if o.width.is_none() && o.height.is_none() && o.scale.is_none() {
        return Err("give width= or height= (model units), or scale= (model units per pixel)".into());
    }
    if let Some(t) = o.threshold {
        if !(0.0..=1.0).contains(&t) {
            return Err(format!("threshold must be 0..1 (a brightness cut) or \"auto\", got {t}"));
        }
    }
    if o.simplify.is_some_and(|s| !(s.is_finite() && s >= 0.0)) || o.min_area.is_some_and(|s| !(s.is_finite() && s >= 0.0)) {
        return Err("simplify= and min_area= must be >= 0".into());
    }
    if bad(o.stroke) {
        return Err("stroke= (line width) must be > 0".into());
    }
    if o.smooth > 32 {
        return Err(format!("smooth= is a number of blur passes, 0..32 (got {})", o.smooth));
    }
    let (iw, ih) = (img.w, img.h);
    let mut v = shape_values(img, o.invert);
    let f = if iw * ih > MAX_PIXELS { ((iw * ih) as f64 / MAX_PIXELS as f64).sqrt().ceil() as usize } else { 1 };
    let (w, h) = if f > 1 {
        let (s, w, h) = shrink(&v, iw, ih, f);
        v = s;
        (w, h)
    } else {
        (iw, ih)
    };
    for _ in 0..o.smooth {
        blur(&mut v, w, h);
    }
    let auto = o.threshold.is_none();
    let level = match o.threshold {
        Some(t) => (if o.invert { t } else { 1.0 - t }).clamp(1e-3, 1.0 - 1e-3),
        None => auto_level(&v).ok_or(if o.invert {
            "nothing to trace: every pixel is the same shade (transparent pixels are background); invert=false traces dark shapes"
        } else {
            "nothing to trace: every pixel is the same shade (transparent pixels are background); for light shapes on a dark or transparent background pass invert=true"
        })?,
    };
    let threshold = if o.invert { level } else { 1.0 - level };
    let none_found = || {
        let (side, other) = if o.invert { ("lighter", "invert=false traces dark shapes") } else { ("darker", "invert=true traces light shapes") };
        format!("no shape found: no pixels {side} than threshold {threshold:.2} ({other})")
    };

    // contours in picture pixels (x right, y down; pixel (x, y) covers [x, x+1] x [y, y+1])
    let mut rings: Vec<Vec<Pt>> = if let Some(sw) = o.stroke {
        let mask: Vec<bool> = v.iter().map(|&x| f64::from(x) > level).collect();
        if !mask.iter().any(|&m| m) {
            return Err(none_found());
        }
        // every line grows (or thins) from the drawing's median width to `stroke`; the stroke is
        // in model units, so the scale comes first: the art's box grows by the same amount
        let drawn: Vec<Vec<Pt>> = march(&v, w, h, level as f32, 0.0).into_iter().filter(|r| area(r).abs() >= DEFAULT_MIN_AREA_PX).collect();
        let half = half_width(&drawn);
        let k = if o.width.is_none() && o.height.is_none() {
            o.scale.unwrap_or(1.0) * f as f64
        } else {
            let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
            for i in (0..w * h).filter(|&i| mask[i]) {
                let (x, y) = (i % w, i / w);
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
            // fit: k * (box + 2 * (stroke / 2k - half)) = size
            match (o.width, o.height) {
                (Some(tw), _) => (tw - sw) / ((x1 - x0 + 1) as f64 - 2.0 * half),
                (_, th) => (th.unwrap_or(0.0) - sw) / ((y1 - y0 + 1) as f64 - 2.0 * half),
            }
        };
        if !(k.is_finite() && k > 0.0) {
            return Err(format!(
                "stroke={} is as wide as the whole drawing: give a larger {} or a thinner stroke",
                fmt_num(sw),
                if o.width.is_some() { "width=" } else { "height=" }
            ));
        }
        offset_rings(&mask, w, h, sw / 2.0 / k - half)?
    } else {
        march(&v, w, h, level as f32, 0.0).into_iter().map(|r| r.into_iter().map(|(x, y)| (x + 0.5, y + 0.5)).collect()).collect()
    };
    if rings.is_empty() {
        return Err(match o.stroke {
            Some(sw) => format!("stroke={} thins every line away: give a wider stroke", fmt_num(sw)),
            None => none_found(),
        });
    }

    // scale from the shapes' bounding box; specks do not count toward it
    let fit = |rings: &[Vec<Pt>]| -> f64 {
        let b = bbox(&rings.concat());
        match (o.width, o.height) {
            (Some(tw), _) => tw / (b[2] - b[0]).max(1e-9),
            (None, Some(th)) => th / (b[3] - b[1]).max(1e-9),
            _ => o.scale.unwrap_or(1.0) * f as f64,
        }
    };
    let px_areas: Vec<f64> = rings.iter().map(|r| area(r).abs()).collect();
    let k = match o.min_area {
        None => {
            let mut i = 0;
            rings.retain(|_| {
                i += 1;
                px_areas[i - 1] >= DEFAULT_MIN_AREA_PX
            });
            if rings.is_empty() {
                return Err("only specks found (pieces under 2 x 2 pixels): pass min_area=0 to keep them, or check threshold=".into());
            }
            fit(&rings)
        }
        Some(ma) => {
            let k0 = fit(&rings);
            let mut i = 0;
            rings.retain(|_| {
                i += 1;
                px_areas[i - 1] * k0 * k0 >= ma
            });
            if rings.is_empty() {
                return Err(format!("every shape is smaller than min_area={} (units^2)", fmt_num(ma)));
            }
            fit(&rings)
        }
    };
    let tol = o.simplify.unwrap_or_else(|| (DEFAULT_SIMPLIFY_PX * k).max(o.default_tol)) / k;
    let rings = simplify_all(&rings, tol);

    // nesting: outlines at even depth, holes at odd depth
    let parent = parents(&rings);
    let depth = |mut i: usize| {
        let mut d = 0;
        while let Some(p) = parent[i] {
            d += 1;
            i = p;
        }
        d
    };
    let (cx, cy) = if o.center {
        let b = bbox(&rings.iter().enumerate().filter(|&(i, _)| parent[i].is_none()).flat_map(|(_, r)| r.iter().copied()).collect::<Vec<_>>());
        ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0)
    } else {
        (0.0, h as f64)
    };
    let to_model = |r: &[Pt]| -> Vec<Pt> { r.iter().map(|&(x, y)| ((x - cx) * k, (cy - y) * k)).collect() };
    let mut slot = vec![usize::MAX; rings.len()];
    let mut pieces: Vec<Piece> = Vec::new();
    for i in 0..rings.len() {
        if depth(i) % 2 == 0 && (o.holes || parent[i].is_none()) {
            slot[i] = pieces.len();
            pieces.push(Piece { outline: to_model(&rings[i]), holes: Vec::new() });
        }
    }
    if o.holes {
        for i in 0..rings.len() {
            if let Some(p) = parent[i].filter(|_| depth(i) % 2 == 1) {
                pieces[slot[p]].holes.push(to_model(&rings[i]));
            }
        }
    }
    for p in &mut pieces {
        if area(&p.outline) < 0.0 {
            p.outline.reverse();
        }
        for hl in &mut p.holes {
            if area(hl) > 0.0 {
                hl.reverse();
            }
        }
    }

    // a shape that fills the picture to its edges is usually the background
    let filled: f64 = pieces.iter().map(|p| area(&p.outline) + p.holes.iter().map(|hl| area(hl)).sum::<f64>()).sum::<f64>() / (k * k);
    let edges = {
        let b = bbox(&rings.concat());
        [b[0] < 1.0, b[1] < 1.0, b[2] > w as f64 - 1.0, b[3] > h as f64 - 1.0].iter().filter(|&&e| e).count()
    };
    let hint = (o.stroke.is_none() && filled > 0.6 * (w * h) as f64 && edges >= 3).then(|| {
        format!(
            "trace: the shape fills {:.0}% of the picture up to its edges, which looks like the background: pass invert={} to trace the {} parts",
            100.0 * filled / (w * h) as f64,
            !o.invert,
            if o.invert { "dark" } else { "light" }
        )
    });
    Ok(Traced { pieces, threshold, auto_threshold: auto, pixel: k / f as f64, image: (iw, ih), hint })
}

/// Cap triangles of a piece (indices into its rings' points, outline first, counter-clockwise)
/// from a constrained Delaunay triangulation. `None` when the triangulation cannot be trusted
/// (merged points, a constraint it could not recover, or caps whose area is not the piece's).
fn cdt_caps(rings: &[&[Pt]]) -> Option<Vec<[usize; 3]>> {
    let pts: Vec<Pt> = rings.iter().flat_map(|r| r.iter().copied()).collect();
    let b = bbox(&pts);
    let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let r = (b[2] - b[0]).hypot(b[3] - b[1]).max(1e-9);
    let mut s = crate::cdt::CdtScratch::with_capacity(pts.len() + 3, 2 * pts.len() + 8);
    let sup = [[cx, cy + 20.0 * r], [cx - 17.4 * r, cy - 10.0 * r], [cx + 17.4 * r, cy - 10.0 * r]];
    if !s.cdt.reset(sup, r * 1e-13) {
        return None;
    }
    for (i, p) in pts.iter().enumerate() {
        // every point must become its own vertex, in order (3 + i)
        if s.cdt.insert([p.0, p.1])? as usize != 3 + i {
            return None;
        }
    }
    let mut ring_edges: Vec<(u32, u32)> = Vec::with_capacity(pts.len());
    let mut start = 0u32;
    for ring in rings {
        let n = ring.len() as u32;
        ring_edges.extend((0..n).map(|i| (3 + start + i, 3 + start + (i + 1) % n)));
        start += n;
    }
    // Dense contours are almost all Delaunay edges already: recover only the missing ones (each
    // recovery scans every vertex), then fix every ring edge in place.
    let edge_map = |t: &[[u32; 3]]| -> std::collections::HashMap<(u32, u32), (usize, usize)> {
        let mut m = std::collections::HashMap::with_capacity(t.len() * 3);
        for (ti, tri) in t.iter().enumerate() {
            for k in 0..3 {
                m.insert((tri[(k + 1) % 3], tri[(k + 2) % 3]), (ti, k));
            }
        }
        m
    };
    for _ in 0..3 {
        let map = edge_map(&s.cdt.t);
        let missing: Vec<(u32, u32)> = ring_edges.iter().copied().filter(|&(a, b)| !map.contains_key(&(a, b)) && !map.contains_key(&(b, a))).collect();
        if missing.is_empty() {
            break;
        }
        for (a, b) in missing {
            s.constrain(a, b)?;
        }
    }
    let map = edge_map(&s.cdt.t);
    for &(a, b) in &ring_edges {
        let mut found = false;
        for e in [(a, b), (b, a)] {
            if let Some(&(ti, k)) = map.get(&e) {
                s.cdt.fixed[ti][k] = true;
                found = true;
            }
        }
        if !found {
            return None;
        }
    }
    s.compute_regions();
    // the piece is the region left of the outline's first edge
    let (a, c) = (3u32, 4u32);
    let inside = s.cdt.t.iter().position(|t| (0..3).any(|k| t[k] == a && t[(k + 1) % 3] == c))?;
    let lab = s.label[inside];
    let mut tris = Vec::with_capacity(pts.len() * 2);
    let mut cap_area = 0.0;
    for (t, &l) in s.cdt.t.iter().zip(&s.label) {
        if l != lab {
            continue;
        }
        if t.iter().any(|&v| v < 3) {
            return None;
        }
        let tri = [t[0] as usize - 3, t[1] as usize - 3, t[2] as usize - 3];
        cap_area += area(&[pts[tri[0]], pts[tri[1]], pts[tri[2]]]);
        tris.push(tri);
    }
    let want: f64 = rings.iter().map(|r| area(r)).sum();
    ((cap_area - want).abs() <= 1e-9 * want.abs().max(1e-300)).then_some(tris)
}

/// Extrude one piece (outline counter-clockwise, holes clockwise) with caps from [`cdt_caps`]:
/// any number of holes, no booleans. Tags and planes as in `extrude2d`.
fn extrude_piece(p: &Piece, z0: f64, z1: f64, op_id: u32) -> Option<PolyMesh> {
    use crate::analytic::{AnalyticSurface, SurfaceRef};
    use crate::math::Vec3;
    let rings: Vec<&[Pt]> = std::iter::once(p.outline.as_slice()).chain(p.holes.iter().map(Vec::as_slice)).collect();
    let tris = cdt_caps(&rings)?;
    let (lo, hi) = (z0.min(z1), z0.max(z1));
    let mut m = PolyMesh::new();
    let mut bot = Vec::new();
    let mut top = Vec::new();
    for r in &rings {
        for &(x, y) in r.iter() {
            bot.push(m.add_vert(Vec3::new(x, y, lo)));
            top.push(m.add_vert(Vec3::new(x, y, hi)));
        }
    }
    let mut start = 0;
    for (ri, r) in rings.iter().enumerate() {
        let n = r.len();
        for i in 0..n {
            let (a, b) = (start + i, start + (i + 1) % n);
            let fi = m.add_face(vec![bot[a], bot[b], top[b], top[a]], op_id, Some(if ri == 0 { "side" } else { "hole" }));
            let nrm = m.face_normal(fi);
            if nrm.len_sq() > 0.5 {
                let sid = m.add_surface(AnalyticSurface::plane(m.verts[bot[a]], nrm));
                m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
            }
        }
        start += n;
    }
    let s_top = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, hi), Vec3::Z));
    let s_bot = m.add_surface(AnalyticSurface::plane(Vec3::new(0.0, 0.0, lo), -Vec3::Z));
    for [a, b, c] in tris {
        let fi = m.add_face(vec![top[a], top[b], top[c]], op_id, Some("top"));
        m.faces[fi].surface = Some(SurfaceRef::new(s_top, true));
        let fi = m.add_face(vec![bot[a], bot[c], bot[b]], op_id, Some("bottom"));
        m.faces[fi].surface = Some(SurfaceRef::new(s_bot, true));
    }
    Some(m)
}

/// `trace()`: picture -> extruded watertight mesh, plus what was traced.
pub fn trace_mesh(img: &Gray, o: &TraceOpts, op_id: u32) -> Result<(PolyMesh, Traced), String> {
    if !(o.z0.is_finite() && o.z1.is_finite()) || (o.z1 - o.z0).abs() < 1e-9 {
        return Err("z0 and z1 must differ (the extrusion height)".into());
    }
    let t = trace_rings(img, o)?;
    let mut out = PolyMesh::new();
    for p in &t.pieces {
        let m = match extrude_piece(p, o.z0, o.z1, op_id) {
            Some(m) => m,
            None => {
                let mut rings = Vec::with_capacity(1 + p.holes.len());
                rings.push(p.outline.clone());
                rings.extend(p.holes.iter().cloned());
                extrude_nested(&rings, o.z0, o.z1, op_id)?
            }
        };
        if out.faces.is_empty() {
            out = m;
        } else {
            out.append_mesh(&m);
        }
    }
    Ok((out, t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::MeshInvariants;
    use std::f64::consts::PI;

    /// Dark shape (0) on white (1) with `ss x ss` samples per pixel (`ss = 1`: a hard mask).
    /// Pixel (x, y) covers [x, x+1] x [y, y+1], y down.
    fn raster(w: usize, h: usize, ss: usize, inside: impl Fn(f64, f64) -> bool) -> Gray {
        let mut v = vec![1.0; w * h];
        let n = (ss * ss) as f64;
        for y in 0..h {
            for x in 0..w {
                let mut c = 0.0;
                for j in 0..ss {
                    for i in 0..ss {
                        if inside(x as f64 + (i as f64 + 0.5) / ss as f64, y as f64 + (j as f64 + 0.5) / ss as f64) {
                            c += 1.0;
                        }
                    }
                }
                v[y * w + x] = 1.0 - c / n;
            }
        }
        Gray { w, h, v, alpha: None }
    }

    fn opts() -> TraceOpts {
        TraceOpts { scale: Some(1.0), ..TraceOpts::default() }
    }

    fn net_area(t: &Traced) -> f64 {
        t.pieces.iter().map(|p| area(&p.outline) + p.holes.iter().map(|h| area(h)).sum::<f64>()).sum()
    }

    fn rel(a: f64, b: f64) -> f64 {
        (a - b).abs() / b
    }

    /// Mesh checks every trace must pass: closed, manifold, the volume of its rings, no crossings.
    fn solid(img: &Gray, o: &TraceOpts) -> (PolyMesh, Traced, MeshInvariants) {
        let (m, t) = trace_mesh(img, o, 0).unwrap();
        let inv = MeshInvariants::compute(&m);
        assert!(inv.watertight && inv.non_manifold_edges == 0 && inv.boundary_edges == 0, "{inv:?}");
        assert!(!crate::polyfill::has_crossings(&t.rings()), "rings cross");
        assert!(t.pieces.iter().all(|p| extrude_piece(p, o.z0, o.z1, 0).is_some()), "triangulation fell back");
        let want = net_area(&t) * (o.z1 - o.z0).abs();
        assert!(rel(m.signed_volume(), want) < 1e-6, "vol {} want {want}", m.signed_volume());
        (m, t, inv)
    }

    fn star(cx: f64, cy: f64, ro: f64, ri: f64) -> Vec<Pt> {
        (0..10)
            .map(|i| {
                let a = PI / 2.0 + f64::from(i) * PI / 5.0;
                let r = if i % 2 == 0 { ro } else { ri };
                (cx + r * a.cos(), cy - r * a.sin())
            })
            .collect()
    }

    #[test]
    fn disc_area_soft_and_hard_edges() {
        for ss in [4, 1] {
            let img = raster(300, 300, ss, |x, y| (x - 150.0).hypot(y - 150.0) < 100.0);
            let (m, t, inv) = solid(&img, &opts());
            let want = PI * 100.0 * 100.0;
            let a = net_area(&t);
            assert!(rel(a, want) < if ss == 1 { 0.01 } else { 0.003 }, "ss {ss}: area {a} want {want}");
            assert_eq!((t.pieces.len(), t.hole_count(), inv.genus), (1, 0, 0));
            assert!(area(&t.pieces[0].outline) > 0.0, "outline counter-clockwise");
            assert!(!crate::boolean::has_self_intersections(&m));
            assert!(t.auto_threshold && (t.threshold - 0.5).abs() < 0.05, "threshold {}", t.threshold);
        }
    }

    #[test]
    fn ring_star_island_and_genus() {
        // annulus around a disc: two pieces, one hole
        let img = raster(300, 300, 3, |x, y| {
            let d = (x - 150.0).hypot(y - 150.0);
            (100.0..120.0).contains(&d) || d < 40.0
        });
        let (_, t, inv) = solid(&img, &opts());
        let want = PI * (120.0f64.powi(2) - 100.0f64.powi(2) + 40.0f64.powi(2));
        assert!(rel(net_area(&t), want) < 0.005, "area {} want {want}", net_area(&t));
        assert_eq!((t.pieces.len(), t.hole_count(), inv.genus), (2, 1, 1));
        // a star with a round hole and an island in the hole
        let s = star(200.0, 200.0, 180.0, 80.0);
        let img = raster(400, 400, 3, |x, y| {
            let d = (x - 200.0).hypot(y - 200.0);
            (point_in(&s, (x, y)) && d >= 40.0) || d < 15.0
        });
        let (_, t, inv) = solid(&img, &opts());
        let want = area(&s).abs() - PI * 40.0 * 40.0 + PI * 15.0 * 15.0;
        assert!(rel(net_area(&t), want) < 0.005, "area {} want {want}", net_area(&t));
        assert_eq!((t.pieces.len(), t.hole_count(), inv.genus), (2, 1, 1));
        // the star's corners survive; its straight sides stay few points
        let o = &t.pieces.iter().max_by(|a, b| area(&a.outline).total_cmp(&area(&b.outline))).unwrap().outline;
        assert!(o.len() >= 10 && o.len() < 200, "{} points", o.len());
    }

    /// Rasterize the top faces of a mesh (`ss` samples per pixel, `scale` pixels per unit, centred).
    fn raster_top(m: &PolyMesh, scale: f64, w: usize, h: usize, ss: usize) -> Gray {
        let (gw, gh) = (w * ss, h * ss);
        let mut hit = vec![false; gw * gh];
        let zmax = m.verts.iter().map(|v| v.z).fold(f64::MIN, f64::max);
        for (fi, f) in m.faces.iter().enumerate() {
            if m.face_normal(fi).z < 0.5 || f.verts.iter().any(|&v| (m.verts[v].z - zmax).abs() > 1e-9) {
                continue;
            }
            let p: Vec<Pt> = f.verts.iter().map(|&v| (m.verts[v].x * scale + w as f64 / 2.0, h as f64 / 2.0 - m.verts[v].y * scale)).collect();
            for k in 1..p.len() - 1 {
                let tri = [p[0], p[k], p[k + 1]];
                let b = bbox(&tri);
                let (x0, x1) = ((b[0] * ss as f64).floor().max(0.0) as usize, ((b[2] * ss as f64).ceil() as usize).min(gw));
                let (y0, y1) = ((b[1] * ss as f64).floor().max(0.0) as usize, ((b[3] * ss as f64).ceil() as usize).min(gh));
                for gy in y0..y1 {
                    for gx in x0..x1 {
                        let q = ((gx as f64 + 0.5) / ss as f64, (gy as f64 + 0.5) / ss as f64);
                        let s = |a: Pt, b: Pt| (b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0);
                        let (d0, d1, d2) = (s(tri[0], tri[1]), s(tri[1], tri[2]), s(tri[2], tri[0]));
                        if (d0 >= 0.0 && d1 >= 0.0 && d2 >= 0.0) || (d0 <= 0.0 && d1 <= 0.0 && d2 <= 0.0) {
                            hit[gy * gw + gx] = true;
                        }
                    }
                }
            }
        }
        let mut v = vec![1.0; w * h];
        for y in 0..h {
            for x in 0..w {
                let c = (0..ss).flat_map(|j| (0..ss).map(move |i| (i, j))).filter(|&(i, j)| hit[(y * ss + j) * gw + x * ss + i]).count();
                v[y * w + x] = 1.0 - c as f64 / (ss * ss) as f64;
            }
        }
        Gray { w, h, v, alpha: None }
    }

    #[test]
    fn letters_from_the_builtin_font() {
        let text = "ABD0869&e";
        let m = crate::ttf::builtin_text_mesh(text, 10.0, 1.0, 0.002, 0).unwrap();
        let want_holes = MeshInvariants::compute(&m).genus as usize;
        let want_area = m.signed_volume();
        let k = 12.0; // pixels per unit: letters 120 px tall
        let img = raster_top(&m, k, 1100, 220, 4);
        let (_, t, inv) = solid(&img, &opts());
        let a = net_area(&t) / (k * k);
        assert!(rel(a, want_area) < 0.01, "area {a} want {want_area}");
        assert!(want_holes >= 10, "font holes {want_holes}");
        assert_eq!(t.hole_count(), want_holes);
        assert_eq!(inv.genus as usize, want_holes);
        assert_eq!(t.pieces.len(), text.len(), "one piece per glyph");
    }

    #[test]
    fn noisy_disc_drops_specks_and_pinholes() {
        let mut img = raster(400, 400, 2, |x, y| (x - 200.0).hypot(y - 200.0) < 120.0);
        let mut seed = 12345u64;
        let mut flipped = 0;
        for px in &mut img.v {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            if (seed >> 33) % 50 == 0 {
                *px = 1.0 - *px; // 2% salt and pepper
                flipped += 1;
            }
        }
        assert!(flipped > 2000);
        let (_, t, _) = solid(&img, &opts());
        let want = PI * 120.0 * 120.0;
        assert_eq!((t.pieces.len(), t.hole_count()), (1, 0));
        assert!(rel(net_area(&t), want) < 0.01, "area {} want {want}", net_area(&t));
        // a ragged edge: the radius wobbles +-2 px; smooth= blurs it before the cut
        let img = raster(400, 400, 2, |x, y| {
            let a = (y - 200.0).atan2(x - 200.0);
            (x - 200.0).hypot(y - 200.0) < 120.0 + 2.0 * (37.0 * a).sin()
        });
        let want = PI * (120.0f64.powi(2) + 2.0);
        let (_, t, _) = solid(&img, &TraceOpts { smooth: 2, ..opts() });
        assert!(rel(net_area(&t), want) < 0.01, "area {} want {want}", net_area(&t));
    }

    #[test]
    fn stroke_draws_even_lines_and_keeps_dots() {
        // a pen circle 4 px wide (hard pixels) and a 2 x 2 dot, drawn 12 wide (scale 1)
        let img = raster(300, 300, 1, |x, y| ((x - 150.0).hypot(y - 150.0) - 100.0).abs() < 2.0 || ((20.0..22.0).contains(&x) && (20.0..22.0).contains(&y)));
        let o = TraceOpts { stroke: Some(12.0), ..opts() };
        let (_, t, inv) = solid(&img, &o);
        assert_eq!((t.pieces.len(), t.hole_count(), inv.genus), (2, 1, 1));
        let ring = t.pieces.iter().find(|p| !p.holes.is_empty()).unwrap();
        let b = bbox(&ring.holes[0]);
        let c = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        let radii = |r: &[Pt]| r.iter().map(|p| (p.0 - c.0).hypot(p.1 - c.1)).fold((f64::MAX, f64::MIN), |a, d| (a.0.min(d), a.1.max(d)));
        let (o0, o1) = radii(&ring.outline);
        let (i0, i1) = radii(&ring.holes[0]);
        assert!(o0 > 105.3 && o1 < 106.7 && i0 > 93.3 && i1 < 94.7, "outer {o0}..{o1} inner {i0}..{i1}");
        let want = PI * (106.0f64.powi(2) - 94.0f64.powi(2));
        // the offset works on whole pixels: within a quarter pixel each side
        let got = area(&ring.outline) + area(&ring.holes[0]);
        assert!(rel(got, want) < 0.045, "ring area {got} want {want} (outer {o0}..{o1} inner {i0}..{i1})");
        // the dot grows by about the same 4 px (a 2 x 2 square grown by a disc of radius 4 is 86
        // px^2; pixel steps and the field's smoothing round such a small dot a little more)
        let dot = t.pieces.iter().find(|p| p.holes.is_empty()).unwrap();
        assert!((65.0..95.0).contains(&area(&dot.outline)), "dot area {}", area(&dot.outline));
        // thin lines (1 px) grow, thick ones (12 px) thin down: both end up 6 wide
        for wide in [1.0, 12.0] {
            let img = raster(200, 100, 1, |x, y| (20.0..180.0).contains(&x) && (y - 50.5).abs() < wide / 2.0);
            let t = trace_rings(&img, &TraceOpts { stroke: Some(6.0), ..opts() }).unwrap();
            let b = bbox(&t.pieces[0].outline);
            assert!((b[3] - b[1] - 6.0).abs() < 0.3, "line {wide}: {}", b[3] - b[1]);
        }
        // width= fits the whole stroked drawing
        let t = trace_rings(&img, &TraceOpts { width: Some(60.0), stroke: Some(2.0), ..TraceOpts::default() }).unwrap();
        let b = bbox(&t.rings().concat());
        assert!((b[2] - b[0] - 60.0).abs() < 1e-6, "width {}", b[2] - b[0]);
    }

    #[test]
    fn alpha_is_background_and_invert() {
        let disc = |x: usize, y: usize| (x as f64 + 0.5 - 50.0).hypot(y as f64 + 0.5 - 50.0) < 30.0;
        let mut alpha = vec![0.0; 10000];
        for (i, a) in alpha.iter_mut().enumerate() {
            if disc(i % 100, i / 100) {
                *a = 1.0;
            }
        }
        let mut img = Gray { w: 100, h: 100, v: vec![1.0; 10000], alpha: Some(alpha) };
        // a white disc on a transparent background: nothing dark, invert=true finds it
        let e = trace_rings(&img, &opts()).unwrap_err();
        assert!(e.contains("invert=true"), "{e}");
        let t = trace_rings(&img, &TraceOpts { invert: true, ..opts() }).unwrap();
        assert!(rel(net_area(&t), PI * 900.0) < 0.02, "area {}", net_area(&t));
        // a black disc with a white dot in it, on transparent: the dot is a hole
        for (i, v) in img.v.iter_mut().enumerate() {
            *v = if (i % 100).abs_diff(50) + (i / 100).abs_diff(50) < 6 { 1.0 } else { 0.0 };
        }
        let t = trace_rings(&img, &opts()).unwrap();
        assert_eq!((t.pieces.len(), t.hole_count()), (1, 1));
    }

    #[test]
    fn size_centre_holes_and_min_area() {
        let img = raster(200, 100, 2, |x, y| {
            let d = (x - 60.0).hypot(y - 50.0);
            (20.0..40.0).contains(&d) || (x - 160.0).hypot(y - 50.0) < 3.0
        });
        // width fits the shapes' box, centred
        let t = trace_rings(&img, &TraceOpts { width: Some(50.0), ..TraceOpts::default() }).unwrap();
        let b = bbox(&t.rings().concat());
        assert!((b[2] - b[0] - 50.0).abs() < 1e-9 && (b[0] + b[2]).abs() < 1e-9 && (b[1] + b[3]).abs() < 1e-9, "{b:?}");
        assert_eq!(t.pieces.len(), 2);
        // min_area drops the small dot (28 px^2 at 1 unit per px)
        let t = trace_rings(&img, &TraceOpts { min_area: Some(100.0), ..opts() }).unwrap();
        assert_eq!((t.pieces.len(), t.hole_count()), (1, 1));
        // holes=false fills the ring
        let t = trace_rings(&img, &TraceOpts { holes: false, min_area: Some(100.0), ..opts() }).unwrap();
        assert_eq!((t.pieces.len(), t.hole_count()), (1, 0));
        assert!(rel(net_area(&t), PI * 1600.0) < 0.01);
        // center=false: picture coordinates, bottom-left corner at the origin
        let t = trace_rings(&img, &TraceOpts { center: false, ..opts() }).unwrap();
        let b = bbox(&t.rings().concat());
        assert!((b[0] - 20.0).abs() < 0.1 && (b[1] - 10.0).abs() < 0.1 && (b[2] - 163.0).abs() < 0.1, "{b:?}");
        // a light shape on a dark picture traced the wrong way round gets a hint
        let dark = Gray { v: img.v.iter().map(|v| 1.0 - v).collect(), ..img.clone() };
        let t = trace_rings(&dark, &opts()).unwrap();
        assert!(t.hint.as_deref().is_some_and(|h| h.contains("invert=true")), "{:?}", t.hint);
        assert!(trace_rings(&dark, &TraceOpts { invert: true, ..opts() }).unwrap().hint.is_none());
    }

    #[test]
    fn simplify_never_crosses_neighbours() {
        // two blobs 1 px apart and a thin bar, simplified by 3 px
        let img = raster(200, 120, 1, |x, y| {
            (x - 50.0).hypot(y - 60.0) < 40.0 || (x - 131.0).hypot(y - 60.0) < 40.0 || ((40.0..160.0).contains(&x) && (101.0..102.5).contains(&y))
        });
        let (_, t, _) = solid(&img, &TraceOpts { simplify: Some(3.0), ..opts() });
        assert!(!crate::polyfill::has_crossings(&t.rings()));
        assert!(t.pieces.len() >= 2);
    }

    #[test]
    fn errors_name_the_fix() {
        let img = raster(20, 20, 1, |x, _| x < 10.0);
        assert!(trace_rings(&img, &TraceOpts::default()).unwrap_err().contains("width="));
        assert!(trace_rings(&img, &TraceOpts { threshold: Some(1.5), ..opts() }).unwrap_err().contains("threshold"));
        let blank = Gray { w: 10, h: 10, v: vec![1.0; 100], alpha: None };
        assert!(trace_rings(&blank, &opts()).unwrap_err().contains("same shade"));
        assert!(trace_rings(&blank, &TraceOpts { threshold: Some(0.5), ..opts() }).unwrap_err().contains("no shape found"));
        let jpeg = [0xffu8, 0xd8, 0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F'];
        assert!(crate::image_io::decode(&jpeg).unwrap_err().contains("JPEG is not supported"));
    }

    #[test]
    fn big_picture_is_fast() {
        // 1000 x 1000: a lattice of 64 rings in a frame, and a diagonal stroke
        let img = raster(1000, 1000, 1, |x, y| {
            let (cx, cy) = ((x / 120.0).floor() * 120.0 + 80.0, (y / 120.0).floor() * 120.0 + 80.0);
            let d = (x - cx).hypot(y - cy);
            let frame = !(20.0..980.0).contains(&x) || !(20.0..980.0).contains(&y);
            frame || (25.0..45.0).contains(&d) || ((x - y).abs() < 3.0 && x > 40.0 && x < 960.0)
        });
        let t0 = std::time::Instant::now();
        let (m, t, inv) = solid(&img, &TraceOpts { width: Some(200.0), ..TraceOpts::default() });
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!("1000x1000 trace: {ms:.0} ms, {} pieces, {} holes, {} faces", t.pieces.len(), t.hole_count(), m.faces.len());
        assert_eq!(inv.genus as usize, t.hole_count());
        let limit = if cfg!(debug_assertions) { 30_000.0 } else { 2_000.0 };
        assert!(ms < limit, "{ms} ms");
        // a stencil plate: one piece with 196 star-shaped holes
        let stars: Vec<Vec<Pt>> = (0..196).map(|i| star(f64::from(i % 14) * 68.0 + 58.0, f64::from(i / 14) * 68.0 + 58.0, 30.0, 13.0)).collect();
        let img = raster(1000, 1000, 1, |x, y| (10.0..990.0).contains(&x) && (10.0..990.0).contains(&y) && !stars.iter().any(|s| point_in(s, (x, y))));
        let o = TraceOpts { width: Some(200.0), ..TraceOpts::default() };
        let t0 = std::time::Instant::now();
        let t = trace_rings(&img, &o).unwrap();
        let t1 = std::time::Instant::now();
        trace_mesh(&img, &o, 0).unwrap();
        let ms = t1.elapsed().as_secs_f64() * 1000.0;
        eprintln!("rings {:.0} ms, mesh {ms:.0} ms, {} points", (t1 - t0).as_secs_f64() * 1000.0, t.rings().concat().len());
        let (m, t, inv) = solid(&img, &o);
        eprintln!("1000x1000 stencil: {ms:.0} ms, {} pieces, {} holes, {} faces", t.pieces.len(), t.hole_count(), m.faces.len());
        assert_eq!((t.pieces.len(), t.hole_count(), inv.genus), (1, 196, 196));
        assert!(ms < limit, "{ms} ms");
    }
}
