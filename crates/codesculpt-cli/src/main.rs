//! codesculpt: Unix-composable headless 3D modeling CLI for AI agents.
//!
//! Usage:
//!   codesculpt eval [--dialect pipe|compact] [--unit m|cm|mm|um|in|ft] [--set NAME=VALUE]... [--strict|--no-strict] [--max-faces N] [--no-fs] [--allow-import-dir DIR] [--json] [--scene] [--pivot origin|center|base] [--smooth DEG] [--obj-up y|z] [--out FILE] [--render PNG] [--mode section|wire|scale] [--draw SVG|PDF] [file|-]
//!   codesculpt render [--scene] [--no-fs] [--allow-import-dir DIR] [--size 512] [--view quad|front|back|right|left|top|iso|camera] [--mode section|wire|scale] --out preview.png [file|-]
//!   codesculpt draw [--scene] [--no-fs] [--allow-import-dir DIR] --out blueprint.svg|.pdf [file|-]
//!   codesculpt inspect [--unit m|cm|mm|um|in|ft] [--yup|--no-yup] [--json] [--full] <file.(glb|gltf|3mf|obj|stl|ply|off)>
//!   codesculpt convert IN OUT [--from UNIT] [--to UNIT] [--scene] [--yup|--no-yup] [--force]
//!   codesculpt spec [--dialect pipe|compact] [--topic TOPIC] [--gbnf]
//!   codesculpt from-blender FILE.blend [-o OUT.sculpt] [--assets DIR] [--unit mm] [--scale K] [--blender PATH]
//!   codesculpt doctor [--json]
//!   codesculpt version | --version | -V

mod blend_script;
mod convert_cmd;
mod customize;
mod doctor;
mod from_blender;
mod slice_cmd;
mod view_cmd;
use codesculpt_core::render::RenderMode;
use codesculpt_core::{LintOptions, LintProfile, MeshInvariants, Scene, Unit};
use codesculpt_lang::{
    eval_script_opts, spec_topic, Dialect, EvalOptions, ExpectReport, SPEC_COMPACT, SPEC_PIPE, SPEC_PIPE_GBNF,
};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process;

mod camera;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Write one line to stdout, returning `false` cleanly when a downstream pipe (`head`, `grep -q`, etc.) closes early.
fn write_stdout_line(line: &str) -> bool {
    let mut out = io::stdout().lock();
    match writeln!(out, "{line}").and_then(|()| out.flush()) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => false,
        Err(e) => {
            eprintln!("ERR: stdout write failed: {e}");
            process::exit(1);
        }
    }
}

/// One usage line per subcommand: `codesculpt --help` lists them all, `codesculpt CMD --help` prints one.
const USAGES: &[(&str, &str)] = &[
    ("eval", "codesculpt eval [--scene] [--terse] [--set NAME=VALUE]... [--out FILE]... [--render PNG|GIF|Y4M] [--frames N] [--fps F] [--turntable] [--spp N] [--view VIEW] [--size 512] [--mode section|wire|scale] [--draw SVG|PDF] [--unit UNIT] [--strict|--no-strict] [--max-faces N] [--no-fs] [--allow-import-dir DIR] [--critique] [--profile general|mechanical|print] [--min-wall LEN] [--raw-box] [--pivot origin|center|base] [--smooth DEG] [--obj-up y|z] [--print [PRINTER[/MATERIAL]]] [--strict-expect] [--json] [--dialect pipe|compact] [file|-]"),
    ("lint", "codesculpt lint [--unit UNIT] [--profile general|mechanical|print] [--strict|--no-strict] [--max-faces N] [--no-fs] [--allow-import-dir DIR] [--raw-box] [--contact-tolerance LEN] [--min-wall LEN] [--report-disjoint] [--json] [--dialect pipe|compact] [file|-]"),
    ("render", "codesculpt render [--scene] [--no-fs] [--allow-import-dir DIR] [--size 512] [--view quad|front|back|right|left|top|iso|camera] [--mode section|wire|scale] [--camera FILE] [--frames N] [--fps F] [--turntable] --out preview.png|clip.gif|clip.y4m [file|-]"),
    ("view", view_cmd::USAGE),
    ("slice", slice_cmd::USAGE),
    ("from-blender", from_blender::USAGE),
    ("draw", "codesculpt draw [--scene] [--no-fs] [--allow-import-dir DIR] --out blueprint.svg|.pdf [file|-]"),
    ("inspect", "codesculpt inspect [--unit m|cm|mm|um|in|ft] [--yup|--no-yup] [--json] [--full] <file.(glb|gltf|3mf|obj|stl|ply|off)>"),
    ("convert", convert_cmd::USAGE),
    ("spec", "codesculpt spec [--dialect pipe|compact] [--topic maker|deform|curves|uv|remesh|scene] [--gbnf]"),
    ("doctor", doctor::USAGE),
    ("version", "codesculpt version | --version | -V"),
];

const KEY_OPTIONS: &str = "KEY OPTIONS:\n\
  --scene               Export/render/draw ALL named parts together\n\
                        (default without --scene exports ONLY the last-modified part)\n\
  --set NAME=VALUE      Value for the script's param(\"NAME\", ...) instead of its default; repeat\n\
                        for several (out-of-range numbers are clamped with a WARN). With params,\n\
                        --out x.html writes a customizer page (sliders, live updates, downloads)\n\
                        in builds with --features customizer (else the plain viewer)\n\
  --out, -o FILE        Export (.glb .obj .stl .3mf .step .blend .ply .off .amf .x3d .dae .usda .usdz, .bambu.3mf\n\
                        multi-colour project for Bambu/Orca/Prusa, .html 3D viewer, .studio.png photo, .png\n\
                        preview); repeat for several files\n\
  --render PNG          Render studio preview PNG (combine with --scene for full assembly)\n\
  --view VIEW           Preview angle: quad|front|back|right|left|top|iso|camera (default: the
                        script's camera() if it has one, else quad); a named view wins over camera()\n\
  --size PX             Preview PNG size in pixels (default: 512)\n\
  --mode MODE           Native PNG critique mode: section|wire|scale (scale needs orthographic)\n\
  --camera FILE         Render one JSON camera frame (eye, target, up, width, height,\n\
                        and ortho_height or fov_y_degrees)\n\
  --draw SVG|PDF        Emit 3-view orthographic blueprint SVG, or an A4 PDF of it (combine with --scene for full assembly)\n\
  --render x.gif        Animation (script `animate(frames=48, fps=24)`, time t/frame): looping GIF;\n\
                        x.y4m video (ffmpeg -i x.y4m x.mp4); x.png -> x_0000.png...; x.studio.gif\n\
                        path-traced; default 480 px, camera() else iso, 16 spp; other --out files get frame 0\n\
  --frames N, --fps F   Clip length and rate (win over animate(...); default 48 at 24 fps)\n\
  --turntable           Spin everything one full turn over the clip (no script change)\n\
  --unit, -u UNIT       Model unit: m|cm|mm|um|in|ft (default: m)\n\
  --strict/--no-strict  Enforce watertight manifold geometry (default: --strict)\n\
  --max-faces N         Per-part face budget; 0 disables it (default: 200000)\n\
  --no-fs               Disable filesystem imports (load/outline/heightmap/font files)\n\
  --allow-import-dir D  Only allow filesystem imports inside directory D\n\
                        (relative asset paths in a script FILE resolve from the script's folder;\n\
                        stdin scripts resolve them from the current directory)\n\
  --terse               One short line per healthy part (fewer tokens); env CODESCULPT_TERSE=1\n\
  --render x.studio.png Path-traced studio still (also --out x.studio.png); --spp N (default 64),\n\
                        --view iso|front|top..., --size W, --bg light|dark; env CODESCULPT_SPP,\n\
                        CODESCULPT_STUDIO_SIZE=WxH, CODESCULPT_STUDIO_BG=dark\n\
  --critique            Run deterministic craftsmanship lint & assembly contact checks\n\
  --contact-tolerance L Absolute NEAR_GAP window in model units\n\
                        (default: 3e-4 * each pair's bounding-box diagonal, 5e-4 with --profile mechanical|print)\n\
  --min-wall LEN        Absolute minimum measured wall p01 in model units (default: disabled;\n\
                        faceted curved walls can measure slightly below their nominal thickness)\n\
  --report-disjoint     Also list DISJOINT pairs in the contact graph\n\
  --json                Emit machine-readable JSON observation to stdout\n\
  --print [P[/M]]       Append a one-line printability check of every part on the plate\n\
                        (default a1/pla; e.g. --print p1s/petg): `PRINT a1/pla: ok` or the issues\n\
  --strict-expect       A failed expect() check is an error (exit 4, nothing written);\n\
                        default: report `EXPECT FAIL line N: ...` and carry on\n\
  --pivot MODE          glTF node origin for every part: origin|center|base (default: origin)\n\
  --smooth DEG          Default auto-smooth angle for parts that never call smooth()/flat() (0 = flat)\n\
  --obj-up y|z          Up axis of .obj exports: y for Blender/three.js, z as modelled (default: z)";

const EXIT_CODES: &str = "EXIT CODES:\n\
  0  Success\n\
  1  Script, I/O, or export error\n\
  2  Invalid CLI usage or flag\n\
  3  Strict manifold/invariant check failed\n\
  4  An expect() check failed with --strict-expect";

fn print_help() {
    let usage: Vec<&str> = USAGES.iter().map(|(_, u)| *u).collect();
    write_stdout_line(&format!(
        "codesculpt {VERSION} — pure-Rust headless 3D polyhedral modeling engine for AI agents\n\
         \n\
         USAGE:\n\
         {}\n\
           codesculpt --help | codesculpt COMMAND --help\n\
         \n\
         {KEY_OPTIONS}\n\
         \n\
         EXAMPLES:\n\
           codesculpt eval --scene --out scene.glb --render preview.png scene.sculpt\n\
           codesculpt spec --topic deform     # also: curves, uv, remesh, scene\n\
           codesculpt convert part.stl part.usdz --to m\n\
         \n\
         {EXIT_CODES}",
        usage.join("\n")
    ));
}

/// `codesculpt CMD --help`: that subcommand's usage (plus the shared options for script commands).
fn print_command_help(cmd: &str) {
    let Some((_, usage)) = USAGES.iter().find(|(c, _)| *c == cmd) else {
        print_help();
        return;
    };
    let mut text = format!("USAGE:\n  {usage}\n");
    if matches!(cmd, "eval" | "lint" | "render" | "draw") {
        text.push_str(&format!("\n{KEY_OPTIONS}\n\n{EXIT_CODES}\n"));
    }
    text.push_str("\nRun `codesculpt --help` for every subcommand.");
    write_stdout_line(&text);
}

/// Canonical `--view` name, or `None` for an unknown view. Accepts the native renderer's aliases
/// (`f`, `all`, `hero`, ...) so the studio renderer, which only knows the long names, gets one too.
fn canonical_view(v: &str) -> Option<&'static str> {
    Some(match v.to_ascii_lowercase().as_str() {
        "quad" | "all" => "quad",
        "front" | "f" => "front",
        "back" | "b" => "back",
        "right" | "r" => "right",
        "left" | "l" => "left",
        "top" | "t" => "top",
        "iso" | "hero" => "iso",
        // the script's camera(): `auto` falls back to quad without one, `camera` requires it
        "auto" => "auto",
        "camera" | "cam" => "camera",
        _ => return None,
    })
}

/// One path per output flag: a repeated `--out`/`--render`/`--draw` used to drop the earlier path
/// silently (upstream PR #136); now it is a usage error.
fn set_once(slot: &mut Option<PathBuf>, flag: &str, path: &str) {
    if let Some(prev) = slot {
        eprintln!("ERR: {flag} given more than once ('{}' and '{path}'); pass one path per output", prev.display());
        process::exit(2);
    }
    *slot = Some(PathBuf::from(path));
}

// A following flag cannot be an option value. Leave negative numbers and "-" alone.
fn option_value(args: &[String], i: usize) -> Option<&str> {
    let value = args.get(i + 1)?;
    if value.starts_with("--") || matches!(value.as_bytes(), [b'-', c] if c.is_ascii_alphabetic()) {
        return None;
    }
    Some(value)
}

fn set_input_file(input: &mut Option<String>, arg: &str) {
    if input.is_some() {
        eprintln!("ERR: unexpected extra input file '{arg}' (only one script file is accepted)");
        process::exit(2);
    }
    *input = Some(arg.to_string());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print_help();
        return;
    }
    // `codesculpt help [CMD]` and `codesculpt CMD ... --help|-h` print usage and exit 0
    if args[0] == "help" {
        match args.get(1) {
            Some(cmd) => print_command_help(cmd),
            None => print_help(),
        }
        return;
    }
    if USAGES.iter().any(|(c, _)| *c == args[0]) && args[1..].iter().any(|a| a == "--help" || a == "-h") {
        print_command_help(&args[0]);
        return;
    }

    match args[0].as_str() {
        "version" | "--version" | "-V" => {
            write_stdout_line(&format!("codesculpt {VERSION}"));
            return;
        }
        "doctor" => process::exit(doctor::run(&args[1..])),
        "spec" => {
            let mut dialect = Dialect::Pipe;
            let mut gbnf = false;
            let mut topic: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--dialect" | "-d" => {
                        if option_value(&args, i).is_none() {
                            eprintln!("ERR: --dialect requires value (pipe|compact)");
                            process::exit(2);
                        }
                        dialect = Dialect::parse_name(&args[i + 1]).unwrap_or_else(|e| {
                            eprintln!("ERR: {e}");
                            process::exit(2);
                        });
                        i += 2;
                    }
                    "--topic" | "-t" => {
                        if option_value(&args, i).is_none() {
                            eprintln!("ERR: --topic requires value (maker|deform|curves|uv|remesh|scene)");
                            process::exit(2);
                        }
                        topic = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--gbnf" => {
                        gbnf = true;
                        i += 1;
                    }
                    arg if arg.starts_with('-') => {
                        eprintln!("ERR: unknown flag '{arg}' for `codesculpt spec`. Run `codesculpt spec --help`.");
                        process::exit(2);
                    }
                    arg if topic.is_none() => {
                        topic = Some(arg.to_string());
                        i += 1;
                    }
                    arg => {
                        eprintln!("ERR: unexpected argument '{arg}' for `codesculpt spec`. Run `codesculpt spec --help`.");
                        process::exit(2);
                    }
                }
            }
            if let Some(t) = topic {
                match spec_topic(&t) {
                    Ok(s) => {
                        write_stdout_line(s);
                    }
                    Err(e) => {
                        eprintln!("ERR: {e}");
                        process::exit(2);
                    }
                }
            } else if gbnf {
                write_stdout_line(SPEC_PIPE_GBNF);
            } else {
                write_stdout_line(match dialect {
                    Dialect::Pipe => SPEC_PIPE,
                    Dialect::Compact => SPEC_COMPACT,
                });
            }
            return;
        }
        "inspect" => {
            let mut unit = Unit::default();
            let mut as_json = false;
            let mut full = false;
            let mut yup: Option<bool> = None;
            let mut mesh_file: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--unit" | "-u" => {
                        if option_value(&args, i).is_none() {
                            eprintln!("ERR: --unit requires value (m|cm|mm|um|in|ft)");
                            process::exit(2);
                        }
                        unit = Unit::parse(&args[i + 1]).unwrap_or_else(|e| {
                            eprintln!("ERR: {e}");
                            process::exit(2);
                        });
                        i += 2;
                    }
                    "--json" => {
                        as_json = true;
                        i += 1;
                    }
                    "--full" => {
                        full = true;
                        i += 1;
                    }
                    "--yup" => {
                        yup = Some(true);
                        i += 1;
                    }
                    "--no-yup" => {
                        yup = Some(false);
                        i += 1;
                    }
                    arg if arg.starts_with('-') => {
                        eprintln!("ERR: unknown flag '{arg}' for `codesculpt inspect`. Run `codesculpt inspect --help`.");
                        process::exit(2);
                    }
                    arg if mesh_file.is_none() => {
                        mesh_file = Some(arg.to_string());
                        i += 1;
                    }
                    arg => {
                        eprintln!("ERR: unexpected extra argument '{arg}' for `codesculpt inspect`");
                        process::exit(2);
                    }
                }
            }
            let Some(path_str) = mesh_file else {
                eprintln!("ERR: `codesculpt inspect` requires a mesh file ({})", codesculpt_core::import::IMPORT_EXTS);
                process::exit(2);
            };
            let path = PathBuf::from(&path_str);
            if let (Some(_), Some(format)) = (yup, codesculpt_core::import::yup_ignored_format(&path_str)) {
                eprintln!("WARN: --yup/--no-yup has no effect on {format} files, which are read as written (Z-up); it applies to .glb, .gltf and .obj");
            }
            let t0 = std::time::Instant::now();
            let mut scene = Scene::new();
            scene.unit = unit;
            // A GLB with several nodes is welded node by node, as `eval --scene` wrote it, so two
            // parts that touch do not share a vertex and each node is checked on its own.
            let is_glb = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("glb") || e.eq_ignore_ascii_case("gltf"));
            let is_3mf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("3mf"));
            // a multi-plate slicer project is read plate by plate, laid left to right: say so
            let mut plates: Option<(usize, String)> = None;
            let loaded = match is_glb.then(|| scene.load_glb_parts(&path_str, yup)) {
                _ if is_3mf => scene.load_3mf(&path_str, None).and_then(|r| {
                    if r.plates > 1 {
                        let file = path.file_name().and_then(|n| n.to_str()).unwrap_or(&path_str);
                        plates = Some((r.plates, codesculpt_core::import_3mf::plates_note(file, r.plates, r.plate_step, unit)));
                    }
                    let mut it = r.parts.into_iter().map(|(_, m)| m);
                    let mut mesh = it.next().ok_or("3MF has no mesh objects")?;
                    for m in it {
                        mesh.append_mesh(&m);
                    }
                    Ok((mesh, Vec::new()))
                }),
                Some(Ok(parts)) if parts.len() > 1 => {
                    let mut mesh = parts[0].1.clone();
                    for (_, part) in &parts[1..] {
                        mesh.append_mesh(part);
                    }
                    Ok((mesh, parts))
                }
                _ => scene.load_asset_mesh_with_opts(&path_str, yup).map(|mesh| (mesh, Vec::new())),
            };
            match loaded {
                Ok((mesh, parts)) => {
                    let inv = MeshInvariants::compute(&mesh);
                    let part_invs: Vec<(String, MeshInvariants)> =
                        parts.iter().map(|(n, m)| (n.clone(), MeshInvariants::compute(m))).collect();
                    // planes and cylinders cost ~25 us a face on big organic meshes: bounded
                    // unless --full (a 4.85M-triangle plate took 2.5 min)
                    let limit = (!full).then_some(codesculpt_core::features::FEATURE_FACE_LIMIT);
                    let feats = codesculpt_core::features::extract_features_bounded(&mesh, limit);
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    let name = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("mesh");
                    // One line per node; the tags line is left out, it only repeats `imported`.
                    let part_lines: String = part_invs
                        .iter()
                        .filter_map(|(n, i)| Some(format!("\n  {}", i.summary_line(n).lines().next()?)))
                        .collect();
                    let plate_line = plates.as_ref().map(|(_, n)| format!("\nNOTE: {n}")).unwrap_or_default();
                    let text = format!(
                        "OK [{ms:.2}ms]\n{}{part_lines}\n{}{plate_line}",
                        inv.summary_line(name),
                        feats.summary(name, unit)
                    );
                    if as_json {
                        let mut report = serde_json::json!({
                            "ok": true,
                            "elapsed_ms": ms,
                            "part": name,
                            "unit": unit.symbol(),
                            "invariants": inv,
                            "features": feats,
                            "text": text,
                        });
                        if let Some((n, _)) = &plates {
                            report["plates"] = serde_json::json!(n);
                        }
                        if !part_invs.is_empty() {
                            report["parts"] = part_invs
                                .iter()
                                .map(|(n, i)| serde_json::json!({ "name": n, "invariants": i }))
                                .collect();
                        }
                        write_stdout_line(&report.to_string());
                    } else {
                        write_stdout_line(&text);
                    }
                }
                Err(e) => {
                    if as_json {
                        write_stdout_line(&serde_json::json!({ "ok": false, "error": e }).to_string());
                    } else {
                        eprintln!("ERR: {e}");
                    }
                    process::exit(1);
                }
            }
            return;
        }
        "slice" => {
            slice_cmd::run(&args[1..]);
            return;
        }
        "view" => {
            view_cmd::run(&args[1..]);
            return;
        }
        "from-blender" => {
            from_blender::run(&args[1..]);
            return;
        }
        "convert" => {
            convert_cmd::run(&args[1..]);
            return;
        }
        "eval" | "lint" | "render" | "draw" => {}
        other => {
            eprintln!("ERR: unknown subcommand '{other}'. Run `codesculpt --help`.");
            process::exit(2);
        }
    }

    let is_lint_cmd = args[0] == "lint";
    let is_render_cmd = args[0] == "render";
    let is_draw_cmd = args[0] == "draw";
    let mut dialect = Dialect::Pipe;
    let mut unit: Option<Unit> = None;
    let mut export_settings = codesculpt_core::ExportSettings::default();
    let mut strict = true;
    let mut allow_fs_import = true;
    let mut terse = std::env::var("CODESCULPT_TERSE").is_ok_and(|v| v == "1");
    let mut max_faces: Option<usize> = None;
    let mut studio_spp: Option<usize> = None;
    let mut studio_bg: Option<codesculpt_core::studio::Backdrop> = None;
    let mut fs_import_root: Option<PathBuf> = None;
    let mut critique = is_lint_cmd;
    let mut lint_profile = LintProfile::General;
    let mut include_raw_box = false;
    let mut contact_tolerance: Option<f64> = None;
    let mut min_wall: Option<f64> = None;
    let mut report_disjoint = false;
    let mut as_json = false;
    let mut export_scene = false;
    let mut out_paths: Vec<PathBuf> = Vec::new();
    let mut render_path: Option<PathBuf> = None;
    let mut draw_path: Option<PathBuf> = None;
    let mut render_size: usize = 512;
    // `auto`: the script's camera() when it has one, else the quad sheet (the studio: iso)
    let mut render_view: String = "auto".into();
    let mut camera_path = None;
    let mut render_mode: Option<RenderMode> = None;
    let mut preset_option = false;
    let mut view_given = false;
    let mut size_given = false;
    let mut anim_cli = codesculpt_core::anim::Request::default();
    let mut in_file: Option<String> = None;
    let mut print_spec: Option<String> = None;
    let mut strict_expect = false;
    let mut options_ended = false;
    let mut param_overrides = std::collections::BTreeMap::new();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--" if !options_ended => {
                options_ended = true;
                i += 1;
            }
            arg if options_ended => {
                set_input_file(&mut in_file, arg);
                i += 1;
            }
            "--dialect" | "-d" => {
                if option_value(&args, i).is_none() {
                    eprintln!("ERR: --dialect requires value (pipe|compact)");
                    process::exit(2);
                }
                dialect = Dialect::parse_name(&args[i + 1]).unwrap_or_else(|e| {
                    eprintln!("ERR: {e}");
                    process::exit(2);
                });
                i += 2;
            }
            "--unit" | "-u" => {
                if option_value(&args, i).is_none() {
                    eprintln!("ERR: --unit requires value (m|cm|mm|um|in|ft)");
                    process::exit(2);
                }
                unit = Some(Unit::parse(&args[i + 1]).unwrap_or_else(|e| {
                    eprintln!("ERR: {e}");
                    process::exit(2);
                }));
                i += 2;
            }
            "--out" | "-o" => {
                if option_value(&args, i).is_none() {
                    eprintln!("ERR: --out requires path");
                    process::exit(2);
                }
                if is_render_cmd {
                    set_once(&mut render_path, &args[i], &args[i + 1]);
                } else if is_draw_cmd {
                    set_once(&mut draw_path, &args[i], &args[i + 1]);
                } else {
                    // eval: one --out per file (a.3mf, a.html, a.studio.png ...); the same path twice is an error
                    let p = PathBuf::from(&args[i + 1]);
                    if out_paths.contains(&p) {
                        eprintln!("ERR: --out '{}' given more than once", p.display());
                        process::exit(2);
                    }
                    out_paths.push(p);
                }
                i += 2;
            }
            "--render" => {
                if option_value(&args, i).is_none() {
                    eprintln!("ERR: --render requires PNG path");
                    process::exit(2);
                }
                set_once(&mut render_path, "--render", &args[i + 1]);
                i += 2;
            }
            "--draw" => {
                if option_value(&args, i).is_none() {
                    eprintln!("ERR: --draw requires an SVG or PDF path");
                    process::exit(2);
                }
                set_once(&mut draw_path, "--draw", &args[i + 1]);
                i += 2;
            }
            "--camera" if is_render_cmd => {
                camera_path = Some(PathBuf::from(option_value(&args, i).unwrap_or_else(|| {
                    eprintln!("ERR: --camera requires a JSON file");
                    process::exit(2)
                })));
                i += 2;
            }
            "--size" => {
                preset_option = true;
                size_given = true;
                if option_value(&args, i).is_none() {
                    eprintln!("ERR: --size requires pixel integer");
                    process::exit(2);
                }
                render_size = args[i + 1].parse::<u32>().unwrap_or_else(|_| {
                    eprintln!("ERR: invalid --size '{}': expected positive integer up to 4294967295", args[i + 1]);
                    process::exit(2);
                }) as usize;
                if render_size == 0 {
                    eprintln!("ERR: invalid --size '0': expected positive integer");
                    process::exit(2);
                }
                i += 2;
            }
            "--view" => {
                preset_option = true;
                view_given = true;
                if option_value(&args, i).is_none() {
                    eprintln!("ERR: --view requires value (quad|front|back|right|left|top|iso|camera)");
                    process::exit(2);
                }
                // validated here: the studio renderer would silently fall back to iso
                render_view = canonical_view(&args[i + 1])
                    .unwrap_or_else(|| {
                        eprintln!(
                            "ERR: invalid --view '{}': expected quad|front|back|right|left|top|iso|camera",
                            args[i + 1]
                        );
                        process::exit(2);
                    })
                    .to_string();
                i += 2;
            }
            "--mode" => {
                if option_value(&args, i).is_none() {
                    eprintln!("ERR: --mode requires value (section|wire|scale)");
                    process::exit(2);
                }
                render_mode = Some(RenderMode::parse(&args[i + 1]).unwrap_or_else(|e| {
                    eprintln!("ERR: --mode: {e}");
                    process::exit(2);
                }));
                i += 2;
            }
            "--strict" => {
                strict = true;
                i += 1;
            }
            "--frames" => {
                let n = option_value(&args, i).and_then(|v| v.parse::<u32>().ok()).unwrap_or_else(|| {
                    eprintln!("ERR: --frames needs a whole number of frames (1..{})", codesculpt_core::anim::MAX_FRAMES);
                    process::exit(2)
                });
                anim_cli.frames = Some(n);
                i += 2;
            }
            "--fps" => {
                let f = option_value(&args, i).and_then(|v| v.parse::<f64>().ok()).unwrap_or_else(|| {
                    eprintln!("ERR: --fps needs frames per second (e.g. 24)");
                    process::exit(2)
                });
                anim_cli.fps = Some(f);
                i += 2;
            }
            "--turntable" => {
                anim_cli.turntable = true;
                i += 1;
            }
            "--no-strict" => {
                strict = false;
                i += 1;
            }
            "--strict-expect" => {
                strict_expect = true;
                i += 1;
            }
            "--no-fs" => {
                allow_fs_import = false;
                i += 1;
            }
            "--terse" => {
                terse = true;
                i += 1;
            }
            "--spp" => {
                studio_spp = Some(args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or_else(|| {
                    eprintln!("ERR: --spp needs a whole number of samples per pixel");
                    process::exit(2)
                }));
                i += 2;
            }
            "--bg" => {
                studio_bg = Some(option_value(&args, i).and_then(codesculpt_core::studio::Backdrop::parse).unwrap_or_else(|| {
                    eprintln!("ERR: --bg needs light or dark (studio backdrop for .studio.png)");
                    process::exit(2)
                }));
                i += 2;
            }
            "--max-faces" => {
                if option_value(&args, i).is_none() {
                    eprintln!("ERR: --max-faces requires face count integer");
                    process::exit(2);
                }
                max_faces = Some(args[i + 1].parse().unwrap_or_else(|_| {
                    eprintln!("ERR: invalid --max-faces '{}': expected non-negative integer", args[i + 1]);
                    process::exit(2);
                }));
                i += 2;
            }
            "--allow-import-dir" | "--fs-root" => {
                if option_value(&args, i).is_none() {
                    eprintln!("ERR: {} requires a directory path", args[i]);
                    process::exit(2);
                }
                fs_import_root = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--critique" => {
                critique = true;
                i += 1;
            }
            "--profile" => {
                if option_value(&args, i).is_none() {
                    eprintln!("ERR: --profile requires value (general|mechanical|print)");
                    process::exit(2);
                }
                lint_profile = LintProfile::parse(&args[i + 1]).unwrap_or_else(|e| {
                    eprintln!("ERR: {e}");
                    process::exit(2);
                });
                critique = true;
                i += 2;
            }
            "--raw-box" => {
                include_raw_box = true;
                i += 1;
            }
            "--contact-tolerance" => {
                if option_value(&args, i).is_none() {
                    eprintln!("ERR: --contact-tolerance requires a length in model units");
                    process::exit(2);
                }
                match args[i + 1].parse::<f64>() {
                    Ok(t) if t.is_finite() && t > 0.0 => contact_tolerance = Some(t),
                    _ => {
                        eprintln!(
                            "ERR: --contact-tolerance must be a positive finite length (got '{}')",
                            args[i + 1]
                        );
                        process::exit(2);
                    }
                }
                i += 2;
            }
            "--min-wall" => {
                if option_value(&args, i).is_none() {
                    eprintln!("ERR: --min-wall requires a length in model units");
                    process::exit(2);
                }
                match args[i + 1].parse::<f64>() {
                    Ok(wall) if wall.is_finite() && wall > 0.0 => min_wall = Some(wall),
                    _ => {
                        eprintln!(
                            "ERR: --min-wall must be a positive finite length (got '{}')",
                            args[i + 1]
                        );
                        process::exit(2);
                    }
                }
                i += 2;
            }
            "--report-disjoint" => {
                report_disjoint = true;
                i += 1;
            }
            "--json" => {
                as_json = true;
                i += 1;
            }
            "--scene" => {
                export_scene = true;
                i += 1;
            }
            "--set" => {
                let Some(arg) = args.get(i + 1) else {
                    eprintln!("ERR: --set requires NAME=VALUE (e.g. --set width=80)");
                    process::exit(2);
                };
                match codesculpt_core::params::parse_assignment(arg) {
                    Ok((name, value)) => {
                        if param_overrides.insert(name.clone(), value).is_some() {
                            eprintln!("ERR: --set {name} given more than once");
                            process::exit(2);
                        }
                    }
                    Err(e) => {
                        eprintln!("ERR: --set: {e}");
                        process::exit(2);
                    }
                }
                i += 2;
            }
            "--pivot" => {
                if option_value(&args, i).is_none() {
                    eprintln!("ERR: --pivot requires value (origin|center|base)");
                    process::exit(2);
                }
                export_settings.pivot = codesculpt_core::Pivot::parse(&args[i + 1]).unwrap_or_else(|e| {
                    eprintln!("ERR: {e}");
                    process::exit(2);
                });
                i += 2;
            }
            "--smooth" => {
                let deg = args.get(i + 1).and_then(|v| v.parse::<f64>().ok()).filter(|d| d.is_finite() && *d >= 0.0);
                let Some(deg) = deg else {
                    eprintln!("ERR: --smooth requires an angle in degrees (e.g. 35; 0 = flat)");
                    process::exit(2);
                };
                export_settings.smooth_deg = Some(deg.min(180.0));
                i += 2;
            }
            "--obj-up" => {
                export_settings.obj_yup = match args.get(i + 1).map(|v| v.to_ascii_lowercase()).as_deref() {
                    Some("y") => true,
                    Some("z") => false,
                    _ => {
                        eprintln!("ERR: --obj-up requires an axis: y (Blender, three.js) or z (as modelled)");
                        process::exit(2);
                    }
                };
                i += 2;
            }
            arg if arg == "--print" || arg.starts_with("--print=") => {
                // Optional value: `--print=p1s/petg`, or `--print a1` when the next word names a printer.
                let (spec, used) = match arg.strip_prefix("--print=") {
                    Some(v) => (v.to_string(), 1),
                    None => match args.get(i + 1) {
                        // a word that is not a flag, not a file and has no extension names the printer
                        // (so `--print nope x.sculpt` reports the unknown printer, not an extra input)
                        Some(v) if !v.starts_with('-') && !Path::new(v).is_file() && !v.contains('.') => (v.clone(), 2),
                        _ => (String::new(), 1),
                    },
                };
                if let Err(e) = codesculpt_print::parse_print_target(&spec) {
                    eprintln!("ERR: --print: {e}");
                    process::exit(2);
                }
                print_spec = Some(spec);
                i += used;
            }
            arg if arg.starts_with('-') && arg != "-" => {
                eprintln!("ERR: unknown flag '{arg}' for `codesculpt {0}`. Run `codesculpt {0} --help`.", args[0]);
                process::exit(2);
            }
            arg => {
                set_input_file(&mut in_file, arg);
                i += 1;
            }
        }
    }

    if !param_overrides.is_empty() && dialect == Dialect::Compact {
        eprintln!("ERR: --set needs a CodeSculpt-Pipe script: the compact dialect has no param()");
        process::exit(2);
    }
    if print_spec.is_some() && args[0] != "eval" {
        eprintln!("ERR: --print only works with `codesculpt eval`");
        process::exit(2);
    }
    if min_wall.is_some() && !critique {
        eprintln!("ERR: --min-wall requires `codesculpt lint`, `--critique`, or `--profile`");
        process::exit(2);
    }
    if render_mode.is_some() && (is_lint_cmd || draw_path.is_some() || render_path.is_none()) {
        eprintln!("ERR: --mode requires a PNG render and cannot be used with lint or draw");
        process::exit(2);
    }
    if let (Some(mode), Some(path)) = (render_mode, camera_path.as_ref()) {
        if let Err(e) = camera::validate_mode(path, mode) {
            eprintln!("ERR: --mode: {e}");
            process::exit(2);
        }
    }
    if is_render_cmd && render_path.is_none() {
        eprintln!("ERR: `codesculpt render` requires `--out preview.png`");
        process::exit(2);
    }
    if preset_option && camera_path.is_some() {
        eprintln!("ERR: --camera supplies both view and image dimensions");
        process::exit(2)
    }
    if is_draw_cmd && draw_path.is_none() {
        eprintln!("ERR: `codesculpt draw` requires `--out blueprint.svg` (or .pdf)");
        process::exit(2);
    }
    if let Some(ref png) = render_path {
        require_extension(if is_render_cmd { "--out" } else { "--render" }, png, &["png", "gif", "y4m"]);
    }
    if let Err(e) = anim_cli.validate() {
        eprintln!("ERR: --frames/--fps: {e}");
        process::exit(2);
    }
    let studio_clip = render_path.as_deref().map(Path::new).is_some_and(|p| {
        codesculpt_lang::anim::is_studio(p) && codesculpt_core::anim::output_kind(p, false).is_some()
    });
    if render_mode.is_some() && studio_clip {
        eprintln!("ERR: --mode applies to raster frames, not path-traced .studio.gif / .studio.y4m clips");
        process::exit(2);
    }
    if let Some(ref svg) = draw_path {
        require_extension(if is_draw_cmd { "--out" } else { "--draw" }, svg, &["svg", "pdf"]);
    }

    let fail_io = |msg: String| -> ! {
        if as_json {
            write_stdout_line(&serde_json::json!({ "ok": false, "error": msg }).to_string());
        } else {
            eprintln!("ERR: {msg}");
        }
        process::exit(1);
    };

    let src = match in_file.as_deref() {
        None | Some("-") => {
            let mut buf = String::new();
            if let Err(e) = io::stdin().read_to_string(&mut buf) {
                fail_io(format!("stdin read failed: {e}"));
            }
            buf
        }
        Some(path) => match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => fail_io(format!("cannot read '{path}': {e}")),
        },
    };

    // Relative asset paths (load/outline/heightmap/displace/font=) in a script FILE resolve from the
    // script's own folder, like `codesculpt view`; stdin scripts keep the current directory.
    // A relative --allow-import-dir is still taken from the current directory.
    let script_dir = in_file
        .as_deref()
        .filter(|p| *p != "-")
        .and_then(|p| Path::new(p).parent())
        .filter(|d| !d.as_os_str().is_empty())
        .map(Path::to_path_buf);
    let fs_import_root = fs_import_root.map(|root| std::path::absolute(&root).unwrap_or(root));
    let new_scene = || {
        let mut scene = Scene::new();
        scene.strict_manifold = strict;
        scene.terse = terse;
        scene.allow_fs_import = allow_fs_import;
        scene.fs_import_root = fs_import_root.clone();
        if let Some(n) = max_faces {
            scene.max_faces_per_part = n;
        }
        // Script statements `pivot(...)` / `smooth(...)` override these command-line defaults.
        scene.export_settings = export_settings;
        if let Some(u) = unit {
            scene.unit = u;
            scene.unit_set = true;
        }
        scene.params.overrides = param_overrides.clone();
        // frame 0 of a clip: --frames/--fps are known now, the script's animate(...) after the run
        scene.anim.clock.frames = anim_cli.frames.unwrap_or(1);
        scene.anim.clock.fps = anim_cli.fps.unwrap_or(codesculpt_core::anim::DEFAULT_FPS);
        scene
    };

    // expect(..., printable=) runs the same check as --print
    let eval_opts = EvalOptions {
        strict_expect,
        print_check: Some(|s, spec| codesculpt_print::print_brief(s, spec).map(|b| (b.ok, b.line))),
        ..EvalOptions::default()
    };
    let mut scene = new_scene();
    let mut eval_dir = script_dir.clone();
    let mut result = match &script_dir {
        Some(dir) => eval_in_dir(&mut scene, dialect, &src, dir, &eval_opts).unwrap_or_else(|e| fail_io(e)),
        None => eval_script_opts(&mut scene, dialect, &src, &eval_opts),
    };
    // Scripts written for the old cwd-relative lookup keep working: when an asset is missing next
    // to the script, retry once from the current directory and say so.
    let script_dir_is_cwd = script_dir.as_deref().is_some_and(|d| {
        matches!((std::fs::canonicalize(d), std::env::current_dir().and_then(std::fs::canonicalize)), (Ok(a), Ok(b)) if a == b)
    });
    if script_dir.is_some() && !script_dir_is_cwd && allow_fs_import {
        if let Err(e) = &result {
            if is_missing_file_error(&e.to_string()) {
                let mut cwd_scene = new_scene();
                if let Ok(obs) = eval_script_opts(&mut cwd_scene, dialect, &src, &eval_opts) {
                    eprintln!(
                        "NOTE: asset paths were resolved from the current directory; relative paths in a script now resolve from the script's folder ('{}')",
                        script_dir.as_deref().unwrap_or(Path::new(".")).display()
                    );
                    scene = cwd_scene;
                    eval_dir = None;
                    result = Ok(obs);
                }
            }
        }
    }

    match result {
        Ok((mut obs, mut expect_report)) => {
            // The clip: --frames/--fps/--turntable win over the script's animate(...). A script
            // that reads `frames`/`fps` runs frame 0 again once animate(...) has set them.
            let plan = codesculpt_core::anim::Plan::resolve(&anim_cli, scene.anim.request.as_ref())
                .unwrap_or_else(|e| fail_io(format!("animate(): {e}")));
            let script = codesculpt_lang::anim::Script { src: &src, dialect, unit: None };
            if codesculpt_lang::anim::frame0_needs_rerun(&script, scene.anim.clock, &plan) {
                let mut again = new_scene();
                again.anim.clock = plan.clock(0);
                match in_dir(eval_dir.as_deref(), || eval_script_opts(&mut again, dialect, &src, &eval_opts)) {
                    Ok(Ok((o, r))) => {
                        scene = again;
                        obs = o;
                        expect_report = r;
                    }
                    Ok(Err(e)) if e.is_expect_failure() => fail_expect(&e, as_json),
                    Ok(Err(e)) => fail_io(e.to_string()),
                    Err(e) => fail_io(e),
                }
            }
            let is_anim = |p: &Path| codesculpt_core::anim::output_kind(p, plan.animated()).is_some();
            let wrote_any = !out_paths.is_empty() || render_path.is_some() || draw_path.is_some();
            // A scene of only instances has no last part: every format then writes all of them.
            let omitted = scene.implicit_single_export_omitted().filter(|_| !export_scene && wrote_any);
            if let Some((last, names, total_omitted)) = omitted {
                let total_objs = 1 + total_omitted;
                let more = total_omitted - names.len();
                let mut names = names.join(", ");
                if more > 0 {
                    names.push_str(&format!(", ... (+{more} more)"));
                }
                let note = format!(
                    "scene has {total_objs} objects, but exported/rendered only the last part ('{last}') because --scene was not set (omitted: {names}). Pass --scene to export/render all {total_objs} objects together."
                );
                eprintln!("NOTE: {note}");
                // A caller that reads only the JSON on stdout must see it too.
                if as_json {
                    obs.warnings.push(note);
                }
            }
            if export_scene && wrote_any {
                let helpers = scene.consumed_helper_names();
                if !helpers.is_empty() {
                    eprintln!(
                        "NOTE: --scene includes {} consumed helper part(s) [{}]; prefix helpers with '_' or call del() to omit them from multi-part exports.",
                        helpers.len(),
                        helpers.join(", ")
                    );
                }
            }
            let fail_output = |msg: String| -> ! {
                if as_json {
                    write_stdout_line(&serde_json::json!({ "ok": false, "error": msg }).to_string());
                } else {
                    eprintln!("ERR: {msg}");
                }
                process::exit(1);
            };
            // studio stills honour --spp / --view / --size, whether asked for with --out or --render
            let studio_opts = {
                let mut so = codesculpt_core::studio::StudioOpts::from_env();
                // an explicit --view wins over the script's camera(); `--view camera` asks for it
                if !matches!(render_view.as_str(), "auto" | "camera") {
                    so.use_camera = false;
                    if render_view != "quad" {
                        so.view = render_view.clone();
                    }
                }
                if let Some(n) = studio_spp {
                    so.spp = n;
                }
                if let Some(b) = studio_bg {
                    so.backdrop = b;
                }
                if render_size != 512 {
                    so.width = render_size;
                    so.height = render_size * 7 / 9;
                }
                so
            };
            let write_studio = |png: &std::path::Path| {
                if render_view == "camera" && scene.stage.camera.is_none() {
                    return Err(codesculpt_core::SceneError::OpFailed("view 'camera' needs a camera(...) in the script".into()));
                }
                scene
                    .render_studio_png_bytes(export_scene, None, &studio_opts)
                    .and_then(|b| std::fs::write(png, b).map_err(|e| codesculpt_core::SceneError::OpFailed(e.to_string())))
            };
            // `--out x.png` renders the same preview as `--render x.png` (upstream #518).
            let is_studio = |p: &Path| p.to_string_lossy().to_lowercase().ends_with(".studio.png");
            let direct_png = |p: &Path| !is_studio(p) && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
            for out in out_paths.iter().filter(|p| !is_anim(p)) {
                if is_studio(out) {
                    if let Err(e) = write_studio(out) {
                        fail_output(format!("studio render failed: {e}"));
                    }
                } else if direct_png(out) {
                    // written with the --render previews below
                } else if out.to_string_lossy().to_lowercase().ends_with(".bambu.3mf") {
                    // slicer project: also report the filament slots (and parts too big for the bed)
                    if let Err(e) = codesculpt_core::overwrite_guard::check(out) {
                        fail_output(e);
                    }
                    match scene.export_bambu_3mf(export_scene, None) {
                        Ok((bytes, notes)) => {
                            if let Err(e) = std::fs::write(out, bytes) {
                                fail_output(format!("export failed: {e}"));
                            }
                            for n in notes {
                                eprintln!("NOTE: {n}");
                            }
                        }
                        Err(e) => fail_output(format!("export failed: {e}")),
                    }
                } else if customize::is_html(out)
                    && !obs.params.is_empty()
                    && customize::write_page(&scene, out, &src, &obs.params, unit, export_scene, in_file.as_deref())
                        .unwrap_or_else(|e| fail_output(format!("export failed: {e}")))
                {
                    // a script with param(): the viewer plus a customizer that runs it again
                } else if export_scene {
                    if let Err(e) = scene.export_scene_path(out) {
                        fail_output(format!("scene export failed: {e}"));
                    }
                } else if let Err(e) = scene.export(out, None) {
                    fail_output(format!("export failed: {e}"));
                }
                // what glTF cannot hold of the scene's lights and world (one line)
                if let Some(note) = scene.stage_export_note(out) {
                    eprintln!("WARN: {note}");
                }
            }
            for png in out_paths.iter().filter(|p| direct_png(p) && !is_anim(p)).chain(render_path.iter().filter(|p| !is_anim(p))) {
                let res = if is_studio(png) {
                    // path-traced studio still (spp from --spp or CODESCULPT_SPP)
                    write_studio(png)
                } else if let Some(ref path) = camera_path {
                    camera::render(
                        &scene,
                        export_scene,
                        path,
                        png,
                        render_mode.unwrap_or(RenderMode::Default),
                    )
                } else if let Some(mode) = render_mode {
                    if export_scene {
                        scene.render_preview_scene_view_with_mode(png, render_size, &render_view, mode)
                    } else {
                        scene.render_preview_view_with_mode(png, None, render_size, &render_view, mode)
                    }
                } else if export_scene {
                    scene.render_preview_scene_view(png, render_size, &render_view)
                } else {
                    scene.render_preview_view(png, None, render_size, &render_view)
                };
                if let Err(e) = res {
                    fail_output(format!("render failed: {e}"));
                }
            }
            if let Some(ref svg) = draw_path {
                let res = if export_scene {
                    scene.export_blueprint_scene(svg)
                } else {
                    scene.export_blueprint(svg, None)
                };
                if let Err(e) = res {
                    fail_output(format!("draw failed: {e}"));
                }
            }
            // Animated outputs (.gif, .y4m, and .png sequences when the clip has frames): the
            // script runs once per frame; every other output above holds frame 0.
            let anim_outs: Vec<(&PathBuf, codesculpt_core::anim::Format, codesculpt_core::anim::Renderer)> = out_paths
                .iter()
                .chain(render_path.iter())
                .filter_map(|p| codesculpt_core::anim::output_kind(p, plan.animated()).map(|(f, r)| (p, f, r)))
                .collect();
            let mut anim_lines: Vec<String> = Vec::new();
            let mut anim_json = serde_json::Value::Null;
            if plan.animated() {
                let still: Vec<String> = out_paths
                    .iter()
                    .filter(|p| !is_anim(p))
                    .chain(draw_path.iter())
                    .map(|p| p.display().to_string())
                    .collect();
                if anim_outs.is_empty() {
                    eprintln!(
                        "NOTE: {} frames asked for, but only frame 0 was built: add --render clip.gif (or .y4m; .png writes a numbered sequence)",
                        plan.frames
                    );
                } else if !still.is_empty() {
                    eprintln!("NOTE: {} {} frame 0 (t=0) of the {}-frame clip", still.join(", "), if still.len() == 1 { "holds" } else { "hold" }, plan.frames);
                }
            } else if !anim_outs.is_empty() {
                eprintln!("NOTE: one frame: add animate() to the script (48 frames at 24 fps) or pass --frames 48 / --turntable");
            }
            if !anim_outs.is_empty() {
                use codesculpt_core::anim::{self, Renderer};
                let t0 = std::time::Instant::now();
                let camera = camera_path.as_ref().map(|p| camera::load(p).unwrap_or_else(|e| fail_output(e.to_string())));
                let view = codesculpt_lang::anim::anim_view(view_given.then_some(render_view.as_str()));
                let studio = anim_outs.iter().any(|o| o.2 == Renderer::Studio).then(|| {
                    let mut base = codesculpt_core::studio::StudioOpts::from_env();
                    if let Some(b) = studio_bg {
                        base.backdrop = b;
                    }
                    let env_size = std::env::var("CODESCULPT_STUDIO_SIZE").is_ok();
                    let width = if size_given { Some(render_size) } else { env_size.then_some(base.width) };
                    let spp = studio_spp.or_else(|| std::env::var("CODESCULPT_SPP").ok().and_then(|v| v.parse().ok()));
                    codesculpt_lang::anim::studio_frame_opts(&base, width, if view == "quad" { "iso" } else { &view }, spp)
                });
                let studio_spp_used = studio.as_ref().map(|so| so.spp);
                let opts = codesculpt_lang::anim::FrameOpts {
                    all: export_scene,
                    raster: anim_outs.iter().any(|o| o.2 == Renderer::Raster),
                    view,
                    size: if size_given { render_size } else { anim::DEFAULT_SIZE },
                    mode: render_mode.unwrap_or(RenderMode::Default),
                    camera,
                    studio,
                    max_bytes: 0,
                    max_faces: 0,
                };
                let base = {
                    let mut b = new_scene();
                    b.anim.clock = plan.clock(0);
                    b
                };
                let note = |m: &str| eprintln!("NOTE: {m}");
                let frames = in_dir(eval_dir.as_deref(), || {
                    codesculpt_lang::anim::render_clip(&base, &scene, Some(script), &plan, &opts, &obs.warnings, &note)
                })
                .unwrap_or_else(|e| fail_output(e))
                .unwrap_or_else(|e| {
                    let msg = format!("animation: {e}");
                    if as_json {
                        write_stdout_line(&serde_json::json!({ "ok": false, "error": msg }).to_string());
                    } else {
                        eprintln!("ERR: {msg}");
                    }
                    process::exit(if strict && codesculpt_lang::is_invariant_violation_err(&e) { 3 } else { 1 });
                });
                let mut written = Vec::new();
                for (path, format, renderer) in &anim_outs {
                    let drawn = if *renderer == Renderer::Studio { &frames.studio } else { &frames.raster };
                    match anim::write_output(path, *format, drawn, plan.fps, *renderer == Renderer::Studio) {
                        Ok(w) => written.push(w),
                        Err(e) => fail_output(format!("animation: {e}")),
                    }
                }
                let extra = studio_spp_used.map(|n| format!("studio {n} spp")).unwrap_or_default();
                let secs = t0.elapsed().as_secs_f64();
                anim_lines.push(anim::anim_line(&plan, &extra, &written, Some(secs)));
                const SHOWN: usize = 3;
                for w in frames.warnings.iter().take(SHOWN) {
                    anim_lines.push(format!("WARN: later frames: {w}"));
                }
                if frames.warnings.len() > SHOWN {
                    anim_lines.push(format!("WARN: later frames: +{} more warnings", frames.warnings.len() - SHOWN));
                }
                for n in &frames.notes {
                    eprintln!("NOTE: {n}");
                }
                anim_json = serde_json::json!({
                    "frames": plan.frames,
                    "fps": plan.fps,
                    "seconds": plan.seconds(),
                    "turntable": plan.turntable,
                    "outputs": written.iter().map(|w| serde_json::json!({ "path": w.label, "bytes": w.bytes })).collect::<Vec<_>>(),
                    "elapsed_s": secs,
                    "warnings": frames.warnings,
                    "line": anim_lines.first(),
                });
            }
            let lint_report = if critique {
                let mut opts = LintOptions::for_profile(lint_profile);
                opts.include_raw_box = include_raw_box;
                opts.contact_tolerance = contact_tolerance;
                opts.min_wall = min_wall;
                opts.report_disjoint = report_disjoint;
                Some(scene.lint(opts))
            } else {
                None
            };
            let print_brief = print_spec.as_deref().map(|spec| {
                codesculpt_print::print_brief(&scene, spec).map_err(|e| format!("PRINT: {e}"))
            });
            if is_lint_cmd {
                let rep = lint_report.expect("is_lint_cmd forces critique = true");
                if as_json {
                    write_stdout_line(
                        &serde_json::to_string(&rep)
                            .expect("LintReport serialization is infallible"),
                    );
                } else {
                    write_stdout_line(&rep.full_text());
                }
            } else if as_json {
                if lint_report.is_some() || print_brief.is_some() || !anim_json.is_null() || !expect_report.is_empty() {
                    let mut val = serde_json::to_value(&obs)
                        .expect("Observation serialization is infallible");
                    if let Some(obj) = val.as_object_mut() {
                        if let Some(rep) = lint_report {
                            obj.insert(
                                "lint".into(),
                                serde_json::to_value(&rep)
                                    .expect("LintReport serialization is infallible"),
                            );
                        }
                        if let Some(pb) = &print_brief {
                            obj.insert("print".into(), print_brief_json(pb));
                        }
                        if !anim_json.is_null() {
                            obj.insert("anim".into(), anim_json);
                        }
                        if !expect_report.is_empty() {
                            obj.insert("expect".into(), expect_json(&expect_report));
                        }
                    }
                    write_stdout_line(&val.to_string());
                } else {
                    write_stdout_line(
                        &serde_json::to_string(&obs)
                            .expect("Observation serialization is infallible"),
                    );
                }
            } else if write_stdout_line(&obs.text) {
                if let Some(rep) = lint_report {
                    if let Some(crit) = rep.critique_text() {
                        write_stdout_line(&crit);
                    }
                }
                if let Some(pb) = &print_brief {
                    write_stdout_line(pb.as_ref().map_or_else(|e| e.as_str(), |b| b.line.as_str()));
                }
                for line in &anim_lines {
                    write_stdout_line(line);
                }
            }
            if strict && !obs.ok {
                process::exit(3);
            }
        }
        Err(e) if e.is_expect_failure() => fail_expect(&e, as_json),
        Err(e) => {
            let msg = e.to_string();
            if as_json {
                write_stdout_line(&serde_json::json!({ "ok": false, "error": msg }).to_string());
            } else {
                eprintln!("ERR: {msg}");
            }
            if strict && e.is_invariant_violation() {
                process::exit(3);
            }
            process::exit(1);
        }
    }
}

/// A `--strict-expect` run with a failed `expect()` check: the error, then exit 4.
fn fail_expect(e: &codesculpt_lang::LangError, as_json: bool) -> ! {
    let msg = e.to_string();
    if as_json {
        write_stdout_line(&serde_json::json!({ "ok": false, "error": msg }).to_string());
    } else {
        eprintln!("ERR: {msg}");
    }
    process::exit(4);
}

/// `expect` object of `--json`: counts and every check (`skipped` only when true).
fn expect_json(report: &ExpectReport) -> serde_json::Value {
    let checks: Vec<serde_json::Value> = report
        .checks
        .iter()
        .map(|c| {
            let mut v = serde_json::json!({ "line": c.line, "part": c.part, "check": c.check, "ok": c.ok, "text": c.text });
            if c.skipped {
                v["skipped"] = serde_json::json!(true);
            }
            v
        })
        .collect();
    serde_json::json!({ "ok": report.all_ok(), "passed": report.passed(), "total": report.total(), "checks": checks })
}

fn print_brief_json(pb: &Result<codesculpt_print::PrintBrief, String>) -> serde_json::Value {
    match pb {
        Ok(b) => serde_json::to_value(b).unwrap_or(serde_json::Value::Null),
        Err(e) => serde_json::json!({ "ok": false, "error": e }),
    }
}

/// Evaluate `src` with `dir` as the working directory, so relative asset paths resolve next to the
/// script; the previous working directory is restored before any output path is used.
type EvalResult = Result<(codesculpt_core::Observation, ExpectReport), codesculpt_lang::LangError>;

fn eval_in_dir(scene: &mut Scene, dialect: Dialect, src: &str, dir: &Path, opts: &EvalOptions) -> Result<EvalResult, String> {
    let here = std::env::current_dir().map_err(|e| format!("cannot read the current directory: {e}"))?;
    std::env::set_current_dir(dir).map_err(|e| format!("cannot enter script folder '{}': {e}", dir.display()))?;
    let res = eval_script_opts(scene, dialect, src, opts);
    std::env::set_current_dir(&here).map_err(|e| format!("cannot return to '{}': {e}", here.display()))?;
    Ok(res)
}

/// A script error caused by an asset file that does not exist (ENOENT; on Windows also
/// ERROR_PATH_NOT_FOUND), as opposed to a bad file, a sandbox refusal or a geometry error.
fn is_missing_file_error(msg: &str) -> bool {
    msg.contains("(os error 2)") || (cfg!(windows) && msg.contains("(os error 3)"))
}

/// Exit with a usage error unless `path` ends in one of `exts` (any case): the render path
/// always gets PNG/GIF/Y4M bytes and the draw path SVG or PDF, whatever the file is called.
fn require_extension(flag: &str, path: &Path, exts: &[&str]) {
    if !path.extension().is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x))) {
        let clips = match exts {
            ["svg", "pdf"] => " (or .pdf for an A4 page)".to_string(),
            [_, more @ ..] if !more.is_empty() => format!(" (or .{} for a clip)", more.join(", .")),
            _ => String::new(),
        };
        eprintln!("ERR: {flag} expects a .{} path{clips} (got '{}')", exts[0], path.display());
        process::exit(2);
    }
}

/// Run `f` with `dir` (if any) as the working directory, so relative asset paths in a script
/// resolve next to it; the previous directory is restored before any output path is used.
fn in_dir<T>(dir: Option<&Path>, f: impl FnOnce() -> T) -> Result<T, String> {
    let Some(dir) = dir else { return Ok(f()) };
    let here = std::env::current_dir().map_err(|e| format!("cannot read the current directory: {e}"))?;
    std::env::set_current_dir(dir).map_err(|e| format!("cannot enter script folder '{}': {e}", dir.display()))?;
    let res = f();
    std::env::set_current_dir(&here).map_err(|e| format!("cannot return to '{}': {e}", here.display()))?;
    Ok(res)
}
