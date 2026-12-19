//! OBJ up axis (upstream #801): `yup=` turns a Y-up `.obj` (Blender, three.js) the same way as a
//! `.glb`, exports say `# up: Z` (or `# up: Y` when asked), and the default stays Z-up.
use codesculpt_core::export::{
    export_mesh_bytes_with_unit, write_glb_bytes, write_obj_bytes, write_obj_bytes_yup, write_scene_obj_bytes_yup,
};
use codesculpt_core::import::{
    import_mesh_bytes_with_opts, read_glb_bytes, read_obj_bytes, read_obj_bytes_with_opts, yup_ignored_format,
};
use codesculpt_core::math::Vec3;
use codesculpt_core::primitives::make_box;
use codesculpt_core::{PolyMesh, Scene, Unit};

/// A 1 x 3 x 1 box standing along +Y, as a Y-up tool writes it (the issue's repro file).
const TALL_YUP: &str = "v -0.5 0 -0.5\nv 0.5 0 -0.5\nv 0.5 0 0.5\nv -0.5 0 0.5\n\
v -0.5 3 -0.5\nv 0.5 3 -0.5\nv 0.5 3 0.5\nv -0.5 3 0.5\n\
f 1 2 3 4\nf 5 8 7 6\nf 1 5 6 2\nf 2 6 7 3\nf 3 7 8 4\nf 4 8 5 1\n";

fn size(mesh: &PolyMesh) -> [f64; 3] {
    let s = mesh.aabb().size();
    [s.x, s.y, s.z]
}

/// Vertex positions, sorted, so meshes welded in another order compare equal.
fn sorted_verts(mesh: &PolyMesh) -> Vec<[f64; 3]> {
    let mut v: Vec<[f64; 3]> = mesh.verts.iter().map(|p| [p.x, p.y, p.z]).collect();
    v.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    v
}

/// `v` records of an OBJ file, sorted.
fn sorted_obj_verts(text: &str) -> Vec<[f64; 3]> {
    let mut v: Vec<[f64; 3]> = text
        .lines()
        .filter_map(|l| l.strip_prefix("v "))
        .map(|l| {
            let n: Vec<f64> = l.split_whitespace().map(|x| x.parse().expect("number")).collect();
            [n[0], n[1], n[2]]
        })
        .collect();
    v.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    v
}

fn assert_close(a: &[[f64; 3]], b: &[[f64; 3]], tol: f64, what: &str) {
    assert_eq!(a.len(), b.len(), "{what}: vertex count");
    for (p, q) in a.iter().zip(b) {
        for k in 0..3 {
            assert!((p[k] - q[k]).abs() <= tol, "{what}: {p:?} vs {q:?}");
        }
    }
}

#[test]
fn yup_stands_a_y_up_obj_on_z_and_the_default_reads_it_as_written() {
    let bytes = TALL_YUP.as_bytes();
    assert_eq!(size(&read_obj_bytes(bytes).unwrap()), [1.0, 3.0, 1.0], "default: Z-up as written");
    assert_eq!(size(&read_obj_bytes_with_opts(bytes, Some(false)).unwrap()), [1.0, 3.0, 1.0]);
    let up = read_obj_bytes_with_opts(bytes, Some(true)).unwrap();
    assert_eq!(size(&up), [1.0, 1.0, 3.0], "yup=true: height on Z");
    assert_eq!(up.aabb().min.z, 0.0, "the box stands on z=0");
    // the by-extension importer passes yup on to OBJ too
    assert_eq!(size(&import_mesh_bytes_with_opts(bytes, "obj", Some(true)).unwrap()), [1.0, 1.0, 3.0]);
    assert_eq!(size(&import_mesh_bytes_with_opts(bytes, "obj", None).unwrap()), [1.0, 3.0, 1.0]);
}

#[test]
fn obj_yup_uses_the_same_turn_as_glb() {
    // one triangle with distinct coordinates: (x, y, z) in the file becomes (x, -z, y)
    let tri = b"v 1 2 3\nv 4 5 6\nv 7 8 10\nf 1 2 3\n";
    let mesh = read_obj_bytes_with_opts(tri, Some(true)).unwrap();
    assert_eq!(sorted_verts(&mesh), vec![[1.0, -3.0, 2.0], [4.0, -6.0, 5.0], [7.0, -10.0, 8.0]]);
    let flat = read_obj_bytes_with_opts(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n", Some(true)).unwrap();
    assert!(flat.verts.iter().all(|v| !v.y.is_sign_negative()), "z=0 turns into y=0, not -0");

    // a lopsided part exported Y-up as .glb and as .obj reads back to the same place from both
    let mut part = make_box(2.0, 3.0, 5.0, 1);
    part.translate(Vec3::new(1.0, -2.0, 4.0));
    let from_glb = read_glb_bytes(&write_glb_bytes(&part, true).unwrap()).unwrap();
    let from_obj = read_obj_bytes_with_opts(&write_obj_bytes_yup(&part, true).unwrap(), Some(true)).unwrap();
    assert_close(&sorted_verts(&from_obj), &sorted_verts(&from_glb), 1e-5, "obj vs glb");
    assert_close(&sorted_verts(&from_obj), &sorted_verts(&part), 1e-12, "obj vs model");
}

#[test]
fn up_comment_decides_when_yup_is_not_given() {
    let with_y = format!("# from a Y-up tool\n# up: Y\n{TALL_YUP}");
    assert_eq!(size(&read_obj_bytes(with_y.as_bytes()).unwrap()), [1.0, 1.0, 3.0], "# up: Y");
    let lower = format!("#up:y\n{TALL_YUP}");
    assert_eq!(size(&read_obj_bytes(lower.as_bytes()).unwrap()), [1.0, 1.0, 3.0], "#up:y");
    let with_z = format!("# up: Z\n{TALL_YUP}");
    assert_eq!(size(&read_obj_bytes(with_z.as_bytes()).unwrap()), [1.0, 3.0, 1.0], "# up: Z");
    // an explicit yup= wins over the comment
    assert_eq!(size(&read_obj_bytes_with_opts(with_y.as_bytes(), Some(false)).unwrap()), [1.0, 3.0, 1.0]);
    assert_eq!(size(&read_obj_bytes_with_opts(with_z.as_bytes(), Some(true)).unwrap()), [1.0, 1.0, 3.0]);
    // only the leading comment block counts
    let late = format!("{TALL_YUP}# up: Y\n");
    assert_eq!(size(&read_obj_bytes(late.as_bytes()).unwrap()), [1.0, 3.0, 1.0], "comment after the records");
    let other = format!("# up: X\n{TALL_YUP}");
    assert_eq!(size(&read_obj_bytes(other.as_bytes()).unwrap()), [1.0, 3.0, 1.0], "unknown axis");
}

#[test]
fn exports_name_their_up_axis() {
    let mut part = make_box(1.0, 1.0, 3.0, 1);
    part.translate(Vec3::new(0.0, 0.0, 1.5));
    let z = String::from_utf8(write_obj_bytes(&part).unwrap()).unwrap();
    assert_eq!(z.lines().nth(1), Some("# up: Z"), "{z}");
    let by_ext = String::from_utf8(export_mesh_bytes_with_unit(&part, "obj", Unit::Millimeter).unwrap()).unwrap();
    assert_eq!(by_ext, z, "plain .obj export stays Z-up");
    let zmax = sorted_obj_verts(&z).iter().map(|v| v[2]).fold(f64::MIN, f64::max);
    assert_eq!(zmax, 3.0, "Z-up file keeps the height on z");

    let y = String::from_utf8(write_obj_bytes_yup(&part, true).unwrap()).unwrap();
    assert_eq!(y.lines().nth(1), Some("# up: Y"), "{y}");
    let ys = sorted_obj_verts(&y);
    assert_eq!(ys.iter().map(|v| v[1]).fold(f64::MIN, f64::max), 3.0, "Y-up file has the height on y");
    assert!(!y.contains("-0 ") && !y.contains("-0\n"), "no -0 in {y}");

    let parts = [("a", &part)];
    let scene_y = String::from_utf8(write_scene_obj_bytes_yup(&parts, true).unwrap()).unwrap();
    assert_eq!(scene_y.lines().nth(1), Some("# up: Y"));
    assert_eq!(sorted_obj_verts(&scene_y), ys, "scene and single-part Y-up agree");
}

#[test]
fn scene_export_settings_choose_the_obj_axis() {
    let mut scene = Scene::new();
    scene.add_box("tall", 1.0, 1.0, 3.0, Vec3::new(0.0, 0.0, 1.5)).unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
    let mesh = scene.merged_mesh(None).unwrap();
    assert!(text(scene.export_scene_bytes("obj").unwrap()).contains("\n# up: Z\n"));
    assert!(text(scene.export_mesh_bytes(&mesh, "obj").unwrap()).contains("\n# up: Z\n"));
    scene.export_settings.obj_yup = true;
    for (what, obj) in [
        ("scene", text(scene.export_scene_bytes("obj").unwrap())),
        ("part", text(scene.export_mesh_bytes(&mesh, "obj").unwrap())),
    ] {
        assert!(obj.contains("\n# up: Y\n"), "{what}: {obj}");
        let back = read_obj_bytes(obj.as_bytes()).unwrap();
        assert_close(&sorted_verts(&back), &sorted_verts(&mesh), 1e-12, what);
    }
    // the other formats do not move
    let stl = scene.export_mesh_bytes(&mesh, "stl").unwrap();
    scene.export_settings.obj_yup = false;
    assert_eq!(stl, scene.export_mesh_bytes(&mesh, "stl").unwrap());
}

#[test]
fn y_up_obj_round_trips_through_load_and_export() {
    // load Y-up with yup=true, export Y-up, load again: the same vertices, and the file's own numbers
    let first = read_obj_bytes_with_opts(TALL_YUP.as_bytes(), Some(true)).unwrap();
    let written = write_obj_bytes_yup(&first, true).unwrap();
    let text = String::from_utf8(written.clone()).unwrap();
    assert_eq!(sorted_obj_verts(&text), sorted_obj_verts(TALL_YUP), "exported file matches the original");
    for (what, again) in [
        ("header", read_obj_bytes(&written).unwrap()),
        ("yup=true", read_obj_bytes_with_opts(&written, Some(true)).unwrap()),
    ] {
        assert_eq!(sorted_verts(&again), sorted_verts(&first), "{what}");
        assert_eq!(again.faces.len(), first.faces.len(), "{what}");
    }
    // the Z-up default round-trips as before
    let z = write_obj_bytes(&first).unwrap();
    assert_eq!(sorted_verts(&read_obj_bytes(&z).unwrap()), sorted_verts(&first));
}

#[test]
fn formats_that_ignore_yup_are_named() {
    assert_eq!(yup_ignored_format("part.stl"), Some("STL"));
    assert_eq!(yup_ignored_format("plate.3MF"), Some("3MF"));
    assert_eq!(yup_ignored_format("scene.blend"), Some(".blend"));
    for honoured in ["a.glb", "a.obj", "a.OBJ", "asset-key"] {
        assert_eq!(yup_ignored_format(honoured), None, "{honoured}");
    }
}
