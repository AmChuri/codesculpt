//! Ported from upstream Sculta 0.5 (058d7f4, 12e53c6): `ellipsoid()`, `capsule()`, `merge()`,
//! `| box_uv()`, `| offset()`, `conform()`, the data readers and PDF blueprints, plus the
//! compressed-GLB import diagnostic (#473).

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
fn box_uv_projects_world_scale_uvs_with_z_up_walls_and_has_a_functional_form() {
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
    assert!(e.contains("scale must be a number above 0") && e.contains("usage: box_uv(scale=1"), "{e}");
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

// ---- upstream 12e53c6: data import, offset/conform, PDF blueprints ----

fn sandboxed() -> Scene {
    let mut s = strict_scene();
    s.allow_fs_import = false;
    s
}

#[test]
fn load_csv_and_load_json_read_attached_assets_only() {
    let mut s = sandboxed();
    s.insert_asset("t.csv", b"w,d\n# a comment\n10, 4\n\"12\",5.5\n".to_vec());
    s.insert_asset("cfg.json", br#"{"box": {"w": 12, "d": 7}, "holes": [1.5, 2.5]}"#.to_vec());
    run(
        &mut s,
        "rows = load_csv(\"t.csv\", header=true)\nw = load_json(\"cfg.json\", key=\"box.w\")\nh = load_json(\"cfg.json\", key=\"holes.1\")\nb = box(rows[0][0], w, h)",
    );
    let bb = s.get_part("b").unwrap().aabb();
    assert!((bb.max.x - bb.min.x - 10.0).abs() < 1e-9, "{bb:?}");
    assert!((bb.max.y - bb.min.y - 12.0).abs() < 1e-9, "{bb:?}");
    assert!((bb.max.z - bb.min.z - 2.5).abs() < 1e-9, "{bb:?}");
    // A quoted number stays text, so it cannot size a box.
    let e = eval_script(&mut s, Dialect::Pipe, "rows = load_csv(\"t.csv\", header=true)\nx = box(rows[1][0], 1, 1)").unwrap_err();
    assert!(e.contains("number"), "{e}");
    // A key that is not there names the keys that are.
    let e = eval_script(&mut s, Dialect::Pipe, "v = load_json(\"cfg.json\", key=\"box.h\")").unwrap_err();
    assert!(e.contains("keys here: d, w"), "{e}");
    // No file access without an attached asset.
    let e = eval_script(&mut s, Dialect::Pipe, "r = load_csv(\"/etc/hosts\")").unwrap_err();
    assert!(e.contains("load_csv()"), "{e}");
}

#[test]
fn heightfield_builds_a_closed_relief_from_a_grid_or_an_asc_file() {
    let mut s = sandboxed();
    run(&mut s, "h = heightfield([[1, 2, 3], [2, 3, 4]], cell=2, base=0)");
    let h = s.get_part("h").unwrap();
    assert!(MeshInvariants::compute(h).is_valid_solid());
    let bb = h.aabb();
    assert!((bb.max.x - bb.min.x - 4.0).abs() < 1e-9 && (bb.max.y - bb.min.y - 2.0).abs() < 1e-9, "{bb:?}");
    assert!((bb.max.z - 4.0).abs() < 1e-9 && bb.min.z.abs() < 1e-9, "{bb:?}");
    s.insert_asset(
        "dem.asc",
        b"ncols 3\nnrows 2\nxllcorner 0\nyllcorner 0\ncellsize 5\nNODATA_value -9999\n1 2 -9999\n4 5 6\n".to_vec(),
    );
    run(&mut s, "d = heightfield(\"dem.asc\", z_scale=2)");
    let d = s.get_part("d").unwrap();
    assert!(MeshInvariants::compute(d).is_valid_solid());
    let bb = d.aabb();
    assert!((bb.max.x - bb.min.x - 10.0).abs() < 1e-9, "cell size comes from the file: {bb:?}");
    assert!((bb.max.z - 12.0).abs() < 1e-9, "{bb:?}");
    let e = err("h = heightfield([[1, 2], [3]])");
    assert!(e.contains("heightfield"), "{e}");
}

#[test]
fn offset_grows_and_shrinks_and_refuses_to_turn_inside_out() {
    let mut s = strict_scene();
    run(&mut s, "a = box(2, 2, 2) | offset(0.25)\nb = box(2, 2, 2) | offset(-0.25)\nc = offset(box(2, 2, 2), d=0.25)");
    let va = MeshInvariants::compute(s.get_part("a").unwrap()).volume;
    let vb = MeshInvariants::compute(s.get_part("b").unwrap()).volume;
    let vc = MeshInvariants::compute(s.get_part("c").unwrap()).volume;
    assert!((va - 2.5f64.powi(3)).abs() < 1e-6, "{va}");
    assert!((vb - 1.5f64.powi(3)).abs() < 1e-6, "{vb}");
    assert!((vc - va).abs() < 1e-9);
    assert!(MeshInvariants::compute(s.get_part("a").unwrap()).is_valid_solid());
    let e = err("a = box(2, 2, 2) | offset(-1.5)");
    assert!(e.contains("inside out"), "{e}");
    let e = err("a = box(2, 2, 2) | offset()");
    assert!(e.contains("offset("), "{e}");
}

#[test]
fn conform_lays_a_badge_onto_a_sphere() {
    let mut s = strict_scene();
    run(&mut s, "ball = sphere(3, 48)\nbadge = conform(rrect(2, 1.2, 0.3), onto=ball, t=0.2)");
    let badge = s.get_part("badge").unwrap();
    assert!(MeshInvariants::compute(badge).is_valid_solid());
    let bb = badge.aabb();
    assert!(bb.max.z > 2.8 && bb.max.z < 3.4, "badge sits on the top of the sphere: {bb:?}");
    // the walls follow the surface normals, so the top flares a little past 2 x 1.2
    assert!((bb.max.x - bb.min.x - 2.0).abs() < 0.2 && (bb.max.y - bb.min.y - 1.2).abs() < 0.2, "{bb:?}");
    let e = err("ball = sphere(1)\nb = conform(rrect(5, 5, 0.3), onto=ball)");
    assert!(e.contains("conform"), "{e}");
    let e = err("b = conform(rrect(1, 1, 0.1))");
    assert!(e.contains("onto"), "{e}");
}

#[test]
fn blueprint_pdf_is_a_one_page_document() {
    let mut s = strict_scene();
    run(&mut s, "b = box(20, 10, 5)");
    let pdf = codesculpt_core::export::export_mesh_bytes_with_unit(s.get_part("b").unwrap(), "pdf", codesculpt_core::Unit::Millimeter)
        .expect("pdf export");
    assert!(pdf.starts_with(b"%PDF-1.4"));
    assert!(pdf.ends_with(b"%%EOF\n"));
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(text.matches("/Type /Page ").count(), 1, "one page");
    assert!(text.contains("/Producer (CodeSculpt)"));
    // Deterministic: the same part gives the same bytes.
    let again = codesculpt_core::export::export_mesh_bytes_with_unit(s.get_part("b").unwrap(), "pdf", codesculpt_core::Unit::Millimeter).unwrap();
    assert_eq!(pdf, again);
}

// ---- upstream af60582: noise, scatter, deform("noise"), vcolor ramps, lint intents ----

#[test]
fn noise_is_seeded_smooth_and_in_range() {
    let mut s = strict_scene();
    run(
        &mut s,
        "a = noise(0, 0, 0, seed=7)\nb = noise(0, 0, 0, seed=7)\nc = noise(1, 2, 3, seed=7)\nd = noise(0.01, 0, 0, seed=7)\nassert a == b\nassert a != c\nassert a >= 0 and a <= 1 and c >= 0 and c <= 1\nassert abs(a - d) < 0.05",
    );
    // pinned values: the same bits on every target (the npm smoke test checks the WASM build)
    let a = s.get_scalar("a").unwrap();
    assert_eq!(a, codesculpt_core::deform::noise3(0.0, 0.0, 0.0, 7));
    let e = err("x = noise(0, seed=0.5)");
    assert!(e.contains("seed must be a whole number"), "{e}");
}

#[test]
fn deform_noise_roughens_a_dense_part_and_stays_closed() {
    let mut s = strict_scene();
    run(
        &mut s,
        "rock = icosphere(2, subdiv=3) | deform(\"noise\", amount=0.2, scale=1.2, octaves=4, seed=3)\nsame = icosphere(2, subdiv=3) | deform(\"noise\", 0.2, 1.2, 4, 3)",
    );
    let rock = s.get_part("rock").unwrap();
    assert!(MeshInvariants::compute(rock).is_valid_solid());
    let r: Vec<f64> = rock.verts.iter().map(|v| v.len()).collect();
    let (lo, hi) = r.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &x| (lo.min(x), hi.max(x)));
    assert!(lo >= 1.8 - 1e-9 && hi <= 2.2 + 1e-9 && hi - lo > 0.05, "{lo} {hi}");
    assert_eq!(rock.verts, s.get_part("same").unwrap().verts);
    let e = err("r = icosphere(1) | deform(\"noise\")");
    assert!(e.contains("needs amount="), "{e}");
    let e = err("r = icosphere(1) | deform(\"bend\", seed=2)");
    assert!(e.contains("seed= is for deform(\"noise\") only"), "{e}");
    let e = err("r = icosphere(1) | deform(\"noise\", amount=0.1, angle=3)");
    assert!(e.contains("not angle="), "{e}");
}

#[test]
fn scatter_places_seeded_points_on_the_surface() {
    let mut s = strict_scene();
    run(
        &mut s,
        "slab = box(10, 10, 2)\npts = scatter(slab, 12, seed=42, faces=\"top\")\nagain = scatter(slab, 12, seed=42, faces=\"top\")\nother = scatter(slab, 12, seed=43, faces=\"top\")\nassert len(pts) == 12\nassert pts == again\nassert pts != other\ninst(capsule(0.2, 0.4), at=pts, name=\"peg\")",
    );
    assert_eq!(s.total_instance_count(), 12);
    let e = err("b = box(1, 1, 1)\np = scatter(b, 600)");
    assert!(e.contains("over the limit"), "{e}");
    let e = err("p = scatter(3, 4)");
    assert!(e.contains("usage: scatter(part, n"), "{e}");
}

#[test]
fn vcolor_ramp_sets_colour_stops_by_height() {
    let mut s = strict_scene();
    run(&mut s, "slab = box(4, 4, 20, z0=0) | vcolor(ramp=[(0, (0.2, 0.6, 0.2)), (8, (0.8, 0.7, 0.4)), (8, (1, 0, 0)), (18, (0.95, 0.95, 0.95))])");
    let m = s.get_part("slab").unwrap();
    let (mut bottom, mut top) = (false, false);
    for f in &m.faces {
        for (&vi, col) in f.verts.iter().zip(&f.colors) {
            let z = m.verts[vi].z;
            if z < 0.01 {
                assert!((col[0] - 0.2).abs() < 1e-4 && (col[1] - 0.6).abs() < 1e-4, "{col:?}");
                bottom = true;
            } else if z > 19.99 {
                assert!((col[0] - 0.95).abs() < 1e-4 && (col[2] - 0.95).abs() < 1e-4, "{col:?}");
                top = true;
            }
        }
    }
    assert!(bottom && top);
    for (src, needle) in [
        ("p = box(1, 1, 1) | vcolor(ramp=[(0, (1, 0, 0))])", "at least 2 stops"),
        ("p = box(1, 1, 1) | vcolor(ramp=[(5, (1, 0, 0)), (2, (0, 1, 0))])", "must not decrease"),
        ("p = box(1, 1, 1) | vcolor(low=(0, 0, 0), high=(1, 1, 1), ramp=[(0, (0, 0, 0)), (1, (1, 1, 1))])", "not both"),
        ("p = box(1, 1, 1) | vcolor(ramp=[0, 1])", "(position, colour) stops"),
    ] {
        let e = err(src);
        assert!(e.contains(needle), "{needle}: {e}");
    }
}

#[test]
fn lint_intents_turn_meant_findings_into_info() {
    use codesculpt_core::{LintOptions, LintSeverity};
    let mut s = Scene::new();
    run(
        &mut s,
        "ground = box(10, 10, 1, z0=-1)\nrock = sphere(0.5, at=(0, 0, 0.2)) | intent(\"seated\")\nwall = box(20, 1, 5, at=(0, 0, 2.5))\ntrim = box(1, 1, 1, at=(0, 1.004, 2.5)) | intent(\"reveal\")\ncove = box(600, 400, 1, at=(0, -500, 0)) | intent(\"display\")",
    );
    let rep = s.lint(LintOptions::default());
    assert!(rep.clean, "{:?}", rep.findings);
    assert!(rep.findings.iter().all(|f| f.severity == LintSeverity::Info), "{:?}", rep.findings);
    assert!(rep.findings.iter().any(|f| f.code == "PART_INTERSECTION" && f.message.contains("intended: seated")));
    assert!(rep.findings.iter().any(|f| f.code == "THIN_WALL" && f.message.contains("intended: display")));
    // without an intent the same overlap still warns
    let mut bad = Scene::new();
    run(&mut bad, "a = box(2, 2, 2)\nb = box(2, 2, 2, at=(0.5, 0, 0))");
    let rep = bad.lint(LintOptions::default());
    assert!(!rep.clean);
    assert!(rep.findings.iter().any(|f| f.code == "PART_INTERSECTION" && f.severity == LintSeverity::Warn));
    let e = err("a = box(1, 1, 1) | intent(\"decor\")");
    assert!(e.contains("unknown intent 'decor'"), "{e}");
}

#[test]
fn noise_scatter_and_deform_noise_bits_are_pinned_for_wasm_parity() {
    // tests/npm_smoke.mjs runs the same script in the WASM build with the same numbers
    let mut s = strict_scene();
    run(
        &mut s,
        "assert noise(0.3, 1.7, 2.2, seed=5) == 0.3565228684440046\npts = scatter(box(10, 10, 2), 3, seed=42)\nassert pts[2][0] == -0.9995314680206118 and pts[2][1] == 2.785752141482342\nr = icosphere(2, subdiv=3) | deform(\"noise\", amount=0.2, scale=1.2, seed=3)",
    );
    assert_eq!(MeshInvariants::compute(s.get_part("r").unwrap()).volume, 33.161276484084134);
}

#[test]
fn rock_garden_example_runs_strict_and_lints_clean() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/scene/rock-garden.sculpt")).unwrap();
    let mut s = strict_scene();
    run(&mut s, &src);
    assert_eq!(s.total_instance_count(), 30);
    let rep = s.lint(codesculpt_core::LintOptions::default());
    assert!(rep.clean, "{:?}", rep.findings);
}
