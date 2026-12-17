//! Upstream #776: mat(), color() and vcolor() clamped out-of-range values without a word, so an
//! orange written on the 0-255 scale exported as yellow. They still clamp, and now say so.
use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};
use serde_json::Value;

fn warnings(src: &str) -> (Scene, Vec<String>) {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, src).expect("script evaluates");
    (s, obs.warnings)
}

fn glb_material(s: &Scene, part: &str) -> Value {
    let glb = s.export_part_glb_bytes(Some(part)).expect("glb export");
    let len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    let json: Value = serde_json::from_slice(&glb[20..20 + len]).expect("glb json");
    json["materials"][0].clone()
}

#[test]
fn mat_warns_for_every_clamped_value_and_still_clamps() {
    let (s, w) = warnings(
        "a = box(1,1,1) | mat(\"orange\", color=(255,128,0), metallic=3, roughness=-1, alpha=2, \
         emissive=(5,0,0), emissive_strength=-1, transmission=1.5, ior=5)",
    );
    let expected = [
        "line 1 ('a'): mat: color=(255, 128, 0) clamped to (1, 1, 0) (colour channels are 0..1; divide 0-255 values by 255)",
        "line 1 ('a'): mat: metallic=3 clamped to 1 (supported range 0..=1)",
        "line 1 ('a'): mat: roughness=-1 clamped to 0 (supported range 0..=1)",
        "line 1 ('a'): mat: alpha=2 clamped to 1 (supported range 0..=1)",
        "line 1 ('a'): mat: emissive=(5, 0, 0) clamped to (1, 0, 0) (emissive channels are 0..1; divide 0-255 values by 255, \
         or set brightness with emissive_strength=)",
        "line 1 ('a'): mat: emissive_strength=-1 clamped to 0 (supported range 0..)",
        "line 1 ('a'): mat: transmission=1.5 clamped to 1 (supported range 0..=1)",
        "line 1 ('a'): mat: ior=5 clamped to 3 (supported range 1..=3)",
    ];
    assert_eq!(w, expected);
    // a warning, not an error: the values are still clamped
    let m = &s.get_part("a").unwrap().materials[0];
    assert_eq!(m.color, [1.0, 1.0, 0.0, 1.0]);
    assert_eq!((m.metallic, m.roughness, m.transmission, m.ior, m.emissive_strength), (1.0, 0.0, 1.0, 3.0, 0.0));
    assert_eq!(m.emissive, [1.0, 0.0, 0.0]);
}

#[test]
fn clamped_values_reach_the_glb_as_before() {
    let (s, w) = warnings("a = box(1,1,1) | mat(\"orange\", color=(255,128,0), metallic=3, roughness=-1, emissive=(5,0,0))");
    assert_eq!(w.len(), 4, "{w:?}");
    let m = glb_material(&s, "a");
    let pbr = &m["pbrMetallicRoughness"];
    assert_eq!(pbr["baseColorFactor"], serde_json::json!([1.0, 1.0, 0.0, 1.0]));
    assert_eq!((pbr["metallicFactor"].as_f64(), pbr["roughnessFactor"].as_f64()), (Some(1.0), Some(0.0)));
    assert_eq!(m["emissiveFactor"], serde_json::json!([1.0, 0.0, 0.0]));
}

#[test]
fn color_and_vcolor_warn_with_their_line() {
    let (s, w) = warnings(
        "b = box(1,1,1) | color(255, 128, 0)\n\
         c = box(1,1,1) | color((-0.2, 0.5, 0.5, 1))\n\
         d = box(1,1,1) | color(0.5, 0.5, 0.5, alpha=3)\n\
         e = box(1,1,1)\n  | vcolor((255, 128, 0))\n\
         f = box(1,1,1) | bake_color(low=(0,0,0), high=(2,1,1), shadow=(-1,0,0), sun=(0,0,1))\n\
         g = vcolor(box(1,1,1), color=(1, 0, 0, 255))",
    );
    let expected = [
        "line 1 ('b'): color: rgb=(255, 128, 0) clamped to (1, 1, 0) (colour channels are 0..1; divide 0-255 values by 255)",
        "line 2 ('c'): color: rgba=(-0.2, 0.5, 0.5, 1) clamped to (0, 0.5, 0.5, 1) (colour channels are 0..1)",
        "line 3 ('d'): color: alpha=3 clamped to 1 (supported range 0..=1)",
        "line 5 ('e'): vcolor: color=(255, 128, 0) clamped to (1, 1, 0) (colour channels are 0..1; divide 0-255 values by 255)",
        "line 6 ('f'): bake_color: high=(2, 1, 1) clamped to (1, 1, 1) (colour channels are 0..1; divide 0-255 values by 255)",
        "line 6 ('f'): bake_color: shadow=(-1, 0, 0) clamped to (0, 0, 0) (colour channels are 0..1)",
        "line 7 ('g'): vcolor: color=(1, 0, 0, 255) clamped to (1, 0, 0, 1) (colour channels are 0..1; divide 0-255 values by 255)",
    ];
    assert_eq!(w, expected);
    assert_eq!(s.get_part("b").unwrap().materials[0].color, [1.0, 1.0, 0.0, 1.0]);
    let e = s.get_part("e").unwrap();
    assert!(e.faces.iter().flat_map(|f| &f.colors).all(|c| *c == [1.0, 1.0, 0.0, 1.0]));
}

#[test]
fn in_range_values_and_float_noise_stay_silent() {
    let (_, w) = warnings(
        "a = box(1,1,1) | mat(\"edge\", color=(0, 1, 0.3 - 0.1 - 0.2), metallic=1, roughness=0, alpha=1, \
         emissive=(1, 0, 1.0000001), emissive_strength=0, transmission=0, ior=1)\n\
         b = box(1,1,1) | mat(\"top\", color=(1, 1, 1, 1), metallic=0, roughness=1, alpha=0, transmission=1, ior=3)\n\
         c = box(1,1,1) | color(1, 0, 0.3 - 0.1 - 0.2) | color((0, 0, 0, 0))\n\
         d = box(1,1,1) | vcolor(low=(0,0,0), high=(1,1,1), shadow=(0,0,0), sun=(0,0,1))\n\
         e = box(1,1,1) | mat(\"plain\")",
    );
    assert!(w.is_empty(), "{w:?}");
}

#[test]
fn alpha_keyword_replaces_the_tuple_alpha_so_only_it_is_checked() {
    let (s, w) = warnings("a = box(1,1,1) | mat(\"glass\", color=(1, 1, 1, 9), alpha=0.5)\nb = box(1,1,1) | color((1, 1, 1, 9), alpha=0.5)");
    assert!(w.is_empty(), "{w:?}");
    assert_eq!(s.get_part("a").unwrap().materials[0].color[3], 0.5);
}

#[test]
fn a_loop_warns_once_per_line() {
    let (_, w) = warnings("_parts = [box(0.2,0.2,0.2, at=(i,0,0)) | color(200, 0, 0) for i in range(5)]\nx = union(_parts)");
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].starts_with("line 1") && w[0].contains("color: rgb=(200, 0, 0) clamped to (1, 0, 0)"), "{w:?}");
}
