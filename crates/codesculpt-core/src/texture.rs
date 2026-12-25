//! Photo textures on materials: `mat("oak", map="oak.jpg", rough_map=, bump_map=, normal_map=,
//! maps="oak_*", bump=, tile=, project="box"|"uv")`.
//!
//! Maps are decoded once per file content (a process-wide cache keyed by a hash of the bytes, so
//! re-running a script for 48 animation frames decodes each picture once) and projected onto the
//! part without UVs: box projection in the part's own frame (it follows `move`/`rot`/`scale`, so
//! the picture stays on the part), blended across the three axes on curved surfaces. Parts with
//! UVs (`unwrap()`) can use `project="uv"`. The studio path tracer samples colour, roughness and
//! a bump/normal-perturbed shading normal per hit; the raster preview samples colour per pixel;
//! GLB export writes per-corner UVs and embeds the pictures as glTF textures.

use crate::image_io::{decode_image, Image, Samples};
use crate::math::{Aabb, Vec3};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// Largest picture a map may have (4096 x 4096).
pub const MAX_TEX_PIXELS: usize = 4096 * 4096;
/// Largest file a map may be read from.
pub const MAX_TEX_BYTES: usize = 128 << 20;
/// Height of white over black at `bump=1`, as a share of one image repeat.
const BUMP_DEPTH: f64 = 0.012;

/// What a map drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Color,
    Rough,
    Bump,
    Normal,
}

impl Role {
    pub fn arg(self) -> &'static str {
        match self {
            Role::Color => "map",
            Role::Rough => "rough_map",
            Role::Bump => "bump_map",
            Role::Normal => "normal_map",
        }
    }
}

/// How a map is laid onto the part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Projection {
    /// Box (triplanar) projection in the part's frame, blended where the surface turns.
    #[default]
    Box,
    /// The part's own UVs (`unwrap()`).
    Uv,
}

enum Texels {
    /// display sRGB (colour) or raw bytes (normal maps), 3 per texel
    Rgb8(Vec<u8>),
    /// linear 0..65535, one per texel
    Grey16(Vec<u16>),
}

/// A decoded map, ready to sample (bilinear, repeating).
pub struct Texture {
    pub w: usize,
    pub h: usize,
    texels: Texels,
    /// Mean value: linear RGB for colour maps, `[v, v, v]` for grey maps.
    pub mean: [f32; 3],
    /// The file had one channel, or R = G = B everywhere.
    pub grey_source: bool,
}

fn srgb_lut() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [0f32; 256];
        for (i, v) in t.iter_mut().enumerate() {
            *v = crate::export::srgb_to_linear(i as f32 / 255.0);
        }
        t
    })
}

impl Texture {
    /// Bilinear footprint at texture coords `(u, v)` (1 = one repeat, v up): the four texel
    /// indices and the weights of the right and lower texels.
    #[inline]
    fn taps(&self, u: f64, v: f64) -> ([usize; 4], f32, f32) {
        let x = u * self.w as f64 - 0.5;
        let y = (1.0 - v) * self.h as f64 - 0.5;
        let (fx, fy) = (x.floor(), y.floor());
        let (tx, ty) = ((x - fx) as f32, (y - fy) as f32);
        let wrap = |i: f64, n: usize| -> usize {
            let n = n as i64;
            let i = if i.is_finite() { (i as i64).rem_euclid(n) } else { 0 };
            i as usize
        };
        let (x0, y0) = (wrap(fx, self.w), wrap(fy, self.h));
        let x1 = if x0 + 1 == self.w { 0 } else { x0 + 1 };
        let y1 = if y0 + 1 == self.h { 0 } else { y0 + 1 };
        ([y0 * self.w + x0, y0 * self.w + x1, y1 * self.w + x0, y1 * self.w + x1], tx, ty)
    }

    #[inline]
    fn blend(c: [f32; 4], tx: f32, ty: f32) -> f32 {
        let top = c[0] + (c[1] - c[0]) * tx;
        let bot = c[2] + (c[3] - c[2]) * tx;
        top + (bot - top) * ty
    }

    /// Colour map in linear RGB.
    #[inline]
    pub fn rgb_linear(&self, u: f64, v: f64) -> [f32; 3] {
        let lut = srgb_lut();
        self.rgb_with(u, v, |b| lut[usize::from(b)])
    }

    /// Colour (display sRGB) or normal-map bytes, as 0..1.
    #[inline]
    pub fn rgb_raw(&self, u: f64, v: f64) -> [f32; 3] {
        self.rgb_with(u, v, |b| f32::from(b) * (1.0 / 255.0))
    }

    #[inline]
    fn rgb_with(&self, u: f64, v: f64, f: impl Fn(u8) -> f32) -> [f32; 3] {
        let (k, tx, ty) = self.taps(u, v);
        match &self.texels {
            Texels::Rgb8(p) => {
                let mut out = [0f32; 3];
                for (c, o) in out.iter_mut().enumerate() {
                    *o = Self::blend([f(p[3 * k[0] + c]), f(p[3 * k[1] + c]), f(p[3 * k[2] + c]), f(p[3 * k[3] + c])], tx, ty);
                }
                out
            }
            Texels::Grey16(p) => {
                let g = Self::blend(k.map(|i| f32::from(p[i]) * (1.0 / 65535.0)), tx, ty);
                [g; 3]
            }
        }
    }

    /// Grey map value 0..1 (luminance of a colour map).
    #[inline]
    pub fn grey(&self, u: f64, v: f64) -> f32 {
        match &self.texels {
            Texels::Grey16(p) => {
                let (k, tx, ty) = self.taps(u, v);
                Self::blend(k.map(|i| f32::from(p[i]) * (1.0 / 65535.0)), tx, ty)
            }
            Texels::Rgb8(_) => {
                let c = self.rgb_raw(u, v);
                0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
            }
        }
    }

    /// Height slope `(dh/du, dh/dv)` per image repeat (central differences one texel apart).
    #[inline]
    pub fn slope(&self, u: f64, v: f64) -> (f64, f64) {
        let (du, dv) = (1.0 / self.w as f64, 1.0 / self.h as f64);
        let gx = f64::from(self.grey(u + du, v) - self.grey(u - du, v)) / (2.0 * du);
        let gy = f64::from(self.grey(u, v + dv) - self.grey(u, v - dv)) / (2.0 * dv);
        (gx, gy)
    }

    /// The texels as packed RGB bytes (grey expands), for re-encoding.
    fn rgb_bytes(&self, f: impl Fn(u8, u8, u8) -> [u8; 3]) -> Vec<u8> {
        match &self.texels {
            Texels::Rgb8(p) => p.chunks_exact(3).flat_map(|c| f(c[0], c[1], c[2])).collect(),
            Texels::Grey16(p) => p.iter().flat_map(|&g| {
                let b = (g >> 8) as u8;
                f(b, b, b)
            }).collect(),
        }
    }

    fn bytes(&self) -> usize {
        match &self.texels {
            Texels::Rgb8(p) => p.len(),
            Texels::Grey16(p) => p.len() * 2,
        }
    }

    fn from_image(img: Image, role: Role, dx: bool) -> Result<Texture, String> {
        let n = img.w * img.h;
        let stride = (n / 4096).max(1); // means from ~4k samples
        match role {
            Role::Color | Role::Normal => {
                if role == Role::Normal && img.chans == 1 {
                    return Err("a normal map needs colour (RGB) pixels; for a grey height picture use bump_map=".into());
                }
                let mut p = match img.px {
                    // 8-bit RGB (every JPEG photo): the bytes as they are
                    Samples::U8(v) if img.chans == 3 => v,
                    Samples::U8(v) => v.iter().flat_map(|&g| [g, g, g]).collect(),
                    Samples::U16(v) if img.chans == 3 => v.iter().map(|&x| (x >> 8) as u8).collect(),
                    Samples::U16(v) => v.iter().flat_map(|&g| [(g >> 8) as u8; 3]).collect(),
                };
                if role == Role::Normal && dx {
                    for t in p.chunks_exact_mut(3) {
                        t[1] = 255 - t[1];
                    }
                }
                let lut = srgb_lut();
                let (mut sum, mut cnt) = ([0f64; 3], 0usize);
                let mut grey = true;
                for i in (0..n).step_by(stride) {
                    let t = &p[3 * i..3 * i + 3];
                    grey &= t[0] == t[1] && t[1] == t[2];
                    for c in 0..3 {
                        sum[c] += f64::from(if role == Role::Color { lut[usize::from(t[c])] } else { f32::from(t[c]) / 255.0 });
                    }
                    cnt += 1;
                }
                let mean = sum.map(|s| (s / cnt.max(1) as f64) as f32);
                Ok(Texture { w: img.w, h: img.h, texels: Texels::Rgb8(p), mean, grey_source: img.chans == 1 || grey })
            }
            Role::Rough | Role::Bump => {
                let mut grey = img.chans == 1;
                let p: Vec<u16> = if img.chans == 1 {
                    match img.px {
                        Samples::U8(v) => v.iter().map(|&g| u16::from(g) * 257).collect(),
                        Samples::U16(v) => v,
                    }
                } else {
                    let mut all_equal = true;
                    let mut p = Vec::with_capacity(n);
                    for i in 0..n {
                        let (r, g, b) = (img.get16(3 * i), img.get16(3 * i + 1), img.get16(3 * i + 2));
                        all_equal &= r == g && g == b;
                        // integer Rec. 709 luma weights (sum 65536)
                        p.push(((13933 * u32::from(r) + 46871 * u32::from(g) + 4732 * u32::from(b) + 32768) >> 16) as u16);
                    }
                    grey = all_equal;
                    p
                };
                let (mut sum, mut cnt) = (0f64, 0usize);
                for i in (0..n).step_by(stride) {
                    sum += f64::from(p[i]) / 65535.0;
                    cnt += 1;
                }
                let m = (sum / cnt.max(1) as f64) as f32;
                Ok(Texture { w: img.w, h: img.h, texels: Texels::Grey16(p), mean: [m; 3], grey_source: grey })
            }
        }
    }

    /// Height from a colour map's luminance (display values: brighter = higher).
    fn bump_from_color(c: &Texture) -> Texture {
        let p: Vec<u16> = match &c.texels {
            Texels::Rgb8(p) => p
                .chunks_exact(3)
                .map(|t| ((0.2126 * f64::from(t[0]) + 0.7152 * f64::from(t[1]) + 0.0722 * f64::from(t[2])) * 257.0).round() as u16)
                .collect(),
            Texels::Grey16(p) => p.clone(),
        };
        let m = p.iter().step_by((p.len() / 4096).max(1)).map(|&v| f64::from(v) / 65535.0).sum::<f64>()
            / p.len().div_ceil((p.len() / 4096).max(1)).max(1) as f64;
        Texture { w: c.w, h: c.h, texels: Texels::Grey16(p), mean: [m as f32; 3], grey_source: true }
    }
}

/// One loaded map: the sampled texture plus the file it came from (for GLB embedding).
pub struct MapData {
    pub tex: Texture,
    /// Hash of the file bytes (the cache key).
    pub hash: u64,
    /// The file as read.
    pub bytes: Arc<[u8]>,
    /// `image/jpeg` or `image/png`.
    pub mime: &'static str,
    /// The stored pixels are upright (no EXIF turn), so the file can be embedded as it is.
    pub upright: bool,
    /// A DirectX-style normal map (green flipped when loaded).
    pub dx: bool,
    /// A bump map made from the colour map's luminance.
    pub derived: bool,
}

impl std::fmt::Debug for MapData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MapData({}x{} {} {:016x})", self.tex.w, self.tex.h, self.mime, self.hash)
    }
}

/// A map on a material: the path as written plus the shared decoded data.
#[derive(Clone, Debug)]
pub struct MapRef {
    pub path: String,
    pub data: Arc<MapData>,
}

impl PartialEq for MapRef {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.data, &o.data)
            || (self.data.hash == o.data.hash && self.data.dx == o.data.dx && self.data.derived == o.data.derived)
    }
}

// ---------------------------------------------------------------- cache

/// A fast 64-bit hash of a file's bytes (8 bytes per step).
pub fn content_hash(b: &[u8]) -> u64 {
    let mut h = 0x9E37_79B9_7F4A_7C15u64 ^ (b.len() as u64).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    let mut it = b.chunks_exact(8);
    for c in &mut it {
        let w = u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
        h = (h ^ w).wrapping_mul(0xC4CE_B9FE_1A85_EC53).rotate_left(29);
    }
    for (i, &x) in it.remainder().iter().enumerate() {
        h ^= u64::from(x) << (8 * i);
    }
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    h
}

type CacheKey = (u64, usize, Role, bool, bool);

struct Cache {
    map: HashMap<CacheKey, (Arc<MapData>, u64)>,
    tick: u64,
    hits: u64,
}

/// Keep at most this many decoded texel bytes cached (maps still on a material stay alive anyway).
const CACHE_BYTES: usize = 768 << 20;

fn cache() -> &'static Mutex<Cache> {
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(Cache { map: HashMap::new(), tick: 0, hits: 0 }))
}

fn cache_get(key: &CacheKey) -> Option<Arc<MapData>> {
    let mut c = cache().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    c.tick += 1;
    let tick = c.tick;
    let found = c.map.get_mut(key).map(|e| {
        e.1 = tick;
        Arc::clone(&e.0)
    });
    if found.is_some() {
        c.hits += 1;
    }
    found
}

/// Cache `d` and return the map to use: when another thread decoded the same content first, its
/// entry wins, so every load of one content shares one decoded map.
fn cache_put(key: CacheKey, d: Arc<MapData>) -> Arc<MapData> {
    let mut c = cache().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    c.tick += 1;
    let tick = c.tick;
    if let Some(e) = c.map.get_mut(&key) {
        e.1 = tick;
        return Arc::clone(&e.0);
    }
    c.map.insert(key, (Arc::clone(&d), tick));
    loop {
        let total: usize = c.map.values().map(|e| e.0.tex.bytes() + e.0.bytes.len()).sum();
        if total <= CACHE_BYTES || c.map.len() <= 1 {
            break;
        }
        let Some(oldest) = c.map.iter().min_by_key(|e| e.1 .1).map(|e| *e.0) else { break };
        c.map.remove(&oldest);
    }
    d
}

/// How many map loads the cache has answered without decoding (for tests and benchmarks).
pub fn cache_hits() -> u64 {
    cache().lock().map(|c| c.hits).unwrap_or(0)
}

/// A copy of `mesh` without photo maps (materials keep the maps' mean colour and roughness),
/// or `None` when no material has maps.
pub fn without_textures(mesh: &crate::mesh::PolyMesh) -> Option<crate::mesh::PolyMesh> {
    if mesh.materials.iter().all(|m| m.tex.is_none()) {
        return None;
    }
    let mut plain = mesh.clone();
    for m in &mut plain.materials {
        m.tex = None;
    }
    Some(plain)
}

/// Decode (or fetch from the cache) one map. `path` is only used in messages.
pub fn load_map(path: &str, bytes: Vec<u8>, role: Role) -> Result<MapRef, String> {
    if bytes.len() > MAX_TEX_BYTES {
        return Err(format!(
            "{}=\"{path}\" is {:.0} MB; the limit is {} MB: use a smaller (2K) version",
            role.arg(),
            bytes.len() as f64 / 1e6,
            MAX_TEX_BYTES >> 20
        ));
    }
    let dx = role == Role::Normal && is_dx_name(path);
    let hash = content_hash(&bytes);
    let key = (hash, bytes.len(), role, dx, false);
    if let Some(d) = cache_get(&key) {
        return Ok(MapRef { path: path.to_string(), data: d });
    }
    let img = decode_image(&bytes, MAX_TEX_PIXELS).map_err(|e| format!("{}=\"{path}\": {e}", role.arg()))?;
    let upright = img.orientation <= 1;
    let tex = Texture::from_image(img, role, dx).map_err(|e| format!("{}=\"{path}\": {e}", role.arg()))?;
    let mime = if bytes.starts_with(&[0xff, 0xd8]) { "image/jpeg" } else { "image/png" };
    let d = cache_put(key, Arc::new(MapData { tex, hash, bytes: Arc::from(bytes), mime, upright, dx, derived: false }));
    Ok(MapRef { path: path.to_string(), data: d })
}

/// A bump map from a colour map's luminance (cached alongside it).
fn derived_bump(color: &MapRef) -> MapRef {
    let c = &color.data;
    let key = (c.hash, c.bytes.len(), Role::Bump, false, true);
    if let Some(d) = cache_get(&key) {
        return MapRef { path: color.path.clone(), data: d };
    }
    let d = cache_put(key, Arc::new(MapData {
        tex: Texture::bump_from_color(&c.tex),
        hash: c.hash,
        bytes: Arc::clone(&c.bytes),
        mime: c.mime,
        upright: c.upright,
        dx: false,
        derived: true,
    }));
    MapRef { path: color.path.clone(), data: d }
}

/// `_nor_dx`, `NormalDX`, `normal-dx`: a DirectX-convention normal map (green points down).
fn is_dx_name(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
    tokens(&name).iter().any(|t| t == "dx" || t == "normaldx" || t == "nordx" || t == "directx")
}

fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).map(str::to_ascii_lowercase).collect()
}

// ---------------------------------------------------------------- material maps

/// The photo maps of one material and how they sit on the part.
#[derive(Clone, Debug, PartialEq)]
pub struct TexMaps {
    pub color: Option<MapRef>,
    pub rough: Option<MapRef>,
    pub bump: Option<MapRef>,
    pub normal: Option<MapRef>,
    /// Bump strength (0 = no bump; 1 = moderate).
    pub bump_strength: f32,
    /// One image repeat: model units for box projection, UV units for `project="uv"`.
    pub tile: f64,
    pub project: Projection,
    /// Display sRGB colour multiplied into the colour map (glTF `baseColorFactor`).
    pub tint: [f32; 3],
    /// Multiplier for the roughness map (glTF `roughnessFactor`).
    pub rough_factor: f32,
    /// World -> texture space, 3 rows of `[a, b, c, d]`. Moving, turning or scaling the part
    /// updates it so the picture stays where it was put.
    pub frame: [[f64; 4]; 3],
}

fn inv3(m: &[[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if !det.is_finite() || det.abs() < 1e-300 {
        return None;
    }
    let d = 1.0 / det;
    Some([
        [(m[1][1] * m[2][2] - m[1][2] * m[2][1]) * d, (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * d, (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * d],
        [(m[1][2] * m[2][0] - m[1][0] * m[2][2]) * d, (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * d, (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * d],
        [(m[1][0] * m[2][1] - m[1][1] * m[2][0]) * d, (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * d, (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * d],
    ])
}

fn mul3(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut r = [[0.0; 3]; 3];
    for (i, row) in r.iter_mut().enumerate() {
        for (j, x) in row.iter_mut().enumerate() {
            *x = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    r
}

fn transpose(m: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    [[m[0][0], m[1][0], m[2][0]], [m[0][1], m[1][1], m[2][1]], [m[0][2], m[1][2], m[2][2]]]
}

impl TexMaps {
    fn lin(&self) -> [[f64; 3]; 3] {
        let f = &self.frame;
        [[f[0][0], f[0][1], f[0][2]], [f[1][0], f[1][1], f[1][2]], [f[2][0], f[2][1], f[2][2]]]
    }

    /// The part's points moved by `p' = l p + t`: keep the picture on the part.
    pub fn follow(&mut self, l: &[[f64; 3]; 3], t: Vec3) {
        let Some(li) = inv3(l) else { return };
        let a = mul3(&self.lin(), &li);
        let at = t.mul_mat3(&a);
        for (r, row) in a.iter().enumerate() {
            self.frame[r] = [row[0], row[1], row[2], self.frame[r][3] - [at.x, at.y, at.z][r]];
        }
    }

    /// A position in texture space.
    #[inline]
    pub fn to_tex(&self, p: Vec3) -> Vec3 {
        let f = &self.frame;
        Vec3::new(
            f[0][0] * p.x + f[0][1] * p.y + f[0][2] * p.z + f[0][3],
            f[1][0] * p.x + f[1][1] * p.y + f[1][2] * p.z + f[1][3],
            f[2][0] * p.x + f[2][1] * p.y + f[2][2] * p.z + f[2][3],
        )
    }

    /// Mean display colour (sRGB) of the colour map times the tint: the part's plain colour for
    /// outputs without textures (3MF, viewer, slicer slots).
    pub fn mean_srgb(&self) -> Option<[f32; 3]> {
        let c = self.color.as_ref()?;
        let m = c.data.tex.mean;
        Some([0, 1, 2].map(|k| (crate::export::linear_to_srgb(m[k]) * self.tint[k]).clamp(0.0, 1.0)))
    }

    /// Mean roughness (map times factor).
    pub fn mean_rough(&self) -> Option<f32> {
        self.rough.as_ref().map(|r| (r.data.tex.mean[0] * self.rough_factor).clamp(0.0, 1.0))
    }

    /// Feed everything that changes the look into a hash (part deduplication).
    pub fn hash_into(&self, mut mix: impl FnMut(u64)) {
        for m in [&self.color, &self.rough, &self.bump, &self.normal] {
            mix(m.as_ref().map_or(0, |m| m.data.hash ^ u64::from(m.data.dx) << 1 ^ u64::from(m.data.derived)));
        }
        mix(u64::from(self.bump_strength.to_bits()));
        mix(self.tile.to_bits());
        mix(self.project as u64);
        for c in self.tint {
            mix(u64::from(c.to_bits()));
        }
        mix(u64::from(self.rough_factor.to_bits()));
        for row in &self.frame {
            for x in row {
                mix(x.to_bits());
            }
        }
    }

    /// Texture coordinates (v up, one repeat = 1) of a face corner for GLB export: box projection
    /// on the face's main axis, or the face's own UVs for `project="uv"`.
    pub fn corner_uv(&self, p: Vec3, face_n: Vec3, uv: Option<[f32; 2]>) -> [f32; 2] {
        let inv = 1.0 / self.tile.max(1e-12);
        if self.project == Projection::Uv {
            let u = uv.unwrap_or([0.0, 0.0]);
            return [(f64::from(u[0]) * inv) as f32, (f64::from(u[1]) * inv) as f32];
        }
        let nt = normal_to_tex(&self.lin(), face_n);
        let (axis, s) = main_axis(nt);
        let uv = box_uv(self.to_tex(p), axis, s);
        [(uv[0] * inv) as f32, (uv[1] * inv) as f32]
    }
}

/// A world normal in texture space (inverse transpose of the frame), normalised.
fn normal_to_tex(a: &[[f64; 3]; 3], n: Vec3) -> Vec3 {
    match inv3(a) {
        Some(ai) => n.mul_mat3(&transpose(&ai)).normalized(),
        None => n,
    }
}

#[inline]
fn comp(v: Vec3, k: usize) -> f64 {
    match k {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

/// The axis a normal points along most, and its sign.
#[inline]
fn main_axis(n: Vec3) -> (usize, f64) {
    let a = [n.x.abs(), n.y.abs(), n.z.abs()];
    let k = if a[0] >= a[1] && a[0] >= a[2] {
        0
    } else if a[1] >= a[2] {
        1
    } else {
        2
    };
    (k, if comp(n, k) < 0.0 { -1.0 } else { 1.0 })
}

/// Box projection: image coordinates (u right, v up as seen from outside) of texture-space point
/// `q` on the face of `axis` with sign `s`.
#[inline]
fn box_uv(q: Vec3, axis: usize, s: f64) -> [f64; 2] {
    match axis {
        0 => [s * q.y, q.z],
        1 => [-s * q.x, q.z],
        _ => [s * q.x, q.y],
    }
}

/// Texture-space directions of +u and +v for [`box_uv`].
#[inline]
fn box_tangents(axis: usize, s: f64) -> (Vec3, Vec3) {
    match axis {
        0 => (Vec3::new(0.0, s, 0.0), Vec3::Z),
        1 => (Vec3::new(-s, 0.0, 0.0), Vec3::Z),
        _ => (Vec3::new(s, 0.0, 0.0), Vec3::Y),
    }
}

/// Blend weights of the three box projections: 1 on flat faces, a short blend where the
/// surface turns between two axes.
#[inline]
fn box_weights(n: Vec3) -> [f64; 3] {
    let w = [n.x.abs(), n.y.abs(), n.z.abs()].map(|a| (a - 0.5).max(0.0).powi(3));
    let s = w[0] + w[1] + w[2];
    if s > 0.0 {
        w.map(|x| x / s)
    } else {
        [1.0 / 3.0; 3]
    }
}

/// A `project="uv"` hit: texture coords and the world directions of +u and +v there.
#[derive(Clone, Copy, Debug)]
pub struct UvHit {
    pub uv: [f64; 2],
    pub du: Vec3,
    pub dv: Vec3,
}

/// World directions of +u and +v on a triangle with corner UVs (zero when the UVs are degenerate).
pub fn tri_uv_axes(p: [Vec3; 3], uv: [[f32; 2]; 3]) -> (Vec3, Vec3) {
    let (e1, e2) = (p[1] - p[0], p[2] - p[0]);
    let (a1, b1) = (f64::from(uv[1][0] - uv[0][0]), f64::from(uv[1][1] - uv[0][1]));
    let (a2, b2) = (f64::from(uv[2][0] - uv[0][0]), f64::from(uv[2][1] - uv[0][1]));
    let det = a1 * b2 - a2 * b1;
    if det.abs() < 1e-20 {
        return (Vec3::ZERO, Vec3::ZERO);
    }
    let r = 1.0 / det;
    ((e1 * b2 - e2 * b1) * r, (e2 * a1 - e1 * a2) * r)
}

/// What a texture gives one surface point.
#[derive(Clone, Copy, Debug)]
pub struct Shade {
    /// Linear albedo (colour map times tint), if there is a colour map.
    pub albedo: Option<Vec3>,
    /// Roughness (map times factor), if there is a roughness map.
    pub rough: Option<f64>,
    /// Shading normal after bump / normal maps.
    pub n: Vec3,
}

/// A material's maps prepared for rendering.
pub struct TexShader<'a> {
    maps: &'a TexMaps,
    /// world -> texture linear part, its inverse (texture -> world directions) and the normal matrix
    ainv: [[f64; 3]; 3],
    nmat: [[f64; 3]; 3],
    inv_tile: f64,
    tint: [f32; 3],
    bump_k: f64,
}

impl<'a> TexShader<'a> {
    pub fn new(maps: &'a TexMaps) -> Self {
        let a = maps.lin();
        let ainv = inv3(&a).unwrap_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        TexShader {
            maps,
            ainv,
            nmat: transpose(&ainv),
            inv_tile: 1.0 / maps.tile.max(1e-12),
            tint: maps.tint.map(crate::export::srgb_to_linear),
            bump_k: if maps.bump.is_some() { f64::from(maps.bump_strength) * BUMP_DEPTH } else { 0.0 },
        }
    }

    /// Shade one surface point: world position `p`, outward unit shading normal `n`, and the
    /// UV hit for `project="uv"` parts.
    pub fn shade(&self, p: Vec3, n: Vec3, uvh: Option<&UvHit>) -> Shade {
        let m = self.maps;
        let mut col = [0f32; 3];
        let mut rough = 0f32;
        let mut nsum = Vec3::ZERO;
        let perturb = m.normal.is_some() || self.bump_k > 0.0;
        let mut sample = |w: f64, uv: [f64; 2], du: Vec3, dv: Vec3| {
            let (u, v) = (uv[0] * self.inv_tile, uv[1] * self.inv_tile);
            if let Some(c) = &m.color {
                let s = c.data.tex.rgb_linear(u, v);
                for k in 0..3 {
                    col[k] += w as f32 * s[k];
                }
            }
            if let Some(r) = &m.rough {
                rough += w as f32 * r.data.tex.grey(u, v);
            }
            if perturb {
                // tangent frame: +u and +v made perpendicular to n
                let t = (du - n * n.dot(du)).normalized();
                let b0 = dv - n * n.dot(dv) - t * t.dot(dv);
                let b = if b0.len_sq() > 1e-24 { b0.normalized() } else { n.cross(t) };
                let mut tn = match &m.normal {
                    Some(nm) => {
                        let c = nm.data.tex.rgb_raw(u, v);
                        Vec3::new(f64::from(c[0]) * 2.0 - 1.0, f64::from(c[1]) * 2.0 - 1.0, (f64::from(c[2]) * 2.0 - 1.0).max(0.05))
                    }
                    None => Vec3::Z,
                };
                if let (Some(bm), true) = (&m.bump, self.bump_k > 0.0) {
                    let (gx, gy) = bm.data.tex.slope(u, v);
                    tn = Vec3::new(tn.x - self.bump_k * gx * tn.z, tn.y - self.bump_k * gy * tn.z, tn.z);
                }
                let nn = (t * tn.x + b * tn.y + n * tn.z).normalized();
                nsum += if nn.is_finite() { nn * w } else { n * w };
            }
        };
        match uvh {
            Some(h) if m.project == Projection::Uv => sample(1.0, h.uv, h.du, h.dv),
            _ => {
                let q = m.to_tex(p);
                let nt = n.mul_mat3(&self.nmat).normalized();
                let ws = box_weights(nt);
                for (axis, &w) in ws.iter().enumerate() {
                    if w < 1e-3 {
                        continue;
                    }
                    let s = if comp(nt, axis) < 0.0 { -1.0 } else { 1.0 };
                    let (tu, tv) = box_tangents(axis, s);
                    sample(w, box_uv(q, axis, s), tu.mul_mat3(&self.ainv), tv.mul_mat3(&self.ainv));
                }
            }
        }
        let n_out = if perturb && nsum.len_sq() > 1e-24 { nsum.normalized() } else { n };
        Shade {
            albedo: m.color.as_ref().map(|_| Vec3::new(f64::from(col[0] * self.tint[0]), f64::from(col[1] * self.tint[1]), f64::from(col[2] * self.tint[2]))),
            rough: m.rough.as_ref().map(|_| f64::from(rough * m.rough_factor)),
            n: n_out,
        }
    }

    /// Display-sRGB colour (0..1) for the raster preview: one projection (the face's main axis),
    /// times the tint. `None` without a colour map.
    pub fn preview_rgb(&self, p: Vec3, face_n: Vec3, uv: Option<[f64; 2]>) -> Option<[f32; 3]> {
        let c = self.maps.color.as_ref()?;
        let uv = match uv {
            Some(uv) if self.maps.project == Projection::Uv => uv,
            _ => {
                let nt = face_n.mul_mat3(&self.nmat).normalized();
                let (axis, s) = main_axis(nt);
                box_uv(self.maps.to_tex(p), axis, s)
            }
        };
        let s = c.data.tex.rgb_raw(uv[0] * self.inv_tile, uv[1] * self.inv_tile);
        Some([0, 1, 2].map(|k| s[k] * self.maps.tint[k]))
    }
}

// ---------------------------------------------------------------- mat() arguments

/// Photo-map arguments of one `mat()` call, as written.
#[derive(Clone, Debug, Default)]
pub struct TexArgs {
    pub map: Option<String>,
    pub rough_map: Option<String>,
    pub bump_map: Option<String>,
    pub normal_map: Option<String>,
    /// One pattern for a whole downloaded set: `"oak"`, `"tex/oak_*"`, `"Wood049_1K-JPG"`.
    pub maps: Option<String>,
    pub bump: Option<f64>,
    pub tile: Option<f64>,
    pub project: Option<String>,
    /// `color=` given: tints the colour map.
    pub tint: Option<[f32; 3]>,
    /// `roughness=` given: multiplies the roughness map.
    pub roughness: Option<f32>,
}

impl TexArgs {
    pub fn any(&self) -> bool {
        self.map.is_some() || self.rough_map.is_some() || self.bump_map.is_some() || self.normal_map.is_some() || self.maps.is_some()
    }
}

/// Image files the engine reads (by extension).
const IMAGE_EXT: [&str; 3] = ["jpg", "jpeg", "png"];
/// Picture formats in texture sets that are listed as skipped.
const OTHER_EXT: [&str; 7] = ["exr", "tif", "tiff", "webp", "hdr", "tga", "bmp"];

/// Files of a texture set, by role.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoundSet {
    pub color: Option<String>,
    pub rough: Option<String>,
    pub bump: Option<String>,
    pub normal: Option<String>,
    /// Matching files not used (other maps such as AO or metalness, unsupported formats, duplicates).
    pub skipped: Vec<String>,
}

/// The directory part of a pattern (through the last `/` or `\`), and the file part.
pub fn split_pattern(pattern: &str) -> (&str, &str) {
    match pattern.rfind(['/', '\\']) {
        Some(i) => (&pattern[..=i], &pattern[i + 1..]),
        None => ("", pattern),
    }
}

fn ext_of(name: &str) -> Option<String> {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())
}

/// Sort a texture set's files into roles. `pattern` is `maps=` as written (`"oak"`, `"oak_*"`,
/// `"tex/oak_*.jpg"`); `names` are the file names in the pattern's directory.
pub fn find_set(pattern: &str, names: &[String]) -> Result<FoundSet, String> {
    let (dir, file) = split_pattern(pattern);
    let (pre, suf) = match file.split_once('*') {
        Some((a, b)) => (a.to_ascii_lowercase(), b.to_ascii_lowercase()),
        None => (file.to_ascii_lowercase(), String::new()),
    };
    let starred = file.contains('*');
    let mut cands: Vec<(String, String, bool)> = Vec::new(); // (name, middle, readable)
    let mut sorted: Vec<&String> = names.iter().collect();
    sorted.sort();
    for name in sorted {
        let low = name.to_ascii_lowercase();
        let Some(ext) = ext_of(&low) else { continue };
        let readable = IMAGE_EXT.contains(&ext.as_str());
        if !readable && !OTHER_EXT.contains(&ext.as_str()) {
            continue;
        }
        let stem = if suf.contains('.') { low.as_str() } else { &low[..low.len() - ext.len() - 1] };
        if !stem.starts_with(&pre) || !stem.ends_with(&suf) || stem.len() < pre.len() + suf.len() {
            continue;
        }
        let mid = &stem[pre.len()..stem.len() - suf.len()];
        // "oak" matches oak.jpg and oak_rough.jpg, not oaktree.jpg
        if !starred && !pre.is_empty() && !pre.ends_with(|c: char| !c.is_ascii_alphanumeric()) && mid.starts_with(|c: char| c.is_ascii_alphanumeric()) {
            continue;
        }
        cands.push((name.clone(), mid.to_string(), readable));
    }
    if cands.is_empty() {
        let shown: Vec<&str> = names
            .iter()
            .filter(|n| ext_of(n).is_some_and(|e| IMAGE_EXT.contains(&e.as_str())))
            .map(String::as_str)
            .take(8)
            .collect();
        let where_ = if dir.is_empty() { "the current folder".to_string() } else { format!("'{dir}'") };
        let star = if starred { String::new() } else { "_*".into() };
        return Err(if shown.is_empty() {
            format!("maps=\"{pattern}\": no JPEG/PNG files named {file}{star} in {where_}")
        } else {
            format!("maps=\"{pattern}\": no files named {file}{star} in {where_} (found: {})", shown.join(", "))
        });
    }
    let mut set = FoundSet::default();
    let mut unknown: Vec<String> = Vec::new();
    let mut dx_normal: Option<String> = None;
    for (name, mid, readable) in cands {
        if !readable {
            set.skipped.push(format!("{name} (format)"));
            continue;
        }
        let toks = tokens(&mid);
        let has = |list: &[&str]| toks.iter().any(|t| list.contains(&t.as_str()));
        let slot = if has(&["normal", "nor", "nrm", "norm", "nml", "normalgl", "normaldx", "normals"]) {
            if has(&["dx", "normaldx", "directx"]) {
                if dx_normal.is_none() {
                    dx_normal = Some(name);
                } else {
                    set.skipped.push(name);
                }
                continue;
            }
            &mut set.normal
        } else if has(&["rough", "roughness", "rgh"]) {
            &mut set.rough
        } else if has(&["bump", "disp", "displacement", "height", "heightmap", "displace"]) {
            &mut set.bump
        } else if has(&["color", "colour", "col", "albedo", "alb", "diff", "diffuse", "basecolor", "basecolour", "base", "diffuseoriginal"]) {
            &mut set.color
        } else if has(&[
            "ao", "ambientocclusion", "occlusion", "metal", "metallic", "metalness", "arm", "orm", "opacity", "alpha", "mask", "spec",
            "specular", "gloss", "glossiness", "emission", "emissive", "preview", "thumb", "thumbnail", "sss", "translucency", "cavity",
            "idmap", "id",
        ]) {
            set.skipped.push(name);
            continue;
        } else {
            unknown.push(name);
            continue;
        };
        if slot.is_none() {
            *slot = Some(name);
        } else {
            set.skipped.push(name);
        }
    }
    if set.normal.is_none() {
        set.normal = dx_normal;
    } else if let Some(d) = dx_normal {
        set.skipped.push(d);
    }
    // a file with no role word ("oak.jpg", "oak_2k.jpg") is the colour map
    for u in unknown {
        if set.color.is_none() {
            set.color = Some(u);
        } else {
            set.skipped.push(u);
        }
    }
    let full = |n: &Option<String>| n.as_ref().map(|n| format!("{dir}{n}"));
    Ok(FoundSet {
        color: full(&set.color),
        rough: full(&set.rough),
        bump: full(&set.bump),
        normal: full(&set.normal),
        skipped: set.skipped,
    })
}

fn short(path: &str) -> &str {
    split_pattern(path).1
}

/// Round a length to 2 significant digits for the auto tile.
fn round2(x: f64) -> f64 {
    if !(x.is_finite() && x > 0.0) {
        return 1.0;
    }
    let e = 10f64.powi(x.log10().floor() as i32 - 1);
    (x / e).round() * e
}

/// Build a material's maps from `mat()` arguments. `read` loads a file (asset key or path, with
/// the scene's sandbox rules); `list` names the files in a directory (`""` = current folder).
/// Returns the maps and a one-line note of what was used.
pub fn build(
    args: &TexArgs,
    part: Aabb,
    part_has_uvs: bool,
    read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    list: &dyn Fn(&str) -> Result<Vec<String>, String>,
) -> Result<(TexMaps, String), String> {
    let project = match args.project.as_deref().map(str::to_ascii_lowercase).as_deref() {
        None | Some("box") | Some("triplanar") | Some("tri") => Projection::Box,
        Some("uv") => Projection::Uv,
        Some(o) => return Err(format!("project=\"{o}\" is not a projection: use \"box\" (default, no UVs needed) or \"uv\" (after unwrap())")),
    };
    if project == Projection::Uv && !part_has_uvs {
        return Err("project=\"uv\" needs UVs: add | unwrap() before mat(), or leave project= out for box projection".into());
    }
    let mut set = FoundSet::default();
    let mut from_set = false;
    if let Some(pat) = &args.maps {
        let (dir, _) = split_pattern(pat);
        let names = list(dir).map_err(|e| format!("maps=\"{pat}\": {e}"))?;
        set = find_set(pat, &names)?;
        from_set = true;
        let given_color = args.map.is_some() || args.tint.is_some();
        if set.color.is_none() && !given_color {
            let mut found: Vec<String> = Vec::new();
            for (role, f) in [("rough", &set.rough), ("bump", &set.bump), ("normal", &set.normal)] {
                if let Some(f) = f {
                    found.push(format!("{role} {}", short(f)));
                }
            }
            let found = if found.is_empty() { "no usable map".to_string() } else { format!("found {}", found.join(", ")) };
            return Err(format!(
                "maps=\"{pat}\": {found}; missing the colour map (*_color, *_albedo, *_diff, *_basecolor): add map=\"file\" or color=(r,g,b)"
            ));
        }
    }
    let pick = |explicit: &Option<String>, found: &Option<String>| explicit.clone().or_else(|| found.clone());
    let color_p = pick(&args.map, &set.color);
    let rough_p = pick(&args.rough_map, &set.rough);
    let normal_p = pick(&args.normal_map, &set.normal);
    // a set's height map doubles its normal map's relief: only used then when bump= asks for it
    let bump_p = match (&args.bump_map, &set.bump) {
        (Some(b), _) => Some(b.clone()),
        (None, Some(b)) if normal_p.is_none() || args.bump.is_some() => Some(b.clone()),
        _ => None,
    };
    let load = |p: &Option<String>, role: Role| -> Result<Option<MapRef>, String> {
        match p {
            None => Ok(None),
            Some(p) => {
                let bytes = read(p).map_err(|e| format!("{}=\"{p}\": {e}", role.arg()))?;
                load_map(p, bytes, role).map(Some)
            }
        }
    };
    let color = load(&color_p, Role::Color)?;
    let rough = load(&rough_p, Role::Rough)?;
    let normal = load(&normal_p, Role::Normal)?;
    let mut bump = load(&bump_p, Role::Bump)?;
    let mut bump_strength = args.bump.unwrap_or(if bump.is_some() { 1.0 } else { 0.0 });
    if !(bump_strength.is_finite() && (0.0..=20.0).contains(&bump_strength)) {
        return Err(format!("bump={bump_strength} is out of range: use 0 (off) to 20; 1 is a moderate relief"));
    }
    let mut from_lum = false;
    if bump.is_none() && normal.is_none() && bump_strength > 0.0 {
        match &color {
            Some(c) => {
                bump = Some(derived_bump(c));
                from_lum = true;
            }
            None => return Err("bump= needs a picture: add bump_map=\"height.png\" (or map= to use its brightness)".into()),
        }
    }
    if bump.is_none() {
        bump_strength = 0.0;
    }
    let size = part.size();
    let auto = args.tile.is_none();
    let tile = match args.tile {
        Some(t) if t.is_finite() && t > 0.0 => t,
        Some(t) => return Err(format!("tile={t} must be > 0 (model units per image repeat)")),
        None if project == Projection::Uv => 1.0,
        None if part.is_valid() => round2(size.x.max(size.y).max(size.z)),
        None => 1.0,
    };
    let o = if part.is_valid() { part.min } else { Vec3::ZERO };
    let maps = TexMaps {
        color,
        rough,
        bump,
        normal,
        bump_strength: bump_strength as f32,
        tile,
        project,
        tint: args.tint.unwrap_or([1.0, 1.0, 1.0]),
        rough_factor: args.roughness.unwrap_or(1.0),
        // texture origin at the part's lower corner: one repeat covers the part from its corner
        frame: [[1.0, 0.0, 0.0, -o.x], [0.0, 1.0, 0.0, -o.y], [0.0, 0.0, 1.0, -o.z]],
    };
    // note: what was used, in one line
    let mut parts: Vec<String> = Vec::new();
    if let Some(c) = &maps.color {
        parts.push(format!("map {} {}x{}", short(&c.path), c.data.tex.w, c.data.tex.h));
    }
    if let Some(r) = &maps.rough {
        parts.push(if from_set { format!("rough {}", short(&r.path)) } else { "rough".into() });
    }
    if let Some(n) = &maps.normal {
        let dx = if n.data.dx { " (DirectX, green flipped)" } else { "" };
        parts.push(if from_set { format!("normal {}{dx}", short(&n.path)) } else { format!("normal{dx}") });
    }
    if let Some(b) = &maps.bump {
        let src = if from_lum { " from map brightness".to_string() } else if from_set { format!(" {}", short(&b.path)) } else { String::new() };
        parts.push(format!("bump={}{src}", maps.bump_strength));
    }
    let tile_note = if auto && project == Projection::Box { format!("tile={} (auto: part size)", maps.tile) } else { format!("tile={}", maps.tile) };
    let proj = if project == Projection::Uv { ", uv" } else { "" };
    let mut note = format!("{}; {tile_note}{proj}", parts.join(", "));
    if from_set && !set.skipped.is_empty() {
        let shown: Vec<&str> = set.skipped.iter().take(4).map(|s| short(s)).collect();
        note.push_str(&format!("; skipped {}", shown.join(", ")));
        if set.skipped.len() > 4 {
            note.push_str(&format!(" +{}", set.skipped.len() - 4));
        }
    }
    Ok((maps, note))
}

// ---------------------------------------------------------------- glTF images

/// An image to embed in a GLB.
pub struct GltfImage {
    pub bytes: Arc<[u8]>,
    pub mime: &'static str,
    /// Identity for sharing one image between materials.
    pub key: (u64, u8, u32),
}

fn png(w: usize, h: usize, rgb: &[u8]) -> Arc<[u8]> {
    Arc::from(crate::render::encode_png_rgb_pub(w as u32, h as u32, rgb))
}

impl TexMaps {
    /// `baseColorTexture`: the file as it is when it is upright, else re-encoded as PNG.
    pub fn gltf_color(&self) -> Option<GltfImage> {
        let c = &self.color.as_ref()?.data;
        Some(if c.upright {
            GltfImage { bytes: Arc::clone(&c.bytes), mime: c.mime, key: (c.hash, 0, 0) }
        } else {
            GltfImage { bytes: png(c.tex.w, c.tex.h, &c.tex.rgb_bytes(|r, g, b| [r, g, b])), mime: "image/png", key: (c.hash, 1, 0) }
        })
    }

    /// `metallicRoughnessTexture` (roughness in G, metalness in B): a grey file is used as it is
    /// when the part is not metallic (B is then multiplied by `metallicFactor` 0); otherwise a
    /// PNG with G = roughness and B = 1.
    pub fn gltf_rough(&self, metallic: f32) -> Option<GltfImage> {
        let r = &self.rough.as_ref()?.data;
        Some(if r.upright && r.tex.grey_source && metallic <= 0.0 {
            GltfImage { bytes: Arc::clone(&r.bytes), mime: r.mime, key: (r.hash, 0, 0) }
        } else {
            GltfImage { bytes: png(r.tex.w, r.tex.h, &r.tex.rgb_bytes(|_, g, _| [255, g, 255])), mime: "image/png", key: (r.hash, 2, 0) }
        })
    }

    /// `normalTexture`: the normal map (as it is when it is an upright OpenGL-style file), else a
    /// tangent-space normal map baked from the bump map at this material's bump strength.
    pub fn gltf_normal(&self) -> Option<GltfImage> {
        if let Some(n) = &self.normal {
            let n = &n.data;
            return Some(if n.upright && !n.dx {
                GltfImage { bytes: Arc::clone(&n.bytes), mime: n.mime, key: (n.hash, 0, 0) }
            } else {
                GltfImage { bytes: png(n.tex.w, n.tex.h, &n.tex.rgb_bytes(|r, g, b| [r, g, b])), mime: "image/png", key: (n.hash, 3, 0) }
            });
        }
        let b = &self.bump.as_ref()?.data;
        if self.bump_strength <= 0.0 {
            return None;
        }
        let t = &b.tex;
        // at most 2048 px a side
        let step = t.w.max(t.h).div_ceil(2048).max(1);
        let (w, h) = (t.w.div_ceil(step), t.h.div_ceil(step));
        let k = f64::from(self.bump_strength) * BUMP_DEPTH;
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let u = (x * step) as f64 / t.w as f64 + 0.5 / t.w as f64;
                let v = 1.0 - ((y * step) as f64 / t.h as f64 + 0.5 / t.h as f64);
                let (gx, gy) = t.slope(u, v);
                let n = Vec3::new(-k * gx, -k * gy, 1.0).normalized();
                rgb.extend([n.x, n.y, n.z].map(|c| ((c * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8));
            }
        }
        Some(GltfImage { bytes: png(w, h, &rgb), mime: "image/png", key: (b.hash, 4 + u8::from(b.derived), self.bump_strength.to_bits()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn finds_poly_haven_and_ambientcg_sets() {
        let ph = names(&[
            "oak_veneer_01_diff_1k.jpg",
            "oak_veneer_01_rough_1k.jpg",
            "oak_veneer_01_nor_gl_1k.jpg",
            "oak_veneer_01_nor_dx_1k.jpg",
            "oak_veneer_01_disp_1k.png",
            "oak_veneer_01_arm_1k.jpg",
            "oak_veneer_01_rough_1k.exr",
            "other_diff_1k.jpg",
        ]);
        let s = find_set("tex/oak_veneer_01", &ph).unwrap();
        assert_eq!(s.color.as_deref(), Some("tex/oak_veneer_01_diff_1k.jpg"));
        assert_eq!(s.rough.as_deref(), Some("tex/oak_veneer_01_rough_1k.jpg"));
        assert_eq!(s.normal.as_deref(), Some("tex/oak_veneer_01_nor_gl_1k.jpg"));
        assert_eq!(s.bump.as_deref(), Some("tex/oak_veneer_01_disp_1k.png"));
        assert!(s.skipped.iter().any(|x| x.contains("arm")) && s.skipped.iter().any(|x| x.contains("nor_dx")));
        let acg = names(&["Wood049_1K-JPG_Color.jpg", "Wood049_1K-JPG_Roughness.jpg", "Wood049_1K-JPG_NormalDX.jpg", "Wood049_1K-JPG_Displacement.jpg"]);
        let s = find_set("Wood049_*", &acg).unwrap();
        assert_eq!(s.color.as_deref(), Some("Wood049_1K-JPG_Color.jpg"));
        assert_eq!(s.normal.as_deref(), Some("Wood049_1K-JPG_NormalDX.jpg"));
        assert!(is_dx_name("Wood049_1K-JPG_NormalDX.jpg") && !is_dx_name("oak_nor_gl_1k.jpg"));
        // "oak" is a word: oaktree is not part of the set
        let s = find_set("oak", &names(&["oak.jpg", "oak_rough.png", "oaktree.jpg"])).unwrap();
        assert_eq!((s.color.as_deref(), s.rough.as_deref()), (Some("oak.jpg"), Some("oak_rough.png")));
        let e = find_set("pine", &names(&["oak.jpg"])).unwrap_err();
        assert!(e.contains("pine_*") && e.contains("oak.jpg"), "{e}");
    }

    #[test]
    fn frame_follows_moves_turns_and_scales() {
        let mut m = TexMaps {
            color: None,
            rough: None,
            bump: None,
            normal: None,
            bump_strength: 0.0,
            tile: 1.0,
            project: Projection::Box,
            tint: [1.0; 3],
            rough_factor: 1.0,
            frame: [[1.0, 0.0, 0.0, -1.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
        };
        let p = Vec3::new(2.0, 3.0, 4.0);
        let q = m.to_tex(p);
        let rot = Vec3::euler_xyz_deg_matrix(10.0, 20.0, 30.0);
        m.follow(&rot, Vec3::new(5.0, -1.0, 2.0));
        let p2 = p.mul_mat3(&rot) + Vec3::new(5.0, -1.0, 2.0);
        assert!((m.to_tex(p2) - q).len() < 1e-9);
        let sc = [[2.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 0.5]];
        m.follow(&sc, Vec3::ZERO);
        assert!((m.to_tex(p2.mul_mat3(&sc)) - q).len() < 1e-9);
    }

    #[test]
    fn box_weights_are_one_on_flat_faces_and_blend_on_diagonals() {
        assert_eq!(box_weights(Vec3::new(0.0, 0.0, 1.0)), [0.0, 0.0, 1.0]);
        let w = box_weights(Vec3::new(1.0, 1.0, 0.0).normalized());
        assert!((w[0] - 0.5).abs() < 1e-9 && (w[1] - 0.5).abs() < 1e-9);
        let w = box_weights(Vec3::new(0.866, 0.5, 0.0));
        assert!(w[0] > 0.99);
    }
}
