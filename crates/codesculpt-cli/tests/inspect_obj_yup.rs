//! `codesculpt inspect --yup` turns a Y-up `.obj` like a `.glb`, and warns on formats that ignore it
//! (upstream #801).
use std::process::Command;

/// A 1 x 3 x 1 box standing along +Y, as Blender or three.js write OBJ.
const TALL_YUP: &str = "v -0.5 0 -0.5\nv 0.5 0 -0.5\nv 0.5 0 0.5\nv -0.5 0 0.5\n\
v -0.5 3 -0.5\nv 0.5 3 -0.5\nv 0.5 3 0.5\nv -0.5 3 0.5\n\
f 1 2 3 4\nf 5 8 7 6\nf 1 5 6 2\nf 2 6 7 3\nf 3 7 8 4\nf 4 8 5 1\n";

fn inspect(args: &[&str], file: &std::path::Path) -> (serde_json::Value, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_codesculpt"))
        .arg("inspect")
        .args(args)
        .args(["--json"])
        .arg(file)
        .output()
        .expect("run codesculpt");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{stderr}");
    (serde_json::from_slice(&output.stdout).expect("json"), stderr)
}

fn size(report: &serde_json::Value) -> Vec<f64> {
    report["invariants"]["size"].as_array().expect("size").iter().map(|v| v.as_f64().expect("number")).collect()
}

#[test]
fn inspect_yup_turns_a_y_up_obj_and_warns_for_stl() {
    let dir = std::env::temp_dir().join(format!("codesculpt-inspect-obj-yup-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let obj = dir.join("tall_yup.obj");
    std::fs::write(&obj, TALL_YUP).unwrap();
    let stl = dir.join("cube.stl");
    let cube = codesculpt_core::primitives::make_box(1.0, 1.0, 1.0, 1);
    std::fs::write(&stl, codesculpt_core::export::export_mesh_bytes(&cube, "stl").unwrap()).unwrap();

    let (plain, err) = inspect(&[], &obj);
    assert_eq!(size(&plain), [1.0, 3.0, 1.0], "default reads the OBJ as written");
    assert!(!err.contains("WARN"), "{err}");
    let (up, err) = inspect(&["--yup"], &obj);
    assert_eq!(size(&up), [1.0, 1.0, 3.0], "--yup stands it on Z");
    assert!(!err.contains("WARN"), "{err}");
    let (no, _) = inspect(&["--no-yup"], &obj);
    assert_eq!(size(&no), [1.0, 3.0, 1.0]);

    let (_, err) = inspect(&["--yup"], &stl);
    assert!(err.contains("WARN") && err.contains("STL"), "{err}");
    let (_, err) = inspect(&[], &stl);
    assert!(!err.contains("WARN"), "{err}");
    std::fs::remove_dir_all(&dir).unwrap();
}
