//! Animation in CodeSculpt-Pipe: the time variables and their still defaults, `animate(...)`,
//! the motion helpers, and the frame loop (`codesculpt_lang::anim::render_clip`).
use codesculpt_core::anim::{Clock, Plan, Request, RgbFrame};
use codesculpt_core::render::RenderMode;
use codesculpt_core::Scene;
use codesculpt_lang::anim::{render_clip, FrameOpts, Frames, Script};
use codesculpt_lang::{eval_script, Dialect};

fn run(src: &str) -> Result<Scene, String> {
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, src)?;
    Ok(s)
}

fn run_at(src: &str, clock: Clock) -> Result<Scene, String> {
    let mut s = Scene::new();
    s.anim.clock = clock;
    eval_script(&mut s, Dialect::Pipe, src)?;
    Ok(s)
}

fn num(src: &str) -> f64 {
    let s = run(src).unwrap_or_else(|e| panic!("{src}: {e}"));
    s.get_scalar("v").unwrap_or_else(|| panic!("{src}: no scalar v"))
}

fn err(src: &str) -> String {
    match run(src) {
        Ok(_) => panic!("expected an error from: {src}"),
        Err(e) => e,
    }
}

fn size_x(s: &Scene, part: &str) -> f64 {
    let bb = s.get_part(part).unwrap_or_else(|e| panic!("no part {part}: {e}")).aabb();
    bb.max.x - bb.min.x
}

#[test]
fn time_variables_default_to_a_still() {
    assert_eq!(num("v = t"), 0.0);
    assert_eq!(num("v = frame"), 0.0);
    assert_eq!(num("v = frames"), 1.0);
    assert_eq!(num("v = fps"), 24.0);
    // inside a clip: frame 12 of 48 at 24 fps is t = 0.5 s
    let s = run_at("v = t + 100 * frame + 10000 * frames", Clock { frame: 12, frames: 48, fps: 24.0 }).unwrap();
    assert_eq!(s.get_scalar("v"), Some(0.5 + 1200.0 + 480_000.0));
}

#[test]
fn scripts_that_use_the_names_keep_their_meaning() {
    // an assignment shadows the time variable, also in a clip
    let clip = Clock { frame: 5, frames: 10, fps: 24.0 };
    let s = run_at("t = 6\nb = box(t, 1, 1)", clip).unwrap();
    assert_eq!(size_x(&s, "b"), 6.0);
    // keyword arguments named t= and loop variables named t are unaffected
    let s = run("p = sheet([[(0, 0, 0), (1, 0, 0)], [(0, 1, 0), (1, 1, 0)]], t=0.25)\nb = box(1 + t, 1, 1)").unwrap();
    let bb = s.get_part("p").unwrap().aabb();
    assert!((bb.max.z - bb.min.z - 0.25).abs() < 1e-9, "{bb:?}");
    assert_eq!(size_x(&s, "b"), 1.0);
    assert_eq!(num("v = sum([t for t in range(4)])"), 6.0);
    assert_eq!(num("def rail(t, z) = t + z\nv = rail(2, 3)"), 5.0);
    // a part called frame (a chair's frame) stays a part
    let s = run_at("frame = box(2, 2, 1)\nseat = box(1, 1, 1) | on(frame)", clip).unwrap();
    assert_eq!(s.get_part("seat").unwrap().aabb().min.z, 0.5);
    // a macro may take a helper's name
    assert_eq!(num("def lerp(a) = 2 * a\nv = lerp(4)"), 8.0);
}

#[test]
fn motion_helpers() {
    assert_eq!(num("v = lerp(2, 4, 0.25)"), 2.5);
    assert_eq!(num("v = lerp(a=0, b=10, x=0.5)"), 5.0);
    assert_eq!(num("v = ease(0.25)"), 0.15625);
    assert_eq!(num("v = ease(-1) + 10 * ease(2)"), 10.0);
    assert_eq!(num("v = ease(0.5)"), 0.5);
    assert_eq!(num("v = pingpong(0.25)"), 0.25);
    assert_eq!(num("v = pingpong(1.5)"), 0.5);
    assert_eq!(num("v = pingpong(2) + pingpong(-0.5)"), 0.5);
    assert_eq!(num("v = wave()"), 0.0);
    // a quarter of the 2 s clip in: sin(pi / 2)
    let s = run_at("v = wave()", Clock { frame: 12, frames: 48, fps: 24.0 }).unwrap();
    assert!((s.get_scalar("v").unwrap() - 1.0).abs() < 1e-12);
    let s = run_at("v = wave(4)", Clock { frame: 24, frames: 48, fps: 24.0 }).unwrap();
    assert!((s.get_scalar("v").unwrap() - 1.0).abs() < 1e-12);
    assert!(err("v = wave(0)").contains("period"), "{}", err("v = wave(0)"));
}

#[test]
fn animate_records_the_request_for_this_run_only() {
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, "animate(96, 30)\nb = box(1, 1, 1)").unwrap();
    let r = s.anim.request.expect("animate() was seen");
    assert_eq!((r.frames, r.fps, r.turntable), (Some(96), Some(30.0), false));
    eval_script(&mut s, Dialect::Pipe, "c = box(1, 1, 1)").unwrap();
    assert!(s.anim.request.is_none(), "a later run without animate() is a still");

    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, "animate(seconds=1.5, turntable=true)").unwrap();
    let plan = Plan::resolve(&Request::default(), s.anim.request.as_ref()).unwrap();
    assert_eq!((plan.frames, plan.fps, plan.turntable), (36, 24.0, true));

    for (src, want) in [
        ("animate(frames=0)", "1..3000"),
        ("animate(frames=2.5)", "whole"),
        ("animate(frames=10, seconds=1)", "seconds"),
        ("animate(fps=500)", "out of range"),
        ("animate(frames=100000)", "1..3000"),
    ] {
        let e = err(src);
        assert!(e.contains(want), "{src}: {e}");
    }
}

fn opts(size: usize) -> FrameOpts {
    FrameOpts {
        all: true,
        raster: true,
        view: "iso".into(),
        size,
        mode: RenderMode::Default,
        camera: None,
        studio: None,
        max_bytes: 0,
        max_faces: 0,
    }
}

/// Frame 0 the way the CLI and MCP server run it, then the clip.
fn clip(src: &str, cli: Request, size: usize) -> Result<Frames, String> {
    clip_with(src, cli, opts(size))
}

fn clip_with(src: &str, cli: Request, opts: FrameOpts) -> Result<Frames, String> {
    let base = Scene::new();
    let mut frame0 = base.clone();
    eval_script(&mut frame0, Dialect::Pipe, src)?;
    let plan = Plan::resolve(&cli, frame0.anim.request.as_ref())?;
    let script = Script { src, dialect: Dialect::Pipe, unit: None };
    render_clip(&base, &frame0, Some(script), &plan, &opts, &[], &|_| {})
}

#[test]
fn a_clip_has_one_frame_per_step_and_is_deterministic() {
    let src = "units(\"mm\")\nanimate(frames=6)\narm = box(40, 4, 4, at=(20, 0, 2)) | rot(0, 0, 60 * frame)\nhub = cyl(5, 6)";
    let a = clip(src, Request::default(), 128).unwrap();
    assert_eq!(a.raster.len(), 6);
    assert!(a.raster.iter().all(|f| (f.w, f.h) == (128, 128)));
    assert!(a.raster[1] != a.raster[0], "the arm moves");
    assert!(a.notes.is_empty(), "{:?}", a.notes);
    let b = clip(src, Request::default(), 128).unwrap();
    assert!(a.raster == b.raster, "same script, same frames");
    // the command line wins over animate(frames=6)
    let c = clip(src, Request { frames: Some(3), ..Request::default() }, 128).unwrap();
    assert_eq!(c.raster.len(), 3);
}

#[test]
fn frame_zero_of_a_clip_matches_the_still() {
    // a clip of a part that does not move is framed like the still preview of the same view
    let src = "units(\"mm\")\nanimate(frames=3)\nb = box(40, 20, 10) | rot(0, 0, 30)";
    let frames = clip(src, Request::default(), 256).unwrap();
    assert_eq!(frames.notes.len(), 1, "all frames equal is noted");
    assert!(frames.notes[0].contains("all 3 frames are the same"), "{:?}", frames.notes);
    let s = run(src).unwrap();
    let still = codesculpt_core::render::render_view_png_bytes(&s.merged_scene_mesh().unwrap(), 256, "iso").unwrap();
    let still = RgbFrame::from_png(&still).unwrap();
    let first = &frames.raster[0];
    assert_eq!((first.w, first.h), (still.w, still.h));
    let diff: u64 = first.rgb.iter().zip(&still.rgb).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    let mean = diff as f64 / first.rgb.len() as f64;
    assert!(mean < 1.5, "frame 0 differs from the still by {mean:.2} per channel");
}

#[test]
fn a_failing_frame_names_its_number_and_a_fix() {
    let e = clip("units(\"mm\")\nanimate(frames=10)\nb = box(10, 10, 10 - 2 * frame)", Request::default(), 64).unwrap_err();
    assert!(e.starts_with("frame 5 (t=0.208 s): "), "{e}");
    assert!(e.contains("fix:"), "{e}");
}

#[test]
fn turntable_turns_a_still_script_and_warnings_are_given_once() {
    let src = "units(\"mm\")\nb = box(40, 20, 10) | color(1.5, 0.2, 0.2)";
    let turn = clip(src, Request { frames: Some(4), turntable: true, ..Request::default() }, 96).unwrap();
    assert_eq!(turn.raster.len(), 4);
    assert!(turn.raster[1] != turn.raster[0]);
    assert!(turn.notes.is_empty(), "a turntable is never 'all the same': {:?}", turn.notes);

    // a warning that changes every frame is listed once per text, never once per frame twice
    let src = "units(\"mm\")\nanimate(frames=4)\nb = box(10, 10, 10) | color(1 + frame, 0.2, 0.2)";
    let mut frame0 = Scene::new();
    let obs = eval_script(&mut frame0, Dialect::Pipe, src).unwrap();
    let frames = clip(src, Request::default(), 64).unwrap();
    let mut unique = frames.warnings.clone();
    unique.dedup();
    assert_eq!(unique, frames.warnings);
    assert!(frames.warnings.iter().all(|w| !obs.warnings.contains(w)), "frame 0's warnings are not repeated");
}

#[test]
fn guards_refuse_clips_that_are_too_big() {
    let src = "animate(frames=3000)\nb = box(1, 1, 1) | rot(0, 0, t)";
    let e = clip(src, Request::default(), 2048).unwrap_err();
    assert!(e.contains("memory") && e.contains("--size"), "{e}");
}

#[test]
fn a_script_camera_is_re_evaluated_per_frame_and_a_named_view_wins() {
    // camera(dir=...) moving with t orbits the model; each frame is the still of that moment
    let src = "units(\"mm\")\nanimate(frames=4)\nb = box(40, 20, 10) | color(0.8, 0.3, 0.2)\ncamera(dir=(cos(pi * t), sin(pi * t), 0.5))";
    let auto = FrameOpts { view: "auto".into(), ..opts(160) };
    let frames = clip_with(src, Request::default(), auto).unwrap();
    assert_eq!(frames.raster.len(), 4);
    assert_eq!((frames.raster[0].w, frames.raster[0].h), (160, 124), "a camera frame is size x 7/9 size");
    assert!(frames.raster[1] != frames.raster[0], "the camera moves");
    for k in [0u32, 2] {
        let s = run_at(src, Clock { frame: k, frames: 4, fps: 24.0 }).unwrap();
        let still = s.render_preview_scene_view_bytes(160, "auto").unwrap();
        let still = RgbFrame::from_png(&still).unwrap();
        assert!(still == frames.raster[k as usize], "frame {k} differs from the still through the same camera");
    }
    // a named view wins over the script's camera: the box never moves, so every frame is the same
    let iso = clip_with(src, Request::default(), FrameOpts { view: "iso".into(), ..opts(160) }).unwrap();
    assert_eq!((iso.raster[0].w, iso.raster[0].h), (160, 160));
    assert!(iso.notes.iter().any(|n| n.contains("are the same")), "{:?}", iso.notes);
    // view 'camera' needs a camera
    let e = clip_with("animate(frames=2)\nb = box(1, 1, t + 1)", Request::default(), FrameOpts { view: "camera".into(), ..opts(128) })
        .unwrap_err();
    assert!(e.contains("needs a camera"), "{e}");
}

#[test]
fn a_turntable_with_a_script_camera_orbits_the_camera() {
    let src = "units(\"mm\")\nb = box(40, 20, 10)\ncamera(\"iso\")";
    let turn = Request { frames: Some(4), turntable: true, ..Request::default() };
    let frames = clip_with(src, turn, FrameOpts { view: "auto".into(), ..opts(160) }).unwrap();
    assert_eq!(frames.raster.len(), 4);
    assert_eq!(frames.raster[0].h, 124, "drawn through the script camera");
    assert!(frames.raster[1] != frames.raster[0]);
    // half a turn round a box that is symmetric under a half turn looks the same
    assert!(frames.raster[2] == frames.raster[0], "the camera orbits the parts' centre");
}

#[test]
fn a_frame_over_the_face_limit_is_refused() {
    let src = "animate(frames=4)\nb = sphere(1, segs=8 + 8 * frame)";
    let e = clip_with(src, Request::default(), FrameOpts { max_faces: 300, ..opts(128) }).unwrap_err();
    assert!(e.starts_with("frame ") && e.contains("over the limit of 300 per frame"), "{e}");
}
