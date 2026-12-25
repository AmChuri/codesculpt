//! Ported from upstream Sculta 0.5 (058d7f4): `ellipsoid()`, `capsule()`, `merge()` and
//! `| box_uv()`, plus the compressed-GLB import diagnostic (#473).

use codesculpt_core::{MeshInvariants, Scene};
use codesculpt_lang::{eval_script, Dialect};

fn strict_scene() -> Scene {
    let mut s = Scene::new();
    s.strict_manifold = true;
    s
}

fn run(s: &mut Scene, src: &str) {
    let obs = eval_script(s, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{src}\n-> {e}"));
    assert!(obs.ok, "{}", obs.text);
}

fn err(src: &str) -> String {
    match eval_script(&mut strict_scene(), Dialect::Pipe, src) {
        Ok(_) => panic!("expected an error for: {src}"),
        Err(e) => e,
    }
}

fn glb_json(glb: &[u8]) -> serde_json::Value {
    assert!(glb.len() >= 20 && &glb[0..4] == b"glTF");
    let n = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    serde_json::from_slice(&glb[20..20 + n]).expect("glTF JSON chunk")
}

#[test]
fn box_uv_projects_world_scale_uvs_with_z_up_walls() {
    let mut s = strict_scene();
    run(&mut s, "wall = box(4, 0.5, 2) | box_uv(scale=0.25)");
    let wall = s.get_part("wall").unwrap();
    assert!(MeshInvariants::compute(wall).is_valid_solid());
    assert!(wall.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
    // 4 wide at 0.25 UV per unit: U spans 1; 2 tall: V spans 0.5.
    let front = wall.faces.iter().find(|f| f.has_tag("front")).expect("front face");
    let span = |k: usize| {
        let (lo, hi) = front.uvs.iter().fold((f32::MAX, f32::MIN), |(lo, hi), uv| (lo.min(uv[k]), hi.max(uv[k])));
        hi - lo
    };
    assert!((span(0) - 1.0).abs() < 1e-4, "u span {}", span(0));
    assert!((span(1) - 0.5).abs() < 1e-4, "v span {}", span(1));
    // the functional form gives the same UVs
    run(&mut s, "wall2 = box_uv(box(4, 0.5, 2), 0.25)");
    let a: Vec<_> = s.get_part("wall").unwrap().faces.iter().map(|f| f.uvs.clone()).collect();
    let b: Vec<_> = s.get_part("wall2").unwrap().faces.iter().map(|f| f.uvs.clone()).collect();
    assert_eq!(a, b);
    let e = err("w = box(1, 1, 1) | box_uv(scale=0)");
    assert!(e.contains("scale must be finite and > 0") && e.contains("usage: part | box_uv("), "{e}");
}

#[test]
fn merge_keeps_parts_and_materials_in_one_mesh_without_a_boolean() {
    let mut s = strict_scene();
    run(
        &mut s,
        "_wall = box(4, 2, 3) | mat(\"brick\", color=(0.7, 0.25, 0.2))\n\
         _trim = box(4.2, 2.2, 0.2, z0=3.0) | mat(\"concrete\", color=(0.6, 0.6, 0.6))\n\
         building = merge([_wall, _trim])\n\
         piped = [_wall, _trim] | merge()\n\
         chained = _wall | merge(_trim)\n",
    );
    let m = s.get_part("building").unwrap();
    let inv = MeshInvariants::compute(m);
    assert!(inv.is_valid_solid(), "{inv:?}");
    assert_eq!(inv.components, 2, "two shells, no union");
    assert_eq!(m.materials.len(), 2);
    for other in ["piped", "chained"] {
        let o = s.get_part(other).unwrap();
        assert_eq!((o.verts.len(), o.faces.len()), (m.verts.len(), m.faces.len()), "{other}");
    }
    let glb = s.export_part_glb_bytes(Some("building")).expect("glb");
    let root = glb_json(&glb);
    let meshes = root["meshes"].as_array().expect("meshes");
    assert_eq!(meshes.len(), 1, "one glTF mesh");
    assert_eq!(meshes[0]["primitives"].as_array().map(Vec::len), Some(2), "a primitive per material");
    let e = err("m = merge([])");
    assert!(e.contains("at least one part"), "{e}");
    let e = err("m = merge([box(1, 1, 1), 3])");
    assert!(e.contains("merge() takes parts"), "{e}");
}

#[test]
fn ellipsoid_and_capsule_are_closed_solids() {
    let mut s = strict_scene();
    run(
        &mut s,
        "egg = ellipsoid(1.5, 1.0, 2.0, segs=24, rings=12)\n\
         ball = ellipsoid(1)\n\
         pill = capsule(0.5, 2.0, segs=24, axis=x)\n\
         round = capsule(0.6, 0, segs=24)\n\
         post = capsule(r=1, h=4)\n",
    );
    for name in ["egg", "ball", "pill", "round", "post"] {
        let inv = MeshInvariants::compute(s.get_part(name).unwrap());
        assert!(inv.is_valid_solid(), "{name}: {inv:?}");
        assert_eq!(inv.genus, 0, "{name}");
    }
    let size = |n: &str| s.get_part(n).unwrap().aabb().size();
    let egg = size("egg");
    assert!((egg.x - 3.0).abs() < 1e-9 && (egg.y - 2.0).abs() < 0.05 && (egg.z - 4.0).abs() < 1e-9, "{egg:?}");
    // a capsule along x: body 2 + two radii 0.5 = 3 long, 1 wide
    let pill = size("pill");
    assert!((pill.x - 3.0).abs() < 1e-9 && pill.z <= 1.0 + 1e-9 && pill.z > 0.98, "{pill:?}");
    let post = size("post");
    assert!((post.z - 6.0).abs() < 1e-9, "{post:?}");
    assert!(err("e = ellipsoid(1, 0, 1)").contains("semi-axes must be finite and > 0"));
    let e = err("c = capsule(1, 2, axis=\"w\")");
    assert!(e.contains("axis must be x, y or z") && e.contains("usage: capsule("), "{e}");
    assert!(err("c = capsule(1, -2)").contains("body length h must be finite and >= 0"));
}

#[test]
fn compressed_glb_import_names_the_extension_and_the_fix() {
    let json = br#"{"asset":{"version":"2.0"},"extensionsRequired":["KHR_draco_mesh_compression"],"meshes":[]}"#;
    let mut chunk = json.to_vec();
    while chunk.len() % 4 != 0 {
        chunk.push(b' ');
    }
    let total = 12 + 8 + chunk.len() + 8;
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    glb.extend_from_slice(&chunk);
    glb.extend_from_slice(&0u32.to_le_bytes());
    glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    let e = codesculpt_core::import::read_glb_bytes(&glb).expect_err("a Draco GLB is refused");
    assert!(e.contains("KHR_draco_mesh_compression") && e.contains("gltf-transform copy"), "{e}");
}
