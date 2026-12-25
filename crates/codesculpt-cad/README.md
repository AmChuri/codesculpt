# `codesculpt-cad` — Opt-In Pure-Rust CAD, STEP/NURBS, CNC DFM & Spatial Probing Plugin

`codesculpt-cad` is an optional companion crate, CLI binary, and stdio MCP server for [CodeSculpt](../../README.md) (mirroring [`codesculpt-print`](../codesculpt-print/)). It stays **out of `workspace.default-members`**, so core `codesculpt`, `codesculpt-mcp`, and `codesculpt.wasm` keep zero extra binary weight or token overhead unless you opt in.

Core analytic B-Rep STEP AP214 **export** remains built into `codesculpt-core` (`codesculpt eval --out part.step`). `codesculpt-cad` layers the deeper mechanical engineering & interactive CAD workflows on top:

| Module | Capability |
|---|---|
| `step_import` | Pure-Rust ISO 10303-21 STEP AP203/AP214/AP242 parser, inspector, and analytic importer (`PLANE`, `CYLINDRICAL_SURFACE`, `CONICAL_SURFACE`, `SPHERICAL_SURFACE`, `TOROIDAL_SURFACE`, `B_SPLINE_SURFACE_WITH_KNOTS`, `NEXT_ASSEMBLY_USAGE_OCCURRENCE` trees, and AP214 `COLOUR_RGB` materials), preserving `codesculpt_core::AnalyticSurface` tags on imported faces. |
| `nurbs` | Rational tensor-product NURBS surface evaluation (Cox-de Boor Algorithm A2.3 basis & first partials), Coons patches, clamped-uniform constructors, and quad/triangle tessellation. |
| `cnc_dfm` | 6 deterministic subtractive CNC machinability checks powered by `codesculpt-core`'s exact `AnalyticSurface` & feature extraction: `watertight_solid`, `bore_depth_ratio`, `internal_corner_radius`, `thin_wall_chatter`, `standard_drill_size`, and `setup_accessibility` (`3axis`/`5axis`/`lathe`, `alu6061`/`steel304`/`brass360`/`delrin`). |
| `fits` | ISO 286-1/2 hole/shaft tolerance & clearance/transition/interference fit calculator (`1..500 mm`, `IT5..IT11`) plus built-in ISO metric fastener hardware table (`M2`..`M12` clearance holes, tap drills, SHCS counterbores, and hex nut pockets). |
| `params` | Bidirectional parametric schema extraction for `.codesculpt` scripts (turns top-level scalar declarations + optional `# [min..max, step=s] unit: Label` comments into slider specs, bounded override evaluation, and variant drift diffs). |
| `sketch_solver` | 2D parametric sketch constraint solver: points, circles and centred rects under `fix_x`/`fix_y`, `horizontal`/`vertical`, `coincident`, `distance`/`distance_x`/`distance_y`, `symmetric_x`/`symmetric_y`, `radius`, `equal_radius` and `tangent_circles` constraints. Reports solved values, remaining degrees of freedom, measured reference dimensions (`driving: false`) and the names of conflicting constraints (the input is returned unchanged on conflict). At most 256 free variables and 512 constraints per sketch. |
| `workplane` | Face-attached local workplanes from persistent face references (part, tag, expected normal, anchor and edge-axis hints). After a rebuild each reference resolves to a frame (origin, normal, X/Y axes) or reports that its face was split, is ambiguous or is missing, naming the dependent features. `Workplane::place_mesh_on_plane` moves a part modelled in local XY onto the face. |
| `joints` | Assembly joints (`rigid`, `revolute`, `slider`) between named part frames with travel limits: `place_by_joint` poses a part, `evaluate_joint_motion` sweeps the joint and reports the first pose that hits an obstacle (bearing contacts can be excluded) or a sweep past the limits. |
| `trimmed_solid` | `AnalyticSolid`: plane and cylinder face groups with exact areas, face adjacency, and an exact volume independent of the tessellation for planar polyhedra, discs/rings/perforated pucks, and boxes with axis-aligned through-bores (`None` for other shapes rather than an estimate). `export_step_strict` refuses to write faceted STEP. |
| `spatial` | Point-at-the-part analytic surface probing (`Plane`, `Cylinder` bore/boss diameter & axis, `Cone`, `Sphere`, `Torus`) and persistent Named Spot anchor verification (`on_surface` / `drifted` / `detached`) across parametric rebuilds. |

---

## Build & Run

```bash
cargo build --release -p codesculpt-cad
```

### CLI Examples

```bash
# Inspect an external or CodeSculpt-exported STEP assembly without tessellating
codesculpt-cad inspect-step assembly.step --json

# Import a STEP file into CodeSculpt (preserving analytic surfaces & colors) and render/convert
codesculpt-cad import-step assembly.step --out preview.png --view quad
# Exits 3 and writes nothing when faces could not be tessellated or a solid is not watertight.
# --no-strict exports anyway and prints the skipped surface kinds as a warning
codesculpt-cad import-step assembly.step --out preview.png --no-strict

# Run subtractive CNC machinability DFM checks
codesculpt-cad cnc-check bracket.sculpt --machine 3axis --material alu6061

# Compute an ISO 286 hole/shaft fit or look up metric fastener clearance/counterbore dims
codesculpt-cad fit 20 H7 g6
codesculpt-cad hardware M4

# Extract parametric slider schema or re-evaluate a .codesculpt script with bounded overrides
codesculpt-cad params flange.sculpt --json
codesculpt-cad params flange.sculpt --set width=80 --set bore_r=10 --out flange_v2.step

# Probe the exact analytic surface (plane vs cylindrical bore diameter) at a 3D point
codesculpt-cad probe bracket.sculpt --point 7.9,0,0 --json
```

### Opt-In MCP Server (`codesculpt-cad --mcp`)

Add alongside `codesculpt-mcp` when doing mechanical CAD / STEP import / CNC DFM work:

```json
{
  "mcpServers": {
    "codesculpt-cad": {
      "command": "/path/to/codesculpt-cad",
      "args": ["--mcp"]
    }
  }
}
```

Exposes 8 focused tools: `cad_inspect_step`, `cad_import_step`, `cad_cnc_check`, `cad_iso_fit`, `cad_params`, `cad_probe`, `cad_solve_sketch`, and `cad_resolve_workplane`.

`cad_solve_sketch` takes the sketch as JSON, for example two holes 8 mm in from the ends of a 60 mm plate:

```json
{
  "entities": [
    { "kind": "rect", "id": "plate", "cx": 0, "cy": 0, "w": 60, "h": 30, "fixed_center": true, "fixed_size": true },
    { "kind": "circle", "id": "hole_l", "x": -10, "y": 3, "r": 1.5 },
    { "kind": "circle", "id": "hole_r", "x": 10, "y": -2, "r": 3 }
  ],
  "constraints": [
    { "kind": "horizontal", "name": "on_centerline", "a": { "entity": "hole_l" }, "b": { "entity": "plate" } },
    { "kind": "symmetric_x", "name": "mirrored", "a": { "entity": "hole_l" }, "b": { "entity": "hole_r" } },
    { "kind": "radius", "name": "m4_clearance", "circle": "hole_l", "value": 2.2 },
    { "kind": "equal_radius", "name": "same_holes", "a": "hole_l", "b": "hole_r" },
    { "kind": "distance_x", "name": "end_offset", "a": { "entity": "plate", "anchor": "left" }, "b": { "entity": "hole_l" }, "value": 8 },
    { "kind": "distance_x", "name": "pitch", "a": { "entity": "hole_l" }, "b": { "entity": "hole_r" }, "value": 0, "driving": false }
  ]
}
```

The result has `status: "fully_constrained"`, `degrees_of_freedom: 0`, the holes at x = -22 and 22, and `reference_dimensions.pitch = 44`. Change `w` to 80 and solve again to move the holes with the plate.

`cad_resolve_workplane` checks that faces later features hang off still exist after an edit:

```json
{
  "input": "pad = box(30, 24, 12) | rot(35, 0, 0)",
  "references": [
    { "id": "mount", "part": "pad", "face_tag": "top", "expected_normal": [0, -0.57, 0.82], "normal_tol_deg": 25, "dependent_features": ["cbore_m4"] }
  ]
}
```

Each entry of `resolutions` has `status` `resolved` (with `workplane`), `split` (the face now has several separate patches), `ambiguous` (two faces fit equally well) or `missing`, plus `affected_features`. `input` can also be a `.codesculpt`, `.step`, `.glb`, `.obj` or `.stl` path, and follows `--root` like the other tools.

`cad_import_step` reports `watertight`, `skipped_faces` and `open_parts` in its result. It still writes a requested output even if the import is incomplete. To check a solid first, omit `out` and verify `watertight` before requesting an export.

When an agent can be steered by untrusted content, add `"--root", "/path/to/workdir"` to `args` (repeatable, or set `CODESCULPT_MCP_ROOT=DIR[:DIR]`). Every file a tool reads or writes, including `load()` inside scripts, must then resolve (through symlinks and `..`) inside a root; a call that names any other path is refused before anything is written. Without a root the server can read and write anywhere the user can. A blank root, a `--root` with no folder, or a root that is not an existing folder stops the server with exit 2.
