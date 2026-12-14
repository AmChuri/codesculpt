//! Optional bridge to a local Blender: finding the executable, running it headless, and
//! reading `.blend` scenes through the embedded `blender_dump.py` (native targets only).
//!
//! Native `.blend` parsing is out of scope: Blender itself evaluates the scene (modifiers,
//! curves, text, instances) and writes a JSON description plus one raw mesh per object.
//! The `.blend` file is always copied into a scratch folder first and Blender runs with
//! `--factory-startup --disable-autoexec` there, so nothing is ever written next to the
//! user's file.

use crate::math::Vec3;
use crate::mesh::{Material, PolyMesh};
use crate::units::Unit;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// The Python script Blender runs to describe a scene (see the file header for the format).
pub const DUMP_PY: &str = include_str!("blender_dump.py");

/// Hint appended to every "Blender not found" error.
pub const INSTALL_HINT: &str = "install Blender (https://www.blender.org/download/, macOS: `brew install --cask blender`) \
or set BLENDER_BIN=/path/to/blender";

/// A scene as described by `blender_dump.py`.
#[derive(Debug, Clone, Deserialize)]
pub struct BlendScene {
    #[serde(default)]
    pub format: u32,
    #[serde(default)]
    pub blender: String,
    #[serde(default)]
    pub file: String,
    pub unit: BlendUnit,
    #[serde(default)]
    pub objects: Vec<BlendObject>,
    /// Non-geometry objects left out, by Blender type (`LIGHT`, `CAMERA`, `EMPTY`...).
    #[serde(default)]
    pub skipped: BTreeMap<String, usize>,
}

/// `scene.unit_settings`.
#[derive(Debug, Clone, Deserialize)]
pub struct BlendUnit {
    #[serde(default)]
    pub system: String,
    #[serde(default = "one")]
    pub scale_length: f64,
    #[serde(default)]
    pub length_unit: String,
}

fn one() -> f64 {
    1.0
}

fn yes() -> bool {
    true
}

/// One geometry object (or one instance made by a collection instance / geometry nodes).
#[derive(Debug, Clone, Deserialize)]
pub struct BlendObject {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub visible: bool,
    #[serde(default)]
    pub hide_render: bool,
    #[serde(default)]
    pub display_type: String,
    #[serde(default)]
    pub instance: bool,
    /// Collection path below the scene collection (empty = scene collection).
    #[serde(default)]
    pub collection: Vec<String>,
    /// Row-major 4x4 world matrix in Blender units.
    pub matrix_world: [[f64; 4]; 4],
    #[serde(default)]
    pub materials: Vec<Option<BlendMaterial>>,
    #[serde(default)]
    pub modifiers: Vec<BlendModifier>,
    /// The un-modified mesh in object space (small meshes only).
    #[serde(default)]
    pub base_mesh: Option<BaseMesh>,
    #[serde(default)]
    pub base_counts: Option<[usize; 2]>,
    /// The evaluated mesh (modifiers applied, world space), for visible objects.
    #[serde(default)]
    pub eval: Option<EvalMesh>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Principled BSDF inputs (or the viewport colour) of one material slot.
#[derive(Debug, Clone, Deserialize)]
pub struct BlendMaterial {
    pub name: String,
    /// Linear RGB, as Blender stores it.
    pub base_color: [f64; 3],
    #[serde(default = "one")]
    pub alpha: f64,
    #[serde(default)]
    pub metallic: f64,
    #[serde(default = "half")]
    pub roughness: f64,
    /// The base colour comes from a texture or node network (only its default value is known).
    #[serde(default)]
    pub textured: bool,
}

fn half() -> f64 {
    0.5
}

/// One modifier of the stack, with the parameters CodeSculpt can map.
#[derive(Debug, Clone, Deserialize)]
pub struct BlendModifier {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "yes")]
    pub show_viewport: bool,
    #[serde(default)]
    pub params: serde_json::Map<String, serde_json::Value>,
}

impl BlendModifier {
    pub fn num(&self, key: &str) -> Option<f64> {
        self.params.get(key).and_then(serde_json::Value::as_f64)
    }
    pub fn flag(&self, key: &str) -> Option<bool> {
        self.params.get(key).and_then(serde_json::Value::as_bool)
    }
    pub fn text(&self, key: &str) -> Option<&str> {
        self.params.get(key).and_then(serde_json::Value::as_str)
    }
    pub fn vec3(&self, key: &str) -> Option<[f64; 3]> {
        let a = self.params.get(key)?.as_array()?;
        Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
    }
    pub fn flags3(&self, key: &str) -> Option<[bool; 3]> {
        let a = self.params.get(key)?.as_array()?;
        Some([a.first()?.as_bool()?, a.get(1)?.as_bool()?, a.get(2)?.as_bool()?])
    }
}

/// Object-space vertices and polygons.
#[derive(Debug, Clone, Deserialize)]
pub struct BaseMesh {
    pub verts: Vec<[f64; 3]>,
    pub faces: Vec<Vec<usize>>,
}

/// Statistics of an evaluated mesh (world space, Blender units) and its raw mesh file.
#[derive(Debug, Clone, Deserialize)]
pub struct EvalMesh {
    #[serde(default)]
    pub verts: usize,
    #[serde(default)]
    pub tris: usize,
    #[serde(default)]
    pub volume: f64,
    /// Surface area (compared instead of the volume for open meshes).
    #[serde(default)]
    pub area: Option<f64>,
    #[serde(default)]
    pub bbox_min: Option<[f64; 3]>,
    #[serde(default)]
    pub bbox_max: Option<[f64; 3]>,
    #[serde(default)]
    pub bin: Option<String>,
    /// Present when the mesh was decimated below the face limit: the stats of what was written.
    #[serde(default)]
    pub decimated: Option<Box<EvalMesh>>,
}

/// How Blender units map to the target unit.
#[derive(Debug, Clone)]
pub struct UnitScale {
    /// Target units per Blender unit.
    pub factor: f64,
    /// Metres per Blender unit that were assumed.
    pub meters_per_bu: f64,
    /// One line explaining the choice (for the script header and the console).
    pub note: String,
    /// True when the scene's own unit setting was overridden by the size heuristic.
    pub guessed: bool,
}

/// Largest extent (Blender units) of the visible evaluated geometry.
pub fn scene_extent(scene: &BlendScene) -> f64 {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for o in &scene.objects {
        if let Some(e) = &o.eval {
            if let (Some(a), Some(b)) = (e.bbox_min, e.bbox_max) {
                for k in 0..3 {
                    lo[k] = lo[k].min(a[k]);
                    hi[k] = hi[k].max(b[k]);
                }
            }
        }
    }
    (0..3).map(|k| hi[k] - lo[k]).filter(|d| d.is_finite()).fold(0.0, f64::max)
}

/// Pick the Blender-unit to target-unit factor.
///
/// Blender stores lengths in Blender units (BU); `unit_settings.scale_length` says how many
/// metres one BU is (1.0 by default, 0.001 for a millimetre scene). Many 3D-printing models
/// are drawn with 1 BU = 1 mm but keep the default scale, which would make a 150 mm part
/// 150 m long: when the scale is the default 1.0 and the scene is more than 10 BU across,
/// millimetres are assumed and the note says so. `override_factor` (target units per BU)
/// replaces all of this.
pub fn blend_unit_scale(scene: &BlendScene, target: Unit, override_factor: Option<f64>) -> UnitScale {
    let tgt = target.meters_per_unit();
    if let Some(f) = override_factor {
        return UnitScale {
            factor: f,
            meters_per_bu: f * tgt,
            note: format!("1 Blender unit = {} {} (--scale)", fmt_num(f), target.symbol()),
            guessed: false,
        };
    }
    let s = if scene.unit.scale_length.is_finite() && scene.unit.scale_length > 0.0 {
        scene.unit.scale_length
    } else {
        1.0
    };
    let extent = scene_extent(scene);
    if (s - 1.0).abs() < 1e-9 && extent > 10.0 {
        let factor = 0.001 / tgt;
        return UnitScale {
            factor,
            meters_per_bu: 0.001,
            note: format!(
                "scene unit scale is 1 m but the model is {} BU across, so 1 Blender unit = 1 mm was assumed \
                 (pass --scale to override)",
                fmt_num(extent)
            ),
            guessed: true,
        };
    }
    let factor = s / tgt;
    let label = if (s - 1.0).abs() < 1e-9 {
        "1 Blender unit = 1 m".to_string()
    } else if (s - 0.001).abs() < 1e-9 {
        "1 Blender unit = 1 mm (unit scale 0.001)".to_string()
    } else if (s - 0.01).abs() < 1e-9 {
        "1 Blender unit = 1 cm (unit scale 0.01)".to_string()
    } else {
        format!("1 Blender unit = {} m (unit scale)", fmt_num(s))
    };
    UnitScale { factor, meters_per_bu: s, note: label, guessed: false }
}

/// Which objects become parts: visible geometry with an evaluated mesh, minus boolean cutters
/// that are shown as wire/bounds or hidden from renders.
pub fn part_objects(scene: &BlendScene) -> (Vec<usize>, Vec<String>) {
    let operands: HashSet<&str> = scene
        .objects
        .iter()
        .flat_map(|o| o.modifiers.iter())
        .filter(|m| m.kind == "BOOLEAN" && m.show_viewport)
        .filter_map(|m| m.text("object"))
        .collect();
    let mut parts = Vec::new();
    let mut skipped = Vec::new();
    for (i, o) in scene.objects.iter().enumerate() {
        if !o.visible {
            continue;
        }
        let Some(e) = &o.eval else {
            if let Some(err) = &o.error {
                skipped.push(format!("{}: Blender could not evaluate it ({err})", o.name));
            }
            continue;
        };
        if e.tris == 0 {
            skipped.push(format!("{}: no faces (an empty, a curve without depth or a flat text?)", o.name));
            continue;
        }
        if !o.instance
            && operands.contains(o.name.as_str())
            && (matches!(o.display_type.as_str(), "WIRE" | "BOUNDS") || o.hide_render)
        {
            skipped.push(format!("{}: boolean cutter (shown as {} in Blender), used inside its target", o.name, o.display_type.to_lowercase()));
            continue;
        }
        parts.push(i);
    }
    (parts, skipped)
}

/// Compact decimal: up to 6 places, no trailing zeros, no `-0`.
pub fn fmt_num(v: f64) -> String {
    let mut s = format!("{v:.6}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        s = "0".into();
    }
    s
}

/// Blender's linear RGB to display sRGB (what `color()` / `mat(color=)` take).
pub fn linear_to_srgb(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// A CodeSculpt material from a Blender material slot.
pub fn material_from_blend(m: &BlendMaterial) -> Material {
    let c = m.base_color.map(linear_to_srgb);
    Material {
        name: m.name.clone(),
        color: [c[0] as f32, c[1] as f32, c[2] as f32, m.alpha.clamp(0.0, 1.0) as f32],
        metallic: m.metallic.clamp(0.0, 1.0) as f32,
        roughness: m.roughness.clamp(0.0, 1.0) as f32,
        ..Material::default()
    }
}

/// Parse a `obj_N.bin` mesh written by `blender_dump.py`, scaling positions by `scale`.
pub fn parse_mesh_bin(bytes: &[u8], scale: f64) -> Result<PolyMesh, String> {
    if bytes.len() < 16 || &bytes[0..4] != b"CSMB" {
        return Err("not a CodeSculpt Blender mesh file (bad header)".into());
    }
    let word = |i: usize| -> u32 {
        let o = 4 + 4 * i;
        u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
    };
    if word(0) != 1 {
        return Err(format!("unsupported Blender mesh file version {}", word(0)));
    }
    let nv = word(1) as usize;
    let nt = word(2) as usize;
    let need = 16usize
        .checked_add(nv.checked_mul(12).ok_or("mesh too large")?)
        .and_then(|n| n.checked_add(nt.checked_mul(12)?))
        .ok_or("mesh too large")?;
    if bytes.len() != need {
        return Err(format!("truncated Blender mesh file ({} bytes, expected {need})", bytes.len()));
    }
    let f32_at = |o: usize| f32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
    let u32_at = |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
    let mut mesh = PolyMesh::new();
    // Blender keeps separate vertices along UV/sharp seams of curves and text: weld exact copies
    let mut seen: HashMap<[u32; 3], usize> = HashMap::with_capacity(nv);
    let mut remap = Vec::with_capacity(nv);
    for i in 0..nv {
        let o = 16 + 12 * i;
        let raw = [f32_at(o), f32_at(o + 4), f32_at(o + 8)];
        let p = Vec3::new(f64::from(raw[0]), f64::from(raw[1]), f64::from(raw[2]));
        if !p.is_finite() {
            return Err(format!("vertex {i} is not finite"));
        }
        // +0.0 and -0.0 are the same point
        let key = raw.map(|c| if c == 0.0 { 0 } else { c.to_bits() });
        let id = *seen.entry(key).or_insert_with(|| mesh.add_vert(p * scale));
        remap.push(id);
    }
    let base = 16 + 12 * nv;
    for t in 0..nt {
        let o = base + 12 * t;
        let (a, b, c) = (u32_at(o) as usize, u32_at(o + 4) as usize, u32_at(o + 8) as usize);
        if a >= nv || b >= nv || c >= nv {
            return Err(format!("triangle {t} references a missing vertex"));
        }
        let (a, b, c) = (remap[a], remap[b], remap[c]);
        if a == b || b == c || a == c {
            continue;
        }
        mesh.add_face(smallvec::smallvec![a, b, c], 0, None);
    }
    Ok(mesh)
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::*;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::{blend_unit_scale, material_from_blend, parse_mesh_bin, part_objects, BlendScene, DUMP_PY, INSTALL_HINT};
    use crate::mesh::PolyMesh;
    use crate::units::Unit;
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    /// Where to look for Blender, in order: `explicit`, `BLENDER_BIN`, `blender` on `PATH`,
    /// then the usual install folders.
    pub fn blender_candidates(explicit: Option<&Path>) -> Vec<PathBuf> {
        if let Some(p) = explicit {
            return vec![p.to_path_buf()];
        }
        if let Ok(v) = std::env::var("BLENDER_BIN") {
            if !v.trim().is_empty() {
                return vec![PathBuf::from(v.trim())];
            }
        }
        let exe = if cfg!(windows) { "blender.exe" } else { "blender" };
        let mut out: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).map(|d| d.join(exe)).collect())
            .unwrap_or_default();
        if cfg!(target_os = "macos") {
            out.push(PathBuf::from("/Applications/Blender.app/Contents/MacOS/Blender"));
            if let Some(home) = std::env::var_os("HOME") {
                out.push(PathBuf::from(home).join("Applications/Blender.app/Contents/MacOS/Blender"));
            }
        } else if cfg!(windows) {
            for root in [std::env::var_os("ProgramFiles"), std::env::var_os("ProgramFiles(x86)")].into_iter().flatten() {
                let dir = PathBuf::from(root).join("Blender Foundation");
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    let mut found: Vec<PathBuf> = rd.flatten().map(|e| e.path().join("blender.exe")).collect();
                    found.sort();
                    out.extend(found.into_iter().rev());
                }
            }
        } else {
            out.push(PathBuf::from("/snap/bin/blender"));
            out.push(PathBuf::from("/usr/bin/blender"));
        }
        out
    }

    /// The first Blender executable found (see [`blender_candidates`]).
    pub fn find_blender(explicit: Option<&Path>) -> Result<PathBuf, String> {
        let cands = blender_candidates(explicit);
        if let Some(found) = cands.iter().find(|p| p.is_file()) {
            return Ok(found.clone());
        }
        let shown: Vec<String> = if explicit.is_some() || std::env::var("BLENDER_BIN").is_ok_and(|v| !v.trim().is_empty()) {
            cands.iter().map(|p| p.display().to_string()).collect()
        } else {
            let on_path = std::env::var_os("PATH").map_or(0, |p| std::env::split_paths(&p).count());
            std::iter::once("blender on PATH".to_string())
                .chain(cands.iter().skip(on_path).map(|p| p.display().to_string()))
                .collect()
        };
        Err(format!("Blender not found (tried: {}); {INSTALL_HINT}", shown.join(", ")))
    }

    /// `BLENDER_TIMEOUT_SECS` (5..=3600), else `default`.
    pub fn blender_timeout_secs(default: u64) -> u64 {
        std::env::var("BLENDER_TIMEOUT_SECS")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(default)
            .clamp(5, 3600)
    }

    /// Run Blender with `args` in `cwd`, killing it after `timeout_secs`. A non-zero exit is an
    /// error carrying Blender's own output; `what` names the job in messages.
    pub fn run_blender(bin: &Path, args: &[OsString], cwd: &Path, timeout_secs: u64, what: &str) -> Result<Output, String> {
        let mut child = Command::new(bin)
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    format!("Blender not found at {}; {INSTALL_HINT}", bin.display())
                } else {
                    format!("failed to start Blender for {what} ({}): {e}", bin.display())
                }
            })?;
        // Drain the pipes on threads so a chatty Blender never blocks on a full pipe.
        let mut so = child.stdout.take();
        let mut se = child.stderr.take();
        let t_out = std::thread::spawn(move || {
            let mut b = Vec::new();
            if let Some(s) = so.as_mut() {
                let _ = std::io::Read::read_to_end(s, &mut b);
            }
            b
        });
        let t_err = std::thread::spawn(move || {
            let mut b = Vec::new();
            if let Some(s) = se.as_mut() {
                let _ = std::io::Read::read_to_end(s, &mut b);
            }
            b
        });
        let start = std::time::Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => {
                    if start.elapsed().as_secs() >= timeout_secs {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(format!(
                            "Blender {what} timed out after {timeout_secs}s ({}); raise BLENDER_TIMEOUT_SECS",
                            bin.display()
                        ));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("failed waiting on Blender ({}): {e}", bin.display()));
                }
            }
        };
        let stdout = t_out.join().unwrap_or_default();
        let stderr = t_err.join().unwrap_or_default();
        let output = Output { status, stdout, stderr };
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            let out = String::from_utf8_lossy(&output.stdout);
            let detail = if err.trim().is_empty() { out.trim().to_string() } else { err.trim().to_string() };
            // keep the end, where Python tracebacks are
            let tail: String = {
                let lines: Vec<&str> = detail.lines().collect();
                lines[lines.len().saturating_sub(25)..].join("\n")
            };
            return Err(format!("Blender {what} failed ({}): {tail}", bin.display()));
        }
        Ok(output)
    }

    /// Options for [`dump_blend`].
    #[derive(Debug, Clone)]
    pub struct DumpOpts {
        /// Explicit Blender executable (else [`find_blender`]).
        pub blender: Option<PathBuf>,
        /// Base meshes with more vertices are not described (no primitive recognition).
        pub max_base_verts: usize,
        /// Evaluated meshes with more triangles are decimated by Blender (0 = never).
        pub max_faces: usize,
    }

    impl Default for DumpOpts {
        fn default() -> Self {
            Self { blender: None, max_base_verts: 4096, max_faces: 0 }
        }
    }

    /// Describe `blend` with Blender: copies it to `work_dir/source.blend`, runs the dump there
    /// and reads `work_dir/out/scene.json` (mesh files land in `work_dir/out`).
    pub fn dump_blend(blend: &Path, work_dir: &Path, opts: &DumpOpts) -> Result<(BlendScene, PathBuf), String> {
        let bin = find_blender(opts.blender.as_deref())?;
        if !blend.is_file() {
            return Err(format!("cannot read '{}': no such file", blend.display()));
        }
        std::fs::create_dir_all(work_dir).map_err(|e| format!("create {}: {e}", work_dir.display()))?;
        let work_dir = std::fs::canonicalize(work_dir).map_err(|e| format!("resolve {}: {e}", work_dir.display()))?;
        let copy = work_dir.join("source.blend");
        std::fs::copy(blend, &copy).map_err(|e| format!("copy '{}' to scratch: {e}", blend.display()))?;
        let script = work_dir.join("codesculpt_blender_dump.py");
        std::fs::write(&script, DUMP_PY).map_err(|e| format!("write {}: {e}", script.display()))?;
        let out_dir = work_dir.join("out");
        let _ = std::fs::remove_dir_all(&out_dir);
        std::fs::create_dir_all(&out_dir).map_err(|e| format!("create {}: {e}", out_dir.display()))?;
        let args: Vec<OsString> = vec![
            "-b".into(),
            "--factory-startup".into(),
            "--disable-autoexec".into(),
            copy.clone().into_os_string(),
            "--python-exit-code".into(),
            "1".into(),
            "--python".into(),
            script.into_os_string(),
            "--".into(),
            out_dir.clone().into_os_string(),
            opts.max_base_verts.to_string().into(),
            opts.max_faces.to_string().into(),
        ];
        run_blender(&bin, &args, &work_dir, blender_timeout_secs(600), "scene read")?;
        let json_path = out_dir.join("scene.json");
        let text = std::fs::read_to_string(&json_path)
            .map_err(|e| format!("Blender did not describe the scene ({}): {e}", json_path.display()))?;
        let scene: BlendScene =
            serde_json::from_str(&text).map_err(|e| format!("bad scene description from Blender: {e}"))?;
        // the copy is no longer needed; Blender never saved anything, but tidy up the scratch
        let _ = std::fs::remove_file(&copy);
        Ok((scene, out_dir))
    }

    /// Read one evaluated mesh of a dump, scaled by `scale`.
    pub fn read_mesh_bin(path: &Path, scale: f64) -> Result<PolyMesh, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        parse_mesh_bin(&bytes, scale).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn fnv1a(bytes: &[u8], mut h: u64) -> u64 {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }

    /// Dump a `.blend` once per (file, size, mtime, dump script) into the cache folder
    /// (`CODESCULPT_CACHE_DIR` or the temp folder) and reuse it afterwards.
    fn cached_dump(blend: &Path) -> Result<(BlendScene, PathBuf), String> {
        let canon = std::fs::canonicalize(blend).map_err(|e| format!("cannot resolve '{}': {e}", blend.display()))?;
        let meta = std::fs::metadata(&canon).map_err(|e| format!("cannot read '{}': {e}", blend.display()))?;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let mut h = fnv1a(canon.to_string_lossy().as_bytes(), 0xcbf2_9ce4_8422_2325);
        h = fnv1a(&meta.len().to_le_bytes(), h);
        h = fnv1a(&mtime.to_le_bytes(), h);
        h = fnv1a(DUMP_PY.as_bytes(), h);
        let root = std::env::var_os("CODESCULPT_CACHE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("codesculpt-blend-cache"));
        let dir = root.join(format!("{h:016x}"));
        let out = dir.join("out");
        if let Ok(text) = std::fs::read_to_string(out.join("scene.json")) {
            if let Ok(scene) = serde_json::from_str::<BlendScene>(&text) {
                return Ok((scene, out));
            }
        }
        // build in a private folder, then move it into place (parallel loads stay safe)
        let tmp = root.join(format!("{h:016x}.tmp{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let (scene, _) = dump_blend(&canon, &tmp, &DumpOpts::default())?;
        let _ = std::fs::remove_dir_all(&dir);
        if std::fs::rename(&tmp, &dir).is_err() {
            // another process won the race: use its copy if complete, else ours
            if out.join("scene.json").is_file() {
                let _ = std::fs::remove_dir_all(&tmp);
                return Ok((scene, out));
            }
            return Ok((scene, tmp.join("out")));
        }
        Ok((scene, out))
    }

    /// Every visible object of a `.blend` as a named mesh in `unit` (modifiers applied, world
    /// space, first material slot as its material). Names are Blender's object names.
    pub fn load_blend_parts(blend: &Path, unit: Unit) -> Result<Vec<(String, PolyMesh)>, String> {
        let (scene, dir) = cached_dump(blend)?;
        let scale = blend_unit_scale(&scene, unit, None);
        let mut parts = Vec::new();
        let (ids, _) = part_objects(&scene);
        for o in ids.iter().filter_map(|&i| scene.objects.get(i)) {
            let Some(bin) = o.eval.as_ref().and_then(|e| e.bin.as_ref()) else { continue };
            let mut mesh = read_mesh_bin(&dir.join(bin), scale.factor)?;
            if mesh.faces.is_empty() {
                continue;
            }
            if let Some(Some(m)) = o.materials.first() {
                mesh.assign_material(material_from_blend(m), None);
            }
            parts.push((o.name.clone(), mesh));
        }
        if parts.is_empty() {
            return Err(format!("'{}' has no visible mesh, curve or text objects", blend.display()));
        }
        Ok(parts)
    }
}

/// Is `path` a `.blend` file name?
pub fn is_blend_path(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("blend"))
}

/// Error for `.blend` loads on targets without a local Blender (WASM, sandboxes).
pub fn blend_unavailable(path: &str, why: &str) -> String {
    format!("load(\"{path}\"): reading .blend files needs a native CodeSculpt with a local Blender ({why}); export the scene to .glb in Blender, or convert it with `codesculpt from-blender`")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(scale: f64, extent: f64) -> BlendScene {
        serde_json::from_value(serde_json::json!({
            "unit": {"system": "METRIC", "scale_length": scale},
            "objects": [{"name": "a", "type": "MESH", "visible": true,
                "matrix_world": [[1,0,0,0],[0,1,0,0],[0,0,1,0],[0,0,0,1]],
                "eval": {"bbox_min": [0,0,0], "bbox_max": [extent, 1, 1]}}]
        }))
        .unwrap()
    }

    #[test]
    fn unit_scale_follows_scene_setting_and_guesses_mm() {
        assert!((blend_unit_scale(&scene(1.0, 2.0), Unit::Millimeter, None).factor - 1000.0).abs() < 1e-9);
        assert!((blend_unit_scale(&scene(0.001, 200.0), Unit::Millimeter, None).factor - 1.0).abs() < 1e-9);
        let g = blend_unit_scale(&scene(1.0, 150.0), Unit::Millimeter, None);
        assert!(g.guessed && (g.factor - 1.0).abs() < 1e-9, "{g:?}");
        assert!((blend_unit_scale(&scene(1.0, 150.0), Unit::Millimeter, Some(2.0)).factor - 2.0).abs() < 1e-12);
        assert!((blend_unit_scale(&scene(1.0, 2.0), Unit::Meter, None).factor - 1.0).abs() < 1e-12);
    }

    #[test]
    fn mesh_bin_roundtrip_and_validation() {
        let mut b = b"CSMB".to_vec();
        for w in [1u32, 4, 4] {
            b.extend_from_slice(&w.to_le_bytes());
        }
        for p in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
            for c in p {
                b.extend_from_slice(&c.to_le_bytes());
            }
        }
        for t in [[0u32, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]] {
            for i in t {
                b.extend_from_slice(&i.to_le_bytes());
            }
        }
        let m = parse_mesh_bin(&b, 10.0).unwrap();
        assert_eq!(m.faces.len(), 4);
        assert!((m.signed_volume() - 1000.0 / 6.0).abs() < 1e-6);
        assert!(parse_mesh_bin(&b[..b.len() - 1], 1.0).is_err());
        let mut bad = b.clone();
        let last = bad.len() - 4;
        bad[last..].copy_from_slice(&9u32.to_le_bytes());
        assert!(parse_mesh_bin(&bad, 1.0).is_err());
    }

    #[test]
    fn srgb_conversion_matches_blender_display() {
        assert!((linear_to_srgb(0.214_041) - 0.5).abs() < 1e-3);
        assert_eq!(linear_to_srgb(0.0), 0.0);
        assert!((linear_to_srgb(1.0) - 1.0).abs() < 1e-12);
    }
}
