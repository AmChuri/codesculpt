// Never overwrite a .3mf that a slicer saved: the npm twin of crates/codesculpt-core/src/overwrite_guard.rs.
// Makers keep their tuned print projects as .3mf (Bambu Studio, OrcaSlicer and PrusaSlicer save
// printer, filament and plate settings, and sometimes G-code, inside it). Only a .3mf that
// CodeSculpt itself wrote (Application metadata "CodeSculpt", no slicer settings added since) may
// be replaced; every other existing .3mf is left alone.
import { readFile } from "node:fs/promises";

/** Env var that allows overwriting anyway (`1`). */
export const OVERRIDE_ENV = "CODESCULPT_OVERWRITE_SLICER_3MF";

// Zip entries only a slicer writes (CodeSculpt writes model_settings.config and
// Slic3r_PE_model.config, never these).
const SLICER_MARKERS = [
  "Metadata/project_settings.config",
  "Metadata/Slic3r_PE.config",
  "Metadata/slice_info.config",
  "Metadata/plate_1.gcode",
].map((s) => Buffer.from(s, "latin1"));

// Written into every CodeSculpt 3MF model; a slicer that re-saves the file replaces it.
const OWN_MARKER = Buffer.from('<metadata name="Application">CodeSculpt</metadata>', "latin1");

/** True when the 3MF bytes contain entries only a slicer writes. */
export function isSlicerProject(bytes) {
  return SLICER_MARKERS.some((m) => bytes.indexOf(m) !== -1);
}

/**
 * Throws when `path` is an existing .3mf that CodeSculpt did not write (or that a slicer has saved
 * since), unless CODESCULPT_OVERWRITE_SLICER_3MF=1. Other paths and missing files pass.
 */
export async function checkOverwrite(path) {
  if (!String(path).toLowerCase().endsWith(".3mf") || process.env[OVERRIDE_ENV] === "1") return;
  let bytes;
  try {
    bytes = await readFile(path);
  } catch {
    return;
  }
  if (isSlicerProject(bytes)) {
    throw new Error(
      `'${path}' was saved by a slicer (it holds print settings or G-code); CodeSculpt will not overwrite it. ` +
        `Write to a new file name (or set ${OVERRIDE_ENV}=1)`
    );
  }
  if (bytes.indexOf(OWN_MARKER) === -1) {
    throw new Error(
      `'${path}' was not written by CodeSculpt; it will not be overwritten. Write to a new file name (or set ${OVERRIDE_ENV}=1)`
    );
  }
}
