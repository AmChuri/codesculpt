//! `codesculpt view [-o viewer.html] [--title T] [--unit mm] [--open] FILE...`: one self-contained
//! HTML viewer for any mix of `.sculpt` scripts (every named part), `.glb`, `.3mf` (every object,
//! slicer filament colours), `.stl` and `.obj` files.
//! Several files make a gallery.

use codesculpt_core::{Scene, Unit};
use codesculpt_lang::{eval_script_typed, Dialect};
use std::path::{Path, PathBuf};
use std::process;

/// Usage line shared with `codesculpt --help` and `codesculpt view --help`.
pub const USAGE: &str = "codesculpt view [-o viewer.html] [--title T] [--unit mm] [--open] FILE.(sculpt|glb|3mf|stl|obj)...";

/// File types the viewer reads: `.sculpt` scripts plus meshes it can import.
const SUPPORTED: &str = ".sculpt, .glb, .3mf, .stl, .obj";

/// Usage error for a file the viewer cannot read (an unknown extension used to be evaluated as a
/// script and failed with "stream did not contain valid UTF-8").
fn check_supported(path: &Path) -> Result<(), String> {
    let ext = path.extension().and_then(|s| s.to_str()).map(str::to_lowercase).unwrap_or_default();
    match ext.as_str() {
        "sculpt" | "glb" | "3mf" | "stl" | "obj" => Ok(()),
        _ => {
            let kind = if ext.is_empty() { "(no extension)".to_string() } else { format!(".{ext}") };
            Err(format!("`codesculpt view` cannot open '{}' ({kind} files are not supported); supported: {SUPPORTED}", path.display()))
        }
    }
}

struct Built {
    name: String,
    glb: Vec<u8>,
    unit: Unit,
    /// watertight / volume badges when the file was read into a scene (not for a raw .glb)
    badges: Vec<codesculpt_core::viewer::ViewerBadge>,
    /// printed as `NOTE:` (a multi-plate project laid out plate by plate)
    note: Option<String>,
}

fn build(path: &Path, default_unit: Unit) -> Result<Built, String> {
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("model").to_string();
    let ext = path.extension().and_then(|s| s.to_str()).map(str::to_lowercase).unwrap_or_default();
    match ext.as_str() {
        "glb" => Ok(Built {
            name,
            glb: std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?,
            unit: Unit::Millimeter,
            badges: Vec::new(),
            note: None,
        }),
        "3mf" => {
            // one part per build item, slicer filament colours as materials, in the file's unit -> mm
            let mut scene = Scene::new();
            scene.unit = Unit::Millimeter;
            scene.max_faces_per_part = 0; // slicer meshes often pass 200k faces; the importer caps the total
            let read = scene.load_3mf(&path.to_string_lossy(), None).map_err(|e| format!("{}: {e}", path.display()))?;
            let file = path.file_name().and_then(|n| n.to_str()).unwrap_or(&name);
            let note = (read.plates > 1).then(|| codesculpt_core::import_3mf::plates_note(file, read.plates, read.plate_step, Unit::Millimeter));
            for (part, mesh) in read.parts {
                scene.set_part(part, mesh).map_err(|e| e.to_string())?;
            }
            let glb = scene.export_scene_glb_bytes(true).map_err(|e| e.to_string())?;
            let name = name.trim_end_matches(".bambu").trim_end_matches(".gcode").to_string();
            Ok(Built { name, glb, unit: Unit::Millimeter, badges: scene.viewer_badges(), note })
        }
        "stl" | "obj" => {
            let mut scene = Scene::new();
            scene.unit = Unit::Millimeter; // STL/OBJ carry no unit; slicers read them as mm
            let mesh = scene.load_asset_mesh_with_opts(&path.to_string_lossy(), None)?;
            scene.set_part(name.clone(), mesh).map_err(|e| e.to_string())?;
            let glb = scene.export_scene_glb_bytes(true).map_err(|e| e.to_string())?;
            Ok(Built { name, glb, unit: Unit::Millimeter, badges: scene.viewer_badges(), note: None })
        }
        _ => {
            // a .sculpt script (check_supported ran first): evaluate it next to its own files (outline("x.svg"), heightmap("y.png"), load("z.stl"))
            let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let here = std::env::current_dir().map_err(|e| e.to_string())?;
            let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf);
            if let Some(d) = &dir {
                std::env::set_current_dir(d).map_err(|e| format!("{}: {e}", d.display()))?;
            }
            let mut scene = Scene::new();
            scene.unit = default_unit;
            scene.strict_manifold = true;
            let res = eval_script_typed(&mut scene, Dialect::Pipe, &src).map(|_| ()).map_err(|e| format!("{}: {e}", path.display()));
            let glb = res.and_then(|()| scene.export_scene_glb_bytes(true).map_err(|e| format!("{}: {e}", path.display())));
            std::env::set_current_dir(&here).map_err(|e| e.to_string())?;
            Ok(Built { name, glb: glb?, unit: scene.unit, badges: scene.viewer_badges(), note: None })
        }
    }
}

pub fn run(args: &[String]) {
    let mut out: Option<PathBuf> = None;
    let mut title: Option<String> = None;
    let mut unit = Unit::Millimeter;
    let mut open = false;
    let mut files: Vec<PathBuf> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let need = |i: usize| -> String {
            args.get(i + 1).cloned().unwrap_or_else(|| {
                eprintln!("ERR: {} requires a value", args[i]);
                process::exit(2)
            })
        };
        match args[i].as_str() {
            "-o" | "--out" => {
                out = Some(PathBuf::from(need(i)));
                i += 2;
            }
            "--title" => {
                title = Some(need(i));
                i += 2;
            }
            "--unit" | "-u" => {
                unit = Unit::parse(&need(i)).unwrap_or_else(|e| {
                    eprintln!("ERR: {e}");
                    process::exit(2)
                });
                i += 2;
            }
            "--open" => {
                open = true;
                i += 1;
            }
            a if a.starts_with('-') => {
                eprintln!("ERR: unknown flag '{a}' for `codesculpt view`. Usage: {USAGE}");
                process::exit(2);
            }
            a => {
                files.push(PathBuf::from(a));
                i += 1;
            }
        }
    }
    if files.is_empty() {
        eprintln!("ERR: `codesculpt view` needs at least one file ({SUPPORTED})");
        process::exit(2);
    }
    for f in &files {
        if let Err(e) = check_supported(f) {
            eprintln!("ERR: {e}");
            process::exit(2);
        }
    }
    let mut built = Vec::new();
    for f in &files {
        match build(f, unit) {
            Ok(b) => built.push(b),
            Err(e) => {
                eprintln!("ERR: {e}");
                process::exit(1);
            }
        }
    }
    let models: Vec<codesculpt_core::viewer::ViewerModel> = built
        .iter()
        .map(|b| codesculpt_core::viewer::ViewerModel {
            name: &b.name,
            glb: &b.glb,
            unit: b.unit.symbol(),
            meters_per_unit: b.unit.meters_per_unit(),
            badges: b.badges.clone(),
        })
        .collect();
    let title = title.unwrap_or_else(|| if built.len() == 1 { built[0].name.clone() } else { "CodeSculpt gallery".into() });
    let html = codesculpt_core::viewer::viewer_html(&title, &models);
    let out = out.unwrap_or_else(|| PathBuf::from(if built.len() == 1 { format!("{}.html", built[0].name) } else { "viewer.html".into() }));
    if let Err(e) = std::fs::write(&out, &html) {
        eprintln!("ERR: cannot write '{}': {e}", out.display());
        process::exit(1);
    }
    println!("OK view: {} ({} model{}, {} KB)", out.display(), built.len(), if built.len() == 1 { "" } else { "s" }, html.len() / 1024);
    for n in built.iter().filter_map(|b| b.note.as_deref()) {
        eprintln!("NOTE: {n}");
    }
    if open {
        let opener = if cfg!(target_os = "macos") { "open" } else if cfg!(target_os = "windows") { "explorer" } else { "xdg-open" };
        let _ = process::Command::new(opener).arg(&out).spawn();
    }
}
