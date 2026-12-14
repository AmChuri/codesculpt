//! `codesculpt from-blender FILE.blend`: convert a Blender scene into a CodeSculpt script.
//!
//! Blender (headless, on a scratch copy of the file) describes the scene; plain primitives with
//! mappable modifiers become CodeSculpt code, everything else becomes one `.glb` per object in
//! the assets folder loaded with `load()`. Every part is checked against Blender's own
//! evaluated mesh (volume and bounding box): a recognised primitive that does not match falls
//! back to the mesh, and the finished script is evaluated once more and compared part by part.

use crate::blend_script::{ident_for, material_op, render_script, Expr, Gen, PartCode};
use codesculpt_core::blender::{blend_unit_scale, dump_blend, fmt_num, read_mesh_bin, DumpOpts, EvalMesh};
use codesculpt_core::{MeshInvariants, PolyMesh, Scene, Unit};
use codesculpt_lang::{eval_script_typed, Dialect};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process;

pub const USAGE: &str = "codesculpt from-blender FILE.blend [-o OUT.sculpt] [--assets DIR] [--unit mm] [--scale K] [--blender PATH] [--max-faces N]";

const HELP: &str = "Convert a Blender .blend scene into a readable CodeSculpt script (needs a local Blender).\n\
  -o, --out FILE      Script to write (default: FILE's name with .sculpt, in the current folder)\n\
  --assets DIR        Folder for meshes that stay meshes (default: assets/ next to the script)\n\
  --unit UNIT         Target unit m|cm|mm|um|in|ft (default: mm)\n\
  --scale K           Target units per Blender unit (default: from the scene's unit scale)\n\
  --blender PATH      Blender executable (default: BLENDER_BIN, blender on PATH, /Applications/Blender.app)\n\
  --max-faces N       Decimate meshes above N triangles (default and maximum: 199999, the .glb import limit)\n\
  Plain boxes, cylinders, cones, UV spheres and tori become code (with Boolean, Bevel, Solidify,\n\
  Array and Mirror modifiers); other objects become assets/<file>_<object>.glb loaded with load().\n\
  Every part is compared with Blender's evaluated mesh (volume, bounding box).";

/// Most triangles a `.glb` may have for `load()` (the importer refuses 200000 and more).
const GLB_FACE_LIMIT: usize = 199_999;

struct Args {
    input: PathBuf,
    out: Option<PathBuf>,
    assets: Option<PathBuf>,
    unit: Unit,
    scale: Option<f64>,
    blender: Option<PathBuf>,
    max_faces: usize,
}

fn usage_err(msg: &str) -> ! {
    eprintln!("ERR: {msg}\nUSAGE: {USAGE}");
    process::exit(2);
}

fn parse_args(args: &[String]) -> Args {
    let mut a = Args {
        input: PathBuf::new(),
        out: None,
        assets: None,
        unit: Unit::Millimeter,
        scale: None,
        blender: None,
        max_faces: GLB_FACE_LIMIT,
    };
    let mut input = None;
    let mut i = 0;
    let val = |i: usize, flag: &str| -> String {
        args.get(i + 1).cloned().unwrap_or_else(|| usage_err(&format!("{flag} requires a value")))
    };
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                println!("USAGE: {USAGE}\n\n{HELP}");
                process::exit(0);
            }
            "-o" | "--out" => {
                a.out = Some(PathBuf::from(val(i, "--out")));
                i += 2;
            }
            "--assets" => {
                a.assets = Some(PathBuf::from(val(i, "--assets")));
                i += 2;
            }
            "--unit" | "-u" => {
                a.unit = Unit::parse(&val(i, "--unit")).unwrap_or_else(|e| usage_err(&e));
                i += 2;
            }
            "--scale" => {
                let v = val(i, "--scale");
                a.scale = Some(v.parse::<f64>().ok().filter(|k| k.is_finite() && *k > 0.0).unwrap_or_else(|| {
                    usage_err(&format!("--scale must be a positive number (got '{v}')"))
                }));
                i += 2;
            }
            "--blender" => {
                a.blender = Some(PathBuf::from(val(i, "--blender")));
                i += 2;
            }
            "--max-faces" => {
                let v = val(i, "--max-faces");
                a.max_faces = v
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (100..=GLB_FACE_LIMIT).contains(n))
                    .unwrap_or_else(|| usage_err(&format!("--max-faces must be 100..={GLB_FACE_LIMIT} (got '{v}')")));
                i += 2;
            }
            s if s.starts_with('-') => usage_err(&format!("unknown flag '{s}' for `codesculpt from-blender`")),
            s => {
                if input.is_some() {
                    usage_err(&format!("unexpected extra argument '{s}'"));
                }
                input = Some(PathBuf::from(s));
                i += 1;
            }
        }
    }
    a.input = input.unwrap_or_else(|| usage_err("`codesculpt from-blender` needs a .blend file"));
    a
}

/// Evaluate a script in-process (non-strict, no face budget) for verification.
fn eval_src(src: &str) -> Result<Scene, String> {
    let mut scene = Scene::new();
    scene.strict_manifold = false;
    scene.max_faces_per_part = 0;
    eval_script_typed(&mut scene, Dialect::Pipe, src).map_err(|e| e.to_string())?;
    Ok(scene)
}

fn probe_src(unit: Unit, helpers: &[(String, Expr)], expr: &str) -> String {
    let mut src = format!("units(\"{}\")\n", unit.symbol());
    for (n, e) in helpers {
        src.push_str(&format!("{n} = {}\n", e.inline()));
    }
    src.push_str(&format!("zz_probe = {expr}\n"));
    src
}

fn eval_expr(unit: Unit, helpers: &[(String, Expr)], expr: &str) -> Result<PolyMesh, String> {
    let scene = eval_src(&probe_src(unit, helpers, expr))?;
    let part = scene.get_part("zz_probe").map_err(|e| e.to_string())?;
    Ok((**part).clone())
}

/// Volume / bounding-box agreement between a CodeSculpt mesh and Blender's evaluated mesh.
/// Open meshes have no meaningful volume, so their surface area is compared instead.
#[derive(Debug, Clone, Copy)]
struct Check {
    ours: f64,
    theirs: f64,
    by_area: bool,
    rel: f64,
    bbox_err: f64,
    ok: bool,
}

fn check(mesh: &PolyMesh, e: &EvalMesh, f: f64) -> Check {
    let inv = MeshInvariants::compute(mesh);
    let by_area = !inv.watertight && e.area.is_some();
    let (ours, theirs) = if by_area {
        (inv.surface_area, e.area.unwrap_or(0.0) * f * f)
    } else {
        (mesh.signed_volume(), e.volume * f * f * f)
    };
    let (Some(lo), Some(hi)) = (e.bbox_min, e.bbox_max) else {
        return Check { ours, theirs, by_area, rel: f64::INFINITY, bbox_err: f64::INFINITY, ok: false };
    };
    let (lo, hi) = (lo.map(|x| x * f), hi.map(|x| x * f));
    let diag = ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt().max(1e-12);
    let bb = mesh.aabb();
    let mine_lo = [bb.min.x, bb.min.y, bb.min.z];
    let mine_hi = [bb.max.x, bb.max.y, bb.max.z];
    let bbox_err = (0..3).map(|k| (mine_lo[k] - lo[k]).abs().max((mine_hi[k] - hi[k]).abs())).fold(0.0, f64::max) / diag;
    // relative, but never stricter than a 1e-6 sliver of the bounding box
    let floor = if by_area { 1e-6 * diag * diag } else { 1e-6 * (hi[0] - lo[0]) * (hi[1] - lo[1]) * (hi[2] - lo[2]) };
    let scale = theirs.abs().max(floor);
    let rel = if scale > 0.0 { (ours - theirs).abs() / scale } else { (ours - theirs).abs() };
    Check { ours, theirs, by_area, rel, bbox_err, ok: rel <= 1e-3 && bbox_err <= 1e-3 }
}

fn rel_path(from_dir: &Path, target: &Path) -> String {
    match target.strip_prefix(from_dir) {
        Ok(r) => r.to_string_lossy().replace('\\', "/"),
        Err(_) => target.to_string_lossy().replace('\\', "/"),
    }
}

fn file_stem(p: &Path) -> String {
    p.file_stem().and_then(|s| s.to_str()).unwrap_or("scene").to_string()
}

pub fn run(args: &[String]) {
    let a = parse_args(args);
    if let Err(e) = convert(&a) {
        eprintln!("ERR: {e}");
        process::exit(1);
    }
}

fn convert(a: &Args) -> Result<(), String> {
    if !a.input.is_file() {
        return Err(format!("cannot read '{}': no such file", a.input.display()));
    }
    let stem = file_stem(&a.input);
    let out = a.out.clone().unwrap_or_else(|| PathBuf::from(format!("{stem}.sculpt")));
    let out = std::path::absolute(&out).map_err(|e| format!("resolve {}: {e}", out.display()))?;
    let script_dir = out.parent().map(Path::to_path_buf).unwrap_or_default();
    let assets = match &a.assets {
        Some(d) => std::path::absolute(d).map_err(|e| format!("resolve {}: {e}", d.display()))?,
        None => script_dir.join("assets"),
    };

    let work = std::env::temp_dir().join(format!(
        "codesculpt-from-blender-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
    ));
    let t0 = std::time::Instant::now();
    let result = convert_in(a, &stem, &out, &script_dir, &assets, &work);
    if std::env::var_os("CODESCULPT_KEEP_SCRATCH").is_none() {
        let _ = std::fs::remove_dir_all(&work);
    }
    let summary = result?;
    println!("{summary}");
    println!("done in {:.1}s", t0.elapsed().as_secs_f64());
    Ok(())
}

struct Row {
    name: String,
    kind: String,
    check: Option<Check>,
}

fn convert_in(a: &Args, stem: &str, out: &Path, script_dir: &Path, assets: &Path, work: &Path) -> Result<String, String> {
    let opts = DumpOpts { blender: a.blender.clone(), max_base_verts: 4096, max_faces: a.max_faces };
    let (scene, dump_dir) = dump_blend(&a.input, work, &opts)?;
    let us = blend_unit_scale(&scene, a.unit, a.scale);
    let f = us.factor;
    let unit = a.unit;
    let (ids, skipped) = codesculpt_core::blender::part_objects(&scene);
    if ids.is_empty() {
        return Err(format!("'{}' has no visible mesh, curve or text objects to convert", a.input.display()));
    }

    let probe = move |h: &[(String, Expr)], e: &str| eval_expr(unit, h, e);
    let mut gen = Gen { scene: &scene, factor: f, probe: &probe, helper_names: HashSet::new() };
    let mut taken = HashSet::new();
    let mut parts: Vec<PartCode> = Vec::new();
    let mut asset_files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut notes_out: Vec<String> = Vec::new();
    let (mut n_code, mut n_mesh) = (0usize, 0usize);

    for &i in &ids {
        let o = &scene.objects[i];
        let Some(ev) = o.eval.as_ref() else { continue };
        let ident = ident_for(&o.name, &mut taken);
        let (material, mut notes) = material_op(&o.materials);
        let mut part = PartCode {
            ident: ident.clone(),
            blender_name: o.name.clone(),
            material,
            collection: o.collection.clone(),
            ..Default::default()
        };
        // 1) try code, accepted only when it matches Blender's evaluated mesh
        let fallback_reason = match gen.build(i, None, 0) {
            Ok(b) => match eval_expr(unit, &b.helpers, &b.expr.inline()) {
                Ok(mesh) => {
                    let c = check(&mesh, ev, f);
                    if c.ok {
                        if c.rel > 1e-5 || c.bbox_err > 1e-5 {
                            notes.push(format!(
                                "differs from Blender's mesh by {:.3}% in volume and {:.3}% in size (Blender's bevel/array details are approximated)",
                                c.rel * 100.0,
                                c.bbox_err * 100.0
                            ));
                        }
                        part.summary = b.what.clone();
                        part.helpers = b.helpers;
                        part.expr = b.expr;
                        None
                    } else {
                        Some(format!(
                            "recognised as {} but CodeSculpt's result differs from Blender's ({} {} vs {})",
                            b.what,
                            if c.by_area { "area" } else { "volume" },
                            fmt_num(c.ours),
                            fmt_num(c.theirs),
                        ))
                    }
                }
                Err(e) => Some(format!("recognised as {} but CodeSculpt could not build it ({e})", b.what)),
            },
            Err(reason) => Some(reason),
        };
        if let Some(reason) = fallback_reason {
            // 2) mesh export
            let bin = ev.bin.as_ref().ok_or_else(|| format!("{}: Blender wrote no mesh", o.name))?;
            let mesh = read_mesh_bin(&dump_dir.join(bin), f)?;
            if let Some(d) = &ev.decimated {
                let ratio = if ev.volume.abs() > 0.0 { (d.volume - ev.volume) / ev.volume * 100.0 } else { 0.0 };
                notes.push(format!(
                    "decimated from {} to {} triangles for the .glb import limit (volume change {:+.3}%)",
                    ev.tris, d.tris, ratio
                ));
            }
            // what `load()` will see: the .glb as the importer reads it back (welded)
            let glb = codesculpt_core::export::write_glb_bytes_with_unit(&mesh, true, unit)
                .map_err(|e| format!("{}: cannot write .glb: {e}", o.name))?;
            let back = codesculpt_core::import::read_glb_bytes_with_opts(&glb, None)
                .map_err(|e| format!("{}: the .glb does not read back: {e}", o.name))?;
            let inv = MeshInvariants::compute(&back);
            if !inv.watertight || inv.non_manifold_edges > 0 {
                notes.push(format!(
                    "not a clean closed solid (boundary edges {}, non-manifold edges {}, non-manifold vertices {}{}): \
                     `codesculpt eval --strict` refuses it; use --no-strict, or add `| repair()`",
                    inv.boundary_edges,
                    inv.non_manifold_edges,
                    inv.non_manifold_verts,
                    if inv.consistent_winding { "" } else { ", inconsistent winding" }
                ));
            }
            let file = assets.join(format!("{}_{}.glb", crate::blend_script::sanitize(stem), ident));
            part.summary = format!("mesh ({reason})");
            part.expr = Expr { head: format!("load({})", crate::blend_script::quote(&rel_path(script_dir, &file))), ops: vec![] };
            asset_files.push((file, glb));
            n_mesh += 1;
        } else {
            n_code += 1;
        }
        part.notes = notes;
        parts.push(part);
    }

    // header
    let mut header: Vec<String> = vec![
        format!("Converted from {} by `codesculpt from-blender` (Blender {})", a.input.file_name().map_or_else(String::new, |s| s.to_string_lossy().into_owned()), scene.blender),
        format!("units: {} -> {}", us.note, unit.symbol()),
        format!("{} parts: {n_code} as code, {n_mesh} as {}", parts.len(), if n_mesh == 1 { "mesh" } else { "meshes" }),
    ];
    if !skipped.is_empty() {
        header.push("left out:".into());
        header.extend(skipped.iter().map(|s| format!("  {s}")));
    }
    if !scene.skipped.is_empty() {
        let list: Vec<String> = scene.skipped.iter().map(|(k, v)| format!("{v} {}", k.to_lowercase())).collect();
        header.push(format!("not geometry (skipped): {}", list.join(", ")));
    }
    if us.guessed {
        notes_out.push(format!("NOTE: {}", us.note));
    }

    // write assets + script
    if !asset_files.is_empty() {
        std::fs::create_dir_all(assets).map_err(|e| format!("create {}: {e}", assets.display()))?;
    }
    for (file, glb) in &asset_files {
        std::fs::write(file, glb).map_err(|e| format!("write {}: {e}", file.display()))?;
    }
    let src = render_script(&header, unit, &parts);
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("create {}: {e}", d.display()))?;
    }
    std::fs::write(out, &src).map_err(|e| format!("write {}: {e}", out.display()))?;

    // final check: evaluate the script as written (asset paths made absolute) and compare
    let mut verify_parts = parts.clone();
    for (p, (file, _)) in verify_parts.iter_mut().filter(|p| p.expr.head.starts_with("load(")).zip(&asset_files) {
        p.expr.head = format!("load({})", crate::blend_script::quote(&file.to_string_lossy()));
    }
    let verify_src = render_script(&[], unit, &verify_parts);
    let evaluated = eval_src(&verify_src).map_err(|e| format!("the generated script {} does not evaluate: {e}", out.display()))?;
    // does it also pass the default --strict check? if not, say so at the top of the script
    let mut strict_scene = Scene::new();
    strict_scene.max_faces_per_part = 0;
    strict_scene.strict_manifold = true;
    if let Err(e) = eval_script_typed(&mut strict_scene, Dialect::Pipe, &verify_src) {
        let msg = e.to_string();
        let line = msg.lines().next().unwrap_or("");
        // line numbers refer to the verification copy, not the written script
        let line = match line.strip_prefix("line ").and_then(|r| r.split_once(": ")) {
            Some((_, rest)) => rest,
            None => line,
        };
        let first = line.chars().take(160).collect::<String>();
        header.insert(
            3,
            format!("NOTE: some meshes are not clean closed solids, so evaluate with `codesculpt eval --no-strict` (first problem: {first})"),
        );
        notes_out.push("NOTE: the script needs `codesculpt eval --no-strict` (see the notes above and the script header)".into());
        let src = render_script(&header, unit, &parts);
        std::fs::write(out, &src).map_err(|e| format!("write {}: {e}", out.display()))?;
    }
    let mut rows = Vec::new();
    for (p, &i) in parts.iter().zip(&ids) {
        let o = &scene.objects[i];
        let ev = o.eval.as_ref().map(|e| e.decimated.as_deref().unwrap_or(e));
        let c = match (evaluated.get_part(&p.ident), ev) {
            (Ok(m), Some(e)) => Some(check(m, e, f)),
            _ => None,
        };
        rows.push(Row { name: p.ident.clone(), kind: if p.expr.head.starts_with("load(") { "mesh".into() } else { p.summary.clone() }, check: c });
    }

    let mut s = format!(
        "OK from-blender {} -> {} ({} parts: {n_code} code, {n_mesh} mesh{})",
        a.input.display(),
        out.display(),
        parts.len(),
        if n_mesh > 0 { format!(" in {}", assets.display()) } else { String::new() }
    );
    s.push_str(&format!("\nunits: {} -> {}", us.note, unit.symbol()));
    let mut bad = 0;
    for r in &rows {
        let status = match r.check {
            Some(c) if c.ok && c.by_area => format!("ok   area {} {}2 (open mesh)", fmt_num(c.ours), unit.symbol()),
            Some(c) if c.ok => format!("ok   vol {} {}3", fmt_num(c.ours), unit.symbol()),
            Some(c) => {
                bad += 1;
                format!(
                    "MISMATCH {} {} vs Blender {} ({:.3}% off, bbox {:.3}%)",
                    if c.by_area { "area" } else { "vol" },
                    fmt_num(c.ours),
                    fmt_num(c.theirs),
                    c.rel * 100.0,
                    c.bbox_err * 100.0
                )
            }
            None => {
                bad += 1;
                "MISSING from the evaluated script".into()
            }
        };
        s.push_str(&format!("\n  {:<24} {:<34} {status}", r.name, truncate(&r.kind, 34)));
    }
    for p in &parts {
        for n in &p.notes {
            s.push_str(&format!("\n  note {}: {n}", p.ident));
        }
    }
    for k in &skipped {
        s.push_str(&format!("\n  skipped {k}"));
    }
    for n in &notes_out {
        s.push_str(&format!("\n{n}"));
    }
    s.push_str(&format!(
        "\nverified: {}/{} parts match Blender's evaluated meshes (volume, or area for open meshes, and bounding box within 0.1%)",
        rows.len() - bad,
        rows.len()
    ));
    Ok(s)
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n - 3).collect();
        t.push_str("...");
        t
    }
}
