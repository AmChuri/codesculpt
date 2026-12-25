//! `codesculpt convert IN OUT [--from UNIT] [--to UNIT] [--scene] [--yup|--no-yup] [--force]`:
//! read a mesh file and write it in the format of OUT's extension (see `codesculpt_core::convert`).
//! An existing OUT is kept unless `--force`; an existing `.3mf` that CodeSculpt did not write (or
//! that a slicer saved since) is never replaced, `--force` or not.

use codesculpt_core::convert::{output_format, ConvertOpts};
use codesculpt_core::{Scene, Unit};
use std::path::Path;
use std::process;

/// Usage line shared with `codesculpt --help` and `codesculpt convert --help`.
pub const USAGE: &str = "codesculpt convert IN.(glb|gltf|3mf|obj|stl|ply|off) OUT.(glb|obj|stl|3mf|bambu.3mf|step|ply|off|amf|x3d|dae|usda|usdz|html) [--from mm|cm|m|um|in|ft] [--to UNIT] [--scene] [--yup|--no-yup] [--force]";

fn usage_err(msg: &str) -> ! {
    eprintln!("ERR: {msg}. Usage: {USAGE}");
    process::exit(2)
}

/// Whether `out` may be written: `Err` with the reason when it may not.
pub fn may_write(out: &Path, force: bool) -> Result<(), String> {
    // a slicer project or foreign .3mf: no flag replaces it
    codesculpt_core::overwrite_guard::check(out)?;
    if !force && out.exists() {
        return Err(format!("'{}' exists; pass --force to replace it", out.display()));
    }
    Ok(())
}

pub fn run(args: &[String]) {
    let mut opts = ConvertOpts::default();
    let mut to: Option<Unit> = None;
    let mut force = false;
    let mut files: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let unit_val = |i: usize| -> Unit {
            let v = args.get(i + 1).filter(|v| !v.starts_with("--")).unwrap_or_else(|| usage_err(&format!("{} requires a unit (mm, cm, m, um, in, ft)", args[i])));
            Unit::parse(v).unwrap_or_else(|e| usage_err(&e))
        };
        match args[i].as_str() {
            "--from" => {
                opts.from = unit_val(i);
                i += 2;
            }
            "--to" => {
                to = Some(unit_val(i));
                i += 2;
            }
            "--scene" => {
                opts.scene = true;
                i += 1;
            }
            "--yup" => {
                opts.yup = Some(true);
                i += 1;
            }
            "--no-yup" => {
                opts.yup = Some(false);
                i += 1;
            }
            "--force" | "-f" => {
                force = true;
                i += 1;
            }
            a if a.starts_with('-') && a != "-" => usage_err(&format!("unknown flag '{a}' for `codesculpt convert`")),
            a => {
                files.push(a);
                i += 1;
            }
        }
    }
    let [input, output] = files[..] else {
        usage_err("`codesculpt convert` takes an input file and an output file")
    };
    opts.to = to.unwrap_or(opts.from);
    let format = output_format(output).unwrap_or_else(|e| usage_err(&e));
    if let (Some(_), Some(kind)) = (opts.yup, codesculpt_core::import::yup_ignored_format(input)) {
        eprintln!("WARN: --yup/--no-yup has no effect on {kind} files, which are read as written (Z-up); it applies to .glb, .gltf and .obj");
    }
    let out = Path::new(output);
    if let Err(e) = may_write(out, force) {
        eprintln!("ERR: {e}");
        process::exit(1);
    }
    let mut scene = Scene::new();
    let report = scene.load_for_convert(input, input, output, &opts).unwrap_or_else(|e| {
        eprintln!("ERR: {e}");
        process::exit(1)
    });
    let bytes = scene.convert_bytes(&format, opts.scene).unwrap_or_else(|e| {
        eprintln!("ERR: {e}");
        process::exit(1)
    });
    if let Err(e) = std::fs::write(out, &bytes) {
        eprintln!("ERR: cannot write '{output}': {e}");
        process::exit(1);
    }
    crate::write_stdout_line(&report.text);
}
