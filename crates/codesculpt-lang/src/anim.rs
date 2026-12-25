//! Animation frame loop. A clip is the script run once per frame, each run in a fresh copy of the
//! scene it started from with the time variables (`t`, `frame`, `frames`, `fps`) set for that
//! frame. Frames are drawn by the same renderers as stills (the raster preview and the studio path
//! tracer), all from one camera that holds every frame, so moving parts never make the picture
//! zoom. Natively the frames are evaluated and drawn on every core; WASM uses one.
//!
//! The caller evaluates frame 0 itself (its observation is the normal summary), resolves the
//! [`Plan`] from the command line and the script's `animate(...)`, and hands both here.

use crate::pipeline::Prepared;
use crate::Dialect;
use codesculpt_core::anim::{self, Clock, Plan, RgbFrame};
use codesculpt_core::math::Aabb;
use codesculpt_core::render::{Camera, RenderMode};
use codesculpt_core::studio::StudioOpts;
use codesculpt_core::{PolyMesh, Scene, Unit};

/// Faces of all frames kept in memory between evaluating and drawing them; past this, frames are
/// evaluated again when they are drawn.
const KEEP_FACES: usize = 2_000_000;

/// The script whose frames are drawn.
#[derive(Clone, Copy, Debug)]
pub struct Script<'a> {
    pub src: &'a str,
    pub dialect: Dialect,
    pub unit: Option<Unit>,
}

/// How frames are drawn.
#[derive(Debug)]
pub struct FrameOpts {
    /// Every part (`--scene`, `scene: true`) or only the last one.
    pub all: bool,
    /// Draw raster frames (`.gif`, `.y4m`, `.png`): view, size, mode, optional fixed camera.
    pub raster: bool,
    pub view: String,
    pub size: usize,
    pub mode: RenderMode,
    pub camera: Option<Camera>,
    /// Draw path-traced frames (`.studio.gif`, `.studio.y4m`, `.studio.png`).
    pub studio: Option<StudioOpts>,
    /// Most bytes of frames held at once (0: [`anim::MAX_FRAME_BYTES`]); a hosted server sets less.
    pub max_bytes: usize,
    /// Most faces in one frame's scene (0: no limit), as a hosted server's per-session limit.
    pub max_faces: usize,
}

/// Drawn frames, in order, plus at most a few lines worth telling the caller.
#[derive(Debug, Default)]
pub struct Frames {
    pub raster: Vec<RgbFrame>,
    pub studio: Vec<RgbFrame>,
    /// Warnings of later frames that frame 0 did not already give (each once).
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
}

/// Whether frame 0 must run again with the resolved clip: it ran with `used` (the command-line
/// values), and the script reads `frames`/`fps`, which `animate(...)` may have changed.
pub fn frame0_needs_rerun(script: &Script<'_>, used: Clock, plan: &Plan) -> bool {
    let resolved = plan.clock(0);
    (used.frames != resolved.frames || used.fps != resolved.fps)
        && script.dialect == Dialect::Pipe
        && Prepared::new(script.src).is_ok_and(|p| p.reads_clip_length())
}

/// Size and time checks before any frame is drawn, with the cure in the message.
pub fn check_budget(plan: &Plan, opts: &FrameOpts) -> Result<(), String> {
    let n = plan.frames as usize;
    if plan.frames > anim::MAX_FRAMES {
        return Err(format!("{n} frames is too many (max {}): lower frames= or fps=", anim::MAX_FRAMES));
    }
    let mut per_frame = 0usize;
    if opts.raster {
        let (w, h) = raster_size(opts);
        per_frame += w * h * 3;
    }
    if let Some(so) = &opts.studio {
        per_frame += so.width * so.height * 3;
        let samples = n as f64 * so.width as f64 * so.height as f64 * so.spp.max(1) as f64;
        // ~1e8 samples a second on a laptop: refuse what would take hours before starting
        if samples > 4e11 {
            return Err(format!(
                "studio animation of {n} frames at {}x{}, {} spp is far too slow (~{:.0} min): use --spp 16, --size 480 or fewer frames",
                so.width,
                so.height,
                so.spp,
                samples / 1e8 / 60.0
            ));
        }
    }
    let max_bytes = if opts.max_bytes == 0 { anim::MAX_FRAME_BYTES } else { opts.max_bytes };
    if n.saturating_mul(per_frame) > max_bytes {
        return Err(format!(
            "{n} frames of {} KB each need {} MB of memory (max {} MB): use a smaller --size or fewer frames",
            per_frame / 1024,
            (n * per_frame) >> 20,
            max_bytes >> 20
        ));
    }
    Ok(())
}

fn raster_size(opts: &FrameOpts) -> (usize, usize) {
    match &opts.camera {
        Some(c) => (c.width, c.height),
        None => {
            let s = opts.size.clamp(128, 2048);
            (s, s)
        }
    }
}

/// What a frame draws: every part, or the last part (a scene of only instances draws them all).
fn frame_mesh(scene: &Scene, all: bool) -> Result<PolyMesh, String> {
    if all { scene.merged_scene_mesh() } else { scene.merged_mesh(None) }.map_err(|e| e.to_string())
}

/// One evaluated frame, as far as drawing it needs.
struct Built {
    /// Turned (turntable) frame mesh for raster frames.
    mesh: Option<PolyMesh>,
    /// Turned scene for studio frames.
    scene: Option<Scene>,
    bounds: Aabb,
    /// Extents on the raster view's axes (for the clip's camera).
    view_box: Option<anim::ViewBox>,
    warnings: Vec<String>,
}

/// Evaluate frames, then draw them all from one fitted camera. `script = None` turns `frame0`
/// alone (a turntable of the current scene). `note` gets progress worth printing at once (the
/// expected time of a path-traced clip).
pub fn render_clip(
    base: &Scene,
    frame0: &Scene,
    script: Option<Script<'_>>,
    plan: &Plan,
    opts: &FrameOpts,
    frame0_warnings: &[String],
    note: &dyn Fn(&str),
) -> Result<Frames, String> {
    // wasm draws studio frames without timing them, so it has no expected time to note
    #[cfg(target_arch = "wasm32")]
    let _ = note;
    check_budget(plan, opts)?;
    let n = plan.frames as usize;
    let prepared = match script {
        Some(s) if s.dialect == Dialect::Pipe => Some(Prepared::new(s.src)?),
        _ => None,
    };
    // the script's camera() frames the clip unless a view or a camera file was asked for
    let auto_view = matches!(opts.view.as_str(), "auto" | "camera");
    if opts.view == "camera" && frame0.stage.camera.is_none() {
        return Err("view 'camera' needs a camera(...) in the script".into());
    }
    let cam_mode = opts.camera.is_none()
        && auto_view
        && frame0.stage.camera.is_some()
        && opts.studio.as_ref().is_none_or(|so| so.use_camera);
    let fit_view = if auto_view { "iso" } else { opts.view.as_str() };
    let bb0 = frame_mesh(frame0, opts.all)?.aabb();
    let pivot = ((bb0.min.x + bb0.max.x) * 0.5, (bb0.min.y + bb0.max.y) * 0.5);
    let faces0 = frame_mesh(frame0, opts.all).map_or(0, |m| m.faces.len()).max(1);
    let keep = faces0.saturating_mul(n) <= KEEP_FACES;
    // a script that never reads the clock (or the compact dialect, which has none) gives frame 0
    // every frame: evaluate it once (a turntable of a gallery model)
    let script = script.filter(|_| prepared.as_ref().is_some_and(Prepared::reads_time));

    let build = |i: usize| -> Result<Built, String> {
        let (scene, warnings) = match script {
            Some(s) if i > 0 => eval_frame(base, s, prepared.as_ref(), plan.clock(i as u32))?,
            _ => (frame0.clone(), Vec::new()),
        };
        if opts.max_faces > 0 {
            let faces: usize = scene.placed_nodes().map(|node| node.mesh.faces.len()).sum();
            if faces > opts.max_faces {
                return Err(at_frame(
                    plan,
                    i,
                    &format!("the scene would hold {faces} faces, over the limit of {} per frame: use fewer segments", opts.max_faces),
                ));
            }
        }
        // a turntable turns the parts, or with a script camera() orbits the camera instead
        let deg = if cam_mode { 0.0 } else { plan.spin_deg(i as u32) };
        let mut mesh = frame_mesh(&scene, opts.all).map_err(|e| at_frame(plan, i, &e))?;
        anim::spin_mesh(&mut mesh, deg, pivot);
        let bounds = mesh.aabb();
        let view_box = (opts.raster && opts.camera.is_none() && !cam_mode).then(|| anim::ViewBox::of(fit_view, &mesh.verts)).flatten();
        let scene = (opts.studio.is_some() || cam_mode).then(|| {
            if deg == 0.0 {
                scene
            } else {
                scene.map_world_vertices(|p| anim::spin_point(p, deg, pivot))
            }
        });
        Ok(Built { mesh: (opts.raster || cam_mode).then_some(mesh), scene, bounds, view_box, warnings })
    };

    // pass 1: evaluate every frame for the box the camera must hold (kept when small enough)
    let mut built = par_map(n, |i| build(i).map(|b| if keep { b } else { Built { mesh: None, scene: None, ..b } }))?;
    let mut fit = Aabb::empty();
    let mut view_fit = anim::ViewBox::empty();
    let mut warnings: Vec<String> = Vec::new();
    for b in &mut built {
        if b.bounds.is_valid() {
            fit.include(b.bounds.min);
            fit.include(b.bounds.max);
        }
        if let Some(v) = &b.view_box {
            view_fit.include(v);
        }
        for w in std::mem::take(&mut b.warnings) {
            if !frame0_warnings.contains(&w) && !warnings.contains(&w) {
                warnings.push(w);
            }
        }
    }
    if !fit.is_valid() {
        return Err("animation: nothing to draw".into());
    }
    let centre = ((fit.min.x + fit.max.x) * 0.5, (fit.min.y + fit.max.y) * 0.5);
    let mut frames = Frames { warnings, ..Frames::default() };

    // the script's camera is placed for what every frame holds (all their vertices when kept,
    // else the box around them), so it does not move unless the script moves it
    let framing = (cam_mode && built.iter().all(|b| b.mesh.is_some())).then(|| {
        let mut all = PolyMesh::new();
        all.verts = built.iter().filter_map(|b| b.mesh.as_ref()).flat_map(|m| m.verts.iter().copied()).collect();
        all
    });

    // pass 2: draw (frames not kept are evaluated again)
    if opts.raster {
        let built = &built;
        if cam_mode {
            let corners;
            let framing: &PolyMesh = match framing.as_ref() {
                Some(all) => all,
                None => {
                    let mut m = PolyMesh::new();
                    m.verts = anim::box_corners(fit.min, fit.max).to_vec();
                    corners = m;
                    &corners
                }
            };
            let w = opts.size.clamp(128, 2048);
            let h = (w * 7 / 9).max(1);
            frames.raster = par_map(n, |i| {
                let rebuilt;
                let (mesh, scene) = match (&built[i].mesh, &built[i].scene) {
                    (Some(m), Some(s)) => (m, s),
                    _ => {
                        rebuilt = build(i)?;
                        match (&rebuilt.mesh, &rebuilt.scene) {
                            (Some(m), Some(s)) => (m, s),
                            _ => return Err("animation: frame has no mesh".into()),
                        }
                    }
                };
                let stage_of = if scene.stage.camera.is_some() { scene } else { frame0 };
                let st = stage_of.resolve_stage(&[framing], w as f64 / h as f64).map_err(|e| at_frame(plan, i, &e.to_string()))?;
                let mut c = st.camera.ok_or("animation: the camera did not resolve")?;
                anim::orbit_camera(&mut c, -plan.spin_deg(i as u32), centre);
                let camera = Camera {
                    eye: c.eye.to_array(),
                    target: c.target.to_array(),
                    up: c.up.to_array(),
                    width: w,
                    height: h,
                    ortho_height: c.ortho,
                    fov_y_degrees: if c.ortho.is_some() { None } else { Some(c.fov) },
                };
                let png = codesculpt_core::render::render_camera_png_bytes_keyed(mesh, &camera, opts.mode, st.key_dir())
                    .map_err(|e| at_frame(plan, i, &e))?;
                RgbFrame::from_png(&png)
            })?;
        } else {
            // one camera for the whole clip (a camera the caller gives, e.g. `--camera`, wins)
            let fitted = match opts.camera {
                Some(_) => None,
                None => {
                    let (w, h) = raster_size(opts);
                    anim::fit_camera(fit_view, &view_fit, w, h)
                }
            };
            let camera = opts.camera.as_ref().or(fitted.as_ref());
            frames.raster = par_map(n, |i| {
                let rebuilt;
                let mesh = match &built[i].mesh {
                    Some(m) => m,
                    None => {
                        rebuilt = build(i)?;
                        rebuilt.mesh.as_ref().ok_or("animation: frame has no mesh")?
                    }
                };
                draw_raster(mesh, camera, fit_view, opts).map_err(|e| at_frame(plan, i, &e))
            })?;
        }
    }
    if let Some(so) = &opts.studio {
        let mut so = so.clone();
        so.fit = Some((fit.min, fit.max));
        for (i, slot) in built.iter_mut().enumerate() {
            #[cfg(not(target_arch = "wasm32"))]
            let t0 = std::time::Instant::now();
            let rebuilt;
            let scene = match slot.scene.take() {
                Some(s) => {
                    rebuilt = s;
                    &rebuilt
                }
                None => {
                    let b = build(i)?;
                    rebuilt = b.scene.ok_or("animation: frame has no scene")?;
                    &rebuilt
                }
            };
            so.turn = if cam_mode { -plan.spin_deg(i as u32) } else { 0.0 };
            let png = scene.render_studio_png_bytes_framed(opts.all, None, &so, framing.as_ref()).map_err(|e| at_frame(plan, i, &e.to_string()))?;
            frames.studio.push(RgbFrame::from_png(&png)?);
            #[cfg(not(target_arch = "wasm32"))]
            if i == 0 && n > 1 {
                let each = t0.elapsed().as_secs_f64();
                let total = each * n as f64;
                if total > anim::MAX_STUDIO_SECONDS {
                    return Err(format!(
                        "studio animation would take ~{:.0} min ({n} frames x {each:.1} s at {}x{}, {} spp): use --spp 8, --size 320 or fewer frames",
                        total / 60.0,
                        so.width,
                        so.height,
                        so.spp
                    ));
                }
                if total > 5.0 {
                    note(&format!("studio: {n} frames x {each:.1} s, about {total:.0} s ({}x{}, {} spp)", so.width, so.height, so.spp));
                }
            }
        }
    }
    let drawn = if frames.raster.is_empty() { &frames.studio } else { &frames.raster };
    if n > 1 && !plan.turntable && drawn.iter().all(|f| f == &drawn[0]) {
        frames.notes.push(format!(
            "all {n} frames are the same: move parts with t (seconds) or frame, e.g. | rot(0, 0, 180 * t) or | move(0, 0, 10 * wave())"
        ));
    }
    Ok(frames)
}

fn at_frame(plan: &Plan, i: usize, err: &str) -> String {
    let t = plan.clock(i as u32).t();
    format!("frame {i} (t={} s): {err}", anim::fmt_num((t * 1000.0).round() / 1000.0))
}

fn draw_raster(mesh: &PolyMesh, camera: Option<&Camera>, view: &str, opts: &FrameOpts) -> Result<RgbFrame, String> {
    let png = match camera {
        Some(c) => codesculpt_core::render::render_camera_png_bytes_with_mode(mesh, c, opts.mode)?,
        None => codesculpt_core::render::render_view_png_bytes_with_mode(mesh, opts.size, view, opts.mode)?,
    };
    RgbFrame::from_png(&png)
}

/// Run `script` for one frame in a fresh copy of `base`; the error names the frame and carries
/// the same `; fix:` hint a failed eval gives.
fn eval_frame(base: &Scene, script: Script<'_>, prepared: Option<&Prepared>, clock: Clock) -> Result<(Scene, Vec<String>), String> {
    let plan = Plan { frames: clock.frames, fps: clock.fps, turntable: false };
    let mut s = base.clone();
    s.anim.clock = clock;
    let res = match prepared {
        Some(p) => {
            if let Some(u) = script.unit {
                s.unit = u;
                s.unit_set = true;
            }
            s.take_warnings();
            s.take_notes();
            s.anim.request = None;
            crate::pipeline::eval_prepared(&mut s, p).map_err(|e| e.to_string())
        }
        None => crate::eval_script_with_unit_typed(&mut s, script.dialect, script.src, script.unit)
            .map(|_| ())
            .map_err(|e| e.to_string()),
    };
    match res {
        Ok(()) => {
            let warnings = s.take_warnings();
            s.take_notes();
            Ok((s, warnings))
        }
        Err(first) => {
            // the full eval path adds the verified `; fix: ...` to the message
            let mut again = base.clone();
            again.anim.clock = clock;
            let msg = match prepared {
                Some(_) => crate::eval_script_with_unit_typed(&mut again, script.dialect, script.src, script.unit)
                    .err()
                    .map_or(first, |e| e.to_string()),
                None => first,
            };
            let msg = if msg.contains("fix:") {
                msg
            } else {
                // frame 0 ran, so a value that moves with time went out of range
                format!("{msg}; fix: keep it valid for every frame, e.g. max(1, 10 - 2 * frame) or clamp(x, lo, hi)")
            };
            Err(at_frame(&plan, clock.frame as usize, &msg))
        }
    }
}

/// `f(0..n)` in order on every core (one on wasm); the lowest failing index wins, so the error
/// names the first frame that fails whatever the thread timing.
fn par_map<R: Send>(n: usize, f: impl Fn(usize) -> Result<R, String> + Sync) -> Result<Vec<R>, String> {
    let threads = codesculpt_core::anim::threads(n);
    if threads <= 1 {
        return (0..n).map(&f).collect();
    }
    #[cfg(target_arch = "wasm32")]
    {
        unreachable!("wasm uses one thread")
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let next = AtomicUsize::new(0);
        let stop = AtomicUsize::new(usize::MAX);
        let mut done: Vec<(usize, Result<R, String>)> = std::thread::scope(|sc| {
            let workers: Vec<_> = (0..threads)
                .map(|_| {
                    sc.spawn(|| {
                        let mut out = Vec::new();
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            if i >= n || i > stop.load(Ordering::Relaxed) {
                                break;
                            }
                            let r = f(i);
                            if r.is_err() {
                                stop.fetch_min(i, Ordering::Relaxed);
                            }
                            out.push((i, r));
                        }
                        out
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|w| w.join().unwrap_or_else(|_| vec![(0, Err("animation: a frame worker panicked".to_string()))]))
                .collect()
        });
        done.sort_by_key(|(i, _)| *i);
        let mut out = Vec::with_capacity(n);
        for (_, r) in done {
            out.push(r?);
        }
        if out.len() != n {
            return Err("animation: frames went missing".into());
        }
        Ok(out)
    }
}

/// `true` for an `.y4m`/`.gif`/sequence output drawn by the studio path tracer.
pub fn is_studio(path: &std::path::Path) -> bool {
    matches!(anim::output_kind(path, true), Some((_, anim::Renderer::Studio)))
}

/// View of an animation: `auto` (the script's `camera()`, else `iso`), `camera`, or a named
/// view, which wins over the script's camera. `quad`, the still default, is four small panels
/// that would each frame themselves, so it gives `iso`.
pub fn anim_view(view: Option<&str>) -> String {
    match view.map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) if v == "quad" => "iso".into(),
        Some(v) if !v.is_empty() => v,
        _ => "auto".into(),
    }
}

/// Studio settings for clip frames: `width` (default 480, height 7/9 of it), `view` (a named
/// view turns the script's camera off; `auto`/`camera` keep it) and `spp` (default 16).
pub fn studio_frame_opts(base: &StudioOpts, width: Option<usize>, view: &str, spp: Option<usize>) -> StudioOpts {
    let mut so = base.clone();
    let w = width.unwrap_or(anim::DEFAULT_SIZE).max(16);
    so.width = w;
    so.height = (w * 7 / 9).max(16);
    if !matches!(view, "auto" | "camera" | "quad") {
        so.view = view.to_string();
        so.use_camera = false;
    }
    so.spp = spp.unwrap_or(anim::DEFAULT_STUDIO_SPP);
    so
}
