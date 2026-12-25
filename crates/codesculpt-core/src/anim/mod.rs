//! Animation: the time a script sees (`t`, `frame`, `frames`, `fps`), what `animate(...)` asks
//! for, one steady framing for every frame of a clip, and the frame writers (GIF, Y4M, PNG
//! sequences).
//!
//! A clip is the script evaluated once per frame in a fresh scene (`codesculpt_lang::anim`); this
//! module holds the parts that do not need the language.

pub mod gif;
pub mod y4m;

use crate::math::Vec3;
use crate::mesh::PolyMesh;
use crate::render::Camera;
use std::path::{Path, PathBuf};

/// Frames per second when neither `animate(fps=)` nor `--fps` gives one.
pub const DEFAULT_FPS: f64 = 24.0;
/// Frames of `animate()` / `--turntable` without a count: two seconds at 24 fps.
pub const DEFAULT_FRAMES: u32 = 48;
/// Frame width of an animation without `--size` (raster frames are square, studio frames 7:9).
pub const DEFAULT_SIZE: usize = 480;
/// Samples per pixel of path-traced frames without `--spp` / `CODESCULPT_SPP`.
pub const DEFAULT_STUDIO_SPP: usize = 16;
/// Longest clip: 125 s at 24 fps.
pub const MAX_FRAMES: u32 = 3000;
pub const MAX_FPS: f64 = 120.0;
/// RGB bytes of all frames held at once (a GIF needs every frame for its palette).
pub const MAX_FRAME_BYTES: usize = 1536 << 20;
/// Longest estimated path-traced clip accepted, in seconds.
pub const MAX_STUDIO_SECONDS: f64 = 1800.0;

/// The time of one frame, as the script sees it: `t = frame / fps` seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    pub frame: u32,
    pub frames: u32,
    pub fps: f64,
}

impl Default for Clock {
    /// A still: `t = 0`, `frame = 0`, `frames = 1`, `fps = 24`.
    fn default() -> Self {
        Self { frame: 0, frames: 1, fps: DEFAULT_FPS }
    }
}

impl Clock {
    /// Seconds since the first frame.
    pub fn t(&self) -> f64 {
        f64::from(self.frame) / self.fps
    }

    /// Length of the clip in seconds (`frames / fps`).
    pub fn length(&self) -> f64 {
        f64::from(self.frames) / self.fps
    }
}

/// What `animate(...)` or the command line asks for; unset fields fall back to the defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Request {
    pub frames: Option<u32>,
    pub fps: Option<f64>,
    pub seconds: Option<f64>,
    pub turntable: bool,
}

impl Request {
    /// Range checks shared by `animate(...)` and the command-line flags.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(n) = self.frames {
            if n == 0 || n > MAX_FRAMES {
                return Err(format!("frames={n} is out of range (1..{MAX_FRAMES})"));
            }
        }
        if let Some(f) = self.fps {
            if !(f.is_finite() && f > 0.0 && f <= MAX_FPS) {
                return Err(format!("fps={f} is out of range (0..{MAX_FPS})"));
            }
        }
        if let Some(s) = self.seconds {
            if !(s.is_finite() && s > 0.0) {
                return Err(format!("seconds={s} must be a positive number"));
            }
        }
        if self.frames.is_some() && self.seconds.is_some() {
            return Err("give frames= or seconds=, not both".into());
        }
        Ok(())
    }
}

/// Per-scene animation state: the clock the script runs at and the script's `animate(...)`.
#[derive(Clone, Debug, Default)]
pub struct AnimState {
    pub clock: Clock,
    pub request: Option<Request>,
}

/// A resolved clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub frames: u32,
    pub fps: f64,
    pub turntable: bool,
}

impl Plan {
    /// Command-line values win over the script's `animate(...)`; `animate()` or a turntable with
    /// no count give [`DEFAULT_FRAMES`]; nothing at all is a one-frame still.
    pub fn resolve(cli: &Request, script: Option<&Request>) -> Result<Plan, String> {
        cli.validate()?;
        let s = script.copied().unwrap_or_default();
        s.validate()?;
        let fps = cli.fps.or(s.fps).unwrap_or(DEFAULT_FPS);
        let turntable = cli.turntable || s.turntable;
        let from_seconds = |secs: f64| -> Result<u32, String> {
            let n = (secs * fps).round().max(1.0);
            if n > f64::from(MAX_FRAMES) {
                return Err(format!(
                    "seconds={secs} at {} fps is {n} frames, more than {MAX_FRAMES}: lower seconds= or fps=",
                    fmt_num(fps)
                ));
            }
            Ok(n as u32)
        };
        let frames = match (cli.frames, cli.seconds, s.frames, s.seconds) {
            (Some(n), ..) => n,
            (None, Some(secs), ..) => from_seconds(secs)?,
            (None, None, Some(n), _) => n,
            (None, None, None, Some(secs)) => from_seconds(secs)?,
            _ if script.is_some() || turntable => DEFAULT_FRAMES,
            _ => 1,
        };
        Ok(Plan { frames, fps, turntable })
    }

    pub fn clock(&self, frame: u32) -> Clock {
        Clock { frame, frames: self.frames, fps: self.fps }
    }

    pub fn animated(&self) -> bool {
        self.frames > 1
    }

    pub fn seconds(&self) -> f64 {
        f64::from(self.frames) / self.fps
    }

    /// `48 frames @ 24 fps (2.0 s, turntable)`; `extra` (e.g. `studio 16 spp`) joins the brackets.
    pub fn summary(&self, extra: &str) -> String {
        // `2.0 s`, `0.25 s`, `12.5 s`
        let secs = format!("{:.2}", self.seconds());
        let secs = secs.strip_suffix('0').unwrap_or(&secs);
        let mut notes = vec![format!("{secs} s")];
        if self.turntable {
            notes.push("turntable".into());
        }
        if !extra.is_empty() {
            notes.push(extra.into());
        }
        let noun = if self.frames == 1 { "frame" } else { "frames" };
        format!("{} {noun} @ {} fps ({})", self.frames, fmt_num(self.fps), notes.join(", "))
    }

    /// Turntable angle of `frame` in degrees: one full turn over the clip, last frame one step
    /// short of the first so the loop is seamless.
    pub fn spin_deg(&self, frame: u32) -> f64 {
        if self.turntable {
            360.0 * f64::from(frame) / f64::from(self.frames)
        } else {
            0.0
        }
    }
}

/// `24` or `12.5`.
pub fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e9 {
        format!("{}", v as i64)
    } else {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// How an animated output is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Gif,
    Y4m,
    PngSequence,
}

/// Which renderer draws the frames: the fast raster preview or the path-traced studio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer {
    Raster,
    Studio,
}

/// The animated output a path asks for: `.gif` and `.y4m` always (`.studio.gif` /
/// `.studio.y4m` path-traced), `.png` / `.studio.png` only when the clip has more than one frame
/// (a numbered sequence). `None` for every other file, which gets frame 0.
pub fn output_kind(path: &Path, animated: bool) -> Option<(Format, Renderer)> {
    let name = path.to_string_lossy().to_lowercase();
    let format = if name.ends_with(".gif") {
        Format::Gif
    } else if name.ends_with(".y4m") {
        Format::Y4m
    } else if animated && name.ends_with(".png") {
        Format::PngSequence
    } else {
        return None;
    };
    let studio = [".studio.gif", ".studio.y4m", ".studio.png"].iter().any(|s| name.ends_with(s));
    Some((format, if studio { Renderer::Studio } else { Renderer::Raster }))
}

/// Split `shot.png` into (`shot`, `.png`) and `shot.studio.png` into (`shot`, `.studio.png`).
fn split_sequence_name(path: &Path) -> (String, String) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let lower = name.to_lowercase();
    let ext_len = if lower.ends_with(".studio.png") { ".studio.png".len() } else { ".png".len().min(name.len()) };
    let (stem, ext) = name.split_at(name.len() - ext_len);
    (stem.to_string(), ext.to_string())
}

fn sequence_digits(frames: u32) -> usize {
    frames.saturating_sub(1).to_string().len().max(4)
}

/// `shot.png` -> `shot_0007.png`, `shot.studio.png` -> `shot_0007.studio.png`.
pub fn sequence_path(path: &Path, frame: u32, frames: u32) -> PathBuf {
    let (stem, ext) = split_sequence_name(path);
    let name = format!("{stem}_{frame:0width$}{ext}", width = sequence_digits(frames));
    path.with_file_name(name)
}

/// `shot_0000..0047.png`, for the one-line report.
pub fn sequence_label(path: &Path, frames: u32) -> String {
    let (stem, ext) = split_sequence_name(path);
    let d = sequence_digits(frames);
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    let name = format!("{stem}_{:0d$}..{:0d$}{ext}", 0, frames.saturating_sub(1));
    match dir {
        Some(dir) => dir.join(name).display().to_string(),
        None => name,
    }
}

/// One rendered frame: 8-bit RGB, rows from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbFrame {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

impl RgbFrame {
    /// Decode the 8-bit RGB / RGBA, non-interlaced PNG the renderers write (alpha is dropped).
    pub fn from_png(bytes: &[u8]) -> Result<Self, String> {
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err("frame: not a PNG".into());
        }
        let be32 = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize;
        let (mut w, mut h, mut chans) = (0usize, 0usize, 0usize);
        let mut idat = Vec::new();
        let mut i = 8;
        while i + 8 <= bytes.len() {
            let len = be32(&bytes[i..]);
            let body = bytes.get(i + 8..i + 8 + len).ok_or("frame: truncated PNG")?;
            match &bytes[i + 4..i + 8] {
                b"IHDR" if body.len() >= 13 => {
                    (w, h) = (be32(body), be32(&body[4..]));
                    chans = match (body[8], body[9], body[12]) {
                        (8, 2, 0) => 3,
                        (8, 6, 0) => 4,
                        _ => return Err("frame: only 8-bit RGB/RGBA PNGs are read".into()),
                    };
                }
                b"IDAT" => idat.extend_from_slice(body),
                b"IEND" => break,
                _ => {}
            }
            i += 12 + len;
        }
        if w == 0 || h == 0 || w > 16384 || h > 16384 {
            return Err(format!("frame: bad PNG size {w}x{h}"));
        }
        let stride = w * chans;
        let raw = crate::image_io::inflate_zlib(&idat, (stride + 1) * h + 16)?;
        if raw.len() < (stride + 1) * h {
            return Err("frame: PNG data too short".into());
        }
        let mut img = vec![0u8; stride * h];
        for y in 0..h {
            let filter = raw[y * (stride + 1)];
            let src = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
            let (done, rest) = img.split_at_mut(y * stride);
            let prev: &[u8] = if y > 0 { &done[(y - 1) * stride..] } else { &[] };
            let cur = &mut rest[..stride];
            for x in 0..stride {
                let a = if x >= chans { cur[x - chans] } else { 0 };
                let b = prev.get(x).copied().unwrap_or(0);
                let c = if x >= chans { prev.get(x - chans).copied().unwrap_or(0) } else { 0 };
                let pred = match filter {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                    4 => {
                        let p = i16::from(a) + i16::from(b) - i16::from(c);
                        let (pa, pb, pc) = ((p - i16::from(a)).abs(), (p - i16::from(b)).abs(), (p - i16::from(c)).abs());
                        if pa <= pb && pa <= pc {
                            a
                        } else if pb <= pc {
                            b
                        } else {
                            c
                        }
                    }
                    f => return Err(format!("frame: bad PNG filter {f}")),
                };
                cur[x] = src[x].wrapping_add(pred);
            }
        }
        let rgb = if chans == 3 { img } else { img.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect() };
        Ok(Self { w, h, rgb })
    }

    pub fn to_png(&self) -> Vec<u8> {
        crate::render::encode_png_rgb_pub(self.w as u32, self.h as u32, &self.rgb)
    }
}

/// Camera direction and up vector of a named preview view, as the still renderer uses them;
/// `None` for `quad` (four panels) and unknown names.
fn view_axes(view: &str) -> Option<(Vec3, Vec3)> {
    Some(match view.to_ascii_lowercase().as_str() {
        "front" | "f" => (Vec3::new(0.0, 1.0, 0.0), Vec3::Z),
        "back" | "b" => (Vec3::new(0.0, -1.0, 0.0), Vec3::Z),
        "right" | "r" => (Vec3::new(-1.0, 0.0, 0.0), Vec3::Z),
        "left" | "l" => (Vec3::new(1.0, 0.0, 0.0), Vec3::Z),
        "top" | "t" => (Vec3::new(0.0, 0.0, -1.0), Vec3::Y),
        "iso" | "hero" => (Vec3::new(-1.0, 1.0, -0.78), Vec3::Z),
        _ => return None,
    })
}

/// Extents of geometry along a named view's right, up and forward axes. The union over every
/// frame of a clip is what its one camera must hold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewBox {
    pub lo: [f64; 3],
    pub hi: [f64; 3],
}

impl ViewBox {
    pub fn empty() -> Self {
        Self { lo: [f64::INFINITY; 3], hi: [f64::NEG_INFINITY; 3] }
    }

    /// Extents of `points` seen from `view`; `None` for `quad` and unknown names.
    pub fn of(view: &str, points: &[Vec3]) -> Option<Self> {
        let (fwd, right, up) = view_frame(view)?;
        let mut b = Self::empty();
        for p in points {
            for (k, axis) in [right, up, fwd].iter().enumerate() {
                let d = p.dot(*axis);
                b.lo[k] = b.lo[k].min(d);
                b.hi[k] = b.hi[k].max(d);
            }
        }
        Some(b)
    }

    pub fn include(&mut self, other: &Self) {
        for k in 0..3 {
            self.lo[k] = self.lo[k].min(other.lo[k]);
            self.hi[k] = self.hi[k].max(other.hi[k]);
        }
    }

    pub fn is_valid(&self) -> bool {
        (0..3).all(|k| self.lo[k].is_finite() && self.hi[k].is_finite() && self.lo[k] <= self.hi[k])
    }
}

/// (forward, right, up) of a named view, built as the still renderer builds them.
fn view_frame(view: &str) -> Option<(Vec3, Vec3, Vec3)> {
    let (dir, world_up) = view_axes(view)?;
    let fwd = dir.normalized();
    let right = fwd.cross(world_up).normalized();
    let up = right.cross(fwd).normalized();
    Some((fwd, right, up))
}

/// An orthographic camera that frames `b` from a named view exactly as the preview renderer
/// frames a still of the same extents (same direction, 86% fill, room for the view label), so a
/// clip whose parts do not move matches its still. Every frame of a clip shares it, so moving or
/// turning parts do not make the picture zoom. `None` for `quad`, whose four panels each frame
/// themselves.
pub fn fit_camera(view: &str, b: &ViewBox, w: usize, h: usize) -> Option<Camera> {
    let (fwd, right, up) = view_frame(view)?;
    if !b.is_valid() {
        return None;
    }
    let span = |k: usize| (b.hi[k] - b.lo[k]).max(1e-4);
    let mid = |k: usize| 0.5 * (b.lo[k] + b.hi[k]);
    let (wf, hf) = (w as f64, h as f64);
    let label_pad = 22.0f64.min(hf * 0.12);
    let scale = (0.86 * wf / span(0)).min(0.86 * (hf - label_pad) / span(1));
    // the still puts the middle of the model label_pad / 2 below the centre of the picture
    let target = right * mid(0) + up * (mid(1) + 0.5 * label_pad / scale) + fwd * mid(2);
    let eye = target - fwd * (0.5 * span(2) + span(0).max(span(1)).max(span(2)));
    Some(Camera {
        eye: eye.to_array(),
        target: target.to_array(),
        up: up.to_array(),
        width: w,
        height: h,
        ortho_height: Some(hf / scale),
        fov_y_degrees: None,
    })
}

/// The 8 corners of the box `lo..hi` (bit 0: x, bit 1: y, bit 2: z).
pub fn box_corners(lo: Vec3, hi: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|k| {
        Vec3::new(
            if k & 1 == 0 { lo.x } else { hi.x },
            if k & 2 == 0 { lo.y } else { hi.y },
            if k & 4 == 0 { lo.z } else { hi.z },
        )
    })
}

/// Low and high corner of every vertex of `meshes`.
pub fn bounds_of_meshes(meshes: &[&PolyMesh]) -> (Vec3, Vec3) {
    let mut lo = Vec3::new(f64::MAX, f64::MAX, f64::MAX);
    let mut hi = Vec3::new(f64::MIN, f64::MIN, f64::MIN);
    for p in meshes.iter().flat_map(|m| m.verts.iter()) {
        lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
        hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
    }
    (lo, hi)
}

/// Orbit a resolved scene camera `deg` degrees about the vertical axis through `pivot` (x, y):
/// eye, aim point and up vector turn together.
pub fn orbit_camera(c: &mut crate::stage::ResolvedCamera, deg: f64, pivot: (f64, f64)) {
    c.eye = spin_point(c.eye, deg, pivot);
    c.target = spin_point(c.target, deg, pivot);
    c.up = spin_point(c.up, deg, (0.0, 0.0));
}

/// `p` turned by `deg` about the vertical axis through `pivot` (x, y).
pub fn spin_point(p: Vec3, deg: f64, pivot: (f64, f64)) -> Vec3 {
    let (s, c) = deg.to_radians().sin_cos();
    let (x, y) = (p.x - pivot.0, p.y - pivot.1);
    Vec3::new(pivot.0 + x * c - y * s, pivot.1 + x * s + y * c, p.z)
}

/// Turn `mesh` by `deg` about the vertical axis through `pivot` (turntable frames).
pub fn spin_mesh(mesh: &mut PolyMesh, deg: f64, pivot: (f64, f64)) {
    if deg == 0.0 {
        return;
    }
    for p in &mut mesh.verts {
        *p = spin_point(*p, deg, pivot);
    }
}

/// `812 B`, `41 KB`, `1.3 MB`.
pub fn human_bytes(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{} KB", (n as f64 / 1024.0).round())
    } else {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    }
}

/// Threads for frame work: every core natively (at most 32), one on wasm.
pub fn threads(n: usize) -> usize {
    #[cfg(target_arch = "wasm32")]
    let cores = 1;
    #[cfg(not(target_arch = "wasm32"))]
    let cores = std::thread::available_parallelism().map_or(1, |p| p.get());
    cores.min(32).min(n).max(1)
}

/// `0..n` split into at most `max` contiguous runs, one per thread.
pub(crate) fn par_runs(n: usize, max: usize) -> Vec<std::ops::Range<usize>> {
    let k = threads(n).min(max).max(1);
    (0..k).map(|r| r * n / k..(r + 1) * n / k).filter(|r| !r.is_empty()).collect()
}

/// `f(0..n)` in order, spread over [`threads`] threads (in turn on wasm).
pub(crate) fn par_range<R: Send>(n: usize, f: impl Fn(usize) -> R + Sync) -> Vec<R> {
    let threads = threads(n);
    if threads <= 1 {
        return (0..n).map(f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<Option<R>> = (0..n).map(|_| None).collect();
    std::thread::scope(|s| {
        let work = || {
            let mut got = Vec::new();
            loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= n {
                    return got;
                }
                got.push((i, f(i)));
            }
        };
        let handles: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        for h in handles {
            match h.join() {
                Ok(got) => got.into_iter().for_each(|(i, r)| out[i] = Some(r)),
                Err(e) => std::panic::resume_unwind(e),
            }
        }
    });
    out.into_iter().flatten().collect()
}

/// Encode frames as one GIF or Y4M file (PNG sequences are one file per frame: see
/// [`write_output`]).
pub fn encode(format: Format, frames: &[RgbFrame], fps: f64, dither: bool) -> Result<Vec<u8>, String> {
    match format {
        Format::Gif => gif::encode(frames, fps, dither),
        Format::Y4m => y4m::encode(frames, fps),
        Format::PngSequence => Err("a PNG sequence is one file per frame".into()),
    }
}

/// One written animated output, for the `ANIM:` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub label: String,
    pub bytes: u64,
}

/// Write an animated output (through the same overwrite guard as every export).
#[cfg(not(target_arch = "wasm32"))]
pub fn write_output(path: &Path, format: Format, frames: &[RgbFrame], fps: f64, dither: bool) -> Result<Written, String> {
    if format == Format::PngSequence {
        let n = frames.len() as u32;
        let mut bytes = 0u64;
        for (i, f) in frames.iter().enumerate() {
            let p = sequence_path(path, i as u32, n);
            crate::overwrite_guard::check(&p)?;
            let png = f.to_png();
            std::fs::write(&p, &png).map_err(|e| format!("write {}: {e}", p.display()))?;
            bytes += png.len() as u64;
        }
        return Ok(Written { label: sequence_label(path, n), bytes });
    }
    crate::overwrite_guard::check(path)?;
    let data = encode(format, frames, fps, dither)?;
    std::fs::write(path, &data).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(Written { label: path.display().to_string(), bytes: data.len() as u64 })
}

/// `ANIM: 48 frames @ 24 fps (2.0 s) -> spin.gif 1.3 MB in 2.1 s` (no time on wasm).
pub fn anim_line(plan: &Plan, extra: &str, written: &[Written], secs: Option<f64>) -> String {
    let outs: Vec<String> = written.iter().map(|w| format!("{} {}", w.label, human_bytes(w.bytes))).collect();
    let mut line = format!("ANIM: {}", plan.summary(extra));
    if !outs.is_empty() {
        line.push_str(" -> ");
        line.push_str(&outs.join(", "));
    }
    if let Some(s) = secs {
        line.push_str(&format!(" in {s:.1} s"));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_precedence_and_defaults() {
        let none = Request::default();
        assert_eq!(Plan::resolve(&none, None).unwrap(), Plan { frames: 1, fps: 24.0, turntable: false });
        let bare = Request::default();
        assert_eq!(Plan::resolve(&none, Some(&bare)).unwrap().frames, DEFAULT_FRAMES);
        let script = Request { frames: Some(10), fps: Some(12.0), ..Request::default() };
        let cli = Request { frames: Some(5), ..Request::default() };
        assert_eq!(Plan::resolve(&cli, Some(&script)).unwrap(), Plan { frames: 5, fps: 12.0, turntable: false });
        let secs = Request { seconds: Some(1.5), ..Request::default() };
        let cli_fps = Request { fps: Some(10.0), ..Request::default() };
        assert_eq!(Plan::resolve(&cli_fps, Some(&secs)).unwrap().frames, 15);
        let spin = Request { turntable: true, ..Request::default() };
        assert_eq!(Plan::resolve(&spin, None).unwrap().frames, DEFAULT_FRAMES);
        assert!(Plan::resolve(&Request { frames: Some(MAX_FRAMES + 1), ..none }, None).is_err());
        assert!(Plan::resolve(&none, Some(&Request { seconds: Some(1000.0), ..none })).is_err());
    }

    #[test]
    fn sequence_names() {
        assert_eq!(sequence_path(Path::new("a/shot.png"), 7, 48), PathBuf::from("a/shot_0007.png"));
        assert_eq!(sequence_path(Path::new("shot.studio.png"), 12, 48), PathBuf::from("shot_0012.studio.png"));
        assert_eq!(sequence_label(Path::new("shot.png"), 48), "shot_0000..0047.png");
        assert_eq!(output_kind(Path::new("x.studio.GIF"), false), Some((Format::Gif, Renderer::Studio)));
        assert_eq!(output_kind(Path::new("x.png"), false), None);
        assert_eq!(output_kind(Path::new("x.png"), true), Some((Format::PngSequence, Renderer::Raster)));
        assert_eq!(output_kind(Path::new("x.glb"), true), None);
    }

    #[test]
    fn png_round_trip() {
        let f = RgbFrame { w: 5, h: 3, rgb: (0..45).map(|i| (i * 37 % 251) as u8).collect() };
        assert_eq!(RgbFrame::from_png(&f.to_png()).unwrap(), f);
    }
}
