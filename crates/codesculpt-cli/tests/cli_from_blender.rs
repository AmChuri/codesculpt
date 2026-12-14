//! `codesculpt from-blender` and `load("x.blend")` against a real Blender. These tests build
//! their own .blend files with Blender's Python in a temp folder and are skipped (with a note)
//! when no Blender is installed (BLENDER_BIN, `blender` on PATH, /Applications/Blender.app).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MAKE_PY: &str = r#"
import bpy, sys, math
out, unit = sys.argv[sys.argv.index("--") + 1:][:2]
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
if unit == "mm":
    sc.unit_settings.scale_length = 0.001
    s = 1.0
else:
    s = 0.001  # the same scene drawn in metres

def mat(name, rgb, metal=0.0, rough=0.5):
    m = bpy.data.materials.new(name)
    try:
        m.use_nodes = True
    except Exception:
        pass
    b = next(n for n in m.node_tree.nodes if n.type == 'BSDF_PRINCIPLED')
    b.inputs['Base Color'].default_value = (*rgb, 1)
    b.inputs['Metallic'].default_value = metal
    b.inputs['Roughness'].default_value = rough
    return m

bpy.ops.mesh.primitive_cube_add(size=20 * s, location=(0, 0, 10 * s))
c = bpy.context.object; c.name = "BevelCube"
b = c.modifiers.new("Bevel", 'BEVEL'); b.width = 2 * s; b.segments = 1
c.data.materials.append(mat("Red", (0.8, 0.02, 0.02)))

bpy.ops.mesh.primitive_cylinder_add(vertices=32, radius=10 * s, depth=20 * s, location=(0, 40 * s, 10 * s))
cy = bpy.context.object; cy.name = "Tube"
bpy.ops.mesh.primitive_cube_add(size=s, location=(0, 40 * s, 15 * s), scale=(8, 30, 12))
cut = bpy.context.object; cut.name = "Slot"; cut.display_type = 'WIRE'; cut.hide_render = True
bm = cy.modifiers.new("Boolean", 'BOOLEAN'); bm.operation = 'DIFFERENCE'; bm.object = cut
cy.data.materials.append(mat("Gold", (0.8, 0.5, 0.1), 1.0, 0.3))

bpy.ops.mesh.primitive_uv_sphere_add(segments=24, ring_count=12, radius=5 * s, location=(-40 * s, 0, 5 * s))
sp = bpy.context.object; sp.name = "Beads"
a = sp.modifiers.new("Array", 'ARRAY'); a.count = 4; a.relative_offset_displace = (1.5, 0, 0)

bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=3, radius=8 * s, location=(40 * s, -40 * s, 8 * s))
ic = bpy.context.object; ic.name = "Sculpted"
for v in ic.data.vertices:
    v.co *= 1.0 + 0.15 * math.sin(5 * v.co.x / s)
ic.data.materials.append(mat("Blue", (0.05, 0.1, 0.8)))

coll = bpy.data.collections.new("Decor"); sc.collection.children.link(coll)
bpy.ops.mesh.primitive_torus_add(major_segments=32, minor_segments=12, major_radius=10 * s, minor_radius=2 * s,
                                 location=(40 * s, 40 * s, 2 * s), rotation=(math.radians(20), 0, 0))
to = bpy.context.object; to.name = "Ring"
for c0 in to.users_collection:
    c0.objects.unlink(to)
coll.objects.link(to)
bpy.ops.wm.save_as_mainfile(filepath=out)
"#;

fn blender() -> Option<PathBuf> {
    match codesculpt_core::blender::find_blender(None) {
        Ok(p) => Some(p),
        Err(e) => {
            eprintln!("skipping Blender integration test: {e}");
            None
        }
    }
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("codesculpt_from_blender_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("create temp dir");
    d
}

fn make_blend(bin: &Path, dir: &Path, unit: &str) -> PathBuf {
    let py = dir.join("make.py");
    std::fs::write(&py, MAKE_PY).expect("write make.py");
    let out = dir.join(format!("scene_{unit}.blend"));
    let o = Command::new(bin)
        .current_dir(dir)
        .args(["-b", "--factory-startup", "--python-exit-code", "1", "--python"])
        .arg(&py)
        .arg("--")
        .arg(&out)
        .arg(unit)
        .output()
        .expect("run Blender");
    assert!(o.status.success(), "Blender failed: {}", String::from_utf8_lossy(&o.stderr));
    out
}

fn cs(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_codesculpt"))
        .current_dir(dir)
        .env("CODESCULPT_CACHE_DIR", dir.join("cache"))
        .args(args)
        .output()
        .expect("run codesculpt")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// `name ok ... vol=V` from `eval --terse`.
fn volume(out: &str, part: &str) -> f64 {
    let line = out
        .lines()
        .find(|l| l.trim_start().starts_with(&format!("- {part} ")) || l.trim_start().starts_with(&format!("- {part}:")))
        .unwrap_or_else(|| panic!("no line for {part} in\n{out}"));
    line.split("vol=").nth(1).and_then(|v| v.split_whitespace().next()).and_then(|v| v.parse().ok()).expect("vol= number")
}

#[test]
fn converts_primitives_modifiers_meshes_and_materials() {
    let Some(bin) = blender() else { return };
    let dir = tmp("mm");
    let blend = make_blend(&bin, &dir, "mm");
    let o = cs(&dir, &["from-blender", blend.to_str().unwrap(), "-o", "out/scene.sculpt"]);
    let log = text(&o);
    assert!(o.status.success(), "{log}");
    assert!(log.contains("verified: 5/5 parts match"), "{log}");
    let src = std::fs::read_to_string(dir.join("out/scene.sculpt")).unwrap();
    for want in [
        "units(\"mm\")",
        "BevelCube = box(20, 20, 20) | bevel(all, 2) | move(0, 0, 10)",
        "_Slot = box(8, 30, 12, at=(0, 0, 5))",
        "| cut(_Slot)",
        "sphere(5, segs=24, rings=12) | pattern_linear(4, step=(15, 0, 0))",
        "torus(10, 2, segs=32, rings=12, rot=(20, 0, 0), at=(40, 40, 2))",
        "Sculpted = load(\"assets/scene_mm_Sculpted.glb\")",
        "mat(\"Red\", color=(0.906, 0.152, 0.152))",
        "metallic=1, roughness=0.3",
    ] {
        assert!(src.contains(want), "missing `{want}` in\n{src}");
    }
    assert!(!src.contains("\nSlot ="), "the wire cutter is not a part:\n{src}");
    assert!(dir.join("out/assets/scene_mm_Sculpted.glb").is_file());
    // the user's file is never touched: no .blend1 or other files appear next to it
    let siblings: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(!siblings.iter().any(|n| n.to_string_lossy().ends_with(".blend1")), "{siblings:?}");

    // the script runs in the normal CLI, strict, from another folder
    let e = cs(&dir, &["eval", "--strict", "--terse", "--scene", "out/scene.sculpt"]);
    let out = text(&e);
    assert!(e.status.success(), "{out}");
    assert!((volume(&out, "BevelCube") - 7562.667).abs() < 0.01, "{out}");
    assert!((volume(&out, "Beads") - 2035.276).abs() < 0.01, "{out}");

    // load() / load_scene() of the .blend itself
    std::fs::write(dir.join("load.sculpt"), "units(\"mm\")\nall = load(\"scene_mm.blend\")\n").unwrap();
    let l = cs(&dir, &["eval", "--no-strict", "--terse", "load.sculpt"]); // one mesh of 8 disjoint shells
    let lo = text(&l);
    assert!(l.status.success(), "{lo}");
    let total: f64 = ["BevelCube", "Tube", "Beads", "Sculpted", "Ring"].iter().map(|p| volume(&out, p)).sum();
    assert!((volume(&lo, "all") - total).abs() < 0.5, "{lo}\n{out}");
    std::fs::write(dir.join("scene.sculpt"), "units(\"mm\")\nload_scene(\"scene_mm.blend\")\n").unwrap();
    let s = cs(&dir, &["eval", "--strict", "--terse", "--scene", "scene.sculpt"]);
    let so = text(&s);
    assert!(s.status.success() && so.contains("parts=5"), "{so}");
    let sandbox = cs(&dir, &["eval", "--no-fs", "load.sculpt"]);
    assert!(!sandbox.status.success() && text(&sandbox).contains("needs a native CodeSculpt with a local Blender"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn metre_scenes_convert_to_millimetres() {
    let Some(bin) = blender() else { return };
    let dir = tmp("m");
    let blend = make_blend(&bin, &dir, "m");
    let o = cs(&dir, &["from-blender", blend.to_str().unwrap(), "-o", "m.sculpt", "--assets", "meshes"]);
    let log = text(&o);
    assert!(o.status.success() && log.contains("1 Blender unit = 1 m -> mm"), "{log}");
    let src = std::fs::read_to_string(dir.join("m.sculpt")).unwrap();
    assert!(src.contains("BevelCube = box(20, 20, 20) | bevel(all, 2) | move(0, 0, 10)"), "{src}");
    assert!(src.contains("load(\"meshes/scene_m_Sculpted.glb\")"), "{src}");
    // --scale overrides the scene unit, and --unit picks the target unit
    let o = cs(&dir, &["from-blender", blend.to_str().unwrap(), "-o", "cm.sculpt", "--unit", "cm"]);
    assert!(o.status.success(), "{}", text(&o));
    let src = std::fs::read_to_string(dir.join("cm.sculpt")).unwrap();
    assert!(src.contains("units(\"cm\")") && src.contains("box(2, 2, 2)"), "{src}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_blender_is_a_clear_error() {
    let dir = tmp("missing");
    std::fs::write(dir.join("x.blend"), b"BLENDER").unwrap();
    let o = cs(&dir, &["from-blender", "x.blend", "--blender", "/nonexistent/blender"]);
    let t = text(&o);
    assert!(!o.status.success() && t.contains("Blender not found") && t.contains("BLENDER_BIN"), "{t}");
    let _ = std::fs::remove_dir_all(&dir);
}
