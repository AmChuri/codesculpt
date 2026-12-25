//! codesculpt-mcp: Compact stdio JSON-RPC 2.0 MCP server (~1,480 o200k tokens across 4 tools).
//!
//! Tools:
//!   1. `eval`    — Execute transactional CodeSculpt-Pipe code; returns compact state & spatial diff
//!   2. `inspect` — Return scene invariants/tags or a domain topic spec without mutating state
//!   3. `tx`      — Copy-on-write snapshot control (`checkpoint`, `rollback`, `undo`, `reset`)
//!   4. `export`  — Export `.glb`, `.step`, `.3mf`, `.stl`, `.obj`, `.ply`, `.off`, `.amf`, `.x3d`, `.dae`, `.usda`,
//!      `.usdz`, `.svg`, `.blend` (via Blender bridge), or 4-view `.png`
//!
//! Prompts (`print-part`, `fit-parts`, `review-model`) and the spec as resources
//! (`codesculpt://spec`, `codesculpt://spec/<topic>`) come from `prompts.rs`; they add nothing to
//! `tools/list`.
//!
//! `--http [ADDR]` serves the same tools as a remote MCP server (Streamable HTTP, see `remote.rs`).

mod http;
mod prompts;
mod remote;

use codesculpt_core::anim;
use codesculpt_core::invariants::DisplayVolume;
use codesculpt_core::{Scene, SceneError};
use codesculpt_lang::{eval_script_opts, spec_topic, Dialect, EvalOptions, SPEC_PIPE};
use serde_json::{json, Value};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

/// Opt-in file-access roots (`--root DIR`, repeatable, or `CODESCULPT_MCP_ROOT=DIR[:DIR]`).
/// Empty = unrestricted (previous behaviour).
static ROOTS: OnceLock<Vec<PathBuf>> = OnceLock::new();

use codesculpt_core::fs_roots::parse_roots_from;

fn check_inside_roots(roots: &[PathBuf], p: &str, what: &str) -> Result<(), String> {
    codesculpt_core::fs_roots::check_inside_roots(roots, p, what).map_err(|e| format!("ERR: {e}"))
}

fn check_out_paths(paths: &[String]) -> Result<(), String> {
    let roots = ROOTS.get().map(Vec::as_slice).unwrap_or(&[]);
    for p in paths {
        check_inside_roots(roots, p, "output path")?;
    }
    Ok(())
}

struct ExportOptions<'a> {
    part: Option<&'a str>,
    is_scene: bool,
    size: usize,
    view: &'a str,
    /// The eval's code: `.html` outputs of a script with `param()`s become customizer pages.
    script: Option<&'a str>,
}

/// The WebAssembly engine a customizer page carries (`npm run build:wasm`).
#[cfg(feature = "customizer")]
const ENGINE: &[u8] = include_bytes!("../../../wasm/codesculpt.wasm");

/// Builds without the `customizer` feature: what an `.html` out of a script with `param()`s says.
const NO_ENGINE_NOTE: &str = "NOTE: plain viewer: customizer pages (controls for the param()s) come from the npm package \
     (`npx codesculpt eval x.sculpt --out x.html`), the playground, or a build with `--features customizer`";

struct ToolCallResult {
    is_error: bool,
    text: String,
    png_blocks: Vec<Vec<u8>>,
    /// Extra MCP content blocks (remote mode: embedded export files).
    resources: Vec<Value>,
}

impl ToolCallResult {
    fn ok(ok: ToolOk) -> Self {
        Self {
            is_error: false,
            text: ok.text,
            png_blocks: ok.png_blocks,
            resources: ok.resources,
        }
    }

    fn err(text: impl Into<String>) -> Self {
        Self {
            is_error: true,
            text: text.into(),
            png_blocks: Vec::new(),
            resources: Vec::new(),
        }
    }
}

/// Where `eval(out=[...])` and `export` files go.
enum Sink<'a> {
    /// stdio: files are written to disk (inside `--root` when set).
    Disk,
    /// `--http`: files become download links (small ones also embedded) of one remote session.
    Remote(&'a mut remote::Delivery),
}

impl Sink<'_> {
    /// Check the requested paths before anything runs; remote paths become plain file names.
    fn prepare(&self, paths: Vec<String>) -> Result<Vec<String>, String> {
        match self {
            Sink::Disk => check_out_paths(&paths).map(|()| paths),
            Sink::Remote(_) => remote::file_names(paths),
        }
    }

    fn export_one(&mut self, scene: &mut Scene, p: &str, o: &ExportOptions<'_>) -> Result<(String, Option<Vec<u8>>), String> {
        let mut done = match self {
            Sink::Disk => export_single_path(scene, p, o),
            Sink::Remote(delivery) => match customizer_page(scene, p, o)? {
                Some((msg, bytes)) => remote::deliver_made(scene, delivery, p, msg, bytes),
                None => remote::export_one(scene, delivery, p, o.part, o.is_scene, o.size, o.view),
            },
        }?;
        if !cfg!(feature = "customizer") && customizer_script(scene, p, o).is_some() {
            done.0 = format!("{}\n{NO_ENGINE_NOTE}", done.0);
        }
        Ok(done)
    }

    fn take_resources(&mut self) -> Vec<Value> {
        match self {
            Sink::Disk => Vec::new(),
            Sink::Remote(delivery) => delivery.take_resources(),
        }
    }
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn tools_schema() -> Value {
    json!([
        {
            "name": "eval",
            "description": format!("Run CodeSculpt-Pipe (strict=true default auto-rolls back; auto-lints; out[] exports + inline PNG).\n{SPEC_PIPE}"),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "code": { "type": "string" },
                    "strict": { "type": "boolean" },
                    "strict_expect": { "type": "boolean" },
                    "out": { "type": "array", "items": { "type": "string" }, "description": "Export/render paths (.png returns inline)." },
                    "part": { "type": "string" },
                    "scene": { "type": "boolean", "description": "All parts." },
                    "size": { "type": "integer" },
                    "view": { "type": "string", "enum": ["quad", "front", "back", "right", "left", "top", "iso", "camera"] },
                    "print": { "type": "string", "description": "Print check of the plate: a1, a1/petg, p1s..." },
                    "params": { "type": "object", "description": "param() values" }
                },
                "required": ["code"]
            }
        },
        {
            "name": "inspect",
            "description": "Scene invariants, single-part features, full lint/contacts, or topic spec.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "topic": {
                        "type": "string",
                        "enum": ["maker", "deform", "curves", "sketch", "uv", "normals", "remesh", "scene", "expect", "params", "anim"],
                        "description": "Spec topic."
                    },
                    "part": { "type": "string" },
                    "lint": { "type": "boolean" }
                }
            }
        },
        {
            "name": "tx",
            "description": "CoW snapshot (eval strict=true already auto-rolls back errors).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["checkpoint", "rollback", "undo", "reset"] },
                    "tag": { "type": "string" }
                },
                "required": ["action"]
            }
        },
        {
            "name": "export",
            "description": "Export .glb/.step/.3mf/.stl/.obj/.ply/.off/.amf/.x3d/.dae/.usda/.usdz/.svg/.html/.bambu.3mf/.blend/.png/.studio.png (PNGs return inline).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "paths": { "type": "array", "items": { "type": "string" } },
                    "part": { "type": "string" },
                    "scene": { "type": "boolean", "description": "All parts." },
                    "size": { "type": "integer", "description": "PNG px." },
                    "view": { "type": "string", "description": "quad|front|back|right|left|top|iso|camera" }
                }
            }
        }
    ])
}

fn collect_eval_out_paths(args: &Value) -> Result<Vec<String>, String> {
    let Some(val) = args.get("out") else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Err("ERR: 'out' path must be non-empty".to_string());
        }
        out.push(trimmed.to_string());
        return Ok(out);
    }
    let Some(arr) = val.as_array() else {
        return Err("ERR: 'out' must be a path string or array of path strings".to_string());
    };
    for item in arr {
        let s = item
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "ERR: every entry in 'out' must be a non-empty string".to_string())?;
        if !out.iter().any(|existing| existing == s) {
            out.push(s.to_string());
        }
    }
    Ok(out)
}

fn collect_export_paths(args: &Value) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(p) = args.get("path") {
        let s = p
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "ERR: 'path' must be a non-empty string".to_string())?;
        out.push(s.to_string());
    }
    if let Some(arr) = args.get("paths") {
        let items = arr
            .as_array()
            .ok_or_else(|| "ERR: 'paths' must be an array of non-empty strings".to_string())?;
        for item in items {
            let s = item
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "ERR: every entry in 'paths' must be a non-empty string".to_string())?;
            if !out.iter().any(|existing| existing == s) {
                out.push(s.to_string());
            }
        }
    }
    if out.is_empty() {
        return Err("ERR: missing 'path' or non-empty 'paths'".to_string());
    }
    Ok(out)
}

/// An optional argument: absent or `null` is `None`; any other value must be readable by `read`,
/// so `"scene": "true"` is an error instead of quietly meaning the default.
fn opt_arg<'a, T>(
    args: &'a Value,
    key: &str,
    kind: &str,
    read: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => read(v).map(Some).ok_or_else(|| format!("ERR: '{key}' must be {kind}, got {v}")),
    }
}

fn opt_bool(args: &Value, key: &str) -> Result<Option<bool>, String> {
    opt_arg(args, key, "a boolean", Value::as_bool)
}

/// A non-empty trimmed string, or `None`.
fn opt_str<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    Ok(opt_arg(args, key, "a string", Value::as_str)?
        .map(str::trim)
        .filter(|s| !s.is_empty()))
}

// Validate even fused export options before eval can change the scene.
fn export_options<'a>(args: &'a Value, paths: &[String]) -> Result<ExportOptions<'a>, String> {
    let part = opt_str(args, "part")?;
    let is_scene = opt_bool(args, "scene")?.unwrap_or(false);
    if !paths.is_empty() && part.is_some() && is_scene {
        return Err("ERR: Choose 'part' or 'scene=true' for export, not both".into());
    }
    // JSON numbers like 256.0 are integers too. Only PNG output uses the u32 size.
    let size = opt_arg(args, "size", "an integer", |v| v.as_f64().filter(|n| n.fract() == 0.0))?
        .unwrap_or(512.0);
    // no view: the script's camera() when it has one, else the quad sheet
    let view = opt_arg(args, "view", "a string", Value::as_str)?.unwrap_or("auto").trim();
    if paths.iter().any(|p| Path::new(p).extension().is_some_and(|e| e.eq_ignore_ascii_case("png"))) {
        if !(0.0..=u32::MAX as f64).contains(&size) {
            return Err(format!("ERR: 'size' must be a non-negative 32-bit integer, got {size}"));
        }
        if !matches!(view.to_ascii_lowercase().as_str(),
            "quad" | "all" | "front" | "f" | "back" | "b" | "right" | "r" | "left" | "l" | "top" | "t" | "iso" | "hero" | "auto" | "camera"
        ) {
            return Err("ERR: 'view' must name a preview angle: quad, front, back, right, left, top, iso, or camera".into());
        }
    }
    Ok(ExportOptions { part, is_scene, size: size as usize, view, script: None })
}

fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some((w, h));
    }
    None
}

fn export_single_path(
    scene: &mut Scene,
    p: &str,
    options: &ExportOptions<'_>,
) -> Result<(String, Option<Vec<u8>>), String> {
    let &ExportOptions { part, is_scene, size, view, .. } = options;
    let path = PathBuf::from(p);
    if let Some(parent) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("ERR: {e}"))?;
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    if let Some((msg, bytes)) = customizer_page(scene, p, options)? {
        codesculpt_core::overwrite_guard::check(&path).map_err(|e| format!("ERR: {e}"))?;
        std::fs::write(&path, &bytes).map_err(|e| format!("ERR: {e}"))?;
        scene.mark_exported();
        return Ok((msg, None));
    }

    if p.to_ascii_lowercase().ends_with(".studio.png") {
        // path-traced still: the script's camera, lights and world unless a view was named
        let t0 = Instant::now();
        let mut opts = codesculpt_core::studio::StudioOpts::from_env();
        if size != 512 {
            opts.set_size(&size.clamp(16, 4096).to_string());
        }
        let label = scene.preview_view_label(view).to_string();
        if !matches!(label.as_str(), "camera" | "quad" | "all") {
            opts.view = match label.to_ascii_lowercase().as_str() {
                "f" => "front",
                "b" => "back",
                "r" => "right",
                "l" => "left",
                "t" => "top",
                "front" => "front",
                "back" => "back",
                "right" => "right",
                "left" => "left",
                "top" => "top",
                _ => "iso",
            }
            .to_string();
            opts.use_camera = false;
        }
        let bytes = scene
            .render_studio_png_bytes(is_scene, part, &opts)
            .and_then(|bytes| {
                std::fs::write(&path, &bytes)
                    .map(|()| bytes)
                    .map_err(|e| SceneError::OpFailed(e.to_string()))
            })
            .map_err(|e| format!("ERR: {e}"))?;
        scene.mark_rendered();
        let (w, h) = png_dimensions(&bytes).unwrap_or((opts.width as u32, opts.height as u32));
        let shown = if label == "camera" { "camera" } else { opts.view.as_str() };
        let msg = format!(
            "OK rendered {w}x{h} studio {shown} '{p}' (spp={}) [{:.0}ms]",
            opts.spp,
            t0.elapsed().as_secs_f64() * 1000.0
        );
        return Ok((msg, Some(bytes)));
    }
    let note = scene.stage_export_note(&path).map(|n| format!("\nWARN: {n}")).unwrap_or_default();
    if is_scene {
        if ext == "png" {
            let t0 = Instant::now();
            let bytes = scene
                .render_preview_scene_view_bytes(size, view)
                .and_then(|bytes| {
                    std::fs::write(&path, &bytes)
                        .map(|()| bytes)
                        .map_err(|e| SceneError::OpFailed(e.to_string()))
                })
                .map_err(|e| format!("ERR: {e}"))?;
            scene.mark_rendered();
            let (w, h) = png_dimensions(&bytes).unwrap_or((size as u32, size as u32));
            let msg = format!(
                "OK rendered {w}x{h} scene {} preview '{p}' (parts={}) [{:.2}ms]",
                scene.preview_view_label(view),
                scene.part_names().len(),
                t0.elapsed().as_secs_f64() * 1000.0
            );
            Ok((msg, Some(bytes)))
        } else if ext == "svg" {
            let t0 = Instant::now();
            scene
                .export_blueprint_svg_scene(&path)
                .map_err(|e| format!("ERR: {e}"))?;
            scene.mark_exported();
            let msg = format!(
                "OK drew scene engineering blueprint '{p}' (parts={}) [{:.2}ms]",
                scene.part_names().len(),
                t0.elapsed().as_secs_f64() * 1000.0
            );
            Ok((msg, None))
        } else {
            let byte_len = scene
                .export_scene_path(&path)
                .map_err(|e| format!("ERR: {e}"))?;
            scene.mark_exported();
            let msg = format!(
                "OK exported multi-node scene '{p}' ({byte_len} bytes, parts={}){note}",
                scene.part_names().len()
            );
            Ok((msg, None))
        }
    } else if ext == "png" {
        let t0 = Instant::now();
        let bytes = scene
            .render_preview_view_bytes(part, size, view)
            .and_then(|bytes| {
                std::fs::write(&path, &bytes)
                    .map(|()| bytes)
                    .map_err(|e| SceneError::OpFailed(e.to_string()))
            })
            .map_err(|e| format!("ERR: {e}"))?;
        scene.mark_rendered();
        let (w, h) = png_dimensions(&bytes).unwrap_or((size as u32, size as u32));
        let msg = format!(
            "OK rendered {w}x{h} {} preview '{p}' [{:.2}ms]",
            scene.preview_view_label(view),
            t0.elapsed().as_secs_f64() * 1000.0
        );
        Ok((msg, Some(bytes)))
    } else if ext == "svg" {
        let t0 = Instant::now();
        scene
            .export_blueprint_svg(&path, part)
            .map_err(|e| format!("ERR: {e}"))?;
        scene.mark_exported();
        let msg = format!(
            "OK drew engineering blueprint '{p}' [{:.2}ms]",
            t0.elapsed().as_secs_f64() * 1000.0
        );
        Ok((msg, None))
    } else {
        let inv = scene.export(&path, part).map_err(|e| format!("ERR: {e}"))?;
        scene.mark_exported();
        let msg = format!(
            "OK exported '{p}' V={} F={} WT={} NM={} vol={}{note}",
            inv.verts,
            inv.faces,
            if inv.watertight { "ok" } else { "BAD" },
            inv.non_manifold_edges,
            DisplayVolume(inv.volume)
        );
        Ok((msg, None))
    }
}

/// The eval's script when `p` is an `.html` out and the script declared `param()`s.
fn customizer_script<'a>(scene: &Scene, p: &str, o: &ExportOptions<'a>) -> Option<&'a str> {
    let html = Path::new(p)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
    o.script.filter(|_| html && !scene.params.declared.is_empty())
}

/// Builds without the `customizer` feature have no engine to put in a page: every `.html` out is
/// the plain viewer (`export_one` adds a NOTE).
#[cfg(not(feature = "customizer"))]
fn customizer_page(_scene: &Scene, _p: &str, _o: &ExportOptions<'_>) -> Result<Option<(String, Vec<u8>)>, String> {
    Ok(None)
}

/// For an `.html` out of an eval whose script declared `param()`s: the customizer page (the viewer
/// plus a control per param) and its message; `None` for every other export.
#[cfg(feature = "customizer")]
fn customizer_page(scene: &Scene, p: &str, o: &ExportOptions<'_>) -> Result<Option<(String, Vec<u8>)>, String> {
    let Some(code) = customizer_script(scene, p, o) else {
        return Ok(None);
    };
    let path = Path::new(p);
    let params = &scene.params.declared;
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "model".into());
    let c = codesculpt_core::viewer::Customizer { script: code, params, unit: None, scene: o.is_scene, engine: ENGINE, file_stem: &stem };
    let bytes = scene.customizer_html_bytes(o.is_scene, &c).map_err(|e| format!("ERR: {e}"))?;
    let names: Vec<&str> = params.iter().map(|q| q.name.as_str()).collect();
    Ok(Some((format!("OK exported customizer '{p}' ({} bytes, params: {})", bytes.len(), names.join(", ")), bytes)))
}

fn multi_part_single_export_note(scene: &Scene, part: Option<&str>, is_scene: bool) -> Option<String> {
    if is_scene || part.is_some() {
        return None;
    }
    // names what was left out, instances included (#808)
    let (last, omitted, total_omitted) = scene.implicit_single_export_omitted()?;
    let parts = scene.part_names().len();
    let insts = scene.total_instance_count();
    let mut omitted_str = omitted.join(", ");
    if total_omitted > omitted.len() {
        omitted_str.push_str(&format!(", ... (+{} more)", total_omitted - omitted.len()));
    }
    let counts = if insts == 0 { format!("parts={parts}") } else { format!("parts={parts}, instances={insts}") };
    Some(format!(
        "NOTE: exported last part '{last}' only ({counts}); pass scene=true for all parts [omitted: {omitted_str}]"
    ))
}

fn consumed_helper_export_note(scene: &Scene, is_scene: bool) -> Option<String> {
    if !is_scene {
        return None;
    }
    let helpers = scene.consumed_helper_names();
    if helpers.is_empty() {
        return None;
    }
    Some(format!(
        "note: scene includes {} consumed helper(s) [{}]; prefix with '_' or del() to omit",
        helpers.len(),
        helpers.join(", ")
    ))
}

struct ToolOk {
    text: String,
    png_blocks: Vec<Vec<u8>>,
    resources: Vec<Value>,
}

impl ToolOk {
    fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            png_blocks: Vec::new(),
            resources: Vec::new(),
        }
    }
}

fn handle_tool_call(scene: &mut Scene, name: &str, args: &Value) -> ToolCallResult {
    handle_tool_call_in(scene, name, args, &mut Sink::Disk)
}

fn handle_tool_call_in(scene: &mut Scene, name: &str, args: &Value, sink: &mut Sink<'_>) -> ToolCallResult {
    match handle_tool_call_result(scene, name, args, sink) {
        Ok(ok) => ToolCallResult::ok(ok),
        Err(msg) => ToolCallResult::err(msg),
    }
}

fn export_paths(
    scene: &mut Scene,
    paths: &[String],
    options: ExportOptions<'_>,
    mut lines: Vec<String>,
    sink: &mut Sink<'_>,
) -> Result<ToolOk, String> {
    let after_eval = !lines.is_empty();
    let (part, is_scene) = (options.part, options.is_scene);
    let mut pngs = Vec::new();
    for p in paths {
        match sink.export_one(scene, p, &options) {
            Ok((msg, maybe_png)) => {
                lines.push(msg);
                if let Some(bytes) = maybe_png {
                    pngs.push(bytes);
                }
            }
            Err(e) => {
                let detail = e.strip_prefix("ERR: ").unwrap_or(&e);
                let context = if after_eval {
                    format!(" after eval succeeded (scene at r{})", scene.revision())
                } else {
                    String::new()
                };
                lines.push(format!("ERR: export '{p}' failed{context}: {detail}"));
                return Err(lines.join("\n"));
            }
        }
    }
    if let Some(note) = multi_part_single_export_note(scene, part, is_scene) {
        lines.push(note);
    }
    if let Some(note) = consumed_helper_export_note(scene, is_scene) {
        lines.push(note);
    }
    Ok(ToolOk {
        text: lines.join("\n"),
        png_blocks: pngs,
        resources: sink.take_resources(),
    })
}

/// Draw an animation into `paths` (all animated outputs) and return the one `ANIM:` line plus
/// frame 0 as an inline PNG. `script = None` turns the scene as it is (a turntable). On disk
/// every file a clip writes (each frame of a PNG sequence too) passes the `--root` and
/// overwrite checks before any frame is drawn; a hosted server encodes in memory and hands
/// out download links instead.
#[expect(clippy::too_many_arguments, reason = "one call site per tool; the options are the tool arguments")]
fn animate_paths(
    scene: &mut Scene,
    base: &Scene,
    script: Option<codesculpt_lang::anim::Script<'_>>,
    plan: &anim::Plan,
    paths: &[String],
    args: &Value,
    options: &ExportOptions<'_>,
    frame0_warnings: &[String],
    sink: &mut Sink<'_>,
) -> Result<(String, Option<Vec<u8>>), String> {
    let t0 = Instant::now();
    if options.part.is_some() {
        return Err("ERR: animated output draws the last part or scene=true, not part=".into());
    }
    let size_given = args.get("size").is_some_and(|v| !v.is_null());
    let view = codesculpt_lang::anim::anim_view(args.get("view").and_then(Value::as_str));
    let kinds: Vec<(&String, anim::Format, anim::Renderer)> = paths
        .iter()
        .filter_map(|p| anim::output_kind(Path::new(p), plan.animated()).map(|(f, r)| (p, f, r)))
        .collect();
    let (mut max_bytes, mut max_faces) = (0, 0);
    match sink {
        Sink::Disk => {
            let mut files = Vec::new();
            for (p, format, _) in &kinds {
                if *format == anim::Format::PngSequence {
                    files.extend((0..plan.frames).map(|i| anim::sequence_path(Path::new(p.as_str()), i, plan.frames).to_string_lossy().into_owned()));
                } else {
                    files.push((*p).clone());
                }
            }
            check_out_paths(&files)?;
            for f in &files {
                codesculpt_core::overwrite_guard::check(Path::new(f)).map_err(|e| format!("ERR: export '{f}' failed: {e}"))?;
            }
        }
        Sink::Remote(delivery) => {
            for (p, format, renderer) in &kinds {
                if *renderer == anim::Renderer::Studio {
                    return Err(format!(
                        "ERR: '{p}': a path-traced clip takes minutes, over this server's {} limit per call: write clip.gif (or clip.y4m) instead",
                        delivery.call_limit()
                    ));
                }
                if *format == anim::Format::PngSequence {
                    return Err(format!("ERR: '{p}': this server does not hand out one file per frame: write clip.gif or clip.y4m instead"));
                }
            }
            (max_bytes, max_faces) = (remote::MAX_CLIP_BYTES, delivery.max_faces());
        }
    }
    let studio = kinds.iter().any(|k| k.2 == anim::Renderer::Studio).then(|| {
        let base = codesculpt_core::studio::StudioOpts::from_env();
        let spp = std::env::var("CODESCULPT_SPP").ok().and_then(|v| v.parse().ok());
        codesculpt_lang::anim::studio_frame_opts(&base, size_given.then_some(options.size), &view, spp)
    });
    let spp = studio.as_ref().map(|so| so.spp);
    let opts = codesculpt_lang::anim::FrameOpts {
        all: options.is_scene,
        raster: kinds.iter().any(|k| k.2 == anim::Renderer::Raster),
        view,
        size: if size_given { options.size } else { anim::DEFAULT_SIZE },
        mode: codesculpt_core::render::RenderMode::Default,
        camera: None,
        studio,
        max_bytes,
        max_faces,
    };
    let frames = codesculpt_lang::anim::render_clip(base, scene, script, plan, &opts, frame0_warnings, &|_| {})
        .map_err(|e| format!("ERR: animation: {e}"))?;
    let mut written = Vec::new();
    let mut links = Vec::new();
    for (p, format, renderer) in &kinds {
        let drawn = if *renderer == anim::Renderer::Studio { &frames.studio } else { &frames.raster };
        let dither = *renderer == anim::Renderer::Studio;
        match sink {
            Sink::Disk => {
                let path = Path::new(p.as_str());
                if let Some(parent) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent).map_err(|e| format!("ERR: {e}"))?;
                }
                written.push(
                    anim::write_output(path, *format, drawn, plan.fps, dither).map_err(|e| format!("ERR: export '{p}' failed: {e}"))?,
                );
            }
            Sink::Remote(delivery) => {
                let bytes = anim::encode(*format, drawn, plan.fps, dither).map_err(|e| format!("ERR: export '{p}' failed: {e}"))?;
                written.push(anim::Written { label: (*p).clone(), bytes: bytes.len() as u64 });
                // the per-file limit's advice is about meshes; a clip shrinks with fewer frames or pixels
                links.push(
                    delivery
                        .deliver(p, bytes)
                        .map_err(|e| e.replace("export one part, or use fewer segments", "use fewer frames or a smaller size"))?,
                );
            }
        }
    }
    scene.mark_rendered();
    let extra = spp.map(|n| format!("studio {n} spp")).unwrap_or_default();
    let mut line = anim::anim_line(plan, &extra, &written, Some(t0.elapsed().as_secs_f64()));
    for l in &links {
        line.push('\n');
        line.push_str(l);
    }
    if let Some(w) = frames.warnings.first() {
        let more = frames.warnings.len() - 1;
        line.push_str(&format!("\nWARN: later frames: {w}{}", if more > 0 { format!(" (+{more} more)") } else { String::new() }));
    }
    for n in &frames.notes {
        line.push_str(&format!("\nNOTE: {n}"));
    }
    let first = frames.raster.first().or(frames.studio.first()).map(anim::RgbFrame::to_png);
    Ok((line, first))
}

/// The argument names of each tool, as in `tools_schema()` (a test keeps the two equal).
const TOOL_ARGUMENTS: &[(&str, &[&str])] = &[
    ("eval", &["code", "out", "params", "part", "print", "scene", "size", "strict", "strict_expect", "view"]),
    ("inspect", &["lint", "part", "topic"]),
    ("tx", &["action", "tag"]),
    ("export", &["part", "path", "paths", "scene", "size", "view"]),
];

/// Refuse an argument the tool does not declare, so a typo (`stirct`) or an option the tool
/// does not have (`camera`) is an error instead of being ignored.
fn check_known_arguments(name: &str, args: &Value) -> Result<(), String> {
    let (Some(given), Some((_, valid))) = (
        args.as_object(),
        TOOL_ARGUMENTS.iter().find(|(tool, _)| *tool == name),
    ) else {
        return Ok(());
    };
    match given.keys().find(|k| !valid.contains(&k.as_str())) {
        Some(unknown) => Err(format!(
            "ERR: {name}: unknown argument '{unknown}' (valid: {})",
            valid.join(", ")
        )),
        None => Ok(()),
    }
}

fn handle_tool_call_result(scene: &mut Scene, name: &str, args: &Value, sink: &mut Sink<'_>) -> Result<ToolOk, String> {
    if !args.is_object() && !args.is_null() {
        return Err("ERR: tool arguments must be an object".into());
    }
    check_known_arguments(name, args)?;
    match name {
        "eval" => {
            let code = args
                .get("code")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "ERR: missing 'code' string".to_string())?;
            let out_paths = sink.prepare(collect_eval_out_paths(args)?)?;
            let mut options = export_options(args, &out_paths)?;
            options.script = Some(code);
            let overrides = match args.get("params") {
                None | Some(Value::Null) => Default::default(),
                Some(v) => codesculpt_core::params::overrides_from_json(v).map_err(|e| format!("ERR: {e}"))?,
            };
            scene.strict_manifold = opt_bool(args, "strict")?.unwrap_or(true);
            // expect() is report-only unless strict_expect; printable= runs the PRINT check
            let opts = EvalOptions {
                strict_expect: opt_bool(args, "strict_expect")?.unwrap_or(false),
                print_check: Some(|s, spec| codesculpt_print::print_brief(s, spec).map(|b| (b.ok, b.line))),
                ..EvalOptions::default()
            };
            // the values hold for this call only (every eval sets them), each frame of a clip included
            scene.params.overrides = overrides;
            // An animated `out` (.gif, .y4m, a .png sequence) runs `code` once per frame on a
            // copy of the scene as it was before this call (a plain preview.png skips the copy
            // unless the code calls animate()).
            let may_animate = out_paths.iter().any(|p| {
                anim::output_kind(Path::new(p), false).is_some()
                    || (code.contains("animate") && anim::output_kind(Path::new(p), true).is_some())
            });
            let base = may_animate.then(|| scene.clone());
            scene.anim.clock = anim::Clock::default();
            let (mut obs, _) = eval_script_opts(scene, Dialect::Pipe, code, &opts).map_err(|e| format!("ERR: {e}"))?;
            let plan = anim::Plan::resolve(&anim::Request::default(), scene.anim.request.as_ref())
                .map_err(|e| format!("ERR: animate(): {e}"))?;
            let script = codesculpt_lang::anim::Script { src: code, dialect: Dialect::Pipe, unit: None };
            if let Some(b) = base.as_ref().filter(|_| codesculpt_lang::anim::frame0_needs_rerun(&script, anim::Clock::default(), &plan)) {
                *scene = b.clone();
                scene.anim.clock = plan.clock(0);
                let again = eval_script_opts(scene, Dialect::Pipe, code, &opts).map(|(o, _)| o);
                // later evals of the session are stills again
                scene.anim.clock = anim::Clock::default();
                obs = again.map_err(|e| format!("ERR: {e}"))?;
            }
            let (anim_paths, out_paths): (Vec<String>, Vec<String>) =
                out_paths.into_iter().partition(|p| anim::output_kind(Path::new(p), plan.animated()).is_some());
            let mut lines = vec![obs.text.clone()];
            if let Some(crit) = scene.lint(codesculpt_core::LintOptions::default()).critique_text() {
                lines.push(crit);
            }
            // `print: "a1/petg"` (or true / "" for the default a1/pla) appends one PRINT line.
            let print_spec = match args.get("print") {
                Some(Value::String(s)) => Some(s.as_str()),
                Some(Value::Bool(true)) => Some(""),
                _ => None,
            };
            if let Some(spec) = print_spec {
                lines.push(match codesculpt_print::print_brief(scene, spec) {
                    Ok(b) => b.line,
                    Err(e) => format!("PRINT: {e}"),
                });
            }
            if plan.animated() && anim_paths.is_empty() {
                lines.push(format!(
                    "NOTE: animate(): {} frames, but only frame 0 was built; add out: [\"clip.gif\"] (or .y4m, .png for a sequence)",
                    plan.frames
                ));
            } else if plan.animated() && !out_paths.is_empty() {
                lines.push(format!(
                    "NOTE: {} {} frame 0 of the {}-frame clip",
                    out_paths.join(", "),
                    if out_paths.len() == 1 { "holds" } else { "hold" },
                    plan.frames
                ));
            }
            let mut pngs = Vec::new();
            if let (false, Some(base)) = (anim_paths.is_empty(), base.as_ref()) {
                // a refused model file stops the call before the clip is drawn and written
                if matches!(sink, Sink::Disk) {
                    for p in &out_paths {
                        codesculpt_core::overwrite_guard::check(Path::new(p)).map_err(|e| format!("ERR: export '{p}' failed: {e}"))?;
                    }
                }
                let (line, png) =
                    animate_paths(scene, base, Some(script), &plan, &anim_paths, args, &options, &obs.warnings, sink)?;
                lines.push(line);
                pngs.extend(png);
            }
            if out_paths.is_empty() {
                return Ok(ToolOk { text: lines.join("\n"), png_blocks: pngs, resources: sink.take_resources() });
            }
            let mut done = export_paths(scene, &out_paths, options, lines, sink)?;
            pngs.append(&mut done.png_blocks);
            done.png_blocks = pngs;
            Ok(done)
        }
        "inspect" => {
            let topic = opt_str(args, "topic")?;
            let lint = opt_bool(args, "lint")?.unwrap_or(false);
            let part = opt_str(args, "part")?;
            if let Some(topic) = topic {
                spec_topic(topic)
                    .map(ToolOk::text)
                    .map_err(|e| format!("ERR: {e}"))
            } else if lint {
                let rep = scene.lint(codesculpt_core::LintOptions::default());
                Ok(ToolOk::text(rep.full_text()))
            } else if let Some(part) = part {
                let mut text = scene.observe_part(part).map_err(|e| format!("ERR: {e}"))?;
                // a part or an instance node named by lint (`s_0`, #809)
                if let Ok((name, feats)) = scene.features_owned(Some(part)) {
                    text.push('\n');
                    text.push_str(&feats.summary(&name, scene.unit));
                }
                Ok(ToolOk::text(text))
            } else {
                let mut text = scene.observe(0.0, None).text;
                if !text.contains("\nsync: ") {
                    if let Some(sync) = scene.sync_status(false) {
                        text.push('\n');
                        text.push_str(&sync);
                    }
                }
                Ok(ToolOk::text(text))
            }
        }
        "tx" => {
            let action = opt_arg(args, "action", "a string", Value::as_str)?.unwrap_or("");
            let tag_opt = opt_str(args, "tag")?;
            let msg = match action {
                "checkpoint" => {
                    let tag = tag_opt.unwrap_or("default");
                    scene.checkpoint(tag);
                    format!(
                        "OK checkpoint '{tag}' saved (parts={}, rev=r{})",
                        scene.part_names().len(),
                        scene.revision()
                    )
                }
                "rollback" => {
                    let rolled = match tag_opt {
                        Some(tag) => scene.rollback(tag).map(|()| tag.to_string()),
                        None => scene.rollback_latest(),
                    };
                    rolled
                        .map(|tag| format!("OK rolled back to '{tag}'\n{}", scene.observe(0.0, None).text))
                        .map_err(|e| format!("ERR: {e}"))?
                }
                "undo" => scene
                    .undo()
                    .map(|_| format!("OK undo\n{}", scene.observe(0.0, None).text))
                    .map_err(|e| format!("ERR: {e}"))?,
                "reset" => {
                    // A fresh scene keeps the --root limit on load()/import(), and a remote
                    // session's limits and uploaded files.
                    let roots = scene.fs_import_roots().to_vec();
                    let mut fresh = Scene::new();
                    fresh.set_fs_import_roots(roots);
                    fresh.allow_fs_import = scene.allow_fs_import;
                    fresh.terse = scene.terse;
                    fresh.max_faces_per_part = scene.max_faces_per_part;
                    fresh.max_statements = scene.max_statements;
                    fresh.assets = std::mem::take(&mut scene.assets);
                    *scene = fresh;
                    "OK scene reset".into()
                }
                _ => {
                    return Err(format!(
                        "ERR: unknown tx action '{action}' (valid: checkpoint, rollback, undo, reset)"
                    ))
                }
            };
            Ok(ToolOk::text(msg))
        }
        "export" => {
            let paths = sink.prepare(collect_export_paths(args)?)?;
            let options = export_options(args, &paths)?;
            // `.gif` / `.y4m` without code: a turntable of the scene as it is
            let (anim_paths, paths): (Vec<String>, Vec<String>) =
                paths.into_iter().partition(|p| anim::output_kind(Path::new(p), false).is_some());
            let mut lines = Vec::new();
            let mut pngs = Vec::new();
            if !anim_paths.is_empty() {
                let plan = anim::Plan { frames: anim::DEFAULT_FRAMES, fps: anim::DEFAULT_FPS, turntable: true };
                let base = scene.clone();
                let (line, png) = animate_paths(scene, &base, None, &plan, &anim_paths, args, &options, &[], sink)?;
                lines.push(line);
                pngs.extend(png);
            }
            if paths.is_empty() {
                return Ok(ToolOk { text: lines.join("\n"), png_blocks: pngs, resources: sink.take_resources() });
            }
            let mut done = export_paths(scene, &paths, options, lines, sink)?;
            pngs.append(&mut done.png_blocks);
            done.png_blocks = pngs;
            Ok(done)
        }
        other => Err(format!(
            "ERR: unknown tool '{other}' (valid: eval, inspect, tx, export)"
        )),
    }
}

fn tool_call_content(res: ToolCallResult) -> (Vec<Value>, bool) {
    let mut content = vec![json!({ "type": "text", "text": res.text })];
    if !res.is_error {
        for bytes in res.png_blocks {
            if !bytes.is_empty() {
                content.push(json!({
                    "type": "image",
                    "data": base64_encode(&bytes),
                    "mimeType": "image/png"
                }));
            }
        }
        content.extend(res.resources);
    }
    (content, res.is_error)
}

fn parse_log_path_from<I, S>(args: I, env_log: Option<String>) -> Option<PathBuf>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let s = arg.as_ref();
        if s == "--log" {
            if let Some(val) = iter.next() {
                let trimmed = val.as_ref().trim();
                if !trimmed.is_empty() {
                    return Some(PathBuf::from(trimmed));
                }
            }
        } else if let Some(rest) = s.strip_prefix("--log=") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                return Some(PathBuf::from(trimmed));
            }
        }
    }
    env_log
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

fn append_journal_record(
    log_path: &Path,
    rec_seq: u64,
    tool: &str,
    args: &Value,
    scene: &Scene,
    res: &ToolCallResult,
    elapsed_ms: f64,
) -> io::Result<()> {
    if let Some(parent) = log_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let summary = res.text.lines().next().unwrap_or("");
    let entry = json!({
        "rec": format!("r{rec_seq}"),
        "tool": tool,
        "rev": scene.revision(),
        "ms": (elapsed_ms * 100.0).round() / 100.0,
        "ok": !res.is_error,
        "stale_render": scene.is_stale_since_render(),
        "stale_export": scene.is_stale_since_export(),
        "images": if res.is_error { 0 } else { res.png_blocks.len() },
        "args": args,
        "summary": summary,
        "text": res.text,
    });
    let mut file = OpenOptions::new().create(true).append(true).open(log_path)?;
    writeln!(file, "{entry}")
}

fn write_line(out: &io::Stdout, payload: &Value) -> bool {
    let mut lock = io::BufWriter::new(out.lock());
    writeln!(lock, "{payload}").is_ok() && lock.flush().is_ok()
}

const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024; // matches codesculpt-server's request cap

enum Frame {
    Line(String),
    TooLong,
    Eof,
}

/// Read one newline-delimited JSON-RPC frame, fenced by `max_bytes`.
/// An oversized frame is drained up to its newline so the next call starts on
/// a fresh request; the caller can report the error and keep the session.
fn read_frame<R: io::BufRead>(reader: &mut R, max_bytes: usize) -> io::Result<Frame> {
    let mut raw: Vec<u8> = Vec::new();
    let mut too_long = false;
    loop {
        let avail = match reader.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if avail.is_empty() {
            break;
        }
        let nl = avail.iter().position(|&b| b == b'\n');
        let take = nl.map_or(avail.len(), |p| p + 1);
        if !too_long {
            if raw.len() + take > max_bytes {
                too_long = true;
                raw = Vec::new(); // drop the oversized prefix instead of buffering it
            } else {
                raw.extend_from_slice(&avail[..take]);
            }
        }
        reader.consume(take);
        if nl.is_some() {
            return frame_from_bytes(raw, too_long);
        }
    }
    frame_from_bytes(raw, too_long)
}

fn frame_from_bytes(raw: Vec<u8>, too_long: bool) -> io::Result<Frame> {
    if too_long {
        return Ok(Frame::TooLong);
    }
    if raw.is_empty() {
        return Ok(Frame::Eof);
    }
    let line = String::from_utf8(raw)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid utf-8 in frame"))?;
    Ok(Frame::Line(line))
}

fn main() {
    // `--http [ADDR]` (or CODESCULPT_MCP_HTTP): the remote MCP server instead of stdio.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--http" || a.starts_with("--http=")) && args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", remote::HELP);
        return;
    }
    match remote::Config::from_args(&args, |k| std::env::var(k).ok()) {
        Ok(Some(cfg)) => {
            if let Err(e) = remote::serve(cfg) {
                eprintln!("ERR: {e}");
                std::process::exit(1);
            }
            return;
        }
        Ok(None) => {}
        Err(e) => {
            eprintln!("ERR: {e}");
            std::process::exit(2);
        }
    }
    let log_path = parse_log_path_from(std::env::args().skip(1), std::env::var("CODESCULPT_MCP_LOG").ok());
    // A blank, bare or missing --root stops the server: dropping it would start with no limit.
    let roots = match parse_roots_from(std::env::args().skip(1), std::env::var("CODESCULPT_MCP_ROOT").ok()) {
        Ok(roots) => roots,
        Err(e) => {
            eprintln!("ERR: {e}");
            std::process::exit(2);
        }
    };
    // The journal is the operator's file: keep a relative --log where it was asked for.
    let log_path = log_path.map(|p| std::env::current_dir().map_or_else(|_| p.clone(), |cwd| cwd.join(&p)));
    if let Err(e) = codesculpt_core::fs_roots::start_inside_roots(&roots) {
        eprintln!("ERR: {e}");
        std::process::exit(2);
    }
    let _ = ROOTS.set(roots.clone());
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut scene = Scene::new();
    scene.set_fs_import_roots(roots);
    // `--terse` (or CODESCULPT_TERSE=1): healthy parts report one short line (fewer tokens per eval)
    scene.terse = std::env::args().any(|a| a == "--terse") || std::env::var("CODESCULPT_TERSE").is_ok_and(|v| v == "1");
    let mut rec_seq: u64 = 0;
    let mut journal_warning_shown = false;

    loop {
        // Lock stdin per frame: no stdin/stdout lock is held across handle_tool_call.
        let frame = {
            let mut reader = stdin.lock();
            match read_frame(&mut reader, MAX_FRAME_BYTES) {
                Ok(frame) => frame,
                Err(_) => break,
            }
        };
        let line = match frame {
            Frame::Eof => break,
            Frame::TooLong => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": {
                        "code": -32600,
                        "message": format!("request exceeds {MAX_FRAME_BYTES}-byte frame limit")
                    }
                });
                if !write_line(&stdout, &err) {
                    break;
                }
                continue;
            }
            Frame::Line(line) => line,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("parse error: {e}") }
                });
                if !write_line(&stdout, &err) {
                    break;
                }
                continue;
            }
        };

        // Notifications have no id -> no response
        let Some(id) = req.get("id").cloned() else {
            continue;
        };
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");

        let resp = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {}, "prompts": {}, "resources": {} },
                    "serverInfo": { "name": "codesculpt-mcp", "version": env!("CARGO_PKG_VERSION") }
                }
            }),
            "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
            "prompts/list" => json!({ "jsonrpc": "2.0", "id": id, "result": prompts::prompts_list() }),
            "prompts/get" => match prompts::prompt_get(req.get("params").unwrap_or(&Value::Null)) {
                Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                Err(msg) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": prompts::INVALID_PARAMS, "message": msg } }),
            },
            "resources/list" => json!({ "jsonrpc": "2.0", "id": id, "result": prompts::resources_list() }),
            "resources/read" => match prompts::resource_read(req.get("params").unwrap_or(&Value::Null)) {
                Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                Err((code, msg)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": msg } }),
            },
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tools_schema() }
            }),
            "tools/call" => {
                let params = req.get("params").cloned().unwrap_or(json!({}));
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                rec_seq += 1;
                let t0 = Instant::now();
                // Neither stdin nor stdout lock is held across handle_tool_call (avoids lock-order
                // deadlock with scoped worker threads in boolean.rs), and panics are isolated.
                let call_res = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    handle_tool_call(&mut scene, name, &args)
                })) {
                    Ok(res) => res,
                    Err(payload) => {
                        let msg = payload
                            .downcast_ref::<&str>()
                            .copied()
                            .or_else(|| payload.downcast_ref::<String>().map(|s| s.as_str()))
                            .unwrap_or("internal panic");
                        ToolCallResult::err(format!("ERR: internal panic in tool '{name}': {msg}"))
                    }
                };
                if let Some(ref lp) = log_path {
                    if let Err(err) = append_journal_record(
                        lp,
                        rec_seq,
                        name,
                        &args,
                        &scene,
                        &call_res,
                        t0.elapsed().as_secs_f64() * 1000.0,
                    ) {
                        if !journal_warning_shown {
                            journal_warning_shown = true;
                            let _ = writeln!(
                                io::stderr(),
                                "WARN: CodeSculpt could not write the MCP journal '{}': {err}",
                                lp.display()
                            );
                        }
                    }
                }
                let (content, is_err) = tool_call_content(call_res);
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": content,
                        "isError": is_err
                    }
                })
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("method not found: {method}") }
            }),
        };

        if !write_line(&stdout, &resp) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Cursor};

    #[test]
    fn root_confinement_refuses_outside_paths() {
        let base = std::env::temp_dir().join(format!("codesculpt_mcp_root_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("root");
        let outside = base.join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let roots = parse_roots_from(["--root", root.to_str().unwrap()], None).unwrap();
        assert_eq!(roots.len(), 1);
        let inside = root.join("nested").join("a.stl");
        assert!(check_inside_roots(&roots, inside.to_str().unwrap(), "output path").is_ok());
        let dotdot = root.join("..").join("outside").join("b.stl");
        assert!(check_inside_roots(&roots, dotdot.to_str().unwrap(), "output path").is_err());
        let abs_out = outside.join("c.stl");
        let err = check_inside_roots(&roots, abs_out.to_str().unwrap(), "output path").unwrap_err();
        assert!(err.contains("outside the allowed --root"), "{err}");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
            let via_link = root.join("link").join("d.stl");
            assert!(check_inside_roots(&roots, via_link.to_str().unwrap(), "output path").is_err());
            // Dangling symlink pointing to a not-yet-existing file outside --root must also be refused.
            let dangling = root.join("dangling.stl");
            std::os::unix::fs::symlink(outside.join("new_outside.stl"), &dangling).unwrap();
            assert!(check_inside_roots(&roots, dangling.to_str().unwrap(), "output path").is_err());
        }
        // Native Scene::fs_import_roots confines load() inside eval as well.
        let obj = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 3 2\nf 1 2 4\nf 1 4 3\nf 2 3 4\n";
        let inside_obj = root.join("in.obj");
        let outside_obj = outside.join("out.obj");
        std::fs::write(&inside_obj, obj).unwrap();
        std::fs::write(&outside_obj, obj).unwrap();
        let mut scene = Scene::new();
        scene.set_fs_import_roots(roots);
        let blocked = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": format!("p = load({:?})", outside_obj.to_string_lossy()) }),
        );
        assert!(blocked.is_error, "outside load() must fail: {}", blocked.text);
        assert!(blocked.text.contains("outside the allowed --root"), "{}", blocked.text);
        let allowed = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": format!("p = load({:?})", inside_obj.to_string_lossy()) }),
        );
        assert!(!allowed.is_error, "inside load() must succeed: {}", allowed.text);
        // tx reset keeps the limit: a fresh scene must not read outside --root.
        let reset = handle_tool_call(&mut scene, "tx", &json!({ "action": "reset" }));
        assert!(!reset.is_error, "{}", reset.text);
        let after_reset = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": format!("p = load({:?})", outside_obj.to_string_lossy()) }),
        );
        assert!(after_reset.is_error, "outside load() after tx reset must fail: {}", after_reset.text);
        assert!(after_reset.text.contains("outside the allowed --root"), "{}", after_reset.text);

        assert!(check_inside_roots(&[], abs_out.to_str().unwrap(), "output path").is_ok());
        assert!(parse_roots_from(Vec::<String>::new(), None).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_encode(&[0x89, 0x50, 0x4e, 0x47]), "iVBORw==");
    }

    #[test]
    fn normals_topic_is_advertised_and_served() {
        let schema = tools_schema();
        let tools = schema.as_array().unwrap();
        let inspect = tools.iter().find(|t| t["name"] == "inspect").unwrap();
        let topics = inspect["inputSchema"]["properties"]["topic"]["enum"]
            .as_array()
            .unwrap();
        assert!(
            topics.iter().any(|t| t == "normals"),
            "inspect topic enum must advertise `normals`: {topics:?}"
        );

        let mut scene = Scene::new();
        let served = handle_tool_call(&mut scene, "inspect", &json!({ "topic": "normals" }));
        assert!(!served.is_error, "{}", served.text);
        assert!(served.text.contains("Smooth Normals"), "{}", served.text);
    }

    #[test]
    fn eval_print_appends_one_line() {
        let mut scene = Scene::new();
        let code = "units(\"mm\")\nt = plaque(70, 24, border=2)";
        let plain = handle_tool_call(&mut scene, "eval", &json!({ "code": code }));
        assert!(!plain.text.contains("PRINT"), "{}", plain.text);
        let mut scene = Scene::new();
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": code, "print": "a1" }));
        assert!(!r.is_error, "{}", r.text);
        assert!(r.text.lines().any(|l| l == "PRINT a1/pla: ok"), "{}", r.text);
        let mut scene = Scene::new();
        let floating = "units(\"mm\")\nb = box(10,10,5) | align_z0() | move(0, 0, 8)\nc = box(10,10,5) | align_z0() | move(30, 0, 0)";
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": floating, "print": true }));
        assert!(r.text.contains("PRINT a1/pla: 1 issue: 'b' floats 8 mm above the bed"), "{}", r.text);
        let mut scene = Scene::new();
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": code, "print": "nope" }));
        assert!(r.text.contains("PRINT: unknown printer 'nope'"), "{}", r.text);
    }

    #[test]
    fn expect_reports_and_strict_expect_rolls_back() {
        let mut scene = Scene::new();
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": "units(\"mm\")\nkeep = box(5, 5, 5, at=(20, 0, 0))" }));
        assert!(!r.is_error, "{}", r.text);
        let code = "lid = box(10, 10, 4, z0=2)\nexpect(lid, size=(10, 10, 4), on_bed=true)";
        let fail = "EXPECT FAIL line 2: lid bottom at z=2, want 0; add | align_z0() (or | lay_flat())";

        // strict_expect: the failed check is an error and the scene is as it was
        let rev = scene.revision();
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": code, "strict_expect": true }));
        assert!(r.is_error, "{}", r.text);
        assert_eq!(r.text, format!("ERR: expect: 1 of 2 checks failed (strict: script rolled back)\n{fail}"));
        assert_eq!(scene.part_names(), vec!["keep".to_string()]);
        assert_eq!(scene.revision(), rev);

        // default: report-only, the part is kept
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": code }));
        assert!(!r.is_error, "{}", r.text);
        assert!(r.text.ends_with(&format!("\nEXPECT: 1/2 ok\n{fail}")), "{}", r.text);
        assert_eq!(scene.part_names().len(), 2);

        // passing checks are one line; printable= runs the real print check
        let r = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": "lid = lid | align_z0()\nexpect(lid, on_bed=true, printable=\"a1\")", "strict_expect": true }),
        );
        assert!(!r.is_error, "{}", r.text);
        assert!(r.text.ends_with("\nEXPECT: 2/2 ok"), "{}", r.text);

        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": "x = box(1, 1, 1)", "strict_expect": "yes" }));
        assert_eq!(r.text, r#"ERR: 'strict_expect' must be a boolean, got "yes""#);
        assert!(!scene.part_names().contains(&"x".to_string()));
    }

    /// The npm server (bin/codesculpt-mcp.mjs) advertises the same tool descriptions.
    #[test]
    fn tool_descriptions_match_the_npm_server() {
        let js_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../bin/codesculpt-mcp.mjs");
        let js = std::fs::read_to_string(js_path).expect("read bin/codesculpt-mcp.mjs");
        let schema = tools_schema();
        for tool in schema.as_array().unwrap() {
            let name = tool["name"].as_str().unwrap();
            let at = js.find(&format!("name: \"{name}\",")).unwrap_or_else(|| panic!("npm server has no '{name}' tool"));
            let rest = &js[at..];
            let start = rest.find("description: ").expect("description") + "description: ".len();
            let quoted = &rest[start..];
            let close = if quoted.starts_with('`') { '`' } else { '"' };
            let npm = &quoted[1..1 + quoted[1..].find(close).unwrap()];
            // eval appends the spec: compare the line before it
            let npm = npm.split("\\n").next().unwrap();
            let native = tool["description"].as_str().unwrap().lines().next().unwrap();
            assert_eq!(native, npm, "'{name}' description differs from bin/codesculpt-mcp.mjs");
        }
    }

    #[test]
    fn schema_and_tool_parity() {
        let schema = tools_schema();
        let tools = schema.as_array().unwrap();
        let inspect = tools.iter().find(|t| t["name"] == "inspect").unwrap();
        let topic_prop = &inspect["inputSchema"]["properties"]["topic"];
        assert_eq!(
            topic_prop["enum"],
            json!(["maker", "deform", "curves", "sketch", "uv", "normals", "remesh", "scene", "expect", "params", "anim"])
        );
        assert!(topic_prop["description"].as_str().is_some());

        let export = tools.iter().find(|t| t["name"] == "export").unwrap();
        assert!(export["inputSchema"]["properties"]["scene"]["description"].as_str().is_some());
        assert!(export["inputSchema"]["properties"]["size"]["description"].as_str().is_some());

        let mut scene = Scene::new();
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": "a = box(2,2,2)" }));
        assert!(!r.is_error);

        // Whitespace-only topic behaves like absent topic (inspects scene).
        let insp = handle_tool_call(&mut scene, "inspect", &json!({ "topic": "   " }));
        assert!(!insp.is_error, "{}", insp.text);
        assert!(insp.text.contains("parts=1"), "{}", insp.text);

        // inspect(part="a") compiles and returns compact geometric facts.
        let feats = handle_tool_call(&mut scene, "inspect", &json!({ "part": "a" }));
        assert!(!feats.is_error, "{}", feats.text);
        assert!(feats.text.contains("features(a):"), "{}", feats.text);
        assert!(feats.text.contains("planes(6):"), "{}", feats.text);
        assert!(feats.text.contains("sym=XYZ"), "{}", feats.text);

        // Unknown tool lists valid tool names.
        let bad = handle_tool_call(&mut scene, "nope", &json!({}));
        assert!(bad.is_error);
        assert!(bad.text.contains("eval, inspect, tx, export"), "{}", bad.text);

        // PNG export (single & scene) includes inline image/png base64 block.
        let tmp_dir = std::env::temp_dir().join(format!("codesculpt-mcp-test-{}", std::process::id()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        for (fname, is_scene) in [("part.png", false), ("scene.png", true)] {
            let p = tmp_dir.join(fname);
            let res = handle_tool_call(
                &mut scene,
                "export",
                &json!({ "path": p.to_str().unwrap(), "size": 128, "scene": is_scene }),
            );
            let (content, is_err) = tool_call_content(res);
            assert!(!is_err, "{content:?}");
            assert_eq!(content.len(), 2, "expected text + image content blocks");
            assert_eq!(content[1]["type"], "image");
            assert_eq!(content[1]["mimeType"], "image/png");
            assert!(
                content[1]["data"].as_str().unwrap().starts_with("iVBORw"),
                "inline base64 must start with PNG magic"
            );
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn preview_preflight_and_partial_export_receipts() {
        let dir = std::env::temp_dir().join(format!("codesculpt-mcp-partial-{}", std::process::id()));
        let first = dir.join("first.glb");
        let blocked = dir.join("blocked.stl");
        let last = dir.join("last.PNG");
        std::fs::create_dir_all(&blocked).unwrap();
        let mut scene = Scene::new();
        let rev = scene.revision();
        scene.strict_manifold = true;
        for mut args in [
            json!({"view":"sideways"}),
            json!({"size":-1}),
            json!({"size":1.5}),
            json!({"size":4294967296_u64}),
        ] {
            args["code"] = json!("extra = box(2,2,2)");
            args["strict"] = json!(false);
            args["out"] = json!([first, last]);
            let result = handle_tool_call(&mut scene, "eval", &args);
            assert!(result.is_error, "{}", result.text);
            assert_eq!(scene.revision(), rev);
            assert!(scene.strict_manifold && !first.exists() && !last.exists());
        }
        let init = handle_tool_call(&mut scene, "eval", &json!({"code":"a = box(1,1,1)"}));
        assert!(!init.is_error, "{}", init.text);
        let bad = handle_tool_call(
            &mut scene,
            "export",
            &json!({"paths":[first,last],"view":false}),
        );
        assert!(bad.is_error && !first.exists());
        let partial = handle_tool_call(
            &mut scene,
            "export",
            &json!({"paths":[first,blocked,last],"view":" HERO "}),
        );
        assert!(
            partial.is_error && first.exists() && !last.exists(),
            "{}",
            partial.text
        );
        assert!(partial
            .text
            .contains(&format!("OK exported '{}'", first.display())));
        assert!(partial
            .text
            .contains(&format!("ERR: export '{}' failed", blocked.display())));
        let mesh = handle_tool_call(
            &mut scene,
            "export",
            &json!({"path":first,"view":"unused","size":-1}),
        );
        assert!(!mesh.is_error, "{}", mesh.text);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unknown_tool_arguments_are_refused_with_the_valid_names() {
        let tmp = std::env::temp_dir().join(format!("codesculpt-mcp-unknown-args-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mut scene = Scene::new();
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": "b = box(1, 1, 1)" }));
        assert!(!r.is_error, "{}", r.text);

        // A camera the tool does not take must not render the default view and answer OK.
        let cam = tmp.join("cam.png");
        let r = handle_tool_call(
            &mut scene,
            "export",
            &json!({ "path": cam, "scene": true, "camera": { "eye": [3, -4, 2], "target": [0, 0, 0] } }),
        );
        assert!(r.is_error, "{}", r.text);
        assert_eq!(
            r.text,
            "ERR: export: unknown argument 'camera' (valid: part, path, paths, scene, size, view)"
        );
        assert!(!cam.exists());

        // A typo is refused before the code runs.
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": "c = box(1, 1, 1)", "stirct": false }));
        assert_eq!(
            r.text,
            "ERR: eval: unknown argument 'stirct' (valid: code, out, params, part, print, scene, size, strict, strict_expect, view)"
        );
        assert_eq!(scene.part_names().len(), 1);
        let r = handle_tool_call(&mut scene, "inspect", &json!({ "lnit": true }));
        assert_eq!(r.text, "ERR: inspect: unknown argument 'lnit' (valid: lint, part, topic)");
        let r = handle_tool_call(&mut scene, "tx", &json!({ "action": "checkpoint", "name": "v1" }));
        assert_eq!(r.text, "ERR: tx: unknown argument 'name' (valid: action, tag)");
        assert!(scene.rollback_latest().is_err(), "the refused call must not save a checkpoint");

        // The table the check reads is the schema clients see.
        let schema = tools_schema();
        let tools = schema.as_array().unwrap();
        assert_eq!(tools.len(), TOOL_ARGUMENTS.len());
        for (tool, names) in TOOL_ARGUMENTS {
            let props = tools.iter().find(|t| t["name"] == *tool).unwrap()["inputSchema"]["properties"]
                .as_object()
                .unwrap();
            let declared: Vec<&str> = props.keys().map(String::as_str).collect();
            assert_eq!(declared, *names, "{tool}");
        }

        // Every declared argument is still accepted.
        let png = tmp.join("all.png");
        for (tool, args) in [
            ("eval", json!({ "code": "d = box(1, 1, 1, at=(3, 0, 0))", "strict": true, "out": [png], "part": "d", "scene": false, "size": 64, "view": "iso" })),
            ("export", json!({ "path": png, "paths": [png], "part": "d", "scene": false, "size": 64, "view": "top" })),
            ("inspect", json!({ "part": "d", "lint": false })),
            ("inspect", json!({ "topic": "uv" })),
            ("tx", json!({ "action": "checkpoint", "tag": "t" })),
        ] {
            let r = handle_tool_call(&mut scene, tool, &args);
            assert!(!r.is_error, "{tool} {args}: {}", r.text);
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn batch_export_view_inspect_part_and_staleness_lifecycle() {
        let schema = tools_schema();
        let tools = schema.as_array().unwrap();
        let export = tools.iter().find(|t| t["name"] == "export").unwrap();
        assert!(
            export["inputSchema"]["properties"]["view"]["description"]
                .as_str()
                .is_some_and(|d| d.contains("quad") && d.contains("iso"))
        );
        assert_eq!(export["inputSchema"]["properties"]["paths"]["type"], json!("array"));

        let tmp_dir = std::env::temp_dir().join(format!("codesculpt-mcp-batch-{}", std::process::id()));
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let mut scene = Scene::new();
        let r1 = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": "base = box(2, 2, 1, z0=0)\ntop = cyl(0.5, 1, z0=1)" }),
        );
        assert!(!r1.is_error, "{}", r1.text);
        assert!(!r1.text.contains("sync:"), "fresh unrendered eval should stay silent: {}", r1.text);
        assert_eq!(scene.revision(), 1);

        // On-demand single-part inspect drill-down omits unrelated parts and reports sync status
        let insp_part = handle_tool_call(&mut scene, "inspect", &json!({ "part": "top" }));
        assert!(!insp_part.is_error, "{}", insp_part.text);
        assert!(insp_part.text.contains("- top:"), "{}", insp_part.text);
        assert!(!insp_part.text.contains("- base:"), "{}", insp_part.text);
        assert!(insp_part.text.contains("sync: rev=r1 render=none export=none"), "{}", insp_part.text);

        let bad_part = handle_tool_call(&mut scene, "inspect", &json!({ "part": "missing" }));
        assert!(bad_part.is_error);

        // Single batch export call: PNG (iso view) + GLB + SVG for the whole scene
        let p_png = tmp_dir.join("iso.png");
        let p_glb = tmp_dir.join("assembly.glb");
        let p_svg = tmp_dir.join("blueprint.svg");
        let batch = handle_tool_call(
            &mut scene,
            "export",
            &json!({
                "paths": [
                    p_png.to_str().unwrap(),
                    p_glb.to_str().unwrap(),
                    p_svg.to_str().unwrap()
                ],
                "scene": true,
                "size": 128,
                "view": "iso"
            }),
        );
        let (content, is_err) = tool_call_content(batch);
        assert!(!is_err, "{content:?}");
        let text = content[0]["text"].as_str().unwrap();
        assert!(text.contains("scene iso preview"), "{text}");
        assert!(text.contains("exported multi-node scene"), "{text}");
        assert!(text.contains("drew scene engineering blueprint"), "{text}");
        assert_eq!(content.len(), 2, "expected 1 text + 1 inline PNG image block");
        assert_eq!(content[1]["type"], "image");
        assert!(p_png.exists() && p_glb.exists() && p_svg.exists());
        assert!(!scene.is_stale_since_render());
        assert!(!scene.is_stale_since_export());

        // Read-only spatial query does NOT mark rendered/exported scene stale
        let q = handle_tool_call(&mut scene, "eval", &json!({ "code": "clearance(base, top)" }));
        assert!(!q.is_error, "{}", q.text);
        assert_eq!(scene.revision(), 1);
        assert!(!q.text.contains("stale"), "{}", q.text);

        // Failed strict eval rolls back and does NOT mark scene stale
        let bad_eval = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": "base = base | cut(box(10, 10, 10))", "strict": true }),
        );
        assert!(bad_eval.is_error);
        assert_eq!(scene.revision(), 1);
        assert!(!scene.is_stale_since_render());
        assert!(!scene.is_stale_since_export());

        // Mutating eval advances revision and flags stale render/export
        let r2 = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": "base = base | cut(cyl(0.3, 2, z0=-0.5))" }),
        );
        assert!(!r2.is_error, "{}", r2.text);
        assert_eq!(scene.revision(), 2);
        assert!(scene.is_stale_since_render());
        assert!(scene.is_stale_since_export());
        assert!(
            r2.text.contains("sync: rev=r2 render=r1(stale) export=r1(stale)"),
            "{}",
            r2.text
        );

        // Invalid view is rejected cleanly
        let bad_view = handle_tool_call(
            &mut scene,
            "export",
            &json!({ "path": tmp_dir.join("bad.png").to_str().unwrap(), "view": "bottom_diagonal" }),
        );
        assert!(bad_view.is_error, "{}", bad_view.text);

        // Missing path & paths is rejected cleanly
        let no_path = handle_tool_call(&mut scene, "export", &json!({}));
        assert!(no_path.is_error);

        // Journal logging writes structured JSONL records with rec IDs and staleness flags
        let log_file = tmp_dir.join("session.jsonl");
        assert_eq!(
            parse_log_path_from(["--log", log_file.to_str().unwrap()], None),
            Some(log_file.clone())
        );
        assert_eq!(
            parse_log_path_from(Vec::<String>::new(), Some(log_file.to_str().unwrap().into())),
            Some(log_file.clone())
        );
        append_journal_record(
            &log_file,
            7,
            "eval",
            &json!({ "code": "base = box(2,2,1)" }),
            &scene,
            &r2,
            3.25,
        )
        .unwrap();
        let logged: Value =
            serde_json::from_str(std::fs::read_to_string(&log_file).unwrap().trim()).unwrap();
        assert_eq!(logged["rec"], "r7");
        assert_eq!(logged["tool"], "eval");
        assert_eq!(logged["rev"], 2);
        assert_eq!(logged["ok"], true);
        assert_eq!(logged["stale_render"], true);
        assert_eq!(logged["stale_export"], true);
        assert_eq!(logged["images"], 0);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn delta_first_eval_and_fused_eval_out_one_turn_workflow() {
        let tmp_dir = std::env::temp_dir().join(format!("codesculpt-mcp-fused-{}", std::process::id()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let p_png = tmp_dir.join("fused_iso.png");
        let p_glb = tmp_dir.join("fused.glb");
        let p_svg = tmp_dir.join("fused.svg");

        let mut scene = Scene::new();
        // 1-turn fused eval + scene render (iso) + GLB + SVG for a 5-part assembly
        let code = "\
p0 = box(1, 1, 1, at=(0, 0, 0))
p1 = box(1, 1, 1, at=(3, 0, 0))
p2 = box(1, 1, 1, at=(6, 0, 0))
p3 = box(1, 1, 1, at=(9, 0, 0))
p4 = cyl(0.5, 1, at=(12, 0, 0))";
        let res = handle_tool_call(
            &mut scene,
            "eval",
            &json!({
                "code": code,
                "strict": true,
                "out": [p_png.to_str().unwrap(), p_glb.to_str().unwrap(), p_svg.to_str().unwrap()],
                "scene": true,
                "size": 128,
                "view": "iso"
            }),
        );
        let (content, is_err) = tool_call_content(res);
        assert!(!is_err, "{content:?}");
        let txt = content[0]["text"].as_str().unwrap();
        // Initial creation prints all 5 newly added parts
        for i in 0..5 {
            assert!(txt.contains(&format!("- p{i}:")), "{txt}");
        }
        assert!(txt.contains("scene iso preview"), "{txt}");
        assert!(txt.contains("exported multi-node scene"), "{txt}");
        assert!(txt.contains("drew scene engineering blueprint"), "{txt}");
        assert_eq!(content.len(), 2, "expected inline PNG from fused eval");
        assert!(p_png.exists() && p_glb.exists() && p_svg.exists());
        assert!(!scene.is_stale_since_render());
        assert!(!scene.is_stale_since_export());

        // Incremental edit to p2 collapses the 4 unchanged parts into 1 compact line
        let inc = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": "p2 = p2 | bevel(vertical, 0.1, segs=1)" }),
        );
        assert!(!inc.is_error, "{}", inc.text);
        assert!(inc.text.contains("- p2:"), "{}", inc.text);
        assert!(!inc.text.contains("- p0:"), "unchanged p0 should be collapsed:\n{}", inc.text);
        assert!(!inc.text.contains("- p4:"), "unchanged p4 should be collapsed:\n{}", inc.text);
        assert!(inc.text.contains("unchanged(4): p0, p1, p3, p4 (all WT=ok)"), "{}", inc.text);
        assert!(inc.text.contains("sync: rev=r2 render=r1(stale) export=r1(stale)"), "{}", inc.text);

        // Read-only query collapses all 5 unchanged parts
        let q = handle_tool_call(&mut scene, "eval", &json!({ "code": "clearance(p0, p1)" }));
        assert!(!q.is_error, "{}", q.text);
        assert!(q.text.contains("unchanged(5): p0, p1, p2, p3, p4 (all WT=ok)"), "{}", q.text);
        assert!(q.text.contains("query: clearance(p0, p1):"), "{}", q.text);

        // Bad 'out' argument fails BEFORE mutating scene
        let rev_before = scene.revision();
        let bad_out = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": "p5 = box(1,1,1)", "out": [""] }),
        );
        assert!(bad_out.is_error);
        assert_eq!(scene.revision(), rev_before);
        assert!(scene.get_part("p5").is_err());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn fuzz_250_mcp_session_state_machine_invariants() {
        let tmp_dir = std::env::temp_dir().join(format!("codesculpt-mcp-fuzz-{}", std::process::id()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let log_file = tmp_dir.join("fuzz_session.jsonl");
        let views = ["quad", "front", "back", "right", "left", "top", "iso"];
        let topics = ["maker", "deform", "curves", "sketch", "uv", "remesh", "scene", "expect", "params", "anim"];

        let mut rng: u64 = 0x5A6E_4721_CAFE_BEEF;
        let mut next_u64 = || -> u64 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        let mut scene = Scene::new();
        let mut checkpoints: Vec<String> = Vec::new();
        let mut rec_seq: u64 = 0;

        for step in 0..250u64 {
            let op = next_u64() % 11;
            let rev_before = scene.revision();
            let stale_r_before = scene.is_stale_since_render();
            let stale_e_before = scene.is_stale_since_export();
            let parts_before = scene.part_names();

            let (tool, args, kind) = match op {
                0 | 1 => {
                    // Add or mutate a valid part
                    let pid = next_u64() % 5;
                    let x = (pid as f64) * 3.0;
                    let sx = 1.0 + ((next_u64() % 10) as f64) * 0.1;
                    let code = if next_u64() % 2 == 0 {
                        format!("p{pid} = box({sx:.2}, 1.2, 1.0, at=({x:.1}, 0, 0)) | bevel(vertical, 0.08, segs=1)")
                    } else {
                        format!("p{pid} = cyl(0.55, 1.2, segs=16, at=({x:.1}, 0, 0)) | cut(cyl(0.2, 2.0, segs=12, at=({x:.1}, 0, 0)))")
                    };
                    ("eval", json!({ "code": code, "strict": true }), "mut_eval")
                }
                2 => {
                    // Fused eval + render + export in one call
                    let pid = next_u64() % 4;
                    let x = (pid as f64) * 3.0;
                    let view = views[(next_u64() as usize) % views.len()];
                    let p_png = tmp_dir.join(format!("s{step}.png"));
                    let p_glb = tmp_dir.join(format!("s{step}.glb"));
                    let code = format!("p{pid} = box(1.2, 1.2, 1.0, at=({x:.1}, 0, 0))");
                    (
                        "eval",
                        json!({
                            "code": code,
                            "strict": true,
                            "out": [p_png.to_str().unwrap(), p_glb.to_str().unwrap()],
                            "scene": true,
                            "size": 64,
                            "view": view
                        }),
                        "fused_eval",
                    )
                }
                3 => {
                    // Intentionally failing strict eval (empty cut) -> must auto-rollback with zero state drift
                    if let Some(p) = parts_before.first() {
                        (
                            "eval",
                            json!({ "code": format!("{p} = {p} | cut(box(100, 100, 100))"), "strict": true }),
                            "fail_eval",
                        )
                    } else {
                        ("eval", json!({ "code": "p0 = box(-1, 1, 1)", "strict": true }), "fail_eval")
                    }
                }
                4 => {
                    // Read-only spatial query (must NOT advance rev or mark stale)
                    if parts_before.len() >= 2 {
                        (
                            "eval",
                            json!({ "code": format!("clearance({}, {})", parts_before[0], parts_before[1]) }),
                            "readonly_eval",
                        )
                    } else if let Some(p) = parts_before.first() {
                        ("eval", json!({ "code": format!("section({p}, 0.0)") }), "readonly_eval")
                    } else {
                        ("inspect", json!({}), "inspect")
                    }
                }
                5 => {
                    // Single-part or full or topic inspect
                    let mode = next_u64() % 3;
                    if mode == 0 && !parts_before.is_empty() {
                        let p = &parts_before[(next_u64() as usize) % parts_before.len()];
                        ("inspect", json!({ "part": p }), "inspect")
                    } else if mode == 1 {
                        let t = topics[(next_u64() as usize) % topics.len()];
                        ("inspect", json!({ "topic": t }), "inspect")
                    } else {
                        ("inspect", json!({}), "inspect")
                    }
                }
                6 => {
                    // Checkpoint
                    let tag = format!("cp{}", step % 6);
                    if !checkpoints.contains(&tag) {
                        checkpoints.push(tag.clone());
                    }
                    ("tx", json!({ "action": "checkpoint", "tag": tag }), "checkpoint")
                }
                7 => {
                    // Rollback or undo
                    if !checkpoints.is_empty() && next_u64() % 2 == 0 {
                        let tag = checkpoints[(next_u64() as usize) % checkpoints.len()].clone();
                        ("tx", json!({ "action": "rollback", "tag": tag }), "rollback")
                    } else {
                        ("tx", json!({ "action": "undo" }), "undo")
                    }
                }
                8 | 9 => {
                    // Batch export (PNG view + GLB or SVG)
                    let view = views[(next_u64() as usize) % views.len()];
                    let p_png = tmp_dir.join(format!("e{step}.png"));
                    let p_out = if next_u64() % 2 == 0 {
                        tmp_dir.join(format!("e{step}.glb"))
                    } else {
                        tmp_dir.join(format!("e{step}.svg"))
                    };
                    (
                        "export",
                        json!({
                            "paths": [p_png.to_str().unwrap(), p_out.to_str().unwrap()],
                            "scene": !parts_before.is_empty(),
                            "size": 64,
                            "view": view
                        }),
                        "batch_export",
                    )
                }
                _ => {
                    // Reset occasionally
                    if step > 0 && step % 60 == 0 {
                        checkpoints.clear();
                        ("tx", json!({ "action": "reset" }), "reset")
                    } else {
                        ("export", json!({ "path": tmp_dir.join(format!("only{step}.stl")).to_str().unwrap() }), "stl_export")
                    }
                }
            };

            rec_seq += 1;
            let res = handle_tool_call(&mut scene, tool, &args);
            append_journal_record(&log_file, rec_seq, tool, &args, &scene, &res, 0.5).unwrap();

            match kind {
                "mut_eval" => {
                    assert!(!res.is_error, "step {step} mut_eval failed: {}", res.text);
                    assert_eq!(scene.revision(), rev_before + 1);
                }
                "fused_eval" => {
                    assert!(!res.is_error, "step {step} fused_eval failed: {}", res.text);
                    assert_eq!(scene.revision(), rev_before + 1);
                    assert!(!scene.is_stale_since_render());
                    assert!(!scene.is_stale_since_export());
                    assert_eq!(res.png_blocks.len(), 1);
                }
                "fail_eval" => {
                    assert!(res.is_error, "step {step} fail_eval unexpectedly succeeded");
                    assert_eq!(scene.revision(), rev_before);
                    assert_eq!(scene.is_stale_since_render(), stale_r_before);
                    assert_eq!(scene.is_stale_since_export(), stale_e_before);
                    assert_eq!(scene.part_names(), parts_before);
                }
                "readonly_eval" | "inspect" | "checkpoint" => {
                    assert!(!res.is_error, "step {step} {kind} failed: {}", res.text);
                    assert_eq!(scene.revision(), rev_before);
                    assert_eq!(scene.is_stale_since_render(), stale_r_before);
                    assert_eq!(scene.is_stale_since_export(), stale_e_before);
                }
                "batch_export" => {
                    if parts_before.is_empty() {
                        assert!(res.is_error);
                    } else {
                        assert!(!res.is_error, "step {step} batch_export failed: {}", res.text);
                        assert!(!scene.is_stale_since_render());
                        assert!(!scene.is_stale_since_export());
                    }
                }
                "stl_export" => {
                    if parts_before.is_empty() {
                        assert!(res.is_error);
                    } else {
                        assert!(!res.is_error, "step {step} stl_export failed: {}", res.text);
                        assert!(!scene.is_stale_since_export());
                    }
                }
                "reset" => {
                    assert!(!res.is_error);
                    assert_eq!(scene.revision(), 0);
                    assert!(scene.part_names().is_empty());
                }
                _ => {
                    if !res.is_error {
                        assert!(scene.revision() > rev_before);
                    }
                }
            }

            // Every surviving part in strict mode must remain watertight & manifold
            for name in scene.part_names() {
                let inv = scene.get_invariants(&name).unwrap();
                assert!(inv.watertight && inv.non_manifold_edges == 0, "step {step} part {name} invalid");
            }
        }

        // Verify full 250-record JSONL journal integrity
        let log_text = std::fs::read_to_string(&log_file).unwrap();
        let records: Vec<Value> = log_text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(records.len(), 250);
        assert_eq!(records[0]["rec"], "r1");
        assert_eq!(records[249]["rec"], "r250");

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn inspect_lint_on_an_empty_scene_is_not_a_pass() {
        let mut scene = Scene::new();
        let empty = handle_tool_call(&mut scene, "inspect", &json!({ "lint": true }));
        assert!(!empty.is_error, "{}", empty.text);
        assert!(!empty.text.contains("OK lint"), "{}", empty.text);
        assert!(empty.text.contains("EMPTY_SCENE"), "{}", empty.text);

        // A scalar-only eval still costs 0 lint tokens.
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": "w = 5" }));
        assert!(!r.is_error, "{}", r.text);
        assert!(!r.text.contains("lint"), "{}", r.text);

        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": "b = box(w, 1, 1)" }));
        assert!(!r.is_error, "{}", r.text);
        let clean = handle_tool_call(&mut scene, "inspect", &json!({ "lint": true }));
        assert_eq!(clean.text, "OK lint: 0 findings");
    }

    #[test]
    fn inspect_lint_reports_contacts_and_defects() {
        let schema = tools_schema();
        let tools = schema.as_array().unwrap();
        let inspect = tools.iter().find(|t| t["name"] == "inspect").unwrap();
        assert_eq!(inspect["inputSchema"]["properties"]["lint"]["type"], json!("boolean"));

        let mut scene = Scene::new();
        let r = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": "base = box(3, 3, 1, z0=0) | bevel(vertical, 0.2)\ntop = cyl(0.6, 1.5, segs=24) | on(base)" }),
        );
        assert!(!r.is_error, "{}", r.text);
        let clean = handle_tool_call(&mut scene, "inspect", &json!({ "lint": true }));
        assert!(!clean.is_error, "{}", clean.text);
        assert!(clean.text.contains("OK lint: 0 findings"), "{}", clean.text);
        assert!(clean.text.contains("base<->top=CONTACT"), "{}", clean.text);

        // Introduce interpenetration + grazing gap
        let r2 = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": "clash = box(2, 2, 2, at=(0.5, 0, 0.5))\nfloat = box(1, 1, 1, z0=2.5004)" }),
        );
        assert!(!r2.is_error, "{}", r2.text);
        let bad = handle_tool_call(&mut scene, "inspect", &json!({ "lint": true }));
        assert!(!bad.is_error, "{}", bad.text);
        assert!(bad.text.contains("PART_INTERSECTION"), "{}", bad.text);
        assert!(bad.text.contains("GRAZING_GAP"), "{}", bad.text);
    }

    #[test]
    fn export_of_an_instance_only_scene_writes_every_instance_to_bambu() {
        let mut scene = Scene::new();
        let code = "units(\"mm\")\n_rock = box(10, 10, 6)\nrocks = inst(_rock, at=[(0, 0, 0), (30, 0, 0), (0, 30, 0)])";
        let ev = handle_tool_call(&mut scene, "eval", &json!({ "code": code }));
        assert!(!ev.is_error, "{}", ev.text);
        let path = std::env::temp_dir().join(format!("codesculpt-mcp-inst-only-{}.bambu.3mf", std::process::id()));
        let exp = handle_tool_call(&mut scene, "export", &json!({ "path": path.to_str().unwrap() }));
        assert!(!exp.is_error, "{}", exp.text);
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let objects = codesculpt_core::import_3mf::read_3mf_parts(&bytes, codesculpt_core::Unit::Millimeter).unwrap();
        assert_eq!(objects.len(), 3);
        assert!(exp.text.contains("WT=ok") && !exp.text.contains("NOTE: exported last part"), "{}", exp.text);
    }

    #[test]
    fn mcp_ax_auto_lint_nested_dirs_partial_out_and_multipart_note() {
        let schema = tools_schema();
        let tools = schema.as_array().unwrap();
        let eval_tool = tools.iter().find(|t| t["name"] == "eval").unwrap();
        assert_eq!(eval_tool["inputSchema"]["properties"]["part"]["type"], json!("string"));
        assert!(eval_tool["inputSchema"]["properties"]["out"]["description"].as_str().is_some());
        assert_eq!(
            eval_tool["inputSchema"]["properties"]["view"]["enum"],
            json!(["quad", "front", "back", "right", "left", "top", "iso", "camera"])
        );

        let tmp_dir = std::env::temp_dir().join(format!("codesculpt-mcp-ax-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);

        let mut scene = Scene::new();
        // Clean build emits 0 lint lines
        let clean = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": "base = box(3, 3, 1, z0=0) | bevel(vertical, 0.2)\ntop = cyl(0.6, 1.5, segs=24) | on(base)" }),
        );
        assert!(!clean.is_error, "{}", clean.text);
        assert!(!clean.text.contains("lint["), "clean eval must emit 0 lint tokens:\n{}", clean.text);

        // Multi-part single export without scene=true or part emits NOTE + auto-creates nested parent dirs
        let nested_png = tmp_dir.join("nested/dir/preview.png");
        let single_exp = handle_tool_call(
            &mut scene,
            "export",
            &json!({ "path": nested_png.to_str().unwrap(), "size": 64, "view": "iso" }),
        );
        assert!(!single_exp.is_error, "{}", single_exp.text);
        assert!(nested_png.exists(), "nested parent dirs should be auto-created");
        assert!(
            single_exp.text.contains("NOTE: exported last part 'top' only (parts=2); pass scene=true for all parts"),
            "{}",
            single_exp.text
        );

        // Explicit part suppresses the multi-part NOTE
        let explicit_png = tmp_dir.join("nested/dir/base.png");
        let explicit_exp = handle_tool_call(
            &mut scene,
            "export",
            &json!({ "path": explicit_png.to_str().unwrap(), "part": "base", "size": 64 }),
        );
        assert!(!explicit_exp.is_error, "{}", explicit_exp.text);
        assert!(!explicit_exp.text.contains("NOTE: exported last part"), "{}", explicit_exp.text);

        // Defective eval auto-appends compact critique lines directly on eval
        let dirty = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": "clash = box(2, 2, 2, at=(0.5, 0, 0.5))\nfloat = box(1, 1, 1, z0=2.5004)" }),
        );
        assert!(!dirty.is_error, "{}", dirty.text);
        assert!(dirty.text.contains("lint[WARN|PART_INTERSECTION]"), "{}", dirty.text);
        assert!(dirty.text.contains("lint[WARN|GRAZING_GAP]"), "{}", dirty.text);

        // Partial eval(out=[...]) failure preserves obs.text and reports committed revision
        let ok_png = tmp_dir.join("partial/ok.png");
        let bad_ext = tmp_dir.join("partial/bad.xyz");
        let partial = handle_tool_call(
            &mut scene,
            "eval",
            &json!({
                "code": "extra = box(1, 1, 1, at=(10, 0, 0))",
                "out": [ok_png.to_str().unwrap(), bad_ext.to_str().unwrap()],
                "scene": true,
                "size": 64
            }),
        );
        assert!(partial.is_error, "{}", partial.text);
        assert!(ok_png.exists());
        assert!(partial.text.contains("- extra:"), "obs.text should be preserved:\n{}", partial.text);
        assert!(
            partial.text.contains(&format!("failed after eval succeeded (scene at r{})", scene.revision())),
            "{}",
            partial.text
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn conflicting_export_targets_do_not_change_the_scene() {
        let mut scene = Scene::new();
        let rev = scene.revision();
        let args = json!({"part":"a", "scene":true, "code":"a = box(1,1,1)", "out":["ignored.glb"]});
        let eval = handle_tool_call(&mut scene, "eval", &args);
        let export = handle_tool_call(&mut scene, "export", &json!({"part":"a", "scene":true, "path":"ignored.glb"}));
        for result in [eval, export] {
            assert!(result.is_error && result.text.contains("Choose 'part' or 'scene=true'"), "{}", result.text);
        }
        assert_eq!(scene.revision(), rev);
    }

    #[test]
    fn wrong_typed_arguments_are_refused_not_defaulted() {
        let tmp = std::env::temp_dir().join(format!("codesculpt-mcp-arg-types-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("temp dir");
        let mut scene = Scene::new();
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": "a = box(1, 1, 1)\nb = sphere(0.5, at=(3, 0, 0))" }));
        assert!(!r.is_error, "{}", r.text);
        let png = tmp.join("t.png");

        // A string where the schema says boolean or integer must not fall back to the default.
        for (tool, args, expected) in [
            ("export", json!({ "path": png, "scene": "true" }), r#"ERR: 'scene' must be a boolean, got "true""#),
            ("export", json!({ "path": png, "size": "64" }), r#"ERR: 'size' must be an integer, got "64""#),
            ("export", json!({ "path": png, "size": -64 }), "ERR: 'size' must be a non-negative 32-bit integer, got -64"),
            ("export", json!({ "path": png, "part": ["a"] }), r#"ERR: 'part' must be a string, got ["a"]"#),
            ("export", json!({ "path": png, "view": 1 }), "ERR: 'view' must be a string, got 1"),
            ("inspect", json!({ "lint": "true" }), r#"ERR: 'lint' must be a boolean, got "true""#),
            ("inspect", json!({ "topic": true }), "ERR: 'topic' must be a string, got true"),
            ("tx", json!({ "action": "checkpoint", "tag": 7 }), "ERR: 'tag' must be a string, got 7"),
        ] {
            let r = handle_tool_call(&mut scene, tool, &args);
            assert!(r.is_error, "{tool} {args}: {}", r.text);
            assert_eq!(r.text, expected, "{tool} {args}");
        }
        assert!(!png.exists(), "a refused export must not write");
        assert!(scene.rollback_latest().is_err(), "the refused tx must not save a checkpoint");

        // eval refuses before the code runs, for strict and for the fused export options alike.
        let rattle = "r = box(4, 4, 4) | cut(box(3, 3, 3)) | add(sphere(0.5))";
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": rattle, "strict": "false" }));
        assert_eq!(r.text, r#"ERR: 'strict' must be a boolean, got "false""#);
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": "c = box(1, 1, 1)", "out": [png], "scene": "true" }));
        assert_eq!(r.text, r#"ERR: 'scene' must be a boolean, got "true""#);
        assert_eq!(scene.part_names().len(), 2, "a refused eval must not run");
        assert!(!png.exists());

        // null is the same as leaving the argument out, and a whole-number float is a size.
        let r = handle_tool_call(
            &mut scene,
            "export",
            &json!({ "path": png, "scene": null, "size": null, "view": null, "part": null }),
        );
        assert!(!r.is_error, "{}", r.text);
        assert!(r.text.contains("512x512"), "{}", r.text);
        let r = handle_tool_call(&mut scene, "export", &json!({ "path": png, "scene": true, "size": 256.0 }));
        assert!(r.text.starts_with("OK rendered 256x256 scene"), "{}", r.text);
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": rattle, "strict": false }));
        assert!(!r.text.contains("invariant violation"), "{}", r.text);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn issue_144_tx_rollback_without_tag_restores_latest_checkpoint() {
        let mut scene = Scene::new();
        let empty = handle_tool_call(&mut scene, "tx", &json!({ "action": "rollback" }));
        assert!(empty.is_error, "rollback with no checkpoints must error");
        assert!(empty.text.contains("no checkpoints saved"), "{}", empty.text);

        let r1 = handle_tool_call(&mut scene, "eval", &json!({ "code": "p = box(1,1,1)" }));
        assert!(!r1.is_error, "{}", r1.text);
        let ckpt = handle_tool_call(
            &mut scene,
            "tx",
            &json!({ "action": "checkpoint", "tag": "before" }),
        );
        assert!(!ckpt.is_error, "{}", ckpt.text);

        let r2 = handle_tool_call(&mut scene, "eval", &json!({ "code": "q = sphere(3)" }));
        assert!(!r2.is_error, "{}", r2.text);
        assert_eq!(scene.part_names().len(), 2);

        let rb = handle_tool_call(&mut scene, "tx", &json!({ "action": "rollback" }));
        assert!(!rb.is_error, "{}", rb.text);
        assert!(rb.text.contains("OK rolled back to 'before'"), "{}", rb.text);
        assert!(rb.text.contains("parts=1"), "{}", rb.text);
        assert_eq!(scene.part_names(), vec!["p".to_string()]);
    }

    #[test]
    fn issue_171_preview_success_text_reports_clamped_png_dimensions() {
        let tmp_dir = std::env::temp_dir().join(format!("codesculpt-mcp-size-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let mut scene = Scene::new();
        let fused = tmp_dir.join("fused.png");
        let r1 = handle_tool_call(
            &mut scene,
            "eval",
            &json!({
                "code": "units(\"mm\")\nplate = box(26, 9, 4, z0=0)",
                "strict": true,
                "out": [fused.to_str().unwrap()],
                "scene": true,
                "view": "top",
                "size": 96
            }),
        );
        assert!(!r1.is_error, "{}", r1.text);
        let fused_bytes = std::fs::read(&fused).unwrap();
        assert_eq!(png_dimensions(&fused_bytes), Some((128, 128)));
        assert!(r1.text.contains("OK rendered 128x128 scene top preview"), "{}", r1.text);

        let batch = tmp_dir.join("batch.png");
        let r2 = handle_tool_call(
            &mut scene,
            "export",
            &json!({ "paths": [batch.to_str().unwrap()], "scene": true, "view": "top", "size": 96 }),
        );
        assert!(!r2.is_error, "{}", r2.text);
        let batch_bytes = std::fs::read(&batch).unwrap();
        assert_eq!(png_dimensions(&batch_bytes), Some((128, 128)));
        assert!(r2.text.contains("OK rendered 128x128 scene top preview"), "{}", r2.text);

        let single_hi = tmp_dir.join("single_hi.png");
        let r3 = handle_tool_call(
            &mut scene,
            "export",
            &json!({ "path": single_hi.to_str().unwrap(), "view": "iso", "size": 4096 }),
        );
        assert!(!r3.is_error, "{}", r3.text);
        let hi_bytes = std::fs::read(&single_hi).unwrap();
        assert_eq!(png_dimensions(&hi_bytes), Some((2048, 2048)));
        assert!(r3.text.contains("OK rendered 2048x2048 iso preview"), "{}", r3.text);

        let control = tmp_dir.join("control.png");
        let r4 = handle_tool_call(
            &mut scene,
            "export",
            &json!({ "paths": [control.to_str().unwrap()], "scene": true, "view": "top", "size": 192 }),
        );
        assert!(!r4.is_error, "{}", r4.text);
        let ctrl_bytes = std::fs::read(&control).unwrap();
        assert_eq!(png_dimensions(&ctrl_bytes), Some((192, 192)));
        assert!(r4.text.contains("OK rendered 192x192 scene top preview"), "{}", r4.text);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    fn reader(input: &[u8], cap: usize) -> BufReader<Cursor<Vec<u8>>> {
        BufReader::with_capacity(cap, Cursor::new(input.to_vec()))
    }

    fn read<R: io::BufRead>(reader: &mut R, max: usize) -> Frame {
        read_frame(reader, max).expect("frame read")
    }

    fn assert_line(frame: Frame, expected: &str) {
        match frame {
            Frame::Line(line) => assert_eq!(line, expected),
            Frame::TooLong => panic!("expected a line, got an oversized frame"),
            Frame::Eof => panic!("expected a line, got eof"),
        }
    }

    #[test]
    fn frames_within_limit_and_eof() {
        let mut r = reader(b"{\"a\":1}\n{\"b\":2}\n", 3);
        assert_line(read(&mut r, 64), "{\"a\":1}\n");
        assert_line(read(&mut r, 64), "{\"b\":2}\n");
        assert!(matches!(read(&mut r, 64), Frame::Eof));
    }

    #[test]
    fn frame_limit_includes_the_newline() {
        let mut r = reader(b"abcd\n", 16);
        assert_line(read(&mut r, 5), "abcd\n");
        let mut r = reader(b"abcd\n", 16);
        assert!(matches!(read(&mut r, 4), Frame::TooLong));
    }

    #[test]
    fn oversized_frame_is_drained_and_the_session_recovers() {
        let mut input = vec![b'x'; 128];
        input.push(b'\n');
        input.extend_from_slice(b"{\"ok\":true}\n");
        let mut r = reader(&input, 7);
        assert!(matches!(read(&mut r, 64), Frame::TooLong));
        assert_line(read(&mut r, 64), "{\"ok\":true}\n");
        assert!(matches!(read(&mut r, 64), Frame::Eof));
    }

    #[test]
    fn animated_out_returns_one_line_and_frame_zero() {
        let dir = std::env::temp_dir().join(format!("codesculpt_mcp_anim_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let gif = dir.join("spin.gif");
        let glb = dir.join("spin.glb");
        let mut scene = Scene::new();
        let res = handle_tool_call(
            &mut scene,
            "eval",
            &json!({
                "code": "units(\"mm\")\nanimate(frames=4)\narm = box(40, 4, 4) | rot(0, 0, 90 * frame)",
                "out": [gif.to_str().unwrap(), glb.to_str().unwrap()],
                "size": 128,
            }),
        );
        assert!(!res.is_error, "{}", res.text);
        let anim: Vec<&str> = res.text.lines().filter(|l| l.starts_with("ANIM:")).collect();
        assert_eq!(anim.len(), 1, "{}", res.text);
        assert!(anim[0].starts_with("ANIM: 4 frames @ 24 fps (0.17 s) -> "), "{}", anim[0]);
        assert!(res.text.contains("spin.glb holds frame 0"), "{}", res.text);
        assert!(!res.text.contains("frame 1"), "no per-frame text: {}", res.text);
        assert_eq!(res.png_blocks.len(), 1, "frame 0 comes back inline");
        assert_eq!(&res.png_blocks[0][..4], b"\x89PNG");
        assert_eq!(&std::fs::read(&gif).unwrap()[..6], b"GIF89a");
        assert!(glb.exists());
        // later calls of the session are stills; the clip's parts are frame 0's
        assert_eq!(scene.anim.clock, anim::Clock::default());
        let bb = scene.get_part("arm").unwrap().aabb();
        assert!((bb.max.x - bb.min.x - 40.0).abs() < 1e-9, "{bb:?}");

        // a model file the overwrite guard refuses stops the call before the clip is written
        let foreign = dir.join("foreign.3mf");
        std::fs::write(&foreign, b"PK not ours").unwrap();
        let clip = dir.join("held.gif");
        let res = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": "animate(frames=2)\nb = box(1, 1, 1 + t)", "out": [clip.to_str().unwrap(), foreign.to_str().unwrap()], "size": 128 }),
        );
        assert!(res.is_error && res.text.contains("not written by CodeSculpt"), "{}", res.text);
        assert!(!clip.exists(), "nothing is written when one output is refused");
        assert_eq!(std::fs::read(&foreign).unwrap(), b"PK not ours");

        // export of a .gif is a turntable of the session scene
        let turn = dir.join("turn.gif");
        let res = handle_tool_call(&mut scene, "export", &json!({ "path": turn.to_str().unwrap(), "size": 128 }));
        assert!(!res.is_error, "{}", res.text);
        assert!(res.text.contains("ANIM: 48 frames @ 24 fps (2.0 s, turntable) -> "), "{}", res.text);

        // a failing frame names its number
        let res = handle_tool_call(
            &mut scene,
            "eval",
            &json!({
                "code": "animate(frames=10)\nb = box(10, 10, 10 - 2 * frame)",
                "out": [dir.join("fail.gif").to_str().unwrap()],
            }),
        );
        assert!(res.is_error);
        assert!(res.text.contains("frame 5 (t=0.208 s)") && res.text.contains("fix:"), "{}", res.text);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unterminated_final_frame_behaves_like_read_line() {
        let mut r = reader(b"last", 2);
        assert_line(read(&mut r, 16), "last");
        assert!(matches!(read(&mut r, 16), Frame::Eof));

        let mut r = reader(b"0123456789", 4);
        assert!(matches!(read(&mut r, 8), Frame::TooLong));
        assert!(matches!(read(&mut r, 8), Frame::Eof));
    }

    #[test]
    fn eval_params_hold_for_one_call() {
        let code = "units(\"mm\")\nw = param(\"w\", 20, min=10, max=40, label=\"Width\")\nb = box(w, 10, 2)";
        let mut scene = Scene::new();
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": code, "params": { "w": 30 } }));
        assert!(!r.is_error, "{}", r.text);
        assert!(r.text.contains("params: w=30 [10..40]"), "{}", r.text);
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": code, "params": { "w": "99" } }));
        assert!(r.text.contains("param w=99 clamped to 40"), "{}", r.text);
        // the next call without params runs the defaults
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": code }));
        assert!(r.text.contains("params: w=20 [10..40]"), "{}", r.text);
        let bad = handle_tool_call(&mut scene, "eval", &json!({ "code": code, "params": [1] }));
        assert!(bad.is_error && bad.text.contains("params"), "{}", bad.text);
        let bad = handle_tool_call(&mut scene, "eval", &json!({ "code": code, "params": { "w": "wide" } }));
        assert!(bad.is_error && bad.text.contains("\"wide\" is not a number"), "{}", bad.text);
    }

    /// Without the engine an `.html` out of a script with params is the plain viewer, with a NOTE.
    #[cfg(not(feature = "customizer"))]
    #[test]
    fn html_out_with_params_is_the_plain_viewer_and_a_note() {
        let dir = std::env::temp_dir().join(format!("codesculpt_mcp_params_plain_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut scene = Scene::new();
        let (page, same) = (dir.join("plate.html"), dir.join("same.html"));
        let code = "units(\"mm\")\nw = param(\"w\", 20, min=10, max=40)\nb = box(w, 10, 2)";
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": code, "params": { "w": 30 }, "out": [page.to_str().unwrap()] }));
        assert!(!r.is_error, "{}", r.text);
        assert!(r.text.contains("NOTE: plain viewer: customizer pages") && r.text.contains("--features customizer"), "{}", r.text);
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": "units(\"mm\")\nb = box(30, 10, 2)", "out": [same.to_str().unwrap()] }));
        assert!(!r.is_error && !r.text.contains("NOTE: plain viewer"), "{}", r.text);
        assert_eq!(std::fs::read(&page).unwrap(), std::fs::read(&same).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "customizer")]
    #[test]
    fn html_out_with_params_is_a_customizer() {
        let dir = std::env::temp_dir().join(format!("codesculpt_mcp_params_page_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let code = "units(\"mm\")\nw = param(\"w\", 20, min=10, max=40, label=\"Width\")\nb = box(w, 10, 2)";
        let mut scene = Scene::new();
        let page = dir.join("plate.html");
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": code, "out": [page.to_str().unwrap()] }));
        assert!(!r.is_error, "{}", r.text);
        assert!(r.text.contains("OK exported customizer") && r.text.contains("params: w)"), "{}", r.text);
        let html = std::fs::read_to_string(&page).unwrap();
        assert!(html.contains("id=\"cs-custom\"") && html.contains("id=\"cs-engine\""));
        assert!(html.contains("\"file\":\"plate\"") && html.contains("\"label\":\"Width\""));
        // a script without params writes the plain viewer
        let plain = dir.join("plain.html");
        let r = handle_tool_call(&mut scene, "eval", &json!({ "code": "b = box(1, 1, 1)", "out": [plain.to_str().unwrap()] }));
        assert!(!r.is_error, "{}", r.text);
        let html = std::fs::read_to_string(&plain).unwrap();
        assert!(!html.contains("cs-custom") && !html.contains("cs-engine"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn issue_809_inspect_and_export_address_lint_instance_names() {
        let dir = std::env::temp_dir().join(format!("codesculpt-mcp-809-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out_glb = dir.join("s_1.glb");

        let mut scene = Scene::new();
        let ev = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": "_s = box(1, 1, 1)\ninst(_s, at=[(1, 0, 0), (2, 0, 0)])" }),
        );
        assert!(!ev.is_error, "{}", ev.text);

        let lint = handle_tool_call(&mut scene, "inspect", &json!({ "lint": true }));
        assert!(!lint.is_error, "{}", lint.text);
        assert!(lint.text.contains("s_0<->s_1=CONTACT"), "{}", lint.text);

        let insp = handle_tool_call(&mut scene, "inspect", &json!({ "part": "s_0" }));
        assert!(!insp.is_error, "{}", insp.text);
        assert!(insp.text.contains("bbox=[0.50,-0.50,-0.50]..[1.50,0.50,0.50]"), "{}", insp.text);
        assert!(insp.text.contains("features(s_0):"), "{}", insp.text);

        let exp = handle_tool_call(
            &mut scene,
            "export",
            &json!({ "part": "s_1", "path": out_glb.to_str().unwrap() }),
        );
        assert!(!exp.is_error, "{}", exp.text);
        let bytes = std::fs::read(&out_glb).unwrap();
        let loaded = codesculpt_core::import::read_glb_bytes(&bytes).unwrap();
        let bb = loaded.aabb();
        assert!((bb.min.x - 1.5).abs() < 1e-4 && (bb.max.x - 2.5).abs() < 1e-4, "{bb:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn issue_808_single_export_note_lists_omitted_parts_and_instances() {
        let dir = std::env::temp_dir().join(format!("codesculpt-mcp-808-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p1 = dir.join("one.glb");
        let p2 = dir.join("two.glb");
        let p3 = dir.join("three.glb");

        // Mixed scene: 1 named part + 2 instances -> implicit export omits s_0, s_1.
        let mut scene = Scene::new();
        let ev = handle_tool_call(
            &mut scene,
            "eval",
            &json!({ "code": "a = box(1, 1, 1)\n_s = box(0.5, 0.5, 0.5)\ninst(_s, at=[(2, 0, 0), (4, 0, 0)])" }),
        );
        assert!(!ev.is_error, "{}", ev.text);
        let implicit = handle_tool_call(&mut scene, "export", &json!({ "path": p1.to_str().unwrap() }));
        assert!(!implicit.is_error, "{}", implicit.text);
        assert!(
            implicit.text.contains("NOTE: exported last part 'a' only")
                && implicit.text.contains("omitted: s_0, s_1")
                && implicit.text.contains("pass scene=true"),
            "{}",
            implicit.text
        );

        // Explicit part or scene=true stays quiet.
        let explicit = handle_tool_call(
            &mut scene,
            "export",
            &json!({ "part": "a", "path": p2.to_str().unwrap() }),
        );
        assert!(!explicit.is_error && !explicit.text.contains("NOTE:"), "{}", explicit.text);

        let whole = handle_tool_call(
            &mut scene,
            "export",
            &json!({ "scene": true, "path": p3.to_str().unwrap() }),
        );
        assert!(!whole.is_error && !whole.text.contains("NOTE:"), "{}", whole.text);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
