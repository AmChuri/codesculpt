//! Opt-in JSON-RPC 2.0 stdio MCP server for `codesculpt-print` (`607` `o200k` tokens for tools/list).

use crate::calibration::{radial_clearance_from_value, resolve_bore_fit, BoreOrientation, FitCalibrationProfile};
use crate::dfm::{
    compute_checked_pose, CheckedPose, CompactDfmIssue, DfmCheckStatus, DfmOptions, DfmReport,
    PlacementMode, PrintStats,
};
use crate::export_3mf::Export3mfOptions;
use crate::gate::{verify_spec_on_mesh, SpecContract, SpecEvalContext, SpecReport};
use crate::orient::OrientCandidate;
use crate::profiles::{
    default_material_for_printer, get_material, list_heat_inserts, list_materials,
    list_printers, MaterialProfile, PrinterProfile,
};
use crate::units::{UnitMode, UnitScale};
use crate::{
    check_heatmap_out, check_model_out, load_input_or_inline_with_roots, parse_tech, LoadedInput,
    PrintError, DEFAULT_PRINTER_ID,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub fn tools_list_json() -> Value {
    json!([
        {
            "name": "print_check",
            "description": "Audit 3D printability (9 DFM checks) on .sculpt/.stl/.obj/.glb or CodeSculpt-Pipe script; optional heatmap PNG (saved to heatmap_out, also returned inline).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input": { "type": "string" },
                    "printer": { "type": "string" },
                    "material": { "type": "string" },
                    "unit": { "type": "string", "enum": ["auto", "m", "mm"] },
                    "scale": { "type": "number" },
                    "nozzle": { "type": "number" },
                    "placement": { "type": "string", "enum": ["auto", "fixed"], "description": "fixed: as given, no centring" },
                    "spec": { "description": "bores/bbox_mm to verify: object or .json path" },
                    "calibration": { "description": "measured bore corrections: object or .json path" },
                    "heatmap_out": { "type": "string" }
                },
                "required": ["input"]
            }
        },
        {
            "name": "print_prep",
            "description": "Auto-orient part for minimal overhangs/islands and bed stability: best plus up to 5 runner-up top_candidates; optional oriented mesh or heatmap PNG (saved to heatmap_out, also returned inline).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input": { "type": "string" },
                    "printer": { "type": "string" },
                    "material": { "type": "string" },
                    "unit": { "type": "string", "enum": ["auto", "m", "mm"] },
                    "scale": { "type": "number" },
                    "out": { "type": "string" },
                    "heatmap_out": { "type": "string" }
                },
                "required": ["input"]
            }
        },
        {
            "name": "print_export",
            "description": "Export mm-scaled Deflate .3mf (slicer configs + thumbnail), .step, .stl, .obj, or .glb.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input": { "type": "string" },
                    "out": { "type": "string" },
                    "printer": { "type": "string" },
                    "material": { "type": "string" },
                    "unit": { "type": "string", "enum": ["auto", "m", "mm"] },
                    "scale": { "type": "number" },
                    "nozzle": { "type": "number" },
                    "placement": { "type": "string", "enum": ["fixed", "auto"], "description": "auto: .3mf at the checked bed pose" },
                    "orient": { "type": "boolean" }
                },
                "required": ["input", "out"]
            }
        },
        {
            "name": "print_profiles",
            "description": "List built-in FDM/MSLA/SLS printers, materials, and M2-M5 heat-set inserts; or with fit, the bore for a shaft.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tech": { "type": "string", "enum": ["fdm", "sla", "msla", "sls"] },
                    "fit": { "type": "object", "description": "{shaft_mm, clearance: mm|fit name (slip), orientation: vertical|horizontal|angled}" },
                    "printer": { "type": "string" },
                    "material": { "type": "string" },
                    "nozzle": { "type": "number" },
                    "calibration": { "description": "object or .json path" }
                }
            }
        }
    ])
}

#[derive(Serialize)]
struct McpCheckOutput {
    printable: bool,
    printer_id: String,
    material_id: String,
    part_count: usize,
    checked_pose: CheckedPose,
    unit_scale: UnitScale,
    checks: BTreeMap<String, DfmCheckStatus>,
    issues: Vec<CompactDfmIssue>,
    stats: PrintStats,
    ams_swaps: usize,
    purge_grams: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    spec_report: Option<SpecReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    heatmap_out: Option<String>,
}

impl McpCheckOutput {
    fn from_report(
        report: DfmReport,
        part_count: usize,
        unit_scale: UnitScale,
        heatmap_out: Option<String>,
        spec_report: Option<SpecReport>,
    ) -> Self {
        let ams_swaps = report.stats.ams_swap_count;
        let purge_grams = report.stats.purge_mass_g;
        let issues = report.issues.iter().map(CompactDfmIssue::from).collect();
        // a failed spec makes the part not printable, as the CLI's `check --spec` does
        let printable = report.printable && spec_report.as_ref().is_none_or(|s| s.passed);
        Self {
            printable,
            printer_id: report.printer_id,
            material_id: report.material_id,
            part_count,
            checked_pose: report.checked_pose,
            unit_scale,
            checks: report.checks,
            issues,
            stats: report.stats,
            ams_swaps,
            purge_grams,
            spec_report,
            heatmap_out,
        }
    }
}

#[derive(Serialize)]
struct McpPrepOutput {
    rotated_from_input: bool,
    candidates_evaluated: usize,
    best: OrientCandidate,
    /// The next-best candidates by score (lowest first), at most [`TOP_CANDIDATES`]; `best` is not repeated.
    top_candidates: Vec<OrientCandidate>,
    report: McpCheckOutput,
    #[serde(skip_serializing_if = "Option::is_none")]
    out: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    heatmap_out: Option<String>,
}

/// How many candidates besides `best` a `print_prep` reply lists.
const TOP_CANDIDATES: usize = 5;

/// The candidates after `best`, lowest score first (ties keep evaluation order), `best` left out.
fn runner_up_candidates(candidates: Vec<OrientCandidate>, best: &OrientCandidate) -> Vec<OrientCandidate> {
    let mut rest: Vec<OrientCandidate> = candidates.into_iter().filter(|c| c.index != best.index).collect();
    rest.sort_by(|a, b| a.score.total_cmp(&b.score));
    rest.truncate(TOP_CANDIDATES);
    rest
}

/// A tool's compact JSON text, plus the heatmap PNG when `heatmap_out` was given.
struct ToolReply {
    text: String,
    png: Option<Vec<u8>>,
}

impl ToolReply {
    fn json<T: Serialize>(value: &T, png: Option<Vec<u8>>) -> std::result::Result<Self, String> {
        let text = serde_json::to_string(value).map_err(|e| format!("json serialization failed: {e}"))?;
        Ok(Self { text, png })
    }
}

#[derive(Serialize)]
struct McpExportOutput {
    ok: bool,
    out: String,
    format: String,
    output_unit: String,
    bytes: usize,
    printer_id: String,
    material_id: String,
    oriented: bool,
    checked_pose: CheckedPose,
    unit_scale: UnitScale,
    parts: usize,
    bbox_min_mm: [f64; 3],
    bbox_max_mm: [f64; 3],
    size_mm: [f64; 3],
}

fn opt_str_arg<'a>(args: &'a Value, keys: &[&str]) -> std::result::Result<Option<&'a str>, String> {
    for &k in keys {
        if let Some(v) = args.get(k) {
            if v.is_null() {
                continue;
            }
            let s = v
                .as_str()
                .ok_or_else(|| format!("'{k}' must be a string"))?;
            return Ok(Some(s));
        }
    }
    Ok(None)
}

fn opt_nonempty_str_arg<'a>(
    args: &'a Value,
    keys: &[&str],
    field_name: &str,
) -> std::result::Result<Option<&'a str>, String> {
    match opt_str_arg(args, keys)? {
        Some(s) if s.trim().is_empty() => Err(format!("'{field_name}' must not be empty")),
        other => Ok(other),
    }
}

fn opt_f64_arg(args: &Value, key: &str) -> std::result::Result<Option<f64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            let n = v
                .as_f64()
                .ok_or_else(|| format!("'{key}' must be a positive finite number"))?;
            if !n.is_finite() || n <= 0.0 {
                return Err(format!("'{key}' must be finite and > 0, got {n}"));
            }
            Ok(Some(n))
        }
    }
}

fn opt_bool_arg(args: &Value, key: &str, default: bool) -> std::result::Result<bool, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| format!("'{key}' must be a boolean")),
    }
}

struct CommonResolved {
    loaded_mm: LoadedInput,
    unit_scale: UnitScale,
    printer: &'static PrinterProfile,
    material: &'static MaterialProfile,
}

fn resolve_common(args: &Value, roots: &[PathBuf]) -> std::result::Result<CommonResolved, String> {
    let input = opt_str_arg(args, &["input", "path", "file", "code", "script"])?
        .ok_or_else(|| "missing 'input' string".to_string())?;
    let printer_id = opt_str_arg(args, &["printer", "printer_id", "profile"])?.unwrap_or(DEFAULT_PRINTER_ID);
    let printer = crate::custom_profiles::resolve_printer(printer_id)?
        .ok_or_else(|| PrintError::UnknownPrinter(printer_id.to_string()).to_string())?;
    let material = match opt_str_arg(args, &["material", "material_id", "filament"])? {
        Some(mid) => get_material(mid)
            .ok_or_else(|| PrintError::UnknownMaterial(mid.to_string()).to_string())?,
        None => default_material_for_printer(printer),
    };
    let unit_mode = match opt_str_arg(args, &["unit", "units"])? {
        Some(u) => UnitMode::parse(u).map_err(|e| e.to_string())?,
        None => UnitMode::Auto,
    };
    let scale_mult = opt_f64_arg(args, "scale")?;

    let loaded = load_input_or_inline_with_roots(input, roots).map_err(|e| e.to_string())?;
    let unit_scale = loaded
        .resolve_units_and_scale(unit_mode, scale_mult)
        .map_err(|e| e.to_string())?;
    let loaded_mm = loaded
        .try_scaled_to_mm(unit_scale.scale_to_mm)
        .map_err(|e| e.to_string())?;

    Ok(CommonResolved {
        loaded_mm,
        unit_scale,
        printer,
        material,
    })
}

/// Refuse the whole call, before anything is read or written, if any output is outside the roots.
fn check_out_paths(roots: &[PathBuf], paths: &[Option<&String>]) -> std::result::Result<(), String> {
    for p in paths.iter().flatten() {
        codesculpt_core::fs_roots::check_inside_roots(roots, p, "output path")?;
    }
    Ok(())
}

/// Write a model file; an existing `.3mf` the overwrite guard protects is left alone.
fn write_model_out(path_str: &str, bytes: &[u8]) -> std::result::Result<(), String> {
    let p = Path::new(path_str);
    check_model_out(p)?;
    std::fs::write(p, bytes).map_err(|e| format!("failed writing '{path_str}': {e}"))
}

/// Write a heatmap PNG; never over an existing `.3mf`.
fn write_heatmap_out(path_str: &str, bytes: &[u8]) -> std::result::Result<(), String> {
    check_heatmap_out(Path::new(path_str))?;
    std::fs::write(path_str, bytes).map_err(|e| format!("failed writing heatmap '{path_str}': {e}"))
}

/// A JSON argument given inline (object or JSON text) or as a path to a `.json` file; a path
/// must be inside the roots like every other file the tools read.
fn json_or_file_arg<T>(
    args: &Value,
    key: &str,
    roots: &[PathBuf],
    from_value: fn(&Value) -> std::result::Result<T, String>,
    from_str: fn(&str) -> std::result::Result<T, String>,
) -> std::result::Result<Option<T>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(obj @ Value::Object(_)) => from_value(obj).map(Some),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.starts_with('{') {
                return from_str(t).map(Some);
            }
            codesculpt_core::fs_roots::check_inside_roots(roots, t, &format!("{key} path"))?;
            let raw = std::fs::read_to_string(t).map_err(|e| format!("failed reading {key} '{t}': {e}"))?;
            from_str(&raw).map(Some)
        }
        Some(_) => Err(format!("'{key}' must be a JSON object or a path to a .json file")),
    }
}

fn spec_arg(args: &Value, roots: &[PathBuf]) -> std::result::Result<Option<SpecContract>, String> {
    json_or_file_arg(args, "spec", roots, SpecContract::from_value, SpecContract::from_json_str)
}

fn calibration_arg(args: &Value, roots: &[PathBuf]) -> std::result::Result<Option<FitCalibrationProfile>, String> {
    json_or_file_arg(
        args,
        "calibration",
        roots,
        FitCalibrationProfile::from_value,
        FitCalibrationProfile::from_json_str,
    )
}

fn placement_arg(args: &Value, default: PlacementMode) -> std::result::Result<PlacementMode, String> {
    match opt_str_arg(args, &["placement"])? {
        Some(p) => PlacementMode::parse(p),
        None => Ok(default),
    }
}

fn handle_print_check(args: &Value, roots: &[PathBuf]) -> std::result::Result<ToolReply, String> {
    let heatmap_out = opt_nonempty_str_arg(args, &["heatmap_out"], "heatmap_out")?.map(str::to_string);
    check_out_paths(roots, &[heatmap_out.as_ref()])?;
    if let Some(ref hm) = heatmap_out {
        check_heatmap_out(Path::new(hm))?;
    }
    let placement = placement_arg(args, PlacementMode::Auto)?;
    let nozzle = opt_f64_arg(args, "nozzle")?;
    let spec = spec_arg(args, roots)?;
    let calibration = calibration_arg(args, roots)?;
    let resolved = resolve_common(args, roots)?;

    let opts = DfmOptions { nozzle_mm: nozzle, placement, ..Default::default() };
    let report = resolved.loaded_mm.audit(resolved.printer, resolved.material, &opts);
    let spec_report = spec.as_ref().map(|contract| {
        let ctx = SpecEvalContext {
            printer_id: resolved.printer.id,
            nozzle_mm: nozzle.unwrap_or(resolved.printer.default_nozzle_mm),
            material_id: resolved.material.id,
            calibration: calibration.as_ref(),
        };
        verify_spec_on_mesh(&resolved.loaded_mm.to_merged_mesh(), contract, Some(ctx))
    });

    let mut png = None;
    if let Some(ref hm_path) = heatmap_out {
        let bytes = resolved
            .loaded_mm
            .render_heatmap_png(&report, 512)
            .map_err(|e| e.to_string())?;
        write_heatmap_out(hm_path, &bytes)?;
        png = Some(bytes);
    }

    let out = McpCheckOutput::from_report(
        report,
        resolved.loaded_mm.part_count(),
        resolved.unit_scale,
        heatmap_out,
        spec_report,
    );
    ToolReply::json(&out, png)
}

fn handle_print_prep(args: &Value, roots: &[PathBuf]) -> std::result::Result<ToolReply, String> {
    let out_path = opt_nonempty_str_arg(args, &["out", "output", "out_path"], "out")?.map(str::to_string);
    let heatmap_out = opt_nonempty_str_arg(args, &["heatmap_out"], "heatmap_out")?.map(str::to_string);
    check_out_paths(roots, &[out_path.as_ref(), heatmap_out.as_ref()])?;
    if let Some(ref p) = out_path {
        check_model_out(Path::new(p))?;
    }
    if let Some(ref hm) = heatmap_out {
        check_heatmap_out(Path::new(hm))?;
    }
    let resolved = resolve_common(args, roots)?;

    let (oriented, orient_res) = resolved
        .loaded_mm
        .auto_orient_mm(resolved.printer, resolved.material, &DfmOptions::default())
        .map_err(|e| e.to_string())?;

    if let Some(ref path_str) = out_path {
        let p = Path::new(path_str);
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
        let opts_3mf = Export3mfOptions {
            part_name: oriented.source_label.clone(),
            scale_to_mm: 1.0,
            ..Default::default()
        };
        let bytes = oriented
            .export_to_format_bytes(ext, resolved.printer, resolved.material, &opts_3mf)
            .map_err(|e| e.to_string())?;
        write_model_out(path_str, &bytes)?;
    }

    let mut png = None;
    if let Some(ref hm_path) = heatmap_out {
        let bytes = oriented
            .render_heatmap_png(&orient_res.report, 512)
            .map_err(|e| e.to_string())?;
        write_heatmap_out(hm_path, &bytes)?;
        png = Some(bytes);
    }

    let top_candidates = runner_up_candidates(orient_res.candidates, &orient_res.best);
    let report = McpCheckOutput::from_report(
        orient_res.report,
        oriented.part_count(),
        resolved.unit_scale,
        heatmap_out.clone(),
        None,
    );
    let out = McpPrepOutput {
        rotated_from_input: orient_res.rotated_from_input,
        candidates_evaluated: orient_res.candidates_evaluated,
        best: orient_res.best,
        top_candidates,
        report,
        out: out_path,
        heatmap_out,
    };
    ToolReply::json(&out, png)
}

fn handle_print_export(args: &Value, roots: &[PathBuf]) -> std::result::Result<ToolReply, String> {
    let out_path = opt_nonempty_str_arg(args, &["out", "output", "out_path"], "out")?
        .ok_or_else(|| "missing 'out' path".to_string())?
        .to_string();
    check_out_paths(roots, &[Some(&out_path)])?;
    check_model_out(Path::new(&out_path))?;
    let orient = opt_bool_arg(args, "orient", false)?;
    let placement = placement_arg(args, PlacementMode::Fixed)?;
    let nozzle = opt_f64_arg(args, "nozzle")?;
    let resolved = resolve_common(args, roots)?;

    let dfm_opts = DfmOptions { nozzle_mm: nozzle, placement, ..Default::default() };
    let target = if orient {
        resolved
            .loaded_mm
            .auto_orient_mm(resolved.printer, resolved.material, &dfm_opts)
            .map_err(|e| e.to_string())?
            .0
    } else {
        resolved.loaded_mm
    };
    let bb = target.aabb();
    // auto_orient_mm already moved the part onto the bed: its pose is checked as it stands
    let pose_opts = if orient { DfmOptions { placement: PlacementMode::Fixed, ..dfm_opts } } else { dfm_opts };
    let checked_pose = compute_checked_pose(bb.min.to_array(), bb.max.to_array(), resolved.printer, &pose_opts);
    let build_transform_mm = checked_pose.transform_3mf.as_ref().map(|_| checked_pose.translation_mm);

    let p = Path::new(&out_path);
    let ext = p
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let opts_3mf = Export3mfOptions {
        part_name: target.source_label.clone(),
        scale_to_mm: 1.0,
        nozzle_mm: nozzle,
        build_transform_mm,
        ..Default::default()
    };

    let bytes = target
        .export_to_format_bytes(&ext, resolved.printer, resolved.material, &opts_3mf)
        .map_err(|e| e.to_string())?;
    write_model_out(&out_path, &bytes)?;

    let sz = bb.size();
    let output_unit = crate::export_format_output_unit(&ext).to_string();
    let out = McpExportOutput {
        ok: true,
        out: out_path,
        format: ext,
        output_unit,
        bytes: bytes.len(),
        printer_id: resolved.printer.id.to_string(),
        material_id: resolved.material.id.to_string(),
        oriented: orient,
        checked_pose,
        unit_scale: resolved.unit_scale,
        parts: target.part_count(),
        bbox_min_mm: bb.min.to_array(),
        bbox_max_mm: bb.max.to_array(),
        size_mm: sz.to_array(),
    };
    ToolReply::json(&out, None)
}

/// `print_profiles` with `fit`: the bore to model for a shaft, and the measured correction if a
/// calibration covers this printer, nozzle, material and orientation.
fn handle_fit(fit: &Value, args: &Value, roots: &[PathBuf]) -> std::result::Result<ToolReply, String> {
    let fit = fit
        .as_object()
        .ok_or_else(|| "'fit' must be an object, e.g. {\"shaft_mm\": 8, \"clearance\": \"slip\", \"orientation\": \"vertical\"}".to_string())?;
    let printer_id = opt_str_arg(args, &["printer", "printer_id"])?.unwrap_or(DEFAULT_PRINTER_ID);
    let printer = crate::custom_profiles::resolve_printer(printer_id)?
        .ok_or_else(|| PrintError::UnknownPrinter(printer_id.to_string()).to_string())?;
    let material = match opt_str_arg(args, &["material", "material_id"])? {
        Some(mid) => get_material(mid).ok_or_else(|| PrintError::UnknownMaterial(mid.to_string()).to_string())?,
        None => default_material_for_printer(printer),
    };
    let nozzle_mm = opt_f64_arg(args, "nozzle")?.unwrap_or(printer.default_nozzle_mm);
    let shaft = fit
        .get("shaft_mm")
        .or_else(|| fit.get("nominal_shaft_diameter_mm"))
        .and_then(Value::as_f64)
        .ok_or_else(|| "'fit' needs shaft_mm (the shaft diameter), e.g. {\"shaft_mm\": 8, \"clearance\": \"slip\"}".to_string())?;
    let clearance_val = match (fit.get("radial_clearance_mm"), fit.get("clearance")) {
        (Some(_), Some(_)) => return Err("'fit' takes clearance or radial_clearance_mm, not both".into()),
        (a, b) => a.or(b),
    };
    let clearance = radial_clearance_from_value(clearance_val)?;
    let orientation = BoreOrientation::parse(fit.get("orientation").and_then(Value::as_str).unwrap_or("vertical"))?;
    let calibration = calibration_arg(args, roots)?;
    let res = resolve_bore_fit(
        calibration.as_ref(),
        printer.id,
        nozzle_mm,
        material.id,
        orientation,
        shaft,
        clearance,
    )?;
    ToolReply::json(&res, None)
}

fn handle_print_profiles(args: &Value, roots: &[PathBuf]) -> std::result::Result<ToolReply, String> {
    if let Some(fit) = args.get("fit").filter(|v| !v.is_null()) {
        return handle_fit(fit, args, roots);
    }
    let tech = match opt_str_arg(args, &["tech", "technology"])? {
        Some(t) => Some(parse_tech(t).map_err(|e| e.to_string())?),
        None => None,
    };
    let mut printers = list_printers(tech);
    printers.extend(
        crate::custom_profiles::list_custom_printers()?
            .into_iter()
            .filter(|p| tech.is_none_or(|t| p.tech == t)),
    );
    let payload = json!({
        "printers": printers,
        "materials": list_materials(tech),
        "heat_inserts": list_heat_inserts(),
    });
    ToolReply::json(&payload, None)
}

fn handle_tool_call(
    name: &str,
    args: &Value,
    roots: &[PathBuf],
) -> std::result::Result<ToolReply, String> {
    if !args.is_object() {
        return Err("'arguments' must be an object".into());
    }
    match name {
        "print_check" => handle_print_check(args, roots),
        "print_prep" => handle_print_prep(args, roots),
        "print_export" => handle_print_export(args, roots),
        "print_profiles" => handle_print_profiles(args, roots),
        other => Err(format!("unknown tool '{other}'")),
    }
}

/// MCP content blocks: the JSON text, then the heatmap as an inline PNG image block (as the
/// core `codesculpt-mcp` server returns renders).
fn tool_content(reply: ToolReply) -> Vec<Value> {
    let mut content = vec![json!({ "type": "text", "text": reply.text })];
    if let Some(png) = reply.png.filter(|b| !b.is_empty()) {
        content.push(json!({
            "type": "image",
            "data": codesculpt_core::viewer::base64(&png),
            "mimeType": "image/png"
        }));
    }
    content
}

pub fn handle_jsonrpc_value(req: &Value) -> Option<Value> {
    handle_jsonrpc_value_with_roots(req, &[])
}

/// Like [`handle_jsonrpc_value`], but tool file reads and writes must be under `roots`
/// (empty = unrestricted).
pub fn handle_jsonrpc_value_with_roots(req: &Value, roots: &[PathBuf]) -> Option<Value> {
    let Some(obj) = req.as_object() else {
        return Some(json!({
            "jsonrpc": "2.0",
            "id": null,
            "error": {
                "code": -32600,
                "message": "invalid request: expected JSON object"
            }
        }));
    };
    let id = obj.get("id").cloned()?;
    let method = obj.get("method").and_then(Value::as_str).unwrap_or("");

    let resp = match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "codesculpt-print-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        }),
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": tools_list_json() }
        }),
        "tools/call" => {
            let Some(params) = obj.get("params").and_then(Value::as_object) else {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {
                        "code": -32602,
                        "message": "invalid params: expected object"
                    }
                }));
            };
            let Some(name) = params
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            else {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {
                        "code": -32602,
                        "message": "invalid params: missing non-empty tool 'name'"
                    }
                }));
            };
            let args = match params.get("arguments") {
                None | Some(Value::Null) => json!({}),
                Some(v) => v.clone(),
            };
            let (is_err, reply) = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                handle_tool_call(name, &args, roots)
            })) {
                Ok(Ok(reply)) => (false, reply),
                Ok(Err(e)) => (true, ToolReply { text: format!("ERR: {e}"), png: None }),
                Err(payload) => {
                    let msg = payload
                        .downcast_ref::<&str>()
                        .copied()
                        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                        .unwrap_or("internal panic");
                    let text = format!("ERR: internal panic in tool '{name}': {msg}");
                    (true, ToolReply { text, png: None })
                }
            };
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": tool_content(reply),
                    "isError": is_err
                }
            })
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32601,
                "message": format!("method not found: {method}")
            }
        }),
    };
    Some(resp)
}

pub fn handle_jsonrpc_request(line: &str) -> Option<String> {
    handle_jsonrpc_request_with_roots(line, &[])
}

/// Like [`handle_jsonrpc_request`], with file access limited to `roots` (empty = unrestricted).
pub fn handle_jsonrpc_request_with_roots(line: &str, roots: &[PathBuf]) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let req: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(e) => {
            let err = json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": {
                    "code": -32700,
                    "message": format!("parse error: {e}")
                }
            });
            return Some(err.to_string());
        }
    };
    handle_jsonrpc_value_with_roots(&req, roots).map(|v| v.to_string())
}

pub fn run_mcp_stdio() -> crate::Result<()> {
    run_mcp_stdio_with_roots(&[])
}

/// Run the stdio server with file access limited to `roots` (empty = unrestricted).
pub fn run_mcp_stdio_with_roots(roots: &[PathBuf]) -> crate::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();

    loop {
        let mut line = String::new();
        let n = stdin.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        if let Some(resp) = handle_jsonrpc_request_with_roots(&line, roots) {
            let mut out = io::BufWriter::new(stdout.lock());
            writeln!(out, "{resp}")?;
            out.flush()?;
        }
    }
    Ok(())
}
