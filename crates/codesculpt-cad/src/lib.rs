//! codesculpt-cad: Opt-in pure-Rust mechanical CAD, STEP/NURBS import, NURBS surfacing,
//! CNC machinability DFM, ISO 286 fit analysis, 2D sketch constraint solving, face-attached
//! workplanes, assembly joints, analytic trimmed solids, CLI, and stdio MCP plugin for CodeSculpt.

pub mod cnc_dfm;
pub mod fits;
pub mod joints;
pub mod mcp;
pub mod nurbs;
pub mod params;
mod rigid;
pub mod sketch_solver;
pub mod spatial;
pub mod step_import;
pub mod trimmed_solid;
pub mod workplane;

pub use cnc_dfm::{
    audit_cnc_mesh, audit_cnc_scene, CncCheck, CncCheckStatus, CncMachine, CncMaterial,
    CncOptions, CncReport,
};
pub use fits::{
    compute_iso_fit, list_metric_fasteners, lookup_metric_fastener, FitClass, IsoFitResult,
    MetricFastenerSpec, ToleranceBand,
};
pub use joints::{
    evaluate_joint_motion, place_by_joint, JointFrame, JointKind, JointMotionReport, JointSpec,
};
pub use nurbs::{NurbsSurface, NurbsTessOptions};
pub use params::{
    apply_param_overrides, diff_params, eval_with_params, eval_with_params_with_roots,
    extract_params, ParamDelta, ParamEvalResult, ParamSchema, ParamSpec,
};
pub use sketch_solver::{
    solve_sketch, EntityRef, SketchConstraint, SketchEntity, SketchSolveResult, SketchSpec,
    SketchStatus, MAX_SKETCH_CONSTRAINTS, MAX_SKETCH_VARIABLES,
};
pub use spatial::{
    probe_mesh_surface, probe_scene_surface, verify_anchors, AnchorCheckResult, AnchorStatus,
    NamedAnchor, ProbedSurfaceKind, SurfaceProbeResult,
};
pub use step_import::{
    import_step_bytes, inspect_step_bytes, StepAssemblyNode, StepColor, StepDocumentSummary,
    StepImportedScene, StepSolidSummary,
};

pub use trimmed_solid::{AnalyticAudit, AnalyticFaceSummary, AnalyticSolid};
pub use workplane::{
    resolve_face_reference, verify_workplane_references, FaceReference, ReferenceResolution,
    ReferenceStatus, Workplane,
};

use codesculpt_core::import::import_mesh_bytes;
use codesculpt_core::{PolyMesh, Scene};
use codesculpt_lang::{eval_script, Dialect};
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum CadError {
    #[error("STEP parse error: {0}")]
    StepParse(String),
    #[error("NURBS error: {0}")]
    Nurbs(String),
    #[error("invalid CNC profile or option: {0}")]
    InvalidOption(String),
    #[error("ISO 286 fit error: {0}")]
    InvalidFit(String),
    #[error("invalid or empty geometry: {0}")]
    InvalidGeometry(String),
    #[error("export error: {0}")]
    Export(String),
    #[error("scene error: {0}")]
    Scene(#[from] codesculpt_core::SceneError),
    #[error("codesculpt-lang evaluation error: {0}")]
    Lang(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, CadError>;

#[derive(Debug, Clone)]
#[expect(clippy::large_enum_variant, reason = "one value per loaded file; boxing the scene would change the public API")]
pub enum LoadedCadInput {
    Mesh(PolyMesh),
    Scene(Scene),
}

/// Load a `.codesculpt`, `.step`/`.stp`, `.glb`, `.obj`, or `.stl` file from disk.
pub fn load_cad_path(path: &Path) -> Result<LoadedCadInput> {
    load_cad_path_with_roots(path, &[])
}

fn check_root(roots: &[PathBuf], p: &Path, what: &str) -> Result<()> {
    codesculpt_core::fs_roots::check_inside_roots(roots, &p.to_string_lossy(), what)
        .map_err(|e| CadError::Io(std::io::Error::new(std::io::ErrorKind::PermissionDenied, e)))
}

/// Like [`load_cad_path`], but the file (and any `load()` in a `.codesculpt` script) must be under
/// `roots` (empty = unrestricted).
pub fn load_cad_path_with_roots(path: &Path, roots: &[PathBuf]) -> Result<LoadedCadInput> {
    check_root(roots, path, "input path")?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let bytes = std::fs::read(path)?;
    load_cad_bytes_with_roots(&bytes, &ext, roots)
}

/// Load geometry from raw bytes given a file extension (or inline CodeSculpt-Pipe script when `ext == "codesculpt"`).
pub fn load_cad_bytes(bytes: &[u8], ext: &str) -> Result<LoadedCadInput> {
    load_cad_bytes_with_roots(bytes, ext, &[])
}

/// Like [`load_cad_bytes`], but `load()`/`import()` inside a script may only read under `roots`.
pub fn load_cad_bytes_with_roots(
    bytes: &[u8],
    ext: &str,
    roots: &[PathBuf],
) -> Result<LoadedCadInput> {
    match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "step" | "stp" => {
            let text = std::str::from_utf8(bytes)
                .map_err(|e| CadError::StepParse(format!("non-UTF8 STEP file: {e}")))?;
            let imported = import_step_bytes(text.as_bytes())?;
            Ok(LoadedCadInput::Scene(imported.scene))
        }
        "glb" | "obj" | "stl" => {
            let mesh = import_mesh_bytes(bytes, ext).map_err(CadError::InvalidGeometry)?;
            Ok(LoadedCadInput::Mesh(mesh))
        }
        "codesculpt" | "" => {
            let src = std::str::from_utf8(bytes)
                .map_err(|e| CadError::Lang(format!("non-UTF8 CodeSculpt script: {e}")))?;
            eval_codesculpt_scene(src, roots)
        }
        other => Err(CadError::InvalidOption(format!(
            "unsupported input extension '.{other}' (supported: .codesculpt, .step, .stp, .glb, .obj, .stl)"
        ))),
    }
}

/// Load either a file path on disk or an inline CodeSculpt-Pipe script string (for MCP tools).
pub fn load_cad_path_or_inline(input: &str) -> Result<LoadedCadInput> {
    load_cad_path_or_inline_with_roots(input, &[])
}

/// Like [`load_cad_path_or_inline`], but file inputs and `load()` inside scripts must be under
/// `roots` (empty = unrestricted).
pub fn load_cad_path_or_inline_with_roots(
    input: &str,
    roots: &[PathBuf],
) -> Result<LoadedCadInput> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(CadError::InvalidGeometry("empty input".into()));
    }
    if !trimmed.contains('\n') {
        let p = Path::new(trimmed);
        if p.exists() && p.is_file() {
            return load_cad_path_with_roots(p, roots);
        }
    }
    if trimmed.starts_with("ISO-10303-21;") {
        let imported = import_step_bytes(trimmed.as_bytes())?;
        return Ok(LoadedCadInput::Scene(imported.scene));
    }
    eval_codesculpt_scene(trimmed, roots)
}

fn eval_codesculpt_scene(script: &str, roots: &[PathBuf]) -> Result<LoadedCadInput> {
    let mut scene = Scene::new();
    scene.strict_manifold = false;
    scene.set_fs_import_roots(roots.to_vec());
    eval_script(&mut scene, Dialect::Pipe, script).map_err(CadError::Lang)?;
    if scene.part_names().is_empty() {
        return Err(CadError::InvalidGeometry(
            "CodeSculpt-Pipe script produced no parts".into(),
        ));
    }
    Ok(LoadedCadInput::Scene(scene))
}

/// Export a [`Scene`] to `.glb`, `.step`/`.stp`, `.3mf`, `.stl`, `.obj`, `.svg`, or `.png`.
/// Returns the number of bytes written.
pub fn export_scene_to_path(
    scene: &Scene,
    out: &Path,
    view: &str,
    size: usize,
) -> Result<usize> {
    let ext = out
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => {
            scene.render_preview_scene_view(out, size, view)?;
            Ok(std::fs::metadata(out)?.len() as usize)
        }
        "svg" => {
            scene.export_blueprint_svg_scene(out)?;
            Ok(std::fs::metadata(out)?.len() as usize)
        }
        "glb" | "step" | "stp" | "3mf" | "stl" | "obj" => Ok(scene.export_scene_path(out)?),
        other => Err(CadError::Export(format!(
            "unsupported export extension '.{other}' (supported: .glb, .step, .stp, .3mf, .stl, .obj, .svg, .png)"
        ))),
    }
}
