//! Studio renderer: a small CPU path tracer for product-style stills of printed parts. GGX
//! metal/roughness + Lambert materials from each part's `mat()`/`color()` (times its `vcolor()`
//! vertex colours, blended across each triangle), smooth shading across soft edges, a procedural
//! studio (softboxes that show up in metal reflections, a key light with soft shadows, a light
//! grey floor), filmic tone mapping, all CPU cores, no GPU.
//! [`Backdrop::Dark`] swaps the white sweep for a near-black one with dim walls and a rim light.
//!
//! A scene's [`crate::stage`] replaces parts of the studio: its camera replaces the automatic
//! framing, its lights replace the key/rim lights and the softboxes (sampled with next-event
//! estimation and soft shadows; area lights and HDRI maps also by multiple importance sampling,
//! so they show in glossy reflections), its world replaces the walls and the backdrop.

use crate::math::Vec3;
use crate::mesh::PolyMesh;
use crate::stage::{AreaShape, LightKind, ResolvedStage, WorldKind};

/// Studio backdrop: the default white sweep, or a near-black one (dim walls, plus a rim light
/// behind the part so its silhouette reads against the dark).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backdrop {
    #[default]
    Light,
    Dark,
}

impl Backdrop {
    /// `light` / `dark` (case-insensitive); anything else is `None`.
    pub fn parse(v: &str) -> Option<Backdrop> {
        match v.trim().to_ascii_lowercase().as_str() {
            "light" => Some(Backdrop::Light),
            "dark" => Some(Backdrop::Dark),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct StudioOpts {
    pub width: usize,
    pub height: usize,
    pub spp: usize,
    pub bounces: usize,
    /// iso | front | back | left | right | top
    pub view: String,
    pub floor: bool,
    pub seed: u64,
    /// light (default) or dark studio
    pub backdrop: Backdrop,
    /// Use the scene's `camera()` when it has one; off when a view was asked for explicitly
    /// (`--view`, `CODESCULPT_STUDIO_VIEW`), which then wins.
    pub use_camera: bool,
    /// Frame this box (low, high corner) instead of the parts: camera, floor and lights then stay
    /// put while parts move or turn, so every frame of an animation shares one shot.
    pub fit: Option<(Vec3, Vec3)>,
    /// Turn the scene's `camera()` this many degrees about the vertical axis through the middle
    /// of the framed parts (`fit` when set): a turntable that orbits the camera instead of the
    /// parts, so lights and floor stay where they are.
    pub turn: f64,
}

impl StudioOpts {
    /// Defaults overridden by CODESCULPT_SPP, CODESCULPT_STUDIO_SIZE (`W` or `WxH`),
    /// CODESCULPT_STUDIO_VIEW and CODESCULPT_STUDIO_BG (`light` or `dark`).
    pub fn from_env() -> Self {
        let mut o = Self::default();
        if let Some(n) = std::env::var("CODESCULPT_SPP").ok().and_then(|v| v.parse().ok()) {
            o.spp = n;
        }
        if let Ok(v) = std::env::var("CODESCULPT_STUDIO_SIZE") {
            o.set_size(&v);
        }
        if let Ok(v) = std::env::var("CODESCULPT_STUDIO_VIEW") {
            o.view = v;
            o.use_camera = false;
        }
        if let Some(b) = std::env::var("CODESCULPT_STUDIO_BG").ok().as_deref().and_then(Backdrop::parse) {
            o.backdrop = b;
        }
        o
    }

    /// `"900"` (height 7/9 of width) or `"1400x700"`; bad input leaves the size unchanged.
    pub fn set_size(&mut self, v: &str) {
        let mut it = v.trim().split(['x', 'X']).map(|t| t.trim().parse::<usize>().ok());
        match (it.next().flatten(), it.next().flatten()) {
            (Some(w), Some(h)) if w > 0 && h > 0 => (self.width, self.height) = (w, h),
            (Some(w), None) if w > 0 => (self.width, self.height) = (w, w * 7 / 9),
            _ => {}
        }
    }
}

impl Default for StudioOpts {
    fn default() -> Self {
        StudioOpts {
            width: 900,
            height: 700,
            spp: 64,
            bounces: 4,
            view: "iso".into(),
            floor: true,
            seed: 1,
            backdrop: Backdrop::Light,
            use_camera: true,
            fit: None,
            turn: 0.0,
        }
    }
}

#[derive(Clone, Copy)]
struct Mat {
    albedo: Vec3, // linear
    metal: f64,
    rough: f64,
    /// photo maps: index into the render's texture shaders
    tex: Option<usize>,
}

struct Tri {
    p: [Vec3; 3],
    n: [Vec3; 3],
    m: usize,
    /// Per-corner linear albedo from `vcolor()` (times the material colour, as glTF `COLOR_0`
    /// times `baseColorFactor`); `None` uses the material albedo.
    c: Option<[Vec3; 3]>,
    /// Corner UVs, for photo maps with `project="uv"`.
    uv: Option<[[f32; 2]; 3]>,
}

// ---------------------------------------------------------------- BVH
#[derive(Clone, Copy)]
struct Node {
    lo: Vec3,
    hi: Vec3,
    // leaf: start/count into idx; inner: left child = self+1, right = right
    start: u32,
    count: u32,
    right: u32,
}

struct Bvh {
    nodes: Vec<Node>,
    idx: Vec<u32>,
}

fn vmin(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z))
}
fn vmax(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z))
}
fn axis(v: Vec3, k: usize) -> f64 {
    match k {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

impl Bvh {
    fn build(tris: &[Tri]) -> Bvh {
        let mut idx: Vec<u32> = (0..tris.len() as u32).collect();
        let cent: Vec<Vec3> = tris.iter().map(|t| (t.p[0] + t.p[1] + t.p[2]) * (1.0 / 3.0)).collect();
        let mut nodes = Vec::with_capacity(tris.len() * 2);
        Self::split(tris, &cent, &mut idx, 0, tris.len(), &mut nodes);
        Bvh { nodes, idx }
    }
    fn split(tris: &[Tri], cent: &[Vec3], idx: &mut [u32], s: usize, e: usize, nodes: &mut Vec<Node>) -> usize {
        let (mut lo, mut hi) = (Vec3::new(f64::MAX, f64::MAX, f64::MAX), Vec3::new(f64::MIN, f64::MIN, f64::MIN));
        let (mut clo, mut chi) = (lo, hi);
        for &i in &idx[s..e] {
            for p in tris[i as usize].p {
                lo = vmin(lo, p);
                hi = vmax(hi, p);
            }
            clo = vmin(clo, cent[i as usize]);
            chi = vmax(chi, cent[i as usize]);
        }
        let me = nodes.len();
        nodes.push(Node {
            lo,
            hi,
            start: s as u32,
            count: (e - s) as u32,
            right: 0,
        });
        if e - s <= 4 {
            return me;
        }
        let ext = chi - clo;
        let k = if ext.x >= ext.y && ext.x >= ext.z {
            0
        } else if ext.y >= ext.z {
            1
        } else {
            2
        };
        if axis(ext, k) < 1e-12 {
            return me;
        }
        let mid = (axis(clo, k) + axis(chi, k)) * 0.5;
        let part = &mut idx[s..e];
        let mut m = 0;
        for j in 0..part.len() {
            if axis(cent[part[j] as usize], k) < mid {
                part.swap(j, m);
                m += 1;
            }
        }
        let m = if m == 0 || m == part.len() { part.len() / 2 } else { m };
        nodes[me].count = 0;
        Self::split(tris, cent, idx, s, s + m, nodes);
        let r = Self::split(tris, cent, idx, s + m, e, nodes);
        nodes[me].right = r as u32;
        me
    }
}

fn hit_box(lo: Vec3, hi: Vec3, o: Vec3, inv: Vec3, tmax: f64) -> bool {
    let (mut t0, mut t1) = (0.0f64, tmax);
    for k in 0..3 {
        let (a, b) = ((axis(lo, k) - axis(o, k)) * axis(inv, k), (axis(hi, k) - axis(o, k)) * axis(inv, k));
        let (n, f) = if a < b { (a, b) } else { (b, a) };
        t0 = t0.max(n);
        t1 = t1.min(f);
        if t0 > t1 {
            return false;
        }
    }
    true
}

struct Hit {
    t: f64,
    tri: usize,
    u: f64,
    v: f64,
}

fn intersect(bvh: &Bvh, tris: &[Tri], o: Vec3, d: Vec3, tmax: f64, any: bool) -> Option<Hit> {
    let inv = Vec3::new(1.0 / d.x, 1.0 / d.y, 1.0 / d.z);
    let mut best: Option<Hit> = None;
    let mut tbest = tmax;
    let mut stack = [0u32; 64];
    let mut sp = 1;
    while sp > 0 {
        sp -= 1;
        let ni = stack[sp] as usize;
        let n = bvh.nodes[ni];
        if !hit_box(n.lo, n.hi, o, inv, tbest) {
            continue;
        }
        if n.count > 0 {
            for &ti in &bvh.idx[n.start as usize..(n.start + n.count) as usize] {
                let t = &tris[ti as usize];
                let (e1, e2) = (t.p[1] - t.p[0], t.p[2] - t.p[0]);
                let pv = d.cross(e2);
                let det = e1.dot(pv);
                if det.abs() < 1e-14 {
                    continue;
                }
                let id = 1.0 / det;
                let tv = o - t.p[0];
                let u = tv.dot(pv) * id;
                if !(0.0..=1.0).contains(&u) {
                    continue;
                }
                let qv = tv.cross(e1);
                let v = d.dot(qv) * id;
                if v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let tt = e2.dot(qv) * id;
                if tt > 1e-7 && tt < tbest {
                    tbest = tt;
                    best = Some(Hit {
                        t: tt,
                        tri: ti as usize,
                        u,
                        v,
                    });
                    if any {
                        return best;
                    }
                }
            }
        } else if sp + 2 <= stack.len() {
            // the left child is stored right after its parent
            stack[sp] = ni as u32 + 1;
            sp += 1;
            stack[sp] = n.right;
            sp += 1;
        }
    }
    best
}

// ---------------------------------------------------------------- sampling helpers
struct Rng(u64);
impl Rng {
    fn f(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn onb(n: Vec3) -> (Vec3, Vec3) {
    let a = if n.x.abs() > 0.9 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let t = n.cross(a).normalized();
    (t, n.cross(t))
}

fn srgb2lin(c: f32) -> f64 {
    let c = f64::from(c);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Studio environment: dark-to-light gradient with an overhead softbox and two side strips.
/// `walls` scales the gradient (1 = light studio; the dark studio keeps the softboxes but dims the walls).
/// `boxes` off leaves the bare walls (scene lights replace the softboxes).
fn env(d: Vec3, walls: f64, boxes: bool) -> Vec3 {
    let up = d.z;
    let base = (0.22 + 0.5 * (up * 0.5 + 0.5).powf(1.5)) * walls;
    let mut c = Vec3::new(base, base, base * 1.03);
    if !boxes {
        return c;
    }
    // overhead softbox
    if up > 0.82 {
        c += Vec3::new(4.0, 4.0, 3.9) * ((up - 0.82) / 0.18).min(1.0);
    }
    // two vertical strip boxes left-front and right-back (show as long highlights on metal)
    let az = d.y.atan2(d.x);
    for (a0, k) in [(-2.2f64, 2.6f64), (0.9, 1.6)] {
        let da = (az - a0 + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
        if da.abs() < 0.16 && up > -0.05 && up < 0.6 {
            c += Vec3::new(k, k, k * 0.98);
        }
    }
    c
}

// key light: a disk light up and to the front-left
struct Light {
    c: Vec3,
    n: Vec3,
    r: f64,
    e: Vec3,
}

fn ggx_d(nh: f64, a: f64) -> f64 {
    let a2 = a * a;
    let d = nh * nh * (a2 - 1.0) + 1.0;
    a2 / (std::f64::consts::PI * d * d).max(1e-12)
}
fn smith_g(nv: f64, nl: f64, a: f64) -> f64 {
    let k = a * 0.5;
    (nv / (nv * (1.0 - k) + k)) * (nl / (nl * (1.0 - k) + k))
}
fn fresnel(f0: Vec3, vh: f64) -> Vec3 {
    let f = (1.0 - vh).powi(5);
    f0 + (Vec3::new(1.0, 1.0, 1.0) - f0) * f
}
fn mulv(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x * b.x, a.y * b.y, a.z * b.z)
}

/// BSDF value * cos for directions v (to eye) and l (to light) around normal n.
fn bsdf(m: &Mat, n: Vec3, v: Vec3, l: Vec3) -> Vec3 {
    let (nl, nv) = (n.dot(l), n.dot(v));
    if nl <= 0.0 || nv <= 0.0 {
        return Vec3::ZERO;
    }
    let h = (v + l).normalized();
    let a = (m.rough * m.rough).max(0.002);
    let f0 = Vec3::new(0.04, 0.04, 0.04) * (1.0 - m.metal) + m.albedo * m.metal;
    let f = fresnel(f0, v.dot(h).max(0.0));
    let spec = f * (ggx_d(n.dot(h).max(0.0), a) * smith_g(nv, nl, a) / (4.0 * nv * nl).max(1e-9));
    let kd = (Vec3::new(1.0, 1.0, 1.0) - f) * (1.0 - m.metal);
    (mulv(kd, m.albedo) * (1.0 / std::f64::consts::PI) + spec) * nl
}

/// Solid-angle density with which [`sample_dir`] picks `l`.
fn bsdf_pdf(m: &Mat, n: Vec3, v: Vec3, l: Vec3) -> f64 {
    let nl = n.dot(l);
    if nl <= 0.0 {
        return 0.0;
    }
    let p_spec = (0.25 + 0.75 * m.metal).clamp(0.05, 0.95);
    let a = (m.rough * m.rough).max(0.002);
    let h = (v + l).normalized();
    let pdf_spec = ggx_d(n.dot(h).max(0.0), a) * n.dot(h).max(0.0) / (4.0 * v.dot(h).abs().max(1e-9));
    p_spec * pdf_spec + (1.0 - p_spec) * nl / std::f64::consts::PI
}

/// Power heuristic weight of a strategy with density `a` against one with density `b`.
fn mis(a: f64, b: f64) -> f64 {
    let (a2, b2) = (a * a, b * b);
    if a2 + b2 > 0.0 && a2.is_finite() {
        a2 / (a2 + b2)
    } else if a2.is_infinite() {
        1.0
    } else {
        0.0
    }
}

fn sample_dir(m: &Mat, n: Vec3, v: Vec3, rng: &mut Rng) -> Option<(Vec3, Vec3, f64)> {
    // pick a lobe; return (direction, throughput weight = bsdf*cos/pdf, pdf)
    let p_spec = (0.25 + 0.75 * m.metal).clamp(0.05, 0.95);
    let (t, b) = onb(n);
    let a = (m.rough * m.rough).max(0.002);
    let l = if rng.f() < p_spec {
        // GGX half-vector sampling
        let (u1, u2) = (rng.f(), rng.f());
        let th = ((a * u1.sqrt()) / (1.0 - u1).sqrt()).atan();
        let ph = std::f64::consts::TAU * u2;
        let h = (t * (th.sin() * ph.cos()) + b * (th.sin() * ph.sin()) + n * th.cos()).normalized();
        h * (2.0 * v.dot(h)) - v
    } else {
        let (u1, u2) = (rng.f(), rng.f());
        let r = u1.sqrt();
        let ph = std::f64::consts::TAU * u2;
        (t * (r * ph.cos()) + b * (r * ph.sin()) + n * (1.0 - u1).sqrt()).normalized()
    };
    let nl = n.dot(l);
    if nl <= 0.0 {
        return None;
    }
    let h = (v + l).normalized();
    let pdf_spec = ggx_d(n.dot(h).max(0.0), a) * n.dot(h).max(0.0) / (4.0 * v.dot(h).abs().max(1e-9));
    let pdf_diff = nl / std::f64::consts::PI;
    let pdf = p_spec * pdf_spec + (1.0 - p_spec) * pdf_diff;
    if pdf < 1e-12 {
        return None;
    }
    Some((l, bsdf(m, n, v, l) * (1.0 / pdf), pdf))
}

/// Photo maps at a hit: albedo times the colour map, roughness from its map, and the bump- or
/// normal-mapped shading normal `n` (already facing the viewer `v`), kept off grazing angles.
fn tex_hit(sh: &crate::texture::TexShader<'_>, mut m: Mat, n: Vec3, p: Vec3, v: Vec3, t: &Tri, b: [f64; 3]) -> (Mat, Vec3) {
    let uvh = t.uv.map(|uv| {
        let (du, dv) = crate::texture::tri_uv_axes(t.p, uv);
        let at = |k: usize| f64::from(uv[0][k]) * b[0] + f64::from(uv[1][k]) * b[1] + f64::from(uv[2][k]) * b[2];
        crate::texture::UvHit { uv: [at(0), at(1)], du, dv }
    });
    let s = sh.shade(p, n, uvh.as_ref());
    if let Some(a) = s.albedo {
        m.albedo = mulv(m.albedo, a);
    }
    if let Some(r) = s.rough {
        m.rough = r.clamp(0.04, 1.0);
    }
    let nv = s.n.dot(v);
    let n = if nv < 0.05 { (s.n + v * (0.05 - nv)).normalized() } else { s.n };
    (m, n)
}

fn tonemap(c: Vec3) -> [u8; 3] {
    let f = |x: f64| {
        // ACES fitted curve, then sRGB
        let x = x * 0.8;
        let y = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
        let y = y.clamp(0.0, 1.0);
        let s = if y <= 0.003_130_8 {
            y * 12.92
        } else {
            1.055 * y.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0 + 0.5) as u8
    };
    [f(c.x), f(c.y), f(c.z)]
}

/// Render meshes (scene units, Z up) to an sRGB image buffer.
pub fn render_rgb(meshes: &[&PolyMesh], o: &StudioOpts) -> Result<Vec<u8>, String> {
    render_rgb_with(meshes, o, &ResolvedStage::default())
}

/// A scene light ready for sampling (see [`crate::stage::ResolvedLight`]).
struct UserLight {
    kind: LightKind,
    pos: Vec3,
    /// facing (area/spot), travel direction (sun)
    aim: Vec3,
    /// area: radiance W/(m²·sr); point/spot: intensity W/sr; sun: irradiance W/m² (times colour)
    e: Vec3,
    /// area half sizes along u/v (disc: radius in hw)
    hw: f64,
    hh: f64,
    disc: bool,
    u: Vec3,
    v: Vec3,
    /// model-unit area of an area light
    area: f64,
    /// point/spot soft radius
    radius: f64,
    /// spot: cos of the half angle and the soft edge width (radians); sun: cos of the half angle
    cos_half: f64,
    half: f64,
}

impl UserLight {
    fn new(l: &crate::stage::ResolvedLight, mpu: f64) -> Self {
        let col = l.color;
        let aim = l.aim.normalized();
        let u0 = aim.cross(Vec3::Z);
        let u = if u0.len() > 1e-6 { u0.normalized() } else { Vec3::X };
        let v = u.cross(aim).normalized();
        let disc = l.shape == AreaShape::Disc;
        let (hw, hh) = if disc {
            (l.size[0].abs() * 0.5, l.size[0].abs() * 0.5)
        } else {
            (l.size[0].abs() * 0.5, l.size[1].abs() * 0.5)
        };
        let area = if disc { std::f64::consts::PI * hw * hw } else { 4.0 * hw * hh }.max(1e-18);
        let half = (l.angle.to_radians() * 0.5).clamp(1e-6, std::f64::consts::FRAC_PI_2);
        let e = match l.kind {
            LightKind::Area => col * (l.power / (std::f64::consts::PI * area * mpu * mpu)),
            LightKind::Point | LightKind::Spot => col * (l.power / (4.0 * std::f64::consts::PI)),
            LightKind::Sun => col * l.power,
        };
        UserLight { kind: l.kind, pos: l.pos, aim, e, hw, hh, disc, u, v, area, radius: l.size[0].abs(), cos_half: half.cos(), half }
    }

    /// Distance along the ray (o, d) to the front of an area light, and its cosine there.
    fn hit(&self, o: Vec3, d: Vec3) -> Option<(f64, f64)> {
        if self.kind != LightKind::Area {
            return None;
        }
        let den = d.dot(self.aim);
        if den >= -1e-9 {
            return None;
        }
        let t = (self.pos - o).dot(self.aim) / den;
        if t <= 0.0 {
            return None;
        }
        let q = o + d * t - self.pos;
        let (x, y) = (q.dot(self.u), q.dot(self.v));
        let inside = if self.disc { x * x + y * y <= self.hw * self.hw } else { x.abs() <= self.hw && y.abs() <= self.hh };
        inside.then_some((t, -den))
    }
}

/// [`render_rgb`] with a scene's camera, lights and world. An empty stage renders exactly as
/// [`render_rgb`].
pub fn render_rgb_with(meshes: &[&PolyMesh], o: &StudioOpts, st: &ResolvedStage) -> Result<Vec<u8>, String> {
    // ---- triangles, materials, smooth normals (corners share a normal only across soft edges)
    let mut mats: Vec<Mat> = Vec::new();
    let mut tris: Vec<Tri> = Vec::new();
    let mut tex_maps: Vec<crate::texture::TexMaps> = Vec::new();
    for mesh in meshes {
        let m = mesh.triangulated();
        let base = mats.len();
        if m.materials.is_empty() {
            mats.push(Mat {
                albedo: Vec3::new(0.62, 0.64, 0.68),
                metal: 0.0,
                rough: 0.5,
                tex: None,
            });
        }
        for mt in &m.materials {
            let tex = mt.tex.as_ref().map(|t| {
                tex_maps.push((**t).clone());
                tex_maps.len() - 1
            });
            // a colour map carries the colour (its tint is applied when it is sampled)
            let white = mt.tex.as_ref().is_some_and(|t| t.color.is_some());
            mats.push(Mat {
                albedo: if white { Vec3::new(1.0, 1.0, 1.0) } else { Vec3::new(srgb2lin(mt.color[0]), srgb2lin(mt.color[1]), srgb2lin(mt.color[2])) },
                metal: f64::from(mt.metallic).clamp(0.0, 1.0),
                rough: f64::from(mt.roughness).clamp(0.04, 1.0),
                tex,
            });
        }
        let fnrm: Vec<Vec3> = m
            .faces
            .iter()
            .map(|f| (m.verts[f.verts[1]] - m.verts[f.verts[0]]).cross(m.verts[f.verts[2]] - m.verts[f.verts[0]]))
            .collect();
        let mut vf: Vec<Vec<usize>> = vec![Vec::new(); m.verts.len()];
        for (fi, f) in m.faces.iter().enumerate() {
            for &v in f.verts.iter() {
                vf[v].push(fi);
            }
        }
        let cos_soft = 40f64.to_radians().cos();
        for (fi, f) in m.faces.iter().enumerate() {
            let fnu = fnrm[fi].normalized();
            let mut ns = [Vec3::ZERO; 3];
            for (k, &v) in f.verts.iter().take(3).enumerate() {
                let mut acc = Vec3::ZERO;
                for &g in &vf[v] {
                    if fnrm[g].normalized().dot(fnu) > cos_soft {
                        acc += fnrm[g];
                    }
                }
                ns[k] = if acc.len_sq() > 0.0 { acc.normalized() } else { fnu };
            }
            let mid = if m.materials.is_empty() {
                base
            } else {
                base + (f.mat_id as usize).min(m.materials.len() - 1)
            };
            // vertex colours are display sRGB: to linear, then times the material colour (white
            // when the part has no material), like the GLB export and the plain renderer
            let c = (f.colors.len() == f.verts.len() && f.colors.len() >= 3).then(|| {
                let tint = if m.materials.is_empty() { Vec3::new(1.0, 1.0, 1.0) } else { mats[mid].albedo };
                let lin = |c: [f32; 4]| {
                    let ch = |x: f32| srgb2lin(if x.is_finite() { x.clamp(0.0, 1.0) } else { 1.0 });
                    mulv(tint, Vec3::new(ch(c[0]), ch(c[1]), ch(c[2])))
                };
                [lin(f.colors[0]), lin(f.colors[1]), lin(f.colors[2])]
            });
            let uv = (mats[mid].tex.is_some() && f.uvs.len() == f.verts.len() && f.uvs.len() >= 3).then(|| [f.uvs[0], f.uvs[1], f.uvs[2]]);
            tris.push(Tri {
                p: [m.verts[f.verts[0]], m.verts[f.verts[1]], m.verts[f.verts[2]]],
                n: ns,
                m: mid,
                c,
                uv,
            });
        }
    }
    if tris.is_empty() {
        return Err("studio: nothing to render".into());
    }
    let bvh = Bvh::build(&tris);
    // ---- camera
    let (mut lo, mut hi) = (Vec3::new(f64::MAX, f64::MAX, f64::MAX), Vec3::new(f64::MIN, f64::MIN, f64::MIN));
    for t in &tris {
        for p in t.p {
            lo = vmin(lo, p);
            hi = vmax(hi, p);
        }
    }
    // an animation frames the box every frame fits in (its 8 corners stand in for the vertices)
    let fit_corners: Option<Vec<Vec3>> = o.fit.map(|(a, b)| {
        (lo, hi) = (vmin(a, b), vmax(a, b));
        crate::anim::box_corners(lo, hi).to_vec()
    });
    let points = || -> Box<dyn Iterator<Item = Vec3> + '_> {
        match &fit_corners {
            Some(c) => Box::new(c.iter().copied()),
            None => Box::new(tris.iter().flat_map(|t| t.p)),
        }
    };
    let radius = (hi - lo).len() * 0.5;
    let aspect = o.width as f64 / o.height as f64;
    let scene_cam = st.camera.filter(|_| o.use_camera);
    // (eye, forward, right, up, tan(fov/2), orthographic half height, centre of the shot)
    let (eye, fwd, right, up, th, ortho, center) = if let Some(c) = scene_cam {
        let (f, r, u) = c.basis();
        (c.eye, f, r, u, (c.fov.to_radians() * 0.5).tan(), c.ortho.map(|h| h * 0.5), (lo + hi) * 0.5)
    } else {
        let center = (lo + hi) * 0.5;
        // side views look down more on flat parts (plaques, coasters) so the face stays readable
        let flat = (hi.z - lo.z) < 0.3 * (hi.x - lo.x).max(hi.y - lo.y);
        let el = if flat { 0.6 } else { 0.18 };
        let dir = match o.view.as_str() {
            "front" => Vec3::new(0.0, -1.0, el),
            "back" => Vec3::new(0.0, 1.0, el),
            "left" => Vec3::new(-1.0, 0.0, el),
            "right" => Vec3::new(1.0, 0.0, el),
            "top" => Vec3::new(0.0, -0.001, 1.0),
            _ => Vec3::new(0.95, -1.25, 0.95),
        }
        .normalized();
        let fov = 28f64.to_radians();
        let fwd = dir * -1.0;
        let up0 = if fwd.z.abs() > 0.99 {
            Vec3::new(0.0, 1.0, 0.0)
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        };
        let right = fwd.cross(up0).normalized();
        let up = right.cross(fwd);
        let th = (fov * 0.5).tan();
        // re-aim at the middle of the parts as seen from this side, then take the closest distance
        // at which every vertex stays inside the frame (8% margin)
        let (mut rx, mut ry) = ((f64::MAX, f64::MIN), (f64::MAX, f64::MIN));
        for p in points() {
            let q = p - center;
            let (x, y) = (q.dot(right), q.dot(up));
            rx = (rx.0.min(x), rx.1.max(x));
            ry = (ry.0.min(y), ry.1.max(y));
        }
        let center = center + right * ((rx.0 + rx.1) * 0.5) + up * ((ry.0 + ry.1) * 0.5);
        let mut dist = radius * 0.5;
        for p in points() {
            let q = p - center;
            let (x, y, z) = (q.dot(right).abs(), q.dot(up).abs(), q.dot(fwd));
            dist = dist.max(x / (th * aspect * 0.92) - z).max(y / (th * 0.92) - z);
        }
        (center + dir * dist, fwd, right, up, th, None, center)
    };
    let floor_z = lo.z;
    let size = (hi - lo).len();
    // ---- world and lights: the built-in studio unless the scene says otherwise
    let world = st.world.as_ref();
    let user = !st.lights.is_empty();
    let studio_bd = match world.map(|w| &w.kind) {
        Some(WorldKind::Studio(b)) => *b,
        _ => o.backdrop,
    };
    let dark = studio_bd == Backdrop::Dark;
    let studio_world = world.is_none_or(|w| matches!(w.kind, WorldKind::Studio(_)));
    let mut lights = Vec::new();
    if !user && studio_world {
        let key = Light {
            c: center + Vec3::new(-0.9, -0.7, 1.5) * (size * 1.4),
            n: Vec3::ZERO,
            r: size * 0.45,
            e: Vec3::new(5.5, 5.4, 5.1),
        };
        lights.push(Light {
            n: (center - key.c).normalized(),
            ..key
        });
        if dark {
            // rim light high behind the part (opposite the iso camera) so edges catch a cool highlight
            let c = center + Vec3::new(-0.35, 1.3, 1.2) * (size * 1.4);
            lights.push(Light {
                c,
                n: (center - c).normalized(),
                r: size * 0.35,
                e: Vec3::new(3.2, 3.4, 3.8),
            });
        }
    }
    let mpu = if st.mpu > 0.0 { st.mpu } else { 1.0 };
    let user_lights: Vec<UserLight> = st.lights.iter().map(|l| UserLight::new(l, mpu)).collect();
    let has_area = user_lights.iter().any(|l| l.kind == LightKind::Area);
    let lin3 = |c: [f64; 3]| Vec3::new(crate::stage::srgb_to_linear(c[0]), crate::stage::srgb_to_linear(c[1]), crate::stage::srgb_to_linear(c[2]));
    let strength = world.map_or(1.0, |w| w.strength.max(0.0));
    let world_col = world.and_then(|w| w.color).map(lin3);
    let studio_floor = if dark { Vec3::new(0.02, 0.02, 0.022) } else { Vec3::new(0.74, 0.74, 0.76) };
    let clamp_albedo = |c: Vec3| Vec3::new(c.x.clamp(0.02, 0.85), c.y.clamp(0.02, 0.85), c.z.clamp(0.02, 0.85));
    let floor_mat = Mat {
        albedo: match world.map(|w| &w.kind) {
            None | Some(WorldKind::Studio(_)) => studio_floor,
            Some(WorldKind::Color) => clamp_albedo(world_col.unwrap_or(Vec3::new(1.0, 1.0, 1.0))),
            Some(WorldKind::Sky) => Vec3::new(0.3, 0.28, 0.25),
            Some(WorldKind::Hdri(_)) => world_col.map_or(studio_floor, clamp_albedo),
        },
        metal: 0.0,
        rough: 0.9,
        tex: None,
    };
    let shaders: Vec<crate::texture::TexShader<'_>> = tex_maps.iter().map(crate::texture::TexShader::new).collect();
    // what camera rays see behind the part (and where the floor fades to); bounce rays see env()
    let studio_backdrop = if dark { Vec3::new(0.02, 0.0207, 0.0247) } else { Vec3::new(0.93, 0.93, 0.95) };
    let backdrop = match world.map(|w| &w.kind) {
        None | Some(WorldKind::Studio(_)) => studio_backdrop,
        Some(WorldKind::Color) => world_col.unwrap_or(Vec3::new(1.0, 1.0, 1.0)) * strength,
        Some(WorldKind::Hdri(_)) => world_col.unwrap_or(studio_backdrop),
        Some(WorldKind::Sky) => Vec3::ZERO,
    };
    let walls = if dark { 0.3 } else { 1.0 };
    // scene lights replace the softboxes; the bare walls stay as a dim fill
    let walls = if user && world.is_none() { walls * 0.5 } else { walls };
    let floor = o.floor && world.is_none_or(|w| w.backdrop);
    let (env_map, env_rot) = match world.map(|w| &w.kind) {
        Some(WorldKind::Hdri(m)) => (Some(&**m), world.map_or(0.0, |w| w.rotate.to_radians())),
        _ => (None, 0.0),
    };
    let show_map = env_map.is_some() && world.is_some_and(|w| !w.backdrop);
    // radiance seen along d by bounce rays (the HDRI is added with MIS instead)
    let env_at = |d: Vec3| -> Vec3 {
        match world.map(|w| &w.kind) {
            None => env(d, walls, !user),
            Some(WorldKind::Studio(_)) => env(d, walls, !user) * strength,
            Some(WorldKind::Color) => world_col.unwrap_or(Vec3::new(1.0, 1.0, 1.0)) * strength,
            Some(WorldKind::Sky) => crate::stage::sky_radiance(d) * strength,
            Some(WorldKind::Hdri(m)) => m.radiance(d, env_rot) * strength,
        }
    };
    // what a camera ray sees along d with nothing in the way
    let bg_at = |d: Vec3| -> Vec3 {
        match world.map(|w| &w.kind) {
            Some(WorldKind::Sky) => crate::stage::sky_radiance(d) * strength,
            Some(WorldKind::Hdri(m)) if show_map => m.radiance(d, env_rot) * strength,
            _ => backdrop,
        }
    };
    // ---- render rows in parallel
    let (w, h) = (o.width, o.height);
    // no threads on wasm32 (the browser/edge build renders on one core)
    let threads = if cfg!(target_family = "wasm") {
        1
    } else {
        std::thread::available_parallelism().map_or(4, std::num::NonZero::get).min(32)
    };
    // per pixel: HDR colour, first-hit normal and depth (guides for the denoiser)
    type Px = (Vec3, Vec3, f64, Vec3);
    let (tris, bvh, mats, lights, floor_mat, shaders) = (&tris, &bvh, &mats, &lights, &floor_mat, &shaders);
    let (user_lights, env_at, bg_at) = (&user_lights, &env_at, &bg_at);
    // a shadow ray from p toward a light at distance tmax (f64::MAX: the sun or the sky) is blocked
    // by the parts, or by the floor plane when the light is below it
    let blocked = move |p: Vec3, n: Vec3, l: Vec3, tmax: f64| -> bool {
        if floor && l.z < 0.0 && p.z > floor_z + size * 1e-6 && (tmax == f64::MAX || p.z + l.z * tmax < floor_z) {
            return true;
        }
        intersect(bvh, tris, p + n * (size * 1e-5), l, tmax, true).is_some()
    };
    // rows tid, tid + threads, ... of the image
    let render_rows = move |tid: usize, threads: usize| -> Vec<(usize, Vec<Px>)> {
        let mut out: Vec<(usize, Vec<Px>)> = Vec::new();
        for y in (tid..h).step_by(threads) {
            let mut rng = Rng(o.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((y as u64 + 1) * 0x2545_F491_4F6C_DD1D) | 1);
            let mut row = Vec::with_capacity(w);
            for x in 0..w {
                let mut acc = Vec3::ZERO;
                let (mut gn, mut gd, mut ga) = (Vec3::ZERO, 0.0f64, Vec3::ZERO);
                for si in 0..o.spp.max(1) {
                    let mut floor_fade = 0.0f64;
                    let acc0 = acc;
                    let px = (2.0 * (x as f64 + rng.f()) / w as f64 - 1.0) * th * aspect;
                    let py = (1.0 - 2.0 * (y as f64 + rng.f()) / h as f64) * th;
                    let (mut org, mut d) = match ortho {
                        // parallel rays: px, py are in units of the half height
                        Some(hh) => (eye + right * (px / th * hh) + up * (py / th * hh), fwd),
                        None => (eye, (fwd + right * px + up * py).normalized()),
                    };
                    let d0 = d;
                    let mut thr = Vec3::new(1.0, 1.0, 1.0);
                    // density of the bounce that made `d` (for MIS with lights and the HDRI)
                    let mut last_pdf = 0.0f64;
                    for depth in 0..=o.bounces {
                        let hit = intersect(bvh, tris, org, d, f64::MAX, false);
                        // floor plane
                        let tf = if floor && d.z < -1e-9 {
                            (floor_z - org.z) / d.z
                        } else {
                            f64::MAX
                        };
                        // area lights seen by bounce rays (camera rays do not see lights)
                        if depth > 0 && has_area {
                            let t_geo = match &hit {
                                Some(hh) if hh.t < tf => hh.t,
                                _ if tf > 0.0 => tf,
                                _ => f64::MAX,
                            };
                            for ul in user_lights.iter() {
                                if let Some((t, cos_l)) = ul.hit(org, d) {
                                    if t < t_geo {
                                        let p_l = t * t / (ul.area * cos_l);
                                        acc += mulv(thr, ul.e) * mis(last_pdf, p_l);
                                    }
                                }
                            }
                        }
                        let (p, n, m) = match hit {
                            Some(hh) if hh.t < tf => {
                                let t = &tris[hh.tri];
                                let w0 = 1.0 - hh.u - hh.v;
                                let mut n = (t.n[0] * w0 + t.n[1] * hh.u + t.n[2] * hh.v).normalized();
                                let gn = (t.p[1] - t.p[0]).cross(t.p[2] - t.p[0]).normalized();
                                if gn.dot(d) > 0.0 {
                                    n = -n;
                                }
                                let mut m = match t.c {
                                    // vertex colours: blend the corners' linear albedo at the hit
                                    Some(c) => Mat {
                                        albedo: c[0] * w0 + c[1] * hh.u + c[2] * hh.v,
                                        ..mats[t.m]
                                    },
                                    None => mats[t.m],
                                };
                                let hp = org + d * hh.t;
                                if let Some(ti) = m.tex {
                                    (m, n) = tex_hit(&shaders[ti], m, n, hp, -d, t, [w0, hh.u, hh.v]);
                                }
                                (hp, n, m)
                            }
                            _ if tf < f64::MAX && tf > 0.0 => {
                                let fp = org + d * tf;
                                if depth == 0 {
                                    // seamless sweep: the floor fades into the backdrop far from the model
                                    let r = ((fp.x - center.x).powi(2) + (fp.y - center.y).powi(2)).sqrt();
                                    let t = ((r - 1.5 * radius) / (3.0 * radius)).clamp(0.0, 1.0);
                                    floor_fade = t * t * (3.0 - 2.0 * t);
                                }
                                (fp, Vec3::new(0.0, 0.0, 1.0), *floor_mat)
                            }
                            _ => {
                                // camera rays see a soft backdrop; bounces see the studio
                                let e = if depth == 0 {
                                    bg_at(d)
                                } else if let Some(map) = env_map {
                                    env_at(d) * mis(last_pdf, map.pdf(d, env_rot))
                                } else {
                                    env_at(d)
                                };
                                acc += mulv(thr, e);
                                break;
                            }
                        };
                        let v = -d;
                        if depth == 0 && si == 0 {
                            gn = n;
                            gd = (p - eye).len();
                            ga = m.albedo;
                        }
                        // next-event estimation: one sample on each disk light (key, plus the dark studio's rim)
                        for key in lights.iter() {
                            let (t1, b1) = onb(key.n);
                            let (u1, u2) = (rng.f(), rng.f());
                            let rr = key.r * u1.sqrt();
                            let ang = std::f64::consts::TAU * u2;
                            let lp = key.c + t1 * (rr * ang.cos()) + b1 * (rr * ang.sin());
                            let ld = lp - p;
                            let dist2 = ld.len_sq();
                            let l = ld * (1.0 / dist2.sqrt());
                            let cos_l = (-l).dot(key.n);
                            if cos_l > 0.0 && n.dot(l) > 0.0 {
                                let po = p + n * (size * 1e-5);
                                if intersect(bvh, tris, po, l, dist2.sqrt() * 0.999, true).is_none() {
                                    let area = std::f64::consts::PI * key.r * key.r;
                                    let geo = cos_l * area / dist2;
                                    acc += mulv(thr, mulv(bsdf(&m, n, v, l), key.e)) * geo;
                                }
                            }
                        }
                        // ... and one on each scene light
                        for ul in user_lights.iter() {
                            let (u1, u2) = (rng.f(), rng.f());
                            match ul.kind {
                                LightKind::Area => {
                                    let (a, b) = if ul.disc {
                                        let (r, ang) = (ul.hw * u1.sqrt(), std::f64::consts::TAU * u2);
                                        (r * ang.cos(), r * ang.sin())
                                    } else {
                                        ((2.0 * u1 - 1.0) * ul.hw, (2.0 * u2 - 1.0) * ul.hh)
                                    };
                                    let ld = ul.pos + ul.u * a + ul.v * b - p;
                                    let dist2 = ld.len_sq();
                                    let l = ld * (1.0 / dist2.sqrt());
                                    let cos_l = (-l).dot(ul.aim);
                                    if cos_l > 0.0 && n.dot(l) > 0.0 && !blocked(p, n, l, dist2.sqrt() * 0.999) {
                                        let p_l = dist2 / (ul.area * cos_l);
                                        let wgt = mis(p_l, bsdf_pdf(&m, n, v, l));
                                        acc += mulv(thr, mulv(bsdf(&m, n, v, l), ul.e)) * (wgt / p_l);
                                    }
                                }
                                LightKind::Point | LightKind::Spot => {
                                    let to_p = (p - ul.pos).normalized();
                                    let (t1, b1) = onb(to_p);
                                    let (r, ang) = (ul.radius * u1.sqrt(), std::f64::consts::TAU * u2);
                                    let ld = ul.pos + t1 * (r * ang.cos()) + b1 * (r * ang.sin()) - p;
                                    let dist2 = ld.len_sq();
                                    if dist2 <= 1e-24 {
                                        continue;
                                    }
                                    let l = ld * (1.0 / dist2.sqrt());
                                    let mut k = 1.0;
                                    if ul.kind == LightKind::Spot {
                                        // full inside the cone, a soft edge over its outer 15%
                                        let theta = to_p.dot(ul.aim).clamp(-1.0, 1.0).acos();
                                        let t = ((ul.half - theta) / (0.15 * ul.half)).clamp(0.0, 1.0);
                                        k = t * t * (3.0 - 2.0 * t);
                                    }
                                    if k > 0.0 && n.dot(l) > 0.0 && !blocked(p, n, l, dist2.sqrt() * 0.999) {
                                        acc += mulv(thr, mulv(bsdf(&m, n, v, l), ul.e)) * (k / (dist2 * mpu * mpu));
                                    }
                                }
                                LightKind::Sun => {
                                    let s = -ul.aim;
                                    let (t1, b1) = onb(s);
                                    let ct = 1.0 - u1 * (1.0 - ul.cos_half);
                                    let st = (1.0 - ct * ct).max(0.0).sqrt();
                                    let ang = std::f64::consts::TAU * u2;
                                    let l = (t1 * (st * ang.cos()) + b1 * (st * ang.sin()) + s * ct).normalized();
                                    if n.dot(l) > 0.0 && !blocked(p, n, l, f64::MAX) {
                                        acc += mulv(thr, mulv(bsdf(&m, n, v, l), ul.e));
                                    }
                                }
                            }
                        }
                        // ... and one on the HDRI, by brightness
                        if let Some(map) = env_map {
                            if let Some((l, p_e)) = map.sample(rng.f(), rng.f(), env_rot) {
                                if p_e > 0.0 && n.dot(l) > 0.0 && !blocked(p, n, l, f64::MAX) {
                                    let wgt = mis(p_e, bsdf_pdf(&m, n, v, l));
                                    acc += mulv(thr, mulv(bsdf(&m, n, v, l), env_at(l))) * (wgt / p_e);
                                }
                            }
                        }
                        // continue the path
                        match sample_dir(&m, n, v, &mut rng) {
                            Some((l, wgt, pdf)) => {
                                thr = mulv(thr, wgt);
                                org = p + n * (size * 1e-5);
                                d = l;
                                last_pdf = pdf;
                            }
                            None => break,
                        }
                        if depth >= 2 {
                            let q = thr.x.max(thr.y).max(thr.z).min(0.95);
                            if rng.f() > q {
                                break;
                            }
                            thr = thr * (1.0 / q);
                        }
                    }
                    if floor_fade > 0.0 {
                        let sample = acc - acc0;
                        acc = acc0 + sample * (1.0 - floor_fade) + bg_at(d0) * floor_fade;
                    }
                }
                row.push((acc * (1.0 / o.spp.max(1) as f64), gn, gd, ga));
            }
            out.push((y, row));
        }
        out
    };
    let mut all: Vec<Option<Vec<Px>>> = vec![None; h];
    if threads <= 1 {
        for (y, r) in render_rows(0, 1) {
            all[y] = Some(r);
        }
    } else {
        std::thread::scope(|sc| {
            let handles: Vec<_> = (0..threads).map(|tid| sc.spawn(move || render_rows(tid, threads))).collect();
            for hd in handles {
                if let Ok(rows) = hd.join() {
                    for (y, r) in rows {
                        all[y] = Some(r);
                    }
                }
            }
        });
    }
    let rows: Vec<Vec<Px>> = all
        .into_iter()
        .map(|r| r.unwrap_or_else(|| vec![(Vec3::ZERO, Vec3::ZERO, 0.0, Vec3::ZERO); w]))
        .collect();
    let px: Vec<Px> = rows.into_iter().flatten().collect();
    let col = if o.spp < 256 {
        denoise(&px, w, h)
    } else {
        px.iter().map(|p| p.0).collect()
    };
    Ok(col.into_iter().flat_map(tonemap).collect())
}

/// Edge-aware a-trous filter (steps 1, 2, 4, 8) guided by first-hit normals, depth and colour: smooths
/// Monte-Carlo grain on surfaces without blurring across silhouettes, creases or into the floor.
fn denoise(px: &[(Vec3, Vec3, f64, Vec3)], w: usize, h: usize) -> Vec<Vec3> {
    let mut c: Vec<Vec3> = px.iter().map(|p| p.0).collect();
    let k = [1.0 / 16.0, 1.0 / 4.0, 3.0 / 8.0, 1.0 / 4.0, 1.0 / 16.0];
    let lum = |v: Vec3| 0.2126 * v.x + 0.7152 * v.y + 0.0722 * v.z;
    for (it, step) in [1i64, 2, 4, 8].into_iter().enumerate() {
        let sigma_c = 0.6 / (1 << it) as f64 + 0.05;
        let mut out = c.clone();
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let i = (y as usize) * w + x as usize;
                let (n0, d0, a0) = (px[i].1, px[i].2, px[i].3);
                let l0 = lum(c[i]);
                let (mut sum, mut wsum) = (Vec3::ZERO, 0.0);
                for (dy, ky) in k.iter().enumerate() {
                    for (dx, kx) in k.iter().enumerate() {
                        let (xx, yy) = (x + (dx as i64 - 2) * step, y + (dy as i64 - 2) * step);
                        if xx < 0 || yy < 0 || xx >= w as i64 || yy >= h as i64 {
                            continue;
                        }
                        let j = (yy as usize) * w + xx as usize;
                        let (n1, d1) = (px[j].1, px[j].2);
                        let wn = if n0.len_sq() == 0.0 || n1.len_sq() == 0.0 {
                            if n0.len_sq() == n1.len_sq() {
                                1.0
                            } else {
                                0.0
                            }
                        } else {
                            n0.dot(n1).max(0.0).powi(64)
                        };
                        let wd = if d0 > 0.0 {
                            (-((d0 - d1).abs() / (0.01 * d0 * step as f64 + 1e-9))).exp()
                        } else {
                            1.0
                        };
                        let wl = (-((lum(c[j]) - l0).abs() / (sigma_c * (l0 + 0.05)))).exp();
                        // different first-hit colour = different part (text on a plaque, inlays)
                        let da = px[j].3 - a0;
                        let wa = (-(da.x.abs() + da.y.abs() + da.z.abs()) / 0.06).exp();
                        let wgt = ky * kx * wn * wd * wl * wa;
                        sum += c[j] * wgt;
                        wsum += wgt;
                    }
                }
                if wsum > 0.0 {
                    out[i] = sum * (1.0 / wsum);
                }
            }
        }
        c = out;
    }
    c
}

pub fn render_png(meshes: &[&PolyMesh], o: &StudioOpts) -> Result<Vec<u8>, String> {
    render_png_with(meshes, o, &ResolvedStage::default())
}

/// [`render_png`] with a scene's camera, lights and world.
pub fn render_png_with(meshes: &[&PolyMesh], o: &StudioOpts, st: &ResolvedStage) -> Result<Vec<u8>, String> {
    let rgb = render_rgb_with(meshes, o, st)?;
    Ok(crate::render::encode_png_rgb_pub(o.width as u32, o.height as u32, &rgb))
}
