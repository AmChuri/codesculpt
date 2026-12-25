//! `--out x.html` for a script that declares `param()`s: the viewer plus a customizer that runs
//! the script again in the browser (the WebAssembly engine travels inside the page). Only builds
//! with `--features customizer` carry the engine; others write the plain viewer and a NOTE.

use codesculpt_core::params::Param;
use codesculpt_core::{Scene, Unit};
use std::path::Path;

/// Where customizer pages come from when this build has no engine to put in them.
#[cfg(not(feature = "customizer"))]
const NO_ENGINE_NOTE: &str = "plain viewer: customizer pages (controls for the param()s) come from the npm package \
     (`npx codesculpt eval x.sculpt --out x.html`), the playground, or a build with `--features customizer`";

/// The WebAssembly build of the engine (`npm run build:wasm`), carried by customizer pages.
#[cfg(feature = "customizer")]
pub(crate) const ENGINE: &[u8] = include_bytes!("../../../wasm/codesculpt.wasm");

/// Calls that read a file: a customizer page has no files, so it cannot run these again.
#[cfg(feature = "customizer")]
const FILE_CALLS: &[&str] = &["load(", "load_scene(", "load_solid(", "import(", "outline(", "heightmap(", "trace("];

/// True for a `.html` / `.htm` output path.
pub(crate) fn is_html(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
}

/// A note when the script reads files the page will not have, else `None`.
#[cfg(feature = "customizer")]
pub(crate) fn file_note(script: &str) -> Option<String> {
    let code: String = script
        .lines()
        .map(|l| l.split('#').next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n");
    let mut used: Vec<&str> = FILE_CALLS
        .iter()
        .filter(|c| code.match_indices(*c).any(|(i, _)| !code[..i].ends_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '_')))
        .map(|c| c.trim_end_matches('('))
        .collect();
    if code.contains(".ttf\"") || code.contains(".otf\"") {
        used.push("font=");
    }
    if code.contains("displace(\"") && (code.contains(".png\"") || code.contains(".pgm\"")) {
        used.push("displace(image)");
    }
    (!used.is_empty()).then(|| {
        format!(
            "the customizer page has no files, so it cannot run {} again: changing a value there shows an error (the model as written still shows)",
            used.join(", ")
        )
    })
}

/// `--out x.html` of a script with `param()`s: writes the customizer page for `scene` (evaluated
/// from `script` with `params`) and returns `true`. Without the `customizer` feature it prints
/// where such pages come from and returns `false`: the caller writes the plain viewer.
#[cfg(not(feature = "customizer"))]
pub(crate) fn write_page(
    _scene: &Scene,
    _out: &Path,
    _script: &str,
    _params: &[Param],
    _unit: Option<Unit>,
    _all: bool,
    _input: Option<&str>,
) -> Result<bool, String> {
    eprintln!("NOTE: {NO_ENGINE_NOTE}");
    Ok(false)
}

/// `--out x.html` of a script with `param()`s: writes the customizer page for `scene` (evaluated
/// from `script` with `params`) and returns `true`.
#[cfg(feature = "customizer")]
pub(crate) fn write_page(
    scene: &Scene,
    out: &Path,
    script: &str,
    params: &[Param],
    unit: Option<Unit>,
    all: bool,
    input: Option<&str>,
) -> Result<bool, String> {
    write(scene, out, script, params, unit, all, input)?;
    if let Some(note) = file_note(script) {
        eprintln!("NOTE: {note}");
    }
    Ok(true)
}

#[cfg(feature = "customizer")]
fn write(
    scene: &Scene,
    out: &Path,
    script: &str,
    params: &[Param],
    unit: Option<Unit>,
    all: bool,
    input: Option<&str>,
) -> Result<usize, String> {
    use codesculpt_core::viewer::Customizer;
    codesculpt_core::overwrite_guard::check(out)?;
    let stem = input
        .filter(|p| *p != "-")
        .and_then(|p| Path::new(p).file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "model".to_string());
    let c = Customizer { script, params, unit, scene: all, engine: ENGINE, file_stem: &stem };
    let bytes = scene.customizer_html_bytes(all, &c).map_err(|e| e.to_string())?;
    std::fs::write(out, &bytes).map_err(|e| format!("cannot write '{}': {e}", out.display()))?;
    Ok(bytes.len())
}

#[cfg(all(test, feature = "customizer"))]
mod tests {
    use super::*;

    #[test]
    fn notes_file_reading_calls_only() {
        assert!(file_note("units(\"mm\")\nb = box(10, 10, 10)\n# outline(\"x.svg\")").is_none());
        assert!(file_note("t = text3d(\"A\", font=\"pixel\")").is_none());
        assert!(file_note("p = myload(1)").is_none());
        let n = file_note("p = outline(\"logo.svg\", 0, 2)\nq = load(\"a.stl\")").unwrap_or_default();
        assert!(n.contains("load, outline"), "{n}");
        assert!(file_note("t = text3d(\"A\", font=\"/x/Font.ttf\")").unwrap_or_default().contains("font="));
        assert!(ENGINE.starts_with(b"\0asm"));
    }
}
