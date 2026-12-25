//! `codesculpt convert IN OUT`: read a mesh file and write it in another format, optionally in
//! another unit. The native CLI and the npm CLI (through the WebAssembly session) both run
//! [`Scene::load_for_convert`] then [`Scene::convert_bytes`], so they write the same bytes.
//!
//! Units: files without a unit field (`.stl`, `.obj`, `.ply`, `.off`) are read as `--from` units
//! (default mm); files that declare one (`.glb`, `.gltf`, `.3mf`, `.blend`) keep their real size.
//! The output is written in `--to` units (default: the `--from` unit), declared in the formats that
//! carry a unit and as plain numbers in the ones that do not.

use std::path::Path;

use crate::invariants::MeshInvariants;
use crate::scene::Scene;
use crate::units::Unit;

/// The files `convert` writes, for messages.
pub const OUTPUT_LIST: &str = ".glb, .obj, .stl, .3mf, .bambu.3mf, .step, .ply, .off, .amf, .x3d, .dae, .usda, .usdz, .html";

/// What `convert` is asked to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConvertOpts {
    /// Unit of the numbers in a file without a unit field.
    pub from: Unit,
    /// Unit of the output.
    pub to: Unit,
    /// Keep the file's parts (names, colours, groups) instead of one merged part.
    pub scene: bool,
    /// `yup=` for `.glb`, `.gltf` and `.obj` inputs.
    pub yup: Option<bool>,
}

impl Default for ConvertOpts {
    fn default() -> Self {
        Self { from: Unit::Millimeter, to: Unit::Millimeter, scene: false, yup: None }
    }
}

/// What was read, for the caller to print.
#[derive(Clone, Debug, serde::Serialize)]
pub struct ConvertReport {
    pub ok: bool,
    /// `OK convert 'a.stl' -> 'a.ply' (mm, 1 part)` and one line per part.
    pub text: String,
    pub unit: &'static str,
    pub parts: Vec<ConvertedPart>,
    /// Notes worth showing (a `--from` that a unit-carrying input ignores, plates laid out...).
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct ConvertedPart {
    pub name: String,
    pub invariants: MeshInvariants,
}

/// The output format of `path`: `bambu.3mf` for a Bambu project, else the lower-case extension;
/// an error for a file `convert` does not write.
pub fn output_format(path: &str) -> Result<String, String> {
    let low = path.to_ascii_lowercase();
    if low.ends_with(".bambu.3mf") {
        return Ok("bambu.3mf".into());
    }
    let ext = Path::new(&low).extension().and_then(|e| e.to_str()).unwrap_or("").to_string();
    match ext.as_str() {
        "glb" | "obj" | "stl" | "3mf" | "step" | "stp" | "html" => Ok(ext),
        e if crate::formats::is_export_ext(e) => Ok(ext),
        "" => Err(format!("convert: '{path}' has no extension; the output format comes from it ({OUTPUT_LIST})")),
        e => Err(format!("convert: cannot write '.{e}' (supported: {OUTPUT_LIST}); render pictures with `codesculpt render`")),
    }
}

/// Whether the file at `path` declares its own unit (`.glb`, `.gltf`, `.3mf`, `.blend`).
pub fn input_has_unit(path: &str) -> bool {
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "glb" | "gltf" | "3mf" | "blend")
}

/// The part name for a whole file: its name without the extension (and `.bambu` / `.gcode`).
fn file_stem(path: &str) -> String {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let stem = Path::new(base).file_stem().and_then(|s| s.to_str()).unwrap_or(base);
    let stem = stem.trim_end_matches(".bambu").trim_end_matches(".gcode").trim();
    if stem.is_empty() { "part".into() } else { stem.to_string() }
}

impl Scene {
    /// `convert`, step 1: read `key` (an attached asset, or a file by the scene's import rules)
    /// into this empty scene, in `opts.to` units: every part of the file with `opts.scene`, else
    /// the whole file as one part named after it. `input` and `output` are the names the report
    /// shows. Open and oversized meshes are kept as they are (no strict checks, no face budget).
    pub fn load_for_convert(&mut self, key: &str, input: &str, output: &str, opts: &ConvertOpts) -> Result<ConvertReport, String> {
        if !self.part_names().is_empty() {
            return Err("convert: the scene already has parts; convert into a new session".into());
        }
        let (strict, budget) = (self.strict_manifold, self.max_faces_per_part);
        self.strict_manifold = false;
        self.max_faces_per_part = 0;
        let res = self.load_for_convert_inner(key, input, output, opts);
        self.strict_manifold = strict;
        self.max_faces_per_part = budget;
        res
    }

    fn load_for_convert_inner(&mut self, key: &str, input: &str, output: &str, opts: &ConvertOpts) -> Result<ConvertReport, String> {
        output_format(output)?;
        let mut notes = Vec::new();
        // read in `from`: unit-carrying files are converted to it, the others are taken as it
        self.unit = opts.from;
        let ext = Path::new(key).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let mut parts: Vec<(String, String, crate::mesh::PolyMesh)> = if !opts.scene {
            vec![(file_stem(input), String::new(), self.load_asset_mesh_with_opts(key, opts.yup)?)]
        } else if ext == "3mf" {
            let read = self.load_3mf(key, None)?;
            if read.plates > 1 {
                notes.push(crate::import_3mf::plates_note(input, read.plates, read.plate_step, opts.from));
            }
            read.parts.into_iter().map(|(n, m)| (n, String::new(), m)).collect()
        } else if matches!(ext.as_str(), "glb" | "gltf" | "blend") || ext.is_empty() {
            self.load_glb_parts_with_groups(key, opts.yup)?
        } else {
            vec![(file_stem(input), String::new(), self.load_asset_mesh_with_opts(key, opts.yup)?)]
        };
        if parts.is_empty() {
            return Err(format!("convert: '{input}' has no meshes"));
        }
        let k = opts.from.meters_per_unit() / opts.to.meters_per_unit();
        if (k - 1.0).abs() > 1e-15 {
            for (_, _, m) in &mut parts {
                m.scale(crate::math::Vec3::new(k, k, k));
            }
        }
        self.unit = opts.to;
        self.unit_set = true;
        let mut report_parts = Vec::with_capacity(parts.len());
        let mut taken = std::collections::HashSet::new();
        for (name, group, mesh) in parts {
            let base = if name.trim().is_empty() { "part".to_string() } else { name };
            let mut name = base.clone();
            let mut n = 2;
            while taken.contains(&name) {
                name = format!("{base}_{n}");
                n += 1;
            }
            taken.insert(name.clone());
            let inv = self.set_part(name.clone(), mesh).map_err(|e| format!("convert: {e}"))?;
            if !group.is_empty() {
                self.set_part_group(&name, &group).map_err(|e| format!("convert: {e}"))?;
            }
            report_parts.push(ConvertedPart { name, invariants: inv });
        }
        if input_has_unit(key) && opts.from != Unit::Millimeter && opts.from != opts.to {
            notes.push(format!(
                "--from {} is for files without a unit (.stl, .obj, .ply, .off); '{input}' declares its own, which was used",
                opts.from.symbol()
            ));
        }
        let unit = if opts.from == opts.to || input_has_unit(key) {
            opts.to.symbol().to_string()
        } else {
            format!("{} -> {}", opts.from.symbol(), opts.to.symbol())
        };
        let count = report_parts.len();
        let mut text = format!(
            "OK convert '{input}' -> '{output}' ({unit}, {count} part{})",
            if count == 1 { "" } else { "s" }
        );
        for p in &report_parts {
            if let Some(line) = p.invariants.summary_line(&p.name).lines().next() {
                text.push('\n');
                text.push_str(line);
            }
        }
        for n in &notes {
            text.push_str("\nNOTE: ");
            text.push_str(n);
        }
        Ok(ConvertReport { ok: true, text, unit: opts.to.symbol(), parts: report_parts, notes })
    }

    /// `convert`, step 2: the output file's bytes in `format` (from [`output_format`]): every part
    /// (`scene`) or the one merged part.
    pub fn convert_bytes(&self, format: &str, scene: bool) -> Result<Vec<u8>, String> {
        match format {
            "bambu.3mf" => self.export_bambu_3mf_bytes(scene, None).map_err(|e| e.to_string()),
            f if scene => self.export_scene_bytes(f).map_err(|e| e.to_string()),
            "glb" => self.export_part_glb_bytes(None).map_err(|e| e.to_string()),
            f => {
                let mesh = self.merged_mesh(None).map_err(|e| e.to_string())?;
                self.export_mesh_bytes(&mesh, f)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_formats() {
        assert_eq!(output_format("a/B.USDZ").unwrap(), "usdz");
        assert_eq!(output_format("x.bambu.3mf").unwrap(), "bambu.3mf");
        assert!(output_format("x.png").unwrap_err().contains("codesculpt render"));
        assert!(output_format("noext").unwrap_err().contains("no extension"));
        assert_eq!(file_stem("dir/part.v2.stl"), "part.v2");
        assert_eq!(file_stem("C:\\x\\plate.bambu.3mf"), "plate");
        assert!(input_has_unit("a.GLTF") && !input_has_unit("a.ply"));
    }
}
