//! Scene camera, lights and world (`camera()`, `light()`, `lights()`, `world()` in scripts):
//! the renders and exports that read them from the `Scene`.

use codesculpt_core::hdr;
use codesculpt_core::math::Vec3;
use codesculpt_core::mesh::PolyMesh;
use codesculpt_core::primitives::{make_box, make_sphere};
use codesculpt_core::stage::{load_env_map, CamPlace, LightKind, SceneCamera, SceneLight, World, WorldKind};
use codesculpt_core::studio::{self, StudioOpts};
use codesculpt_core::units::Unit;
use codesculpt_core::Scene;

fn boxed(size: f64, at: Vec3) -> PolyMesh {
    let mut b = make_box(size, size, size, 1);
    b.translate(at);
    b
}

fn scene_with(parts: &[(&str, PolyMesh)]) -> Scene {
    let mut s = Scene::new();
    for (name, m) in parts {
        s.set_part(*name, m.clone()).expect("valid part");
    }
    s
}

fn camera_at(eye: Vec3, look: Vec3) -> SceneCamera {
    SceneCamera { place: CamPlace::At(eye), look: Some(look), fov: 30.0, ..Default::default() }
}

/// Black surroundings and no floor: only the scene lights (or the map) light the parts.
fn black_world() -> World {
    World { kind: WorldKind::Color, color: Some([0.0; 3]), strength: 1.0, rotate: 0.0, backdrop: false }
}

fn point(name: &str, at: Vec3) -> SceneLight {
    SceneLight { at: Some(at), ..SceneLight::new(name, LightKind::Point) }
}

/// Raw RGB studio render of the whole scene through its stage.
fn studio_rgb(s: &Scene, o: &StudioOpts) -> Vec<u8> {
    let meshes: Vec<_> = s.part_names().iter().map(|n| std::sync::Arc::clone(s.get_part(n).expect("part"))).collect();
    let refs: Vec<&PolyMesh> = meshes.iter().map(|m| &**m).collect();
    let st = s.resolve_stage(&refs, o.width as f64 / o.height as f64).expect("stage resolves");
    studio::render_rgb_with(&refs, o, &st).expect("studio render")
}

fn lum(img: &[u8], w: usize, x: usize, y: usize) -> f64 {
    let i = (y * w + x) * 3;
    0.2126 * f64::from(img[i]) + 0.7152 * f64::from(img[i + 1]) + 0.0722 * f64::from(img[i + 2])
}

/// Mean luminance over a pixel rectangle `[x0, x1) x [y0, y1)`.
fn mean_lum(img: &[u8], w: usize, (x0, x1): (usize, usize), (y0, y1): (usize, usize)) -> f64 {
    let mut sum = 0.0;
    for y in y0..y1 {
        for x in x0..x1 {
            sum += lum(img, w, x, y);
        }
    }
    sum / ((x1 - x0) * (y1 - y0)) as f64
}

/// Middle of the extent of the pixels brighter than `min` (x, y).
fn bright_centre(img: &[u8], w: usize, h: usize, min: f64) -> (f64, f64) {
    let (mut lo, mut hi, mut n) = ((usize::MAX, usize::MAX), (0, 0), 0);
    for y in 0..h {
        for x in 0..w {
            if lum(img, w, x, y) > min {
                n += 1;
                lo = (lo.0.min(x), lo.1.min(y));
                hi = (hi.0.max(x), hi.1.max(y));
            }
        }
    }
    assert!(n > 20, "nothing bright in the image");
    ((lo.0 + hi.0) as f64 / 2.0, (lo.1 + hi.1) as f64 / 2.0)
}

#[test]
fn a_scene_without_camera_lights_or_world_renders_like_the_plain_renderers() {
    let m = boxed(20.0, Vec3::new(0.0, 0.0, 10.0));
    let s = scene_with(&[("a", m.clone())]);
    assert!(s.stage.is_empty());
    let o = StudioOpts { width: 64, height: 48, spp: 4, ..Default::default() };
    assert_eq!(s.render_studio_png_bytes(true, None, &o).unwrap(), studio::render_png(&[&m], &o).unwrap());
    assert_eq!(s.render_preview_scene_bytes(128).unwrap(), codesculpt_core::render::render_view_png_bytes(&m, 128, "quad").unwrap());
    assert_eq!(
        s.render_preview_scene_view_bytes(128, "iso").unwrap(),
        codesculpt_core::render::render_view_png_bytes(&m, 128, "iso").unwrap()
    );
    let glb = String::from_utf8_lossy(&s.export_scene_glb_bytes(true).unwrap()).into_owned();
    assert!(!glb.contains("KHR_lights_punctual") && !glb.contains("\"cameras\""), "no stage, nothing extra in the GLB");
    assert!(s.observe(0.0, None).text.lines().all(|l| !l.starts_with("scene:")), "no scene line without a stage");
}

#[test]
fn a_point_light_behind_the_part_leaves_the_visible_face_dark() {
    let m = boxed(20.0, Vec3::new(0.0, 0.0, 10.0));
    let mut s = scene_with(&[("a", m)]);
    s.stage.camera = Some(camera_at(Vec3::new(0.0, -120.0, 10.0), Vec3::new(0.0, 0.0, 10.0)));
    s.stage.world = Some(black_world());
    let o = StudioOpts { width: 64, height: 48, spp: 8, ..Default::default() };
    let face = |img: &[u8]| mean_lum(img, 64, (26, 38), (18, 30));
    s.stage.lights = vec![point("key", Vec3::new(0.0, -60.0, 10.0))];
    let lit = studio_rgb(&s, &o);
    s.stage.lights = vec![point("key", Vec3::new(0.0, 60.0, 10.0))];
    let behind = studio_rgb(&s, &o);
    assert!(face(&lit) > 60.0, "a light on the camera side lights the face: {}", face(&lit));
    assert!(face(&behind) < 8.0 && face(&lit) > face(&behind) + 50.0, "lit {} behind {}", face(&lit), face(&behind));
}

#[test]
fn the_camera_target_lands_in_the_image_centre() {
    // a part well away from the origin, seen from off to one side
    let target = Vec3::new(40.0, 25.0, 5.0);
    let mut s = scene_with(&[("a", boxed(10.0, target))]);
    s.stage.camera = Some(camera_at(Vec3::new(-30.0, -90.0, 60.0), target));
    s.stage.world = Some(black_world());
    s.stage.lights = vec![SceneLight { dir: Some(Vec3::new(-1.0, -1.5, 1.0)), ..SceneLight::new("sun", LightKind::Sun) }];
    let (w, h) = (90, 70);
    let img = studio_rgb(&s, &StudioOpts { width: w, height: h, spp: 4, ..Default::default() });
    let (cx, cy) = bright_centre(&img, w, h, 25.0);
    assert!((cx - w as f64 / 2.0).abs() < 2.5 && (cy - h as f64 / 2.0).abs() < 2.5, "studio part centre ({cx}, {cy})");

    // the raster preview uses the same camera by default (size x 7/9 size)
    let png = s.render_preview_scene_bytes(180).unwrap();
    let g = codesculpt_core::image_io::decode(&png).unwrap();
    assert_eq!((g.w, g.h), (180, 140));
    let bg = g.v[0];
    let (mut lo, mut hi) = ((usize::MAX, usize::MAX), (0, 0));
    for y in 0..g.h {
        for x in 0..g.w {
            if (g.v[y * g.w + x] - bg).abs() > 0.12 {
                lo = (lo.0.min(x), lo.1.min(y));
                hi = (hi.0.max(x), hi.1.max(y));
            }
        }
    }
    let (rx, ry) = ((lo.0 + hi.0) as f64 / 2.0, (lo.1 + hi.1) as f64 / 2.0);
    assert!((rx - 90.0).abs() < 4.0 && (ry - 70.0).abs() < 4.0, "raster part centre ({rx}, {ry}), box {lo:?}..{hi:?}");
    // an explicit view still gives the old sheet
    assert_eq!(
        s.render_preview_scene_view_bytes(128, "quad").unwrap(),
        codesculpt_core::render::render_view_png_bytes(&s.merged_scene_mesh().unwrap(), 128, "quad").unwrap()
    );
    assert!(Scene::new().render_preview_view_bytes(None, 64, "camera").is_err());
}

#[test]
fn a_framing_camera_fits_the_named_part() {
    let far = Vec3::new(60.0, 0.0, 5.0);
    let mut s = scene_with(&[("near", boxed(10.0, Vec3::new(0.0, 0.0, 5.0))), ("far", boxed(10.0, far))]);
    s.stage.camera = Some(SceneCamera { place: CamPlace::View("front"), part: Some("far".into()), ..Default::default() });
    s.stage.world = Some(black_world());
    s.stage.lights = vec![SceneLight { dir: Some(Vec3::new(0.2, -1.0, 0.5)), ..SceneLight::new("sun", LightKind::Sun) }];
    let (w, h) = (90, 70);
    let img = studio_rgb(&s, &StudioOpts { width: w, height: h, spp: 4, ..Default::default() });
    let (cx, cy) = bright_centre(&img, w, h, 25.0);
    assert!((cx - 45.0).abs() < 3.0 && (cy - 35.0).abs() < 4.0, "framed part centre ({cx}, {cy})");
    s.stage.camera.as_mut().unwrap().part = Some("nope".into());
    let e = s.resolve_stage(&[&**s.get_part("far").unwrap()], 1.0).unwrap_err().to_string();
    assert!(e.contains("unknown part") && e.contains("far") && e.contains("near"), "{e}");
}

/// The JSON chunk of a GLB.
fn glb_json(glb: &[u8]) -> serde_json::Value {
    let len = u32::from_le_bytes(glb[12..16].try_into().expect("GLB header")) as usize;
    serde_json::from_slice(&glb[20..20 + len]).expect("GLB JSON chunk")
}

/// Rotate `v` by the quaternion `q` = (x, y, z, w).
fn rotate(q: &serde_json::Value, v: Vec3) -> Vec3 {
    let f = |i: usize| q[i].as_f64().expect("quaternion number");
    let (u, w) = (Vec3::new(f(0), f(1), f(2)), f(3));
    let t = u.cross(v) * 2.0;
    v + t * w + u.cross(t)
}

fn vec_of(v: &serde_json::Value) -> Vec3 {
    let f = |i: usize| v[i].as_f64().expect("vector number");
    Vec3::new(f(0), f(1), f(2))
}

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).len() < 1e-6
}

#[test]
fn glb_carries_the_camera_and_lights_in_y_up_metres() {
    let mut s = scene_with(&[("a", boxed(20.0, Vec3::new(10.0, 0.0, 10.0)))]);
    s.unit = Unit::Millimeter;
    s.stage.camera = Some(camera_at(Vec3::new(10.0, -50.0, 20.0), Vec3::new(10.0, 0.0, 20.0)));
    s.stage.lights = vec![
        SceneLight { power: Some(100.0), ..point("key", Vec3::new(0.0, 0.0, 30.0)) },
        SceneLight { dir: Some(Vec3::Z), power: Some(3.0), ..SceneLight::new("sun", LightKind::Sun) },
        SceneLight { at: Some(Vec3::new(0.0, -40.0, 40.0)), power: Some(2.0), ..SceneLight::new("soft", LightKind::Area) },
    ];
    for glb in [s.export_scene_glb_bytes(true).unwrap(), s.export_part_glb_bytes(None).unwrap()] {
        let j = glb_json(&glb);
        assert!(j["extensionsUsed"].as_array().unwrap().iter().any(|e| e == "KHR_lights_punctual"));
        let nodes = j["nodes"].as_array().unwrap();
        let node = |name: &str| nodes.iter().find(|n| n["name"] == name).unwrap_or_else(|| panic!("no node {name}: {j}"));
        let in_scene = j["scenes"][0]["nodes"].as_array().unwrap();
        for name in ["camera", "light_key", "light_sun", "light_soft"] {
            let i = nodes.iter().position(|n| n["name"] == name).unwrap();
            assert!(in_scene.iter().any(|v| v.as_u64() == Some(i as u64)), "{name} is in the scene");
        }
        // camera: (10, -50, 20) mm Z-up = (0.01, 0.02, 0.05) m Y-up, looking along -Z (its own -Z)
        let cam = node("camera");
        assert!(close(vec_of(&cam["translation"]), Vec3::new(0.01, 0.02, 0.05)), "{cam}");
        assert!(close(rotate(&cam["rotation"], Vec3::new(0.0, 0.0, -1.0)), Vec3::new(0.0, 0.0, -1.0)), "{cam}");
        assert!(close(rotate(&cam["rotation"], Vec3::Y), Vec3::Y), "camera up is +Y: {cam}");
        let c = &j["cameras"][cam["camera"].as_u64().unwrap() as usize];
        assert_eq!(c["type"], "perspective");
        assert!((c["perspective"]["yfov"].as_f64().unwrap() - 30f64.to_radians()).abs() < 1e-9);
        assert!(close(vec_of(&cam["extras"]["codesculpt"]["target"]), Vec3::new(0.01, 0.02, 0.0)));

        let lights = j["extensions"]["KHR_lights_punctual"]["lights"].as_array().unwrap();
        let light = |node: &serde_json::Value| &lights[node["extensions"]["KHR_lights_punctual"]["light"].as_u64().unwrap() as usize];
        // point: 100 W -> candela (683 lm/W over 4 pi sr); (0, 0, 30) mm -> (0, 0.03, 0) m
        let key = node("light_key");
        assert!(close(vec_of(&key["translation"]), Vec3::new(0.0, 0.03, 0.0)), "{key}");
        let kl = light(key);
        assert_eq!(kl["type"], "point");
        assert!((kl["intensity"].as_f64().unwrap() - 100.0 * 683.0 / (4.0 * std::f64::consts::PI)).abs() < 1e-6, "{kl}");
        // sun straight overhead: directional, lux = strength, its -Z points down (-Y in glTF)
        let sun = node("light_sun");
        assert_eq!(light(sun)["type"], "directional");
        assert!((light(sun)["intensity"].as_f64().unwrap() - 3.0).abs() < 1e-9);
        assert!(close(rotate(&sun["rotation"], Vec3::new(0.0, 0.0, -1.0)), Vec3::new(0.0, -1.0, 0.0)), "{sun}");
        // area: a 90-degree spot aimed at the part, its size kept in extras
        let soft = node("light_soft");
        assert_eq!(light(soft)["type"], "spot");
        assert!(soft["extras"]["codesculpt"]["area"]["size_m"].is_array(), "{soft}");
        let aim = rotate(&soft["rotation"], Vec3::new(0.0, 0.0, -1.0));
        let to_part = (Vec3::new(0.01, 0.01, 0.0) - vec_of(&soft["translation"])).normalized();
        assert!(aim.dot(to_part) > 0.999, "area light aims at the part: {aim:?} vs {to_part:?}");
    }
    let note = s.stage_export_note(std::path::Path::new("x.glb")).unwrap();
    assert!(note.contains("soft") && note.contains("spot"), "{note}");
    assert!(s.stage_export_note(std::path::Path::new("x.stl")).is_none());
}

/// A map: black, with a bright square around `dir` (the horizon at azimuth 0 = +X when `dir` is
/// true), or uniform `value` everywhere.
fn map(width: usize, value: Option<f32>) -> Vec<u8> {
    let height = width / 2;
    let mut rgb = vec![0.0f32; width * height * 3];
    for y in 0..height {
        for x in 0..width {
            let i = (y * width + x) * 3;
            let c = match value {
                Some(v) => v,
                // u = 0.5 is +X; v = 0.5 the horizon
                None if (x as f64 + 0.5 - width as f64 * 0.5).abs() < width as f64 * 0.05
                    && (y as f64 + 0.5 - height as f64 * 0.5).abs() < height as f64 * 0.1 =>
                {
                    40.0
                }
                None => 0.0,
            };
            rgb[i..i + 3].copy_from_slice(&[c, c, c]);
        }
    }
    hdr::encode(width, height, &rgb, true)
}

fn hdri_world(bytes: &[u8], rotate: f64) -> World {
    let m = load_env_map("test.hdr", bytes).expect("map decodes");
    World { kind: WorldKind::Hdri(m), color: None, strength: 1.0, rotate, backdrop: false }
}

#[test]
fn hdr_rle_and_flat_files_decode_the_same() {
    let (w, h) = (40, 6);
    let rgb: Vec<f32> = (0..w * h * 3).map(|i| if i % 7 < 3 { 0.25 } else { (i % 11) as f32 * 3.5 }).collect();
    let (rle, flat) = (hdr::encode(w, h, &rgb, true), hdr::encode(w, h, &rgb, false));
    assert_ne!(rle, flat);
    let (a, b) = (hdr::decode(&rle).unwrap(), hdr::decode(&flat).unwrap());
    assert_eq!(a, b);
    assert_eq!((a.width, a.height), (w, h));
    assert!(hdr::decode(b"\x76\x2f\x31\x01rest").unwrap_err().contains(".exr"));
    assert!(hdr::decode(b"P6 2 2 255").unwrap_err().contains("Radiance"));
}

#[test]
fn a_uniform_map_lights_like_a_uniform_world_colour() {
    let m = make_sphere(10.0, 32, 16, 1);
    let mut s = scene_with(&[("a", m)]);
    s.stage.camera = Some(camera_at(Vec3::new(0.0, -80.0, 0.0), Vec3::ZERO));
    let o = StudioOpts { width: 48, height: 36, spp: 32, ..Default::default() };
    s.stage.world = Some(hdri_world(&map(32, Some(0.5)), 0.0));
    let from_map = studio_rgb(&s, &o);
    let srgb = |l: f64| if l <= 0.003_130_8 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
    s.stage.world = Some(World { kind: WorldKind::Color, color: Some([srgb(0.5); 3]), strength: 1.0, rotate: 0.0, backdrop: false });
    let from_colour = studio_rgb(&s, &o);
    let (part, corner) = (|img: &[u8]| mean_lum(img, 48, (19, 29), (13, 23)), |img: &[u8]| mean_lum(img, 48, (0, 4), (0, 4)));
    assert!((corner(&from_map) - corner(&from_colour)).abs() < 3.0, "background {} vs {}", corner(&from_map), corner(&from_colour));
    let (a, b) = (part(&from_map), part(&from_colour));
    assert!(a > 40.0 && (a - b).abs() < 0.06 * b, "part {a} (map) vs {b} (colour)");
}

#[test]
fn a_bright_spot_in_the_map_lights_the_side_facing_it_and_rotate_turns_it() {
    let m = make_sphere(10.0, 32, 16, 1);
    let mut s = scene_with(&[("a", m)]);
    s.stage.camera = Some(camera_at(Vec3::new(0.0, -80.0, 0.0), Vec3::ZERO));
    let o = StudioOpts { width: 48, height: 36, spp: 16, ..Default::default() };
    let bytes = map(64, None);
    let halves = |img: &[u8]| (mean_lum(img, 48, (14, 24), (12, 24)), mean_lum(img, 48, (24, 34), (12, 24)));
    s.stage.world = Some(hdri_world(&bytes, 0.0));
    let (left, right) = halves(&studio_rgb(&s, &o));
    assert!(right > left + 30.0, "the spot at +X lights the right half: left {left} right {right}");
    s.stage.world = Some(hdri_world(&bytes, 180.0));
    let turned = studio_rgb(&s, &o);
    let (left2, right2) = halves(&turned);
    assert!(left2 > right2 + 30.0, "turned 180 degrees it lights the left: left {left2} right {right2}");
    assert_eq!(turned, studio_rgb(&s, &o), "deterministic");
    // the same bytes are decoded once and shared
    let (a, b) = (load_env_map("a.hdr", &bytes).unwrap(), load_env_map("b.hdr", &bytes).unwrap());
    assert!(std::sync::Arc::ptr_eq(&a, &b));
}

#[test]
fn lit_renders_are_deterministic() {
    let mut s = scene_with(&[("a", boxed(20.0, Vec3::new(0.0, 0.0, 10.0)))]);
    s.unit = Unit::Millimeter;
    s.stage.camera = Some(SceneCamera { place: CamPlace::View("hero"), ..Default::default() });
    assert!(s.stage.apply_light_preset("studio").unwrap() >= 2);
    s.stage.lights.push(SceneLight { angle: Some(30.0), ..SceneLight::new("spot", LightKind::Spot) });
    s.stage.lights.push(SceneLight { at: Some(Vec3::new(30.0, -30.0, 30.0)), ..SceneLight::new("bulb", LightKind::Point) });
    s.stage.world = World::preset("sky");
    let o = StudioOpts { width: 48, height: 36, spp: 4, ..Default::default() };
    let a = s.render_studio_png_bytes(true, None, &o).unwrap();
    assert_eq!(a, s.render_studio_png_bytes(true, None, &o).unwrap());
    assert_ne!(a, studio::render_png(&[&**s.get_part("a").unwrap()], &o).unwrap(), "the stage changes the picture");
    let line = s.observe(0.0, None).text.lines().find(|l| l.starts_with("scene:")).map(str::to_string).unwrap();
    assert!(line.contains("camera hero") && line.contains("5 lights") && line.contains("world sky"), "{line}");
}
