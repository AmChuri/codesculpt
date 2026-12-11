//! Never overwrite a `.3mf` that a slicer saved. Makers keep their tuned print projects as
//! `.3mf` (Bambu Studio, OrcaSlicer, PrusaSlicer save printer, filament and plate settings, and
//! sometimes G-code, inside it); regenerating the model under the same name would throw that
//! work away. Only a `.3mf` that CodeSculpt itself wrote (`Application` metadata `CodeSculpt`,
//! no slicer settings added since) may be replaced; every other existing `.3mf` is left alone.

use std::path::Path;

/// Zip entries only a slicer writes (CodeSculpt writes `model_settings.config` and
/// `Slic3r_PE_model.config`, never these).
const SLICER_MARKERS: [&[u8]; 4] = [
    b"Metadata/project_settings.config",
    b"Metadata/Slic3r_PE.config",
    b"Metadata/slice_info.config",
    b"Metadata/plate_1.gcode",
];

/// Env var that allows overwriting anyway (`1`).
pub const OVERRIDE_ENV: &str = "CODESCULPT_OVERWRITE_SLICER_3MF";

/// Written into every CodeSculpt 3MF model; a slicer that re-saves the file replaces it.
const OWN_MARKER: &[u8] = b"<metadata name=\"Application\">CodeSculpt</metadata>";

/// `Err` when `path` is an existing `.3mf` that CodeSculpt did not write (or that a slicer has
/// saved since), unless the override is set.
pub fn check(path: &Path) -> Result<(), String> {
    let name = path.to_string_lossy().to_lowercase();
    if !name.ends_with(".3mf") || std::env::var(OVERRIDE_ENV).is_ok_and(|v| v == "1") {
        return Ok(());
    }
    let Ok(bytes) = std::fs::read(path) else { return Ok(()) };
    if is_slicer_project(&bytes) {
        return Err(format!(
            "'{}' was saved by a slicer (it holds print settings or G-code); CodeSculpt will not overwrite it. \
             Write to a new file name (or set {OVERRIDE_ENV}=1)",
            path.display()
        ));
    }
    if !bytes.windows(OWN_MARKER.len()).any(|w| w == OWN_MARKER) {
        return Err(format!(
            "'{}' was not written by CodeSculpt; it will not be overwritten. Write to a new file name (or set {OVERRIDE_ENV}=1)",
            path.display()
        ));
    }
    Ok(())
}

/// True when the 3MF bytes contain entries only a slicer writes.
pub fn is_slicer_project(bytes: &[u8]) -> bool {
    SLICER_MARKERS.iter().any(|m| bytes.windows(m.len()).any(|w| w == *m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slicer_projects_are_protected_and_own_exports_are_not() {
        let dir = std::env::temp_dir().join(format!("codesculpt_guard_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ours = dir.join("ours.3mf");
        std::fs::write(&ours, b"PK..3D/3dmodel.model..<metadata name=\"Application\">CodeSculpt</metadata>..Metadata/model_settings.config..Metadata/Slic3r_PE_model.config").unwrap();
        assert!(check(&ours).is_ok());
        let other = dir.join("other.3mf");
        std::fs::write(&other, b"PK..3D/3dmodel.model..<metadata name=\"Application\">SomeTool</metadata>").unwrap();
        assert!(check(&other).unwrap_err().contains("not written by CodeSculpt"));
        let saved = dir.join("saved.3mf");
        std::fs::write(&saved, b"PK..<metadata name=\"Application\">CodeSculpt</metadata>..Metadata/project_settings.config").unwrap();
        assert!(check(&saved).unwrap_err().contains("will not overwrite"));
        let gcode = dir.join("plate.gcode.3mf");
        std::fs::write(&gcode, b"PK..Metadata/plate_1.gcode").unwrap();
        assert!(check(&gcode).is_err());
        assert!(check(&dir.join("missing.3mf")).is_ok());
        assert!(check(&dir.join("x.stl")).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
