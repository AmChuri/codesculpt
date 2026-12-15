use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, spec_topic, Dialect};

fn part_bbox(s: &Scene, name: &str) -> ([f64; 3], [f64; 3]) {
    let bb = s.get_part(name).expect("part").aabb();
    ([bb.min.x, bb.min.y, bb.min.z], [bb.max.x, bb.max.y, bb.max.z])
}

#[test]
fn lay_flat_puts_a_part_on_its_best_face_at_z0() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let src = "units(\"mm\")\n\
        plate = box(40, 3, 20) | move(0, 0, 25) | lay_flat()\n\
        tag = plaque(60, 20) | rot(90, 0, 0) | lay_flat()\n\
        lid = cone(15, 5, 4) | rot(180, 0, 0) | move(0, 0, 9) | lay_flat()\n\
        same = box(10, 10, 2) | move(0, 0, 4) | lay_flat()\n\
        f = lay_flat(box(2, 30, 10))";
    eval_script(&mut s, Dialect::Pipe, src).expect("script evaluates");
    let (mn, mx) = part_bbox(&s, "plate");
    assert!(mn[2].abs() < 1e-9 && (mx[2] - 3.0).abs() < 1e-6, "plate {mn:?} {mx:?}");
    let (mn, mx) = part_bbox(&s, "tag");
    assert!(mn[2].abs() < 1e-9 && mx[2] - mn[2] < 3.0, "tag lies flat: {mn:?} {mx:?}");
    // cone stood on its narrow end has 45+ deg overhang; lay_flat turns it wide-end down
    let lid = s.get_part("lid").expect("lid");
    let wide_low = lid.verts.iter().filter(|v| v.z.abs() < 1e-6).map(|v| v.x.hypot(v.y)).fold(0.0, f64::max);
    assert!((wide_low - 15.0).abs() < 0.1, "wide end on the bed, r={wide_low}");
    let (mn, mx) = part_bbox(&s, "same");
    assert!(mn[2].abs() < 1e-9 && (mx[2] - 2.0).abs() < 1e-9, "already flat only drops: {mn:?} {mx:?}");
    let (mn, mx) = part_bbox(&s, "f");
    assert!((mx[2] - mn[2] - 2.0).abs() < 1e-6, "functional form works: {mn:?} {mx:?}");
}

#[test]
fn lay_flat_rests_a_curved_part_on_its_least_overhang_side_and_says_so() {
    let mut s = Scene::new();
    let src = "units(\"mm\")\negg = sphere(10) | scale(1, 1, 2) | move(0, 0, 30) | lay_flat()";
    // The eval's notes are in its observation (the scene clears them after each eval).
    let obs = eval_script(&mut s, Dialect::Pipe, src).expect("script evaluates");
    let (mn, mx) = part_bbox(&s, "egg");
    assert!(mn[2].abs() < 1e-9 && mx[2] - mn[2] < 21.0, "lies on its side: {mn:?} {mx:?}");
    assert!(obs.text.contains("lay_flat: no flat face"), "{}", obs.text);

    let mut s = Scene::new();
    let obs = eval_script(&mut s, Dialect::Pipe, "b = box(4, 1, 2) | lay_flat()").expect("box");
    assert!(!obs.text.contains("lay_flat"), "no note for flat parts: {}", obs.text);
}

#[test]
fn lay_flat_rejects_arguments_and_is_documented() {
    let mut s = Scene::new();
    let err = eval_script(&mut s, Dialect::Pipe, "a = box(1,1,1) | lay_flat(2)").expect_err("no args");
    assert!(err.contains("at most 0 positional"), "{err}");
    let err = eval_script(&mut s, Dialect::Pipe, "a = box(1,1,1) | lay_flat(face=1)").expect_err("no kwargs");
    assert!(err.contains("face"), "{err}");
    assert!(spec_topic("maker").expect("maker").contains("lay_flat()"));
}

/// A shelf bracket (60 x 60 side with a triangular window, 45 deg brace, two bolt holes through the
/// leg) flipped onto its brace when the holes grew from 3.6 to 4.0 mm: the side was scored by its
/// raw face area (window excluded) against the brace's solid face, and the bigger holes' down-facing
/// halves tipped it. Holes in a resting face now count as part of it, so every size picks the side.
#[test]
fn lay_flat_bracket_ignores_holes_in_its_resting_face() {
    for r in [1.5, 1.8, 2.0, 2.2, 2.5] {
        let src = format!(
            "units(\"mm\")\n\
             _s = extrude2d([(0, 0), (8, 0), (60, 52), (60, 60), (0, 60)], -10, 10, holes=[[(8, 14), (8, 52), (46, 52)]])\n\
             bracket = _s | rot(90, 0, 90) | cut(cyl({r}, 30, axis=y, at=[(0, 4, 22), (0, 4, 44)])) | lay_flat()"
        );
        let mut s = Scene::new();
        s.strict_manifold = true;
        eval_script(&mut s, Dialect::Pipe, &src).unwrap_or_else(|e| panic!("r={r}: {e}"));
        let (mn, mx) = part_bbox(&s, "bracket");
        let size = [mx[0] - mn[0], mx[1] - mn[1], mx[2] - mn[2]];
        assert!(
            (size[0] - 60.0).abs() < 1e-6 && (size[1] - 60.0).abs() < 1e-6 && (size[2] - 20.0).abs() < 1e-6,
            "r={r}: rests on the 60 x 60 side, got size {size:?}"
        );
    }
}
