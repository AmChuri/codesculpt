//! Exports of a remote session: the same formats and messages as the stdio server's disk
//! exports (`export_single_path`), made in memory. PNG previews come back inline; every other
//! file becomes a short-lived download link, and small ones are also embedded in the result.

use super::store::{human_bytes, human_duration, lock};
use super::Server;
use codesculpt_core::export_opts::{export_mesh_bytes_opts, write_glb_bytes_opts_named, write_obj_bytes_with_settings};
use codesculpt_core::invariants::DisplayVolume;
use codesculpt_core::{GlbOptions, MeshInvariants, PolyMesh, Scene};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

const MAX_NAME: usize = 100;

/// Most bytes of frames an animated output may hold while it is drawn here (a clip of 48
/// frames at 480 x 480 holds 32 MB).
pub(crate) const MAX_CLIP_BYTES: usize = 256 << 20;

/// A client path becomes a plain file name: the last path component, with only
/// `A-Z a-z 0-9 . _ -` (anything else becomes `_`). Remote exports never touch the disk.
pub(crate) fn file_name(raw: &str) -> Result<String, String> {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let name: String = last
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' })
        .collect();
    let name = name.trim_start_matches('.').to_string();
    if name.is_empty() || name.len() > MAX_NAME {
        return Err(format!(
            "ERR: '{raw}' is not a usable file name here: give a name such as part.stl (up to {MAX_NAME} characters)"
        ));
    }
    Ok(name)
}

/// `Sink::prepare` for remote sessions: file names, duplicates removed.
pub(crate) fn file_names(paths: Vec<String>) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::with_capacity(paths.len());
    for p in &paths {
        let name = file_name(p)?;
        if !out.contains(&name) {
            out.push(name);
        }
    }
    Ok(out)
}

pub(crate) fn mime_for(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    let ext = Path::new(&lower).extension().and_then(|e| e.to_str()).unwrap_or("");
    match ext {
        "stl" => "model/stl",
        "obj" => "model/obj",
        "glb" => "model/gltf-binary",
        "3mf" => "model/3mf",
        "step" | "stp" => "model/step",
        "svg" => "image/svg+xml",
        "html" | "htm" => "text/html",
        "png" => "image/png",
        "gif" => "image/gif",
        "usdz" => "model/vnd.usdz+zip",
        "dae" => "model/vnd.collada+xml",
        "x3d" => "model/x3d+xml",
        "amf" => "application/x-amf",
        _ => "application/octet-stream",
    }
}

/// Collects one tool call's files: stores each as a download link, embeds the small ones.
pub(crate) struct Delivery {
    srv: Arc<Server>,
    session: String,
    base_url: String,
    resources: Vec<Value>,
}

impl Delivery {
    pub(crate) fn new(srv: Arc<Server>, session: String, base_url: String) -> Self {
        Delivery { srv, session, base_url, resources: Vec::new() }
    }

    pub(crate) fn take_resources(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.resources)
    }

    /// This server's face limit per session, which every frame of a clip keeps to as well.
    pub(crate) fn max_faces(&self) -> usize {
        self.srv.cfg.max_faces
    }

    /// This server's time limit per call, as words (`30 s`).
    pub(crate) fn call_limit(&self) -> String {
        human_duration(self.srv.cfg.call_timeout)
    }

    /// Store `bytes` behind a new link; returns the line that tells the agent where it is.
    pub(crate) fn deliver(&mut self, name: &str, bytes: Vec<u8>) -> Result<String, String> {
        let cfg = &self.srv.cfg;
        if bytes.len() > cfg.max_export {
            return Err(format!(
                "ERR: '{name}' is {}, over this server's {} limit per file: export one part, or use fewer segments",
                human_bytes(bytes.len()),
                human_bytes(cfg.max_export)
            ));
        }
        let id = super::random_hex(16);
        let url = format!("{}/dl/{id}/{name}", self.base_url);
        let mime = mime_for(name);
        let size = bytes.len();
        let embedded = size <= cfg.inline_max;
        if embedded {
            self.resources.push(json!({
                "type": "resource",
                "resource": { "uri": url, "mimeType": mime, "blob": crate::base64_encode(&bytes) }
            }));
        }
        lock(&self.srv.downloads)
            .insert(id, name.to_string(), mime, bytes, &self.session, cfg.download_ttl, cfg.download_store, Instant::now())
            .map_err(|e| format!("ERR: '{name}': {e}"))?;
        Ok(format!(
            "file '{name}': {url} ({}{}, link valid {})",
            human_bytes(size),
            if embedded { ", also embedded" } else { "" },
            human_duration(cfg.download_ttl)
        ))
    }
}

const BLEND_REMOTE: &str =
    "ERR: .blend export needs Blender on the server, and this remote server has none: export .glb and import it in Blender";

fn ext_of(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_lowercase)
        .unwrap_or_default()
}

/// One part's file by extension, as `export_mesh_with_options_named` writes it to disk.
fn mesh_bytes(mesh: &PolyMesh, ext: &str, opts: &GlbOptions, node_name: &str) -> Result<Vec<u8>, String> {
    match ext {
        "glb" => write_glb_bytes_opts_named(mesh, opts, node_name),
        "obj" => write_obj_bytes_with_settings(mesh, &opts.settings),
        "blend" => Err(BLEND_REMOTE.into()),
        // the formats with normals (.dae, .usda, .usdz, .x3d) take the export smoothing
        _ => export_mesh_bytes_opts(mesh, ext, opts),
    }
}

fn err(e: impl std::fmt::Display) -> String {
    let e = e.to_string();
    if e.starts_with("ERR: ") {
        e
    } else {
        format!("ERR: {e}")
    }
}

/// `export_single_path` for a remote session: the same branches and messages, in memory.
/// Returns the message (plus the link line) and the PNG bytes of a preview.
pub(crate) fn export_one(
    scene: &mut Scene,
    delivery: &mut Delivery,
    p: &str,
    part: Option<&str>,
    is_scene: bool,
    size: usize,
    view: &str,
) -> Result<(String, Option<Vec<u8>>), String> {
    let ext = ext_of(p);
    let lower = p.to_lowercase();
    let t0 = Instant::now();
    let ms = |t0: Instant| t0.elapsed().as_secs_f64() * 1000.0;

    if ext == "png" {
        // previews (also `.studio.png`, as on stdio) come back inline
        let bytes = if is_scene {
            scene.render_preview_scene_view_bytes(size, view)
        } else {
            scene.render_preview_view_bytes(part, size, view)
        }
        .map_err(err)?;
        scene.mark_rendered();
        let (w, h) = crate::png_dimensions(&bytes).unwrap_or((size as u32, size as u32));
        let msg = if is_scene {
            format!(
                "OK rendered {w}x{h} scene {view} preview '{p}' (parts={}) [{:.2}ms]",
                scene.part_names().len(),
                ms(t0)
            )
        } else {
            format!("OK rendered {w}x{h} {view} preview '{p}' [{:.2}ms]", ms(t0))
        };
        return Ok((msg, Some(bytes)));
    }

    let (msg, bytes) = if is_scene {
        if ext == "svg" {
            let bytes = scene.export_blueprint_svg_scene_string().map_err(err)?.into_bytes();
            let msg = format!(
                "OK drew scene engineering blueprint '{p}' (parts={}) [{:.2}ms]",
                scene.part_names().len(),
                ms(t0)
            );
            (msg, bytes)
        } else {
            let bytes = if lower.ends_with(".bambu.3mf") {
                scene.export_bambu_3mf_bytes(true, None).map_err(err)?
            } else if ext == "blend" {
                return Err(BLEND_REMOTE.into());
            } else {
                scene.export_scene_bytes(&ext).map_err(err)?
            };
            let msg = format!(
                "OK exported multi-node scene '{p}' ({} bytes, parts={})",
                bytes.len(),
                scene.part_names().len()
            );
            (msg, bytes)
        }
    } else if ext == "svg" {
        let mesh = scene.merged_mesh(part).map_err(err)?;
        let title = part.or_else(|| scene.last_part_name()).unwrap_or("codesculpt_part");
        let bytes = codesculpt_core::render::render_blueprint_svg_string_with_unit(&mesh, title, scene.unit)
            .map_err(err)?
            .into_bytes();
        (format!("OK drew engineering blueprint '{p}' [{:.2}ms]", ms(t0)), bytes)
    } else {
        // as `Scene::export`: the named or last part, or for a scene of only instances all of them
        let named = part.or_else(|| scene.last_part_name()).map(str::to_string);
        let (bytes, inv) = if lower.ends_with(".bambu.3mf") {
            let bytes = scene.export_bambu_3mf_bytes(false, part).map_err(err)?;
            let inv = match &named {
                Some(n) => scene.get_invariants(n).cloned().unwrap_or_else(|_| MeshInvariants::compute(&PolyMesh::new())),
                None => MeshInvariants::compute(&scene.merged_scene_mesh().unwrap_or_else(|_| PolyMesh::new())),
            };
            (bytes, inv)
        } else if let Some(n) = &named {
            let mesh = Arc::clone(scene.get_part(n).map_err(err)?);
            let bytes = mesh_bytes(&mesh, &ext, &scene.glb_options(true), n).map_err(err)?;
            (bytes, scene.get_invariants(n).map_err(err)?.clone())
        } else {
            let mesh = scene.merged_scene_mesh().map_err(err)?;
            let bytes = mesh_bytes(&mesh, &ext, &scene.glb_options(true), "codesculpt_mesh").map_err(err)?;
            let inv = MeshInvariants::compute(&mesh);
            (bytes, inv)
        };
        let msg = format!(
            "OK exported '{p}' V={} F={} WT={} NM={} vol={}",
            inv.verts,
            inv.faces,
            if inv.watertight { "ok" } else { "BAD" },
            inv.non_manifold_edges,
            DisplayVolume(inv.volume)
        );
        (msg, bytes)
    };
    let link = delivery.deliver(p, bytes)?;
    scene.mark_exported();
    Ok((format!("{msg}\n{link}"), None))
}

/// A file made outside this module (a customizer page): delivered like every other export.
pub(crate) fn deliver_made(
    scene: &mut Scene,
    delivery: &mut Delivery,
    p: &str,
    msg: String,
    bytes: Vec<u8>,
) -> Result<(String, Option<Vec<u8>>), String> {
    let link = delivery.deliver(p, bytes)?;
    scene.mark_exported();
    Ok((format!("{msg}\n{link}"), None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_paths_become_plain_file_names() {
        assert_eq!(file_name("/tmp/out/box.stl").unwrap(), "box.stl");
        assert_eq!(file_name("C:\\x\\Plate 1.bambu.3mf").unwrap(), "Plate_1.bambu.3mf");
        assert_eq!(file_name("../../etc/passwd").unwrap(), "passwd");
        assert!(file_name("..").unwrap_err().contains("not a usable file name"));
        assert!(file_name("dir/").is_err());
        assert_eq!(file_name(".hidden.glb").unwrap(), "hidden.glb");
        assert_eq!(file_name("naïve.glb").unwrap(), "na_ve.glb");
        assert!(file_name(&"a".repeat(101)).is_err());
        assert_eq!(file_names(vec!["a/x.stl".into(), "b/x.stl".into(), "y.png".into()]).unwrap(), vec!["x.stl", "y.png"]);
    }

    #[test]
    fn mime_types() {
        assert_eq!(mime_for("a.bambu.3mf"), "model/3mf");
        assert_eq!(mime_for("A.STL"), "model/stl");
        assert_eq!(mime_for("v.html"), "text/html");
        assert_eq!(mime_for("x"), "application/octet-stream");
        assert_eq!(mime_for("a.usdz"), "model/vnd.usdz+zip");
        assert_eq!(mime_for("a.dae"), "model/vnd.collada+xml");
    }
}
