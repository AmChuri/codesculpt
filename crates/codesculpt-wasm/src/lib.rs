//! Zero-dependency WebAssembly C-ABI bridge for `codesculpt` (runs in Node.js, Deno, Bun, and browsers).
//! Build with:
//!   cargo build --release --target wasm32-unknown-unknown --manifest-path crates/codesculpt-wasm/Cargo.toml

use codesculpt_core::{MeshInvariants, Scene};
use codesculpt_lang::{eval_script_with_unit, spec_topic, Dialect, SPEC_COMPACT, SPEC_PIPE, SPEC_PIPE_GBNF};
use serde_json::json;
use std::cell::RefCell;
use std::collections::BTreeMap;

struct WasmState {
    next_id: u32,
    sessions: BTreeMap<u32, Scene>,
    result_buf: Vec<u8>,
    result_is_err: u32,
}

impl WasmState {
    fn new() -> Self {
        Self {
            next_id: 1,
            sessions: BTreeMap::new(),
            result_buf: Vec::new(),
            result_is_err: 0,
        }
    }

    fn set_ok_bytes(&mut self, bytes: Vec<u8>) -> u32 {
        self.result_buf = bytes;
        self.result_is_err = 0;
        self.result_buf.len() as u32
    }

    fn set_ok_str(&mut self, s: impl Into<String>) -> u32 {
        self.set_ok_bytes(s.into().into_bytes())
    }

    fn set_err(&mut self, msg: impl Into<String>) -> u32 {
        self.result_buf = msg.into().into_bytes();
        self.result_is_err = 1;
        self.result_buf.len() as u32
    }
}

thread_local! {
    static STATE: RefCell<WasmState> = RefCell::new(WasmState::new());
}

/// Reads a caller-provided UTF-8 byte slice from WASM linear memory.
///
/// # Safety
///
/// When `len > 0`, `ptr` must be valid for reads of `len` bytes for the duration of this call.
unsafe fn read_utf8(ptr: *const u8, len: usize) -> Result<String, String> {
    if len == 0 {
        return Ok(String::new());
    }
    if ptr.is_null() {
        return Err("null pointer with non-zero length".to_string());
    }
    if len > isize::MAX as usize {
        return Err(format!("slice length {len} exceeds isize::MAX"));
    }
    // SAFETY: Caller guarantees `ptr` is valid for reads of `len` bytes; we checked `ptr` is
    // non-null and `len <= isize::MAX`.
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    std::str::from_utf8(slice)
        .map(str::to_owned)
        .map_err(|e| format!("invalid utf-8: {e}"))
}

/// Copies a caller-provided byte slice from WASM linear memory.
///
/// # Safety
///
/// When `len > 0` and `ptr` is non-null, `ptr` must be valid for reads of `len` bytes for the
/// duration of this call.
unsafe fn read_bytes(ptr: *const u8, len: usize) -> Result<Vec<u8>, String> {
    if len == 0 || ptr.is_null() {
        return Ok(Vec::new());
    }
    if len > isize::MAX as usize {
        return Err(format!("slice length {len} exceeds isize::MAX"));
    }
    // SAFETY: Caller guarantees `ptr` is valid for reads of `len` bytes; we checked `ptr` is
    // non-null and `len <= isize::MAX`.
    Ok(unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec())
}

/// Compound export formats that are not plain mesh files: `bambu.3mf` (Bambu Studio project)
/// and `studio.png` (path-traced studio still). Accepts `x.bambu.3mf` style names too.
fn compound_format(ext: &str) -> Option<&'static str> {
    let e = ext.trim().trim_start_matches('.').to_lowercase();
    if e == "bambu.3mf" || e.ends_with(".bambu.3mf") {
        Some("bambu.3mf")
    } else if e == "studio.png" || e.ends_with(".studio.png") {
        Some("studio.png")
    } else {
        None
    }
}

/// Studio render options for WASM: defaults (no env vars on wasm32), optional width
/// (`size`, height 7/9 of it), view (`quad`/`auto`/empty keeps the script's camera() or the
/// default `iso`; a named view wins over the camera) and samples per pixel.
fn studio_opts(size: u32, view: &str, spp: u32) -> codesculpt_core::studio::StudioOpts {
    let mut o = codesculpt_core::studio::StudioOpts::default();
    if size > 0 {
        o.set_size(&size.to_string());
    }
    let v = view.trim();
    if !v.is_empty() && !["quad", "auto", "camera"].iter().any(|k| v.eq_ignore_ascii_case(k)) {
        o.view = v.to_lowercase();
        o.use_camera = false;
    }
    if spp > 0 {
        o.spp = spp as usize;
    }
    o
}

/// Export a compound format (see [`compound_format`]) for the whole scene (`all`) or one part.
fn export_compound(
    scene: &mut Scene,
    fmt: &str,
    all: bool,
    part: Option<&str>,
    size: u32,
    view: &str,
    spp: u32,
) -> Result<Vec<u8>, String> {
    let res = if fmt == "bambu.3mf" {
        scene.export_bambu_3mf_bytes(all, part)
    } else {
        scene.render_studio_png_bytes(all, part, &studio_opts(size, view, spp))
    };
    let bytes = res.map_err(|e| e.to_string())?;
    if fmt == "studio.png" {
        scene.mark_rendered();
    } else {
        scene.mark_exported();
    }
    Ok(bytes)
}

/// Allocates a buffer of at least `len.max(1)` bytes in WASM linear memory.
#[no_mangle]
pub extern "C" fn codesculpt_alloc(len: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(len.max(1));
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// Frees a buffer previously allocated by [`codesculpt_alloc`].
///
/// # Safety
///
/// `ptr` must be null or a pointer returned by [`codesculpt_alloc`] with the same `len` that has not
/// already been deallocated.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_dealloc(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        // SAFETY: Caller guarantees `ptr` was allocated by `codesculpt_alloc(len)` and is not double-freed.
        unsafe {
            let _ = Vec::from_raw_parts(ptr, 0, len.max(1));
        }
    }
}

#[no_mangle]
pub extern "C" fn codesculpt_result_ptr() -> *const u8 {
    STATE.with(|st| st.borrow().result_buf.as_ptr())
}

#[no_mangle]
pub extern "C" fn codesculpt_result_len() -> u32 {
    STATE.with(|st| st.borrow().result_buf.len() as u32)
}

#[no_mangle]
pub extern "C" fn codesculpt_result_is_err() -> u32 {
    STATE.with(|st| st.borrow().result_is_err)
}

/// Return language spec (dialect: 0=pipe, 1=compact) or GBNF grammar (gbnf != 0).
#[no_mangle]
pub extern "C" fn codesculpt_spec(dialect: u32, gbnf: u32) -> u32 {
    let text = if gbnf != 0 {
        SPEC_PIPE_GBNF
    } else if dialect == 1 {
        SPEC_COMPACT
    } else {
        SPEC_PIPE
    };
    STATE.with(|st| st.borrow_mut().set_ok_str(text))
}

/// Return progressive on-demand domain spec for `topic` (`maker|deform|curves|uv|remesh|scene`).
///
/// # Safety
///
/// When `topic_len > 0`, `topic_ptr` must be valid for reads of `topic_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_spec_topic(topic_ptr: *const u8, topic_len: usize) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `topic_ptr`/`topic_len`.
    let topic = match unsafe { read_utf8(topic_ptr, topic_len) } {
        Ok(s) => s,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        match spec_topic(&topic) {
            Ok(text) => s.set_ok_str(text),
            Err(e) => s.set_err(e),
        }
    })
}

#[no_mangle]
pub extern "C" fn codesculpt_session_new() -> u32 {
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let id = s.next_id;
        s.next_id = s.next_id.wrapping_add(1).max(1);
        let mut scene = Scene::new();
        scene.allow_fs_import = false;
        s.sessions.insert(id, scene);
        id
    })
}

/// Set the model unit for a session (`m`, `cm`, `mm`, `um`, `in`, `ft`).
///
/// # Safety
///
/// When `unit_len > 0`, `unit_ptr` must be valid for reads of `unit_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_set_unit(
    id: u32,
    unit_ptr: *const u8,
    unit_len: usize,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `unit_ptr`/`unit_len`.
    let unit_str = match unsafe { read_utf8(unit_ptr, unit_len) } {
        Ok(s) => s,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    let unit = match codesculpt_core::Unit::parse(&unit_str) {
        Ok(u) => u,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        scene.set_unit(unit);
        s.set_ok_str(unit.symbol())
    })
}

#[no_mangle]
pub extern "C" fn codesculpt_session_free(id: u32) {
    STATE.with(|st| {
        st.borrow_mut().sessions.remove(&id);
    });
}

/// Attach an in-memory asset (`.glb`, `.gltf` and its buffers, `.3mf`, `.obj`, `.stl`, `.ply`, `.off`)
/// so `load("name")` works inside WASM.
///
/// # Safety
///
/// When non-zero, `name_ptr`/`name_len` and `data_ptr`/`data_len` must be valid for reads of
/// their respective byte lengths.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_insert_asset(
    id: u32,
    name_ptr: *const u8,
    name_len: usize,
    data_ptr: *const u8,
    data_len: usize,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `name_ptr`/`name_len`.
    let name = match unsafe { read_utf8(name_ptr, name_len) } {
        Ok(s) => s,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    // SAFETY: Caller upholds the `# Safety` contract for `data_ptr`/`data_len`.
    let bytes = match unsafe { read_bytes(data_ptr, data_len) } {
        Ok(b) => b,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        scene.insert_asset(name, bytes);
        s.set_ok_str("OK")
    })
}

/// Evaluate script in session; sets result buffer to JSON Observation (or error string).
/// dialect: 0 = pipe, 1 = compact.
///
/// # Safety
///
/// When `code_len > 0`, `code_ptr` must be valid for reads of `code_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_eval(
    id: u32,
    code_ptr: *const u8,
    code_len: usize,
    dialect: u32,
    strict: u32,
) -> u32 {
    // SAFETY: Same code slice contract, with no unit override.
    unsafe { codesculpt_session_eval_with_unit(id, code_ptr, code_len, dialect, strict, std::ptr::null(), 0) }
}

/// Evaluate with an optional transactional unit override.
///
/// # Safety
/// Each pointer must be readable for its corresponding nonzero length.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_eval_with_unit(
    id: u32,
    code_ptr: *const u8,
    code_len: usize,
    dialect: u32,
    strict: u32,
    unit_ptr: *const u8,
    unit_len: usize,
) -> u32 {
    let unit = if unit_ptr.is_null() {
        None
    } else {
        // SAFETY: The caller supplies a readable unit slice.
        match unsafe { read_utf8(unit_ptr, unit_len) }.and_then(|name| codesculpt_core::Unit::parse(&name)) {
            Ok(unit) => Some(unit),
            Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
        }
    };
    // SAFETY: Caller upholds the `# Safety` contract for `code_ptr`/`code_len`.
    let code = match unsafe { read_utf8(code_ptr, code_len) } {
        Ok(s) => s,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    let d = if dialect == 1 {
        Dialect::Compact
    } else {
        Dialect::Pipe
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        scene.strict_manifold = strict != 0;
        match eval_script_with_unit(scene, d, &code, unit) {
            Ok(obs) => {
                let payload = serde_json::to_string(&obs).unwrap_or_else(|e| {
                    json!({ "ok": false, "text": format!("ERR: {e}") }).to_string()
                });
                s.set_ok_str(payload)
            }
            Err(e) => s.set_err(e),
        }
    })
}

/// Inspect current scene state without mutating it.
#[no_mangle]
pub extern "C" fn codesculpt_session_inspect(id: u32) -> u32 {
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        let mut obs = scene.observe(0.0, None);
        if !obs.text.contains("\nsync: ") {
            if let Some(sync) = scene.sync_status(false) {
                obs.text.push('\n');
                obs.text.push_str(&sync);
            }
        }
        let payload = serde_json::to_string(&obs).unwrap_or_else(|e| {
            json!({ "ok": false, "text": format!("ERR: {e}") }).to_string()
        });
        s.set_ok_str(payload)
    })
}

/// Inspect a single named part's invariants, tags, and sync status without dumping the full scene.
///
/// # Safety
///
/// When `part_len > 0`, `part_ptr` must be valid for reads of `part_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_inspect_part(
    id: u32,
    part_ptr: *const u8,
    part_len: usize,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `part_ptr`/`part_len`.
    let part = match unsafe { read_utf8(part_ptr, part_len) } {
        Ok(s) => s,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        match scene.observe_part(&part) {
            Ok(text) => s.set_ok_str(text),
            Err(e) => s.set_err(e.to_string()),
        }
    })
}

/// Return JSON sync status (`rev`, `stale_render`, `stale_export`, `text`) for a session.
#[no_mangle]
pub extern "C" fn codesculpt_session_sync_status(id: u32) -> u32 {
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        let payload = json!({
            "rev": scene.revision(),
            "stale_render": scene.is_stale_since_render(),
            "stale_export": scene.is_stale_since_export(),
            "parts": scene.part_names().len(),
            "last_part": scene.last_part_name(),
            "text": scene.sync_status(false).unwrap_or_default(),
            "consumed_helpers": scene.consumed_helper_names(),
        })
        .to_string();
        s.set_ok_str(payload)
    })
}

/// Run deterministic Layer A craftsmanship lint + pairwise contact graph; returns JSON report with `text`.
#[no_mangle]
pub extern "C" fn codesculpt_session_lint(id: u32, include_raw_box: u32) -> u32 {
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        let opts = codesculpt_core::LintOptions {
            include_raw_box: include_raw_box != 0,
            ..Default::default()
        };
        let rep = scene.lint(opts);
        let payload = json!({
            "clean": rep.clean,
            "findings": rep.findings,
            "contacts": rep.contacts,
            "text": rep.full_text(),
            "critique": rep.critique_text(),
        })
        .to_string();
        s.set_ok_str(payload)
    })
}

/// Transactional control: action = checkpoint|rollback|undo|reset.
///
/// # Safety
///
/// When non-zero, `action_ptr`/`action_len` and `tag_ptr`/`tag_len` must be valid for reads of
/// their respective byte lengths.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_tx(
    id: u32,
    action_ptr: *const u8,
    action_len: usize,
    tag_ptr: *const u8,
    tag_len: usize,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `action_ptr`/`action_len`.
    let action = match unsafe { read_utf8(action_ptr, action_len) } {
        Ok(s) => s,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    // SAFETY: Caller upholds the `# Safety` contract for `tag_ptr`/`tag_len`.
    let tag_opt = match unsafe { read_utf8(tag_ptr, tag_len) } {
        Ok(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        let res: Result<String, String> = match action.as_str() {
            "checkpoint" => {
                let tag = tag_opt.as_deref().unwrap_or("default");
                scene.checkpoint(tag);
                Ok(format!(
                    "OK checkpoint '{tag}' saved (parts={}, rev=r{})",
                    scene.part_names().len(),
                    scene.revision()
                ))
            }
            "rollback" => {
                let rolled = match tag_opt.as_deref() {
                    Some(tag) => scene.rollback(tag).map(|()| tag.to_string()),
                    None => scene.rollback_latest(),
                };
                rolled
                    .map(|tag| format!("OK rolled back to '{tag}'\n{}", scene.observe(0.0, None).text))
                    .map_err(|e| e.to_string())
            }
            "undo" => scene
                .undo()
                .map(|_| format!("OK undo\n{}", scene.observe(0.0, None).text))
                .map_err(|e| e.to_string()),
            "reset" => {
                let terse = scene.terse;
                *scene = Scene::new();
                scene.allow_fs_import = false;
                scene.terse = terse;
                Ok("OK scene reset".into())
            }
            other => Err(format!(
                "unknown tx action '{other}' (valid: checkpoint, rollback, undo, reset)"
            )),
        };
        match res {
            Ok(msg) => s.set_ok_str(msg),
            Err(e) => s.set_err(e),
        }
    })
}

/// Export mesh bytes for format (`glb`, `obj`, `stl`, `3mf`, `step`, `stp`, `svg`, `pdf`, `png`, `html`,
/// `bambu.3mf`, `studio.png`, and `ply`, `off`, `amf`, `x3d`, `dae`, `usda`, `usdz`).
/// `part_len == 0` exports the default merged/latest part.
///
/// # Safety
///
/// When non-zero, `ext_ptr`/`ext_len` and `part_ptr`/`part_len` must be valid for reads of
/// their respective byte lengths.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_export(
    id: u32,
    ext_ptr: *const u8,
    ext_len: usize,
    part_ptr: *const u8,
    part_len: usize,
    size: u32,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `ext_ptr`/`ext_len`.
    let ext = match unsafe { read_utf8(ext_ptr, ext_len) } {
        Ok(s) => s.trim_start_matches('.').to_lowercase(),
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    // SAFETY: Caller upholds the `# Safety` contract for `part_ptr`/`part_len`.
    let part_opt = match unsafe { read_utf8(part_ptr, part_len) } {
        Ok(s) if !s.is_empty() => Some(s),
        Ok(_) => None,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        if let Some(fmt) = compound_format(&ext) {
            // `size` is the studio image width here (0 = default 900).
            return match export_compound(scene, fmt, false, part_opt.as_deref(), size, "", 0) {
                Ok(bytes) => s.set_ok_bytes(bytes),
                Err(e) => s.set_err(e),
            };
        }
        if ext == "glb" {
            return match scene.export_part_glb_bytes(part_opt.as_deref()) {
                Ok(bytes) => {
                    scene.mark_exported();
                    s.set_ok_bytes(bytes)
                }
                Err(e) => s.set_err(e.to_string()),
            };
        }
        if matches!(ext.as_str(), "html" | "htm") && (scene.stage.camera.is_some() || !scene.stage.lights.is_empty()) {
            // the viewer opens at the script's camera(), its glTF carries the lights
            return match scene.export_part_html_bytes(part_opt.as_deref()) {
                Ok(bytes) => {
                    scene.mark_exported();
                    s.set_ok_bytes(bytes)
                }
                Err(e) => s.set_err(e.to_string()),
            };
        }
        if ext == "pdf" {
            // the A4 blueprint, titled like the native `--draw part.pdf`
            return match scene.blueprint_pdf_bytes(part_opt.as_deref()) {
                Ok(bytes) => {
                    scene.mark_exported();
                    s.set_ok_bytes(bytes)
                }
                Err(e) => s.set_err(e.to_string()),
            };
        }
        let mesh = match scene.merged_mesh(part_opt.as_deref()) {
            Ok(m) => m,
            Err(e) => return s.set_err(e.to_string()),
        };
        let is_png = ext == "png";
        let bytes_res = match ext.as_str() {
            "png" => {
                // the quad sheet, or the script's camera() view
                let sz = if size == 0 { 512 } else { size as usize };
                scene.render_preview_view_bytes(part_opt.as_deref(), sz, "auto").map_err(|e| e.to_string())
            }
            "svg" => {
                let title = part_opt.as_deref().unwrap_or("CODESCULPT PART");
                codesculpt_core::render::render_blueprint_svg_string_with_unit(&mesh, title, scene.unit)
                    .map(|svg| svg.into_bytes())
            }
            other => scene.export_mesh_bytes(&mesh, other),
        };
        match bytes_res {
            Ok(bytes) => {
                if is_png {
                    scene.mark_rendered();
                } else {
                    scene.mark_exported();
                }
                s.set_ok_bytes(bytes)
            }
            Err(e) => s.set_err(e),
        }
    })
}

/// Export all named scene parts as a multi-node binary glTF 2.0 (`.glb`) scene graph.
#[no_mangle]
pub extern "C" fn codesculpt_session_export_scene(id: u32) -> u32 {
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        match scene.export_scene_glb_bytes(true) {
            Ok(bytes) => {
                scene.mark_exported();
                s.set_ok_bytes(bytes)
            }
            Err(e) => s.set_err(e.to_string()),
        }
    })
}

/// Export all named scene parts in the requested format (`glb`, `obj`, `stl`, `3mf`, `step`, `stp`, `png`,
/// `svg`, `pdf`, `html`, `bambu.3mf`, `studio.png`, and `ply`, `off`, `amf`, `x3d`, `dae`, `usda`, `usdz`).
///
/// # Safety
///
/// When `ext_len > 0`, `ext_ptr` must be valid for reads of `ext_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_export_scene_format(
    id: u32,
    ext_ptr: *const u8,
    ext_len: usize,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `ext_ptr`/`ext_len`.
    let ext = match unsafe { read_utf8(ext_ptr, ext_len) } {
        Ok(s) => s.trim().trim_start_matches('.').to_lowercase(),
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        if let Some(fmt) = compound_format(&ext) {
            return match export_compound(scene, fmt, true, None, 0, "", 0) {
                Ok(bytes) => s.set_ok_bytes(bytes),
                Err(e) => s.set_err(e),
            };
        }
        let is_png = ext == "png";
        match scene.export_scene_bytes(&ext) {
            Ok(bytes) => {
                if is_png {
                    scene.mark_rendered();
                } else {
                    scene.mark_exported();
                }
                s.set_ok_bytes(bytes)
            }
            Err(e) => s.set_err(e.to_string()),
        }
    })
}

/// Render a named view (`quad|front|back|right|left|top|iso|camera`; empty = the script's camera() or quad) of a part directly to PNG bytes.
///
/// # Safety
///
/// When non-zero, `part_ptr`/`part_len` and `view_ptr`/`view_len` must be valid for reads of
/// their respective byte lengths.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_export_png_view(
    id: u32,
    part_ptr: *const u8,
    part_len: usize,
    view_ptr: *const u8,
    view_len: usize,
    size: u32,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `part_ptr`/`part_len`.
    let part_opt = match unsafe { read_utf8(part_ptr, part_len) } {
        Ok(s) if !s.is_empty() => Some(s),
        Ok(_) => None,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    // SAFETY: Caller upholds the `# Safety` contract for `view_ptr`/`view_len`.
    let view = match unsafe { read_utf8(view_ptr, view_len) } {
        Ok(s) if !s.trim().is_empty() => s.trim().to_string(),
        Ok(_) => "auto".to_string(),
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        let sz = if size == 0 { 512 } else { size as usize };
        match scene.render_preview_view_bytes(part_opt.as_deref(), sz, &view) {
            Ok(bytes) => s.set_ok_bytes(bytes),
            Err(e) => s.set_err(e.to_string()),
        }
    })
}

/// Render a 2x2 studio quad preview PNG of all named scene parts combined.
#[no_mangle]
pub extern "C" fn codesculpt_session_export_scene_png(id: u32, size: u32) -> u32 {
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        let sz = if size == 0 { 512 } else { size as usize };
        match scene.render_preview_scene_bytes(sz) {
            Ok(bytes) => {
                scene.mark_rendered();
                s.set_ok_bytes(bytes)
            }
            Err(e) => s.set_err(e.to_string()),
        }
    })
}

/// Render a named view (`quad|front|back|right|left|top|iso|camera`; empty = the script's camera() or quad) PNG for either a single part or the full scene.
///
/// # Safety
///
/// When non-zero, `part_ptr`/`part_len` and `view_ptr`/`view_len` must be valid for reads of
/// their respective byte lengths.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_export_view_png(
    id: u32,
    part_ptr: *const u8,
    part_len: usize,
    size: u32,
    view_ptr: *const u8,
    view_len: usize,
    is_scene: u32,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `part_ptr`/`part_len`.
    let part_opt = match unsafe { read_utf8(part_ptr, part_len) } {
        Ok(s) if !s.is_empty() => Some(s),
        Ok(_) => None,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    // SAFETY: Caller upholds the `# Safety` contract for `view_ptr`/`view_len`.
    let view = match unsafe { read_utf8(view_ptr, view_len) } {
        Ok(s) if !s.trim().is_empty() => s.trim().to_string(),
        Ok(_) => "auto".to_string(),
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        let sz = if size == 0 { 512 } else { size as usize };
        let res = if is_scene != 0 {
            scene.render_preview_scene_view_bytes(sz, &view)
        } else {
            scene.render_preview_view_bytes(part_opt.as_deref(), sz, &view)
        };
        match res {
            Ok(bytes) => {
                scene.mark_rendered();
                s.set_ok_bytes(bytes)
            }
            Err(e) => s.set_err(e.to_string()),
        }
    })
}

/// Render a named view (`quad|front|back|right|left|top|iso|camera`; empty = the script's camera() or quad) of all named scene parts combined.
///
/// # Safety
///
/// When `view_len > 0`, `view_ptr` must be valid for reads of `view_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_export_scene_png_view(
    id: u32,
    view_ptr: *const u8,
    view_len: usize,
    size: u32,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `view_ptr`/`view_len`.
    let view = match unsafe { read_utf8(view_ptr, view_len) } {
        Ok(s) if !s.trim().is_empty() => s.trim().to_string(),
        Ok(_) => "auto".to_string(),
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        let sz = if size == 0 { 512 } else { size as usize };
        match scene.render_preview_scene_view_bytes(sz, &view) {
            Ok(bytes) => s.set_ok_bytes(bytes),
            Err(e) => s.set_err(e.to_string()),
        }
    })
}

/// Path-traced studio render (`*.studio.png`) of one part or the whole scene (`is_scene != 0`).
/// `size` = image width (height 7/9 of it; 0 = 900), `view` = `iso|front|back|left|right|top`
/// (empty = iso), `spp` = samples per pixel (0 = 64). Runs on one core under WASM.
///
/// # Safety
///
/// When non-zero, `part_ptr`/`part_len` and `view_ptr`/`view_len` must be valid for reads of
/// their respective byte lengths.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_export_studio_png(
    id: u32,
    part_ptr: *const u8,
    part_len: usize,
    is_scene: u32,
    size: u32,
    view_ptr: *const u8,
    view_len: usize,
    spp: u32,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `part_ptr`/`part_len`.
    let part_opt = match unsafe { read_utf8(part_ptr, part_len) } {
        Ok(s) if !s.is_empty() => Some(s),
        Ok(_) => None,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    // SAFETY: Caller upholds the `# Safety` contract for `view_ptr`/`view_len`.
    let view = match unsafe { read_utf8(view_ptr, view_len) } {
        Ok(s) => s,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        match export_compound(scene, "studio.png", is_scene != 0, part_opt.as_deref(), size, &view, spp) {
            Ok(bytes) => s.set_ok_bytes(bytes),
            Err(e) => s.set_err(e),
        }
    })
}

/// Evaluate `code` on `scene` and draw it as an animation (`fmt` = `gif`, `y4m`, `studio.gif`,
/// `studio.y4m`). Empty `code` turns the scene as it is (a turntable). Frames run on one core.
#[expect(clippy::too_many_arguments, reason = "mirrors the C ABI export")]
fn animate_session(
    scene: &mut Scene,
    code: &str,
    fmt: &str,
    all: bool,
    size: u32,
    view: &str,
    spp: u32,
    cli: codesculpt_core::anim::Request,
) -> Result<Vec<u8>, String> {
    use codesculpt_core::anim::{self, Plan};
    let path = format!("clip.{}", fmt.trim().trim_start_matches('.').to_lowercase());
    let (format, renderer) = anim::output_kind(std::path::Path::new(&path), true)
        .filter(|(f, _)| *f != anim::Format::PngSequence)
        .ok_or_else(|| format!("animation format '{fmt}' is not gif, y4m, studio.gif or studio.y4m"))?;
    let base = scene.clone();
    let mut text = String::new();
    let mut warnings = Vec::new();
    let (script, plan) = if code.trim().is_empty() {
        let plan = Plan::resolve(&anim::Request { turntable: true, ..cli }, None)?;
        (None, plan)
    } else {
        let used = anim::Clock { frames: cli.frames.unwrap_or(1), fps: cli.fps.unwrap_or(anim::DEFAULT_FPS), frame: 0 };
        let script = codesculpt_lang::anim::Script { src: code, dialect: Dialect::Pipe, unit: None };
        let run = |clock: anim::Clock, scene: &mut Scene| {
            scene.anim.clock = clock;
            let res = codesculpt_lang::eval_script(scene, Dialect::Pipe, code);
            // later evals of the session are stills again
            scene.anim.clock = anim::Clock::default();
            res
        };
        let mut obs = run(used, scene)?;
        let plan = Plan::resolve(&cli, scene.anim.request.as_ref())?;
        if codesculpt_lang::anim::frame0_needs_rerun(&script, used, &plan) {
            *scene = base.clone();
            obs = run(plan.clock(0), scene)?;
        }
        text.push_str(&obs.text);
        text.push('\n');
        warnings = obs.warnings;
        (Some(script), plan)
    };
    let view = codesculpt_lang::anim::anim_view(Some(view).filter(|v| !v.trim().is_empty()));
    let studio = (renderer == anim::Renderer::Studio).then(|| {
        let width = (size > 0).then_some(size as usize);
        let spp = (spp > 0).then_some(spp as usize);
        codesculpt_lang::anim::studio_frame_opts(&codesculpt_core::studio::StudioOpts::default(), width, if view == "quad" { "iso" } else { &view }, spp)
    });
    let extra = studio.as_ref().map(|so| format!("studio {} spp", so.spp)).unwrap_or_default();
    let opts = codesculpt_lang::anim::FrameOpts {
        all,
        raster: renderer == anim::Renderer::Raster,
        view,
        size: if size > 0 { size as usize } else { anim::DEFAULT_SIZE },
        mode: codesculpt_core::render::RenderMode::Default,
        camera: None,
        studio,
        max_bytes: 0,
        max_faces: 0,
    };
    let frames = codesculpt_lang::anim::render_clip(&base, scene, script, &plan, &opts, &warnings, &|_| {})?;
    let drawn = if renderer == anim::Renderer::Studio { &frames.studio } else { &frames.raster };
    let bytes = anim::encode(format, drawn, plan.fps, renderer == anim::Renderer::Studio)?;
    scene.mark_rendered();
    let written = [anim::Written { label: path, bytes: bytes.len() as u64 }];
    text.push_str(&anim::anim_line(&plan, &extra, &written, None));
    for w in frames.warnings.iter().take(3) {
        text.push_str(&format!("\nWARN: later frames: {w}"));
    }
    for n in &frames.notes {
        text.push_str(&format!("\nNOTE: {n}"));
    }
    let mut out = Vec::with_capacity(4 + text.len() + bytes.len());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(&bytes);
    Ok(out)
}

/// Animation (`fmt` = `gif`, `y4m`, `studio.gif`, `studio.y4m`) of `code` run once per frame
/// (`animate(...)` in the code; `frames`/`fps_milli`/`turntable` override it when non-zero). Empty
/// code turns the current scene. Result: u32 LE text length, the text (frame 0 summary and one
/// `ANIM:` line), then the file bytes. One core under WASM: keep size, frames and spp modest.
///
/// # Safety
///
/// Each non-null pointer must be valid for reads of its length.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_animate(
    id: u32,
    code_ptr: *const u8,
    code_len: usize,
    fmt_ptr: *const u8,
    fmt_len: usize,
    is_scene: u32,
    size: u32,
    view_ptr: *const u8,
    view_len: usize,
    spp: u32,
    frames: u32,
    fps_milli: u32,
    turntable: u32,
    strict: u32,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for each pointer/length pair.
    let read = |p: *const u8, l: usize| unsafe { read_utf8(p, l) };
    let (code, fmt, view) = match (read(code_ptr, code_len), read(fmt_ptr, fmt_len), read(view_ptr, view_len)) {
        (Ok(c), Ok(f), Ok(v)) => (c, f, v),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    let cli = codesculpt_core::anim::Request {
        frames: (frames > 0).then_some(frames),
        fps: (fps_milli > 0).then_some(f64::from(fps_milli) / 1000.0),
        seconds: None,
        turntable: turntable != 0,
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        scene.strict_manifold = strict != 0;
        match animate_session(scene, &code, &fmt, is_scene != 0, size, &view, spp, cli) {
            Ok(bytes) => s.set_ok_bytes(bytes),
            Err(e) => s.set_err(e),
        }
    })
}

/// Token-lean observations (`on != 0`): healthy parts print one short line, like CLI `--terse`.
#[no_mangle]
pub extern "C" fn codesculpt_session_set_terse(id: u32, on: u32) -> u32 {
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        scene.terse = on != 0;
        s.set_ok_str("OK")
    })
}

/// Set the session's customizer overrides from a JSON object (`{"width": 80, "name": "BEN"}`);
/// they replace earlier ones and apply to every following eval (`{}` clears them).
///
/// # Safety
///
/// When `json_len > 0`, `json_ptr` must be valid for reads of `json_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_set_params(id: u32, json_ptr: *const u8, json_len: usize) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `json_ptr`/`json_len`.
    let text = match unsafe { read_utf8(json_ptr, json_len) } {
        Ok(s) => s,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    let parsed = if text.trim().is_empty() {
        Ok(Default::default())
    } else {
        serde_json::from_str::<serde_json::Value>(&text)
            .map_err(|e| format!("params: invalid JSON: {e}"))
            .and_then(|v| codesculpt_core::params::overrides_from_json(&v))
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let overrides = match parsed {
            Ok(o) => o,
            Err(e) => return s.set_err(e),
        };
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        scene.params.overrides = overrides;
        s.set_ok_str("OK")
    })
}

/// A customizer page (`.html`) for the session's last eval, which must have declared `param()`s.
/// `opts_json`: `{"script": "...", "scene": true, "unit": "mm", "file": "tag"}` (script required:
/// the code of that eval). `engine` is the `codesculpt.wasm` the page carries (this module cannot
/// read its own bytes).
///
/// # Safety
///
/// When non-zero, `opts_ptr`/`opts_len` and `engine_ptr`/`engine_len` must be valid for reads of
/// their respective byte lengths.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_export_customizer(
    id: u32,
    opts_ptr: *const u8,
    opts_len: usize,
    engine_ptr: *const u8,
    engine_len: usize,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `opts_ptr`/`opts_len`.
    let opts = match unsafe { read_utf8(opts_ptr, opts_len) }
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).map_err(|e| format!("options: invalid JSON: {e}")))
    {
        Ok(v) => v,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    // SAFETY: Caller upholds the `# Safety` contract for `engine_ptr`/`engine_len`.
    let engine = match unsafe { read_bytes(engine_ptr, engine_len) } {
        Ok(b) => b,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        let res = customizer_bytes(scene, &opts, &engine);
        match res {
            Ok(bytes) => s.set_ok_bytes(bytes),
            Err(e) => s.set_err(e),
        }
    })
}

fn customizer_bytes(scene: &Scene, opts: &serde_json::Value, engine: &[u8]) -> Result<Vec<u8>, String> {
    let script = opts.get("script").and_then(|v| v.as_str()).ok_or("options: 'script' (the evaluated code) is required")?;
    if scene.params.declared.is_empty() {
        return Err("the last eval declared no param(): export .html for a plain viewer".into());
    }
    if !engine.starts_with(b"\0asm") {
        return Err("engine: expected the codesculpt.wasm bytes".into());
    }
    let unit = match opts.get("unit").and_then(|v| v.as_str()) {
        Some(u) => Some(codesculpt_core::Unit::parse(u)?),
        None => None,
    };
    let c = codesculpt_core::viewer::Customizer {
        script,
        params: &scene.params.declared,
        unit,
        scene: opts.get("scene").and_then(|v| v.as_bool()).unwrap_or(true),
        engine,
        file_stem: opts.get("file").and_then(|v| v.as_str()).unwrap_or("model"),
    };
    scene.customizer_html_bytes(c.scene, &c).map_err(|e| e.to_string())
}

/// Record that the current scene revision has been visually rendered (e.g. after writing a PNG to disk).
#[no_mangle]
pub extern "C" fn codesculpt_session_mark_rendered(id: u32) -> u32 {
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        scene.mark_rendered();
        s.set_ok_str("OK")
    })
}

/// Render a 1200x900 dimensioned engineering SVG blueprint of all named scene parts combined.
#[no_mangle]
pub extern "C" fn codesculpt_session_export_scene_svg(id: u32) -> u32 {
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        match scene.export_blueprint_svg_scene_string() {
            Ok(svg) => {
                scene.mark_exported();
                s.set_ok_str(svg)
            }
            Err(e) => s.set_err(e.to_string()),
        }
    })
}

/// Return JSON invariants for the current (or named) part — useful for MCP `export` summaries.
///
/// # Safety
///
/// When `part_len > 0`, `part_ptr` must be valid for reads of `part_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_invariants(
    id: u32,
    part_ptr: *const u8,
    part_len: usize,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `part_ptr`/`part_len`.
    let part_opt = match unsafe { read_utf8(part_ptr, part_len) } {
        Ok(s) if !s.is_empty() => Some(s),
        Ok(_) => None,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        let mesh = match scene.merged_mesh(part_opt.as_deref()) {
            Ok(m) => m,
            Err(e) => return s.set_err(e.to_string()),
        };
        let inv = MeshInvariants::compute(&mesh);
        let payload = serde_json::to_string(&inv)
            .unwrap_or_else(|e| json!({ "error": e.to_string() }).to_string());
        s.set_ok_str(payload)
    })
}

/// Compile (lazily cached) geometric features for the current or named part.
///
/// # Safety
///
/// When `part_len > 0`, `part_ptr` must be valid for reads of `part_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_features(
    id: u32,
    part_ptr: *const u8,
    part_len: usize,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `part_ptr`/`part_len`.
    let part_opt = match unsafe { read_utf8(part_ptr, part_len) } {
        Ok(s) if !s.is_empty() => Some(s),
        Ok(_) => None,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        // a part or an instance node named by lint (`s_0`, #809)
        match scene.features_owned(part_opt.as_deref()) {
            Ok((name, feats)) => {
                let text = feats.summary(&name, scene.unit);
                let payload = json!({
                    "part": name,
                    "unit": scene.unit.symbol(),
                    "text": text,
                    "features": feats,
                })
                .to_string();
                s.set_ok_str(payload)
            }
            Err(e) => s.set_err(e.to_string()),
        }
    })
}

/// The `--json` report of native `codesculpt inspect` for the mesh file attached as `key`
/// (crates/codesculpt-cli/src/main.rs; keep the two in step): the file read in the scene's
/// unit as one mesh, a multi-node GLB welded node by node with one line per node, a 3MF with
/// every plate laid out. `elapsed_ms` is 0 and the text starts `OK [0.00ms]`: wasm32 has no
/// clock, so the caller times the call.
fn inspect_asset(scene: &Scene, key: &str, yup: Option<bool>, full: bool) -> Result<serde_json::Value, String> {
    let unit = scene.unit;
    let path = std::path::Path::new(key);
    let has_ext = |e: &str| path.extension().is_some_and(|x| x.eq_ignore_ascii_case(e));
    let mut plates: Option<(usize, String)> = None;
    let (mesh, parts) = if has_ext("3mf") {
        let r = scene.load_3mf(key, None)?;
        if r.plates > 1 {
            let file = path.file_name().and_then(|n| n.to_str()).unwrap_or(key);
            plates = Some((r.plates, codesculpt_core::import_3mf::plates_note(file, r.plates, r.plate_step, unit)));
        }
        let mut it = r.parts.into_iter().map(|(_, m)| m);
        let mut mesh = it.next().ok_or("3MF has no mesh objects")?;
        for m in it {
            mesh.append_mesh(&m);
        }
        (mesh, Vec::new())
    } else {
        match (has_ext("glb") || has_ext("gltf")).then(|| scene.load_glb_parts(key, yup)) {
            Some(Ok(parts)) if parts.len() > 1 => {
                let mut mesh = parts[0].1.clone();
                for (_, part) in &parts[1..] {
                    mesh.append_mesh(part);
                }
                (mesh, parts)
            }
            _ => (scene.load_asset_mesh_with_opts(key, yup)?, Vec::new()),
        }
    };
    let inv = MeshInvariants::compute(&mesh);
    let part_invs: Vec<(String, MeshInvariants)> =
        parts.iter().map(|(n, m)| (n.clone(), MeshInvariants::compute(m))).collect();
    let limit = (!full).then_some(codesculpt_core::features::FEATURE_FACE_LIMIT);
    let feats = codesculpt_core::features::extract_features_bounded(&mesh, limit);
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("mesh");
    let part_lines: String = part_invs
        .iter()
        .filter_map(|(n, i)| Some(format!("\n  {}", i.summary_line(n).lines().next()?)))
        .collect();
    let plate_line = plates.as_ref().map(|(_, n)| format!("\nNOTE: {n}")).unwrap_or_default();
    let text = format!(
        "OK [0.00ms]\n{}{part_lines}\n{}{plate_line}",
        inv.summary_line(name),
        feats.summary(name, unit)
    );
    let mut report = json!({
        "ok": true,
        "elapsed_ms": 0.0,
        "part": name,
        "unit": unit.symbol(),
        "invariants": inv,
        "features": feats,
        "text": text,
    });
    if let Some((n, _)) = &plates {
        report["plates"] = json!(n);
    }
    if !part_invs.is_empty() {
        report["parts"] = part_invs
            .iter()
            .map(|(n, i)| json!({ "name": n, "invariants": i }))
            .collect();
    }
    Ok(report)
}

/// Inspect a mesh file (`.glb`, `.gltf`, `.3mf`, `.obj`, `.stl`, `.ply`, `.off`) attached with
/// [`codesculpt_session_insert_asset`], like native `codesculpt inspect --json`; see
/// [`inspect_asset`]. `key` is the asset name: its extension picks the format and its stem
/// names the part. `yup`: 0 = as the file says, 1 = `--yup`, 2 = `--no-yup`. `full != 0`
/// searches planes and cylinders on meshes of any size (`--full`).
///
/// # Safety
///
/// When `key_len > 0`, `key_ptr` must be valid for reads of `key_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_inspect_asset(
    id: u32,
    key_ptr: *const u8,
    key_len: usize,
    yup: u32,
    full: u32,
) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `key_ptr`/`key_len`.
    let key = match unsafe { read_utf8(key_ptr, key_len) } {
        Ok(s) => s,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    let yup = match yup {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        match inspect_asset(scene, &key, yup, full != 0) {
            Ok(report) => s.set_ok_str(report.to_string()),
            Err(e) => s.set_err(e),
        }
    })
}

/// Parse the JSON options of [`codesculpt_session_convert_load`] and load the input into the
/// empty `scene` (see `Scene::load_for_convert`).
fn convert_load(scene: &mut Scene, args: &str) -> Result<serde_json::Value, String> {
    let a: serde_json::Value = serde_json::from_str(args).map_err(|e| format!("convert options: {e}"))?;
    let obj = a.as_object().ok_or("convert options: expected a JSON object")?;
    if let Some(k) = obj.keys().find(|k| !["key", "input", "output", "from", "to", "scene", "yup"].contains(&k.as_str())) {
        return Err(format!("convert options: unknown key '{k}'"));
    }
    let text = |k: &str| -> Result<Option<&str>, String> {
        match obj.get(k) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(v) => v.as_str().map(Some).ok_or_else(|| format!("convert options: '{k}' must be a string")),
        }
    };
    let flag = |k: &str| -> Result<Option<bool>, String> {
        match obj.get(k) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(v) => v.as_bool().map(Some).ok_or_else(|| format!("convert options: '{k}' must be true or false")),
        }
    };
    let key = text("key")?.ok_or("convert options: 'key' (the attached input) is required")?;
    let output = text("output")?.ok_or("convert options: 'output' (the output file name) is required")?;
    let from = codesculpt_core::Unit::parse(text("from")?.unwrap_or("mm"))?;
    let to = match text("to")? {
        Some(t) => codesculpt_core::Unit::parse(t)?,
        None => from,
    };
    let opts = codesculpt_core::convert::ConvertOpts { from, to, scene: flag("scene")?.unwrap_or(false), yup: flag("yup")? };
    let input = text("input")?.unwrap_or(key);
    let report = scene.load_for_convert(key, input, output, &opts)?;
    let mut v = serde_json::to_value(&report).map_err(|e| e.to_string())?;
    v["format"] = json!(codesculpt_core::convert::output_format(output)?);
    Ok(v)
}

/// `codesculpt convert`, step 1: read the attached asset into this new, empty session. `args` is
/// JSON `{"key", "output", "input"?, "from"?: "mm", "to"?: from, "scene"?: false, "yup"?: bool}`.
/// The result is the JSON report (`text`, `unit`, `parts`, `notes`, `format`).
///
/// # Safety
///
/// When `args_len > 0`, `args_ptr` must be valid for reads of `args_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_convert_load(id: u32, args_ptr: *const u8, args_len: usize) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `args_ptr`/`args_len`.
    let args = match unsafe { read_utf8(args_ptr, args_len) } {
        Ok(s) => s,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(scene) = s.sessions.get_mut(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        match convert_load(scene, &args) {
            Ok(report) => s.set_ok_str(report.to_string()),
            Err(e) => s.set_err(e),
        }
    })
}

/// `codesculpt convert`, step 2: the output bytes in `format` (the report's `format`): every
/// part when `scene != 0`, else the merged part.
///
/// # Safety
///
/// When `fmt_len > 0`, `fmt_ptr` must be valid for reads of `fmt_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn codesculpt_session_convert_bytes(id: u32, fmt_ptr: *const u8, fmt_len: usize, scene: u32) -> u32 {
    // SAFETY: Caller upholds the `# Safety` contract for `fmt_ptr`/`fmt_len`.
    let fmt = match unsafe { read_utf8(fmt_ptr, fmt_len) } {
        Ok(s) => s,
        Err(e) => return STATE.with(|st| st.borrow_mut().set_err(e)),
    };
    STATE.with(|st| {
        let mut s = st.borrow_mut();
        let Some(sc) = s.sessions.get(&id) else {
            return s.set_err(format!("invalid session id {id}"));
        };
        match sc.convert_bytes(&fmt, scene != 0) {
            Ok(bytes) => s.set_ok_bytes(bytes),
            Err(e) => s.set_err(e),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_utf8_rejects_null_pointer_with_nonzero_len() {
        // SAFETY: Passing a null pointer is explicitly handled by `read_utf8`'s null check.
        let err = unsafe { read_utf8(std::ptr::null(), 4) }.unwrap_err();
        assert!(err.contains("null pointer"), "{err}");
    }

    #[test]
    fn compound_formats_are_recognised() {
        assert_eq!(compound_format("bambu.3mf"), Some("bambu.3mf"));
        assert_eq!(compound_format(".Studio.PNG"), Some("studio.png"));
        assert_eq!(compound_format("plate.bambu.3mf"), Some("bambu.3mf"));
        assert_eq!(compound_format("3mf"), None);
        assert_eq!(compound_format("png"), None);
        let o = studio_opts(120, "quad", 4);
        assert_eq!((o.width, o.height, o.spp, o.view.as_str()), (120, 93, 4, "iso"));
    }

    /// Two separate unit cubes as an ASCII STL.
    fn two_cubes_stl() -> Vec<u8> {
        let mut s = String::from("solid two\n");
        for x0 in [0.0, 3.0] {
            let v = |x: f64, y: f64, z: f64| format!("vertex {} {y} {z}\n", x0 + x);
            // two triangles per face, outward winding
            let quads = [
                [(0., 0., 0.), (0., 1., 0.), (1., 1., 0.), (1., 0., 0.)],
                [(0., 0., 1.), (1., 0., 1.), (1., 1., 1.), (0., 1., 1.)],
                [(0., 0., 0.), (1., 0., 0.), (1., 0., 1.), (0., 0., 1.)],
                [(0., 1., 0.), (0., 1., 1.), (1., 1., 1.), (1., 1., 0.)],
                [(0., 0., 0.), (0., 0., 1.), (0., 1., 1.), (0., 1., 0.)],
                [(1., 0., 0.), (1., 1., 0.), (1., 1., 1.), (1., 0., 1.)],
            ];
            for q in quads {
                for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                    s.push_str("facet normal 0 0 0\nouter loop\n");
                    for (x, y, z) in t {
                        s.push_str(&v(x, y, z));
                    }
                    s.push_str("endloop\nendfacet\n");
                }
            }
        }
        s.push_str("endsolid two\n");
        s.into_bytes()
    }

    #[test]
    fn inspect_asset_reports_like_native_inspect() {
        let mut scene = Scene::new();
        scene.allow_fs_import = false;
        scene.unit = codesculpt_core::Unit::Millimeter;
        scene.insert_asset("two.stl", two_cubes_stl());
        let r = inspect_asset(&scene, "two.stl", None, false).unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["part"], "two");
        assert_eq!(r["unit"], "mm");
        assert_eq!(r["invariants"]["watertight"], true);
        assert!((r["invariants"]["volume"].as_f64().unwrap() - 2.0).abs() < 1e-9, "{r}");
        let text = r["text"].as_str().unwrap();
        assert!(text.starts_with("OK [0.00ms]\n"), "{text}");
        assert!(r.get("plates").is_none() && r.get("parts").is_none(), "{r}");
        // an asset that was never attached is an error, not a file read
        let err = inspect_asset(&scene, "missing.stl", None, false).unwrap_err();
        assert!(err.contains("sandboxed"), "{err}");
    }

    #[test]
    fn convert_matches_native_steps() {
        let mut scene = Scene::new();
        scene.allow_fs_import = false;
        scene.insert_asset("two.stl", two_cubes_stl());
        let r = convert_load(&mut scene, r#"{"key":"two.stl","output":"two.ply","from":"in","to":"mm"}"#).unwrap();
        assert_eq!((r["format"].as_str(), r["unit"].as_str()), (Some("ply"), Some("mm")), "{r}");
        assert!(r["text"].as_str().unwrap().starts_with("OK convert 'two.stl' -> 'two.ply' (in -> mm, 1 part)"), "{r}");
        let bytes = scene.convert_bytes("ply", false).unwrap();
        let back = codesculpt_core::formats::ply::read_ply(&bytes).unwrap();
        let vol = MeshInvariants::compute(&back).volume;
        assert!((vol - 2.0 * 25.4f64.powi(3)).abs() < 1e-3, "{vol}");
        // a second load into the same session, unknown keys and bad units are errors
        assert!(convert_load(&mut scene, r#"{"key":"two.stl","output":"b.off"}"#).unwrap_err().contains("new session"));
        let mut fresh = Scene::new();
        fresh.allow_fs_import = false;
        fresh.insert_asset("two.stl", two_cubes_stl());
        assert!(convert_load(&mut fresh, r#"{"key":"two.stl","output":"b.off","force":true}"#).unwrap_err().contains("unknown key 'force'"));
        assert!(convert_load(&mut fresh, r#"{"key":"two.stl","output":"b.off","from":"yd"}"#).is_err());
        assert!(convert_load(&mut fresh, r#"{"key":"two.stl","output":"b.png"}"#).unwrap_err().contains("codesculpt render"));
    }

    #[test]
    fn read_utf8_and_bytes_accept_zero_len() {
        // SAFETY: Zero length never dereferences the pointer.
        assert_eq!(unsafe { read_utf8(std::ptr::null(), 0) }.unwrap(), "");
        // SAFETY: Zero length never dereferences the pointer.
        assert!(unsafe { read_bytes(std::ptr::null(), 0) }.unwrap().is_empty());
    }
}
