//! `camera()`, `light()`, `lights()` and `world()`: parsing, errors, re-runs and the scene line.

use codesculpt_core::stage::{CamPlace, LightKind, WorldKind};
use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

const PARTS: &str = "units(\"mm\")\nbase = box(40, 30, 6, z0=0)\nknob = cyl(8, 14, z0=6)\n";

fn run(s: &mut Scene, src: &str) -> String {
    eval_script(s, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{src}\n-> {e}")).text
}

fn err(src: &str) -> String {
    let mut s = Scene::new();
    match eval_script(&mut s, Dialect::Pipe, &format!("{PARTS}{src}")) {
        Ok(_) => panic!("expected an error for: {src}"),
        Err(e) => e,
    }
}

fn scene_line(obs: &str) -> &str {
    obs.lines().find(|l| l.starts_with("scene:")).unwrap_or_else(|| panic!("no scene line in\n{obs}"))
}

#[test]
fn camera_light_and_world_set_the_scene() {
    let mut s = Scene::new();
    let obs = run(
        &mut s,
        &format!(
            "{PARTS}camera((80, -120, 60), (0, 0, 8), fov=30)\nlight(\"area\", at=(-60, -60, 90), power=2, size=(40, 30), name=\"key\")\n\
             light(\"spot\", at=(60, 40, 80), angle=35, color=(1, 0.8, 0.6))\nlight(\"sun\", dir=(1, -1, 2), strength=3, angle=2)\nworld(\"sky\", strength=0.8)\n"
        ),
    );
    let cam = s.stage.camera.as_ref().unwrap();
    assert!(matches!(cam.place, CamPlace::At(p) if p.x == 80.0 && p.y == -120.0));
    assert_eq!(cam.look.map(|l| l.z), Some(8.0));
    assert_eq!(cam.fov, 30.0);
    let names: Vec<&str> = s.stage.lights.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["key", "light1", "light2"], "unnamed lights are numbered in script order");
    assert_eq!(s.stage.lights[0].size, Some([40.0, 30.0]));
    assert_eq!(s.stage.lights[1].angle, Some(35.0));
    assert_eq!(s.stage.lights[2].kind, LightKind::Sun);
    assert_eq!(s.stage.lights[2].power, Some(3.0));
    let w = s.stage.world.as_ref().unwrap();
    assert!(matches!(w.kind, WorldKind::Sky) && (w.strength - 0.8).abs() < 1e-12);
    let line = scene_line(&obs);
    assert!(line.starts_with("scene: camera at=(80,-120,60) look=(0,0,8) fov=30 | 3 lights (area key 2 W, spot light1"), "{line}");
    assert!(line.contains("sun light2 3 W/m²") && line.ends_with("| world sky x0.8"), "{line}");
    assert_eq!(obs.lines().filter(|l| l.starts_with("scene:")).count(), 1, "one line: {obs}");
}

#[test]
fn rerunning_a_script_replaces_rather_than_adds() {
    let src = format!("{PARTS}camera(\"hero\")\nlights(\"studio\")\nlight(\"point\")\nlight(\"sun\", name=\"sun\")\nworld(\"white\")\n");
    let mut s = Scene::new();
    run(&mut s, &src);
    let first = (*s.stage).clone();
    assert_eq!(first.lights.len(), 5, "3 studio lights + 2: {:?}", first.lights.iter().map(|l| &l.name).collect::<Vec<_>>());
    let rev = s.revision();
    run(&mut s, &src);
    assert_eq!(*s.stage, first, "the same script gives the same stage");
    // a new preset replaces the old preset's lights but keeps the hand-made ones
    run(&mut s, "lights(\"rim\")");
    let names: Vec<&str> = s.stage.lights.iter().map(|l| l.name.as_str()).collect();
    assert!(names.contains(&"light1") && names.contains(&"sun") && !names.contains(&"key"), "{names:?}");
    assert!(s.revision() > rev);
    // the same name replaces in place
    run(&mut s, "light(\"spot\", name=\"sun\", angle=20)");
    assert_eq!(s.stage.lights.iter().filter(|l| l.name == "sun").count(), 1);
    assert_eq!(s.stage.lights.iter().find(|l| l.name == "sun").unwrap().kind, LightKind::Spot);
    // undo restores the stage with the parts
    s.undo().unwrap();
    assert_eq!(s.stage.lights.iter().find(|l| l.name == "sun").unwrap().kind, LightKind::Sun);
}

#[test]
fn del_removes_lights_camera_and_world() {
    let mut s = Scene::new();
    run(&mut s, &format!("{PARTS}camera(\"iso\")\nlight(\"area\", name=\"key\")\nlight(\"point\")\nworld(\"dark\")\n"));
    run(&mut s, "del(\"light:key\")");
    assert_eq!(s.stage.lights.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["light1"]);
    run(&mut s, "del(\"camera\")\ndel(\"world\")\ndel(\"light:*\")");
    assert!(s.stage.is_empty(), "{:?}", s.stage);
    assert!(scene_lines(&run(&mut s, "x = 1")).is_empty());
    let e = eval_script(&mut s, Dialect::Pipe, "del(\"light:nope\")").unwrap_err();
    assert!(e.contains("unknown light 'nope'"), "{e}");
    // lights("none") clears every light
    run(&mut s, "lights(\"product\")\nlight(\"sun\")");
    run(&mut s, "lights(\"none\")");
    assert!(s.stage.lights.is_empty());
    // a part called "camera" is still deleted as a part
    run(&mut s, "camera = box(1, 1, 1)\ncamera(\"top\")\ndel(\"camera\")");
    assert!(!s.part_names().contains(&"camera".to_string()) && s.stage.camera.is_some());
}

fn scene_lines(obs: &str) -> Vec<&str> {
    obs.lines().filter(|l| l.starts_with("scene:")).collect()
}

#[test]
fn errors_name_the_argument_and_list_the_choices() {
    let cases: &[(&str, &[&str])] = &[
        ("light(\"lamp\")", &["light()", "unknown light kind 'lamp'", "kinds: area, point, spot, sun"]),
        ("light()", &["missing light kind", "area, point, spot, sun"]),
        ("light(\"spot\", angle=200)", &["angle", "200"]),
        ("light(\"sun\", size=3)", &["sun has no size"]),
        ("light(\"point\", shape=\"disc\")", &["shape"]),
        ("light(\"area\", color=(255, 0, 0))", &["color", "0..1"]),
        ("light(\"area\", power=-1)", &["power"]),
        ("light(\"point\", colour=(1, 0, 0))", &["unknown keyword argument 'colour'", "color"]),
        ("lights(\"party\")", &["unknown lights preset 'party'", "studio, product, rim, outdoor, night"]),
        ("camera(\"side\")", &["unknown view 'side'", "iso, hero, front, back, left, right, top"]),
        ("camera((1, 2, 3), dir=(1, 0, 0))", &["not both at and dir"]),
        ("camera(\"iso\", fov=0)", &["fov", "1..170"]),
        ("camera(dir=(0, 0, 0))", &["dir"]),
        ("camera(part=\"lid\")", &["part 'lid' does not exist", "base", "knob"]),
        ("world(\"forest\")", &["unknown world preset 'forest'", "studio, dark, white, sky"]),
        ("world(hdri=\"x.exr\")", &["OpenEXR", ".hdr"]),
        ("world(rotate=30)", &["rotate"]),
        ("world(\"sky\", color=(1, 0, 0))", &["color"]),
        ("world(strength=-2)", &["strength"]),
    ];
    for (src, needles) in cases {
        let e = err(src);
        for n in *needles {
            assert!(e.contains(n), "{src} -> {e} (wanted '{n}')");
        }
    }
}

#[test]
fn old_shot_names_point_to_the_new_calls() {
    for src in ["sun()", "key = area_light(ev=1)", "spot_light(1)", "env(\"x.hdr\")"] {
        let e = err(src);
        assert!(e.contains("light(\"area\"|\"point\"|\"spot\"|\"sun\"") && e.contains("world("), "{src} -> {e}");
    }
    // a pipe op is not a light: lights set the scene, they do not modify a part
    let e = err("p = box(1,1,1) | light()");
    assert!(e.contains("light"), "{e}");
}

#[test]
fn hdri_worlds_load_through_the_asset_rules() {
    let (w, h) = (16, 8);
    let rgb: Vec<f32> = (0..w * h * 3).map(|i| 0.2 + (i % 5) as f32 * 0.1).collect();
    let bytes = codesculpt_core::hdr::encode(w, h, &rgb, true);
    // sandboxed (no file system): only attached assets load
    let mut s = Scene::new();
    s.allow_fs_import = false;
    let e = eval_script(&mut s, Dialect::Pipe, &format!("{PARTS}world(hdri=\"studio.hdr\")")).unwrap_err();
    assert!(e.contains("studio.hdr"), "{e}");
    s.assets.insert("studio.hdr".into(), bytes);
    let obs = run(&mut s, &format!("{PARTS}world(hdri=\"studio.hdr\", strength=2, rotate=90, backdrop=false)"));
    let world = s.stage.world.as_ref().unwrap();
    assert!(matches!(&world.kind, WorldKind::Hdri(m) if m.img.width == 16 && m.img.height == 8));
    assert!(!world.backdrop && world.rotate == 90.0 && world.strength == 2.0);
    assert!(scene_line(&obs).ends_with("world hdri studio.hdr 16x8 x2 no-floor"), "{obs}");
    // a positional .hdr path is the map too
    run(&mut s, "world(\"studio.hdr\")");
    assert!(matches!(s.stage.world.as_ref().unwrap().kind, WorldKind::Hdri(_)));
    // not a Radiance file
    s.assets.insert("bad.hdr".into(), b"P6 1 1 255 abc".to_vec());
    let e = eval_script(&mut s, Dialect::Pipe, "world(hdri=\"bad.hdr\")").unwrap_err();
    assert!(e.contains("world()") && e.contains("Radiance"), "{e}");
}

#[test]
fn presets_and_bare_calls_get_working_defaults() {
    let mut s = Scene::new();
    let obs = run(&mut s, &format!("{PARTS}camera(\"hero\")\nlights(\"product\")\nworld(\"white\")"));
    let line = scene_line(&obs);
    assert!(line.starts_with("scene: camera hero fov=35 | 3 lights (area key ~") && line.ends_with("| world white"), "{line}");
    // light("point") alone: placed and powered from the parts (auto power shows as ~)
    run(&mut s, "light(\"point\", name=\"bulb\")");
    let resolved = {
        let parts: Vec<_> = s.part_names().iter().map(|n| std::sync::Arc::clone(s.get_part(n).unwrap())).collect();
        let refs: Vec<&codesculpt_core::mesh::PolyMesh> = parts.iter().map(|m| &**m).collect();
        s.resolve_stage(&refs, 9.0 / 7.0).unwrap()
    };
    let bulb = resolved.lights.iter().find(|l| l.name == "bulb").unwrap();
    assert!(bulb.auto && bulb.power > 0.0 && bulb.pos.z > 20.0, "{bulb:?}");
    assert!((bulb.irradiance - codesculpt_core::stage::TARGET_IRRADIANCE).abs() < 1e-6, "{bulb:?}");
    let cam = resolved.camera.unwrap();
    assert!(cam.eye.y < -30.0 && cam.eye.z > 10.0, "hero looks from the front, a little above: {cam:?}");
    // camera(dir=) frames the scene from that side
    run(&mut s, "camera(dir=(1, 0, 0), fov=20)");
    let c = s.stage.camera.as_ref().unwrap();
    assert!(matches!(c.place, CamPlace::Dir(d) if d.x == 1.0) && c.fov == 20.0);
}
