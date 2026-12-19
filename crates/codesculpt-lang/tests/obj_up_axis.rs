//! `load(..., yup=)` on `.obj` and the `obj_up(...)` export default (upstream #801).
use codesculpt_core::export::export_mesh_bytes;
use codesculpt_core::primitives::make_box;
use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

/// A 1 x 3 x 1 box standing along +Y, as a Y-up tool (Blender, three.js) writes it.
const TALL_YUP: &str = "v -0.5 0 -0.5\nv 0.5 0 -0.5\nv 0.5 0 0.5\nv -0.5 0 0.5\n\
v -0.5 3 -0.5\nv 0.5 3 -0.5\nv 0.5 3 0.5\nv -0.5 3 0.5\n\
f 1 2 3 4\nf 5 8 7 6\nf 1 5 6 2\nf 2 6 7 3\nf 3 7 8 4\nf 4 8 5 1\n";

fn scene_with_assets() -> Scene {
    let mut s = Scene::new();
    s.insert_asset("tall_yup.obj", TALL_YUP.as_bytes().to_vec());
    let cube = make_box(1.0, 1.0, 1.0, 1);
    s.insert_asset("cube.stl", export_mesh_bytes(&cube, "stl").expect("test setup"));
    s.insert_asset("cube.3mf", export_mesh_bytes(&cube, "3mf").expect("test setup"));
    s
}

fn size(s: &Scene, part: &str) -> [f64; 3] {
    let v = s.get_part(part).expect("part exists").aabb().size();
    [v.x, v.y, v.z]
}

fn sorted_verts(s: &Scene, part: &str) -> Vec<[f64; 3]> {
    let mut v: Vec<[f64; 3]> = s.get_part(part).expect("part exists").verts.iter().map(|p| [p.x, p.y, p.z]).collect();
    v.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    v
}

#[test]
fn load_yup_true_stands_a_y_up_obj_on_z() {
    let mut s = scene_with_assets();
    let obs = eval_script(
        &mut s,
        Dialect::Pipe,
        "a = load(\"tall_yup.obj\")\nb = load(\"tall_yup.obj\", yup=true)\nc = load(\"tall_yup.obj\", yup=false)\nd = import(\"tall_yup.obj\", true)\n",
    )
    .unwrap();
    assert_eq!(size(&s, "a"), [1.0, 3.0, 1.0], "default stays Z-up");
    assert_eq!(size(&s, "b"), [1.0, 1.0, 3.0], "yup=true");
    assert_eq!(size(&s, "c"), [1.0, 3.0, 1.0], "yup=false");
    assert_eq!(size(&s, "d"), [1.0, 1.0, 3.0], "positional yup");
    assert!(obs.warnings.is_empty(), "OBJ honours yup=, no warning: {:?}", obs.warnings);
}

#[test]
fn yup_on_a_format_that_ignores_it_warns_with_the_format() {
    for (script, format) in [
        ("p = load(\"cube.stl\", yup=true)\n", "STL"),
        ("p = load(\"cube.3mf\", yup=false)\n", "3MF"),
        ("load_scene(\"cube.3mf\", yup=true)\n", "3MF"),
        ("p = load_solid(\"cube.3mf\", yup=true)\n", "3MF"),
    ] {
        let mut s = scene_with_assets();
        let obs = eval_script(&mut s, Dialect::Pipe, script).unwrap();
        assert!(
            obs.warnings.iter().any(|w| w.contains("yup= has no effect on") && w.contains(format)),
            "{script}: {:?}",
            obs.warnings
        );
        assert!(obs.text.contains("WARN:"), "{script}: {}", obs.text);
    }
    // no yup=, no warning
    let mut s = scene_with_assets();
    let obs = eval_script(&mut s, Dialect::Pipe, "p = load(\"cube.stl\")\n").unwrap();
    assert!(obs.warnings.is_empty(), "{:?}", obs.warnings);
}

#[test]
fn obj_up_sets_the_export_axis_and_round_trips() {
    let mut s = scene_with_assets();
    eval_script(&mut s, Dialect::Pipe, "p = load(\"tall_yup.obj\", yup=true)\nobj_up(\"y\")\n").unwrap();
    assert!(s.export_settings.obj_yup);
    let mesh = s.merged_mesh(None).unwrap();
    let part = String::from_utf8(s.export_mesh_bytes(&mesh, "obj").unwrap()).unwrap();
    let scene = String::from_utf8(s.export_scene_bytes("obj").unwrap()).unwrap();
    for (what, obj) in [("part", &part), ("scene", &scene)] {
        assert!(obj.contains("\n# up: Y\n"), "{what}: {obj}");
    }

    // load it back: the `# up: Y` comment turns it without yup=, and yup=true agrees
    let mut back = Scene::new();
    back.insert_asset("again.obj", part.into_bytes());
    eval_script(&mut back, Dialect::Pipe, "q = load(\"again.obj\")\nr = load(\"again.obj\", yup=true)\n").unwrap();
    assert_eq!(sorted_verts(&back, "q"), sorted_verts(&s, "p"));
    assert_eq!(sorted_verts(&back, "r"), sorted_verts(&s, "p"));

    // obj_up("z") (or axis=) goes back to the Z-up default
    eval_script(&mut s, Dialect::Pipe, "obj_up(axis=\"Z\")\n").unwrap();
    assert!(!s.export_settings.obj_yup);
    assert!(String::from_utf8(s.export_mesh_bytes(&mesh, "obj").unwrap()).unwrap().contains("\n# up: Z\n"));
}

#[test]
fn obj_up_errors_are_clear() {
    let mut s = Scene::new();
    let err = eval_script(&mut s, Dialect::Pipe, "obj_up(\"x\")\n").unwrap_err();
    assert!(err.contains("unknown OBJ up axis 'x'"), "{err}");
    let err = eval_script(&mut s, Dialect::Pipe, "obj_up()\n").unwrap_err();
    assert!(err.contains("missing axis"), "{err}");
    assert!(!s.export_settings.obj_yup);
}
