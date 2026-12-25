//! bevel(..., shape=) profiles and the chord_tol() error budget for round primitives. From
//! upstream Sculta 7aabf02 (#898, #880), on our bevel paths and scene.

use codesculpt_core::primitives::{segs_for_chord_tol, MAX_CHORD_SEGS};
use codesculpt_core::{MeshInvariants, Observation, Scene};
use codesculpt_lang::{eval_script, Dialect};

fn run(src: &str) -> Result<(Scene, Observation), String> {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, src).map(|obs| (s, obs))
}

fn solid(s: &Scene, name: &str) -> MeshInvariants {
    let inv = MeshInvariants::compute(s.get_part(name).expect("part exists"));
    assert!(inv.is_valid_solid(), "{name}: {inv:?}");
    inv
}

#[test]
fn round_shape_is_the_old_bevel_point_for_point() {
    for sel in ["vertical", "top_rim", "outer_rim"] {
        let plain = run(&format!("p = box(20, 16, 8) | bevel({sel}, 2, segs=6)")).unwrap().0;
        let round = run(&format!("p = box(20, 16, 8) | bevel({sel}, 2, segs=6, shape=0.5)")).unwrap().0;
        assert_eq!(plain.get_part("p").unwrap().verts, round.get_part("p").unwrap().verts, "{sel}");
    }
    // the hollow-part rim path (tray) too
    let plain = run("p = tray(60, 40, 15) | fillet(top_rim, 1, segs=4)").unwrap().0;
    let round = run("p = tray(60, 40, 15) | fillet(top_rim, 1, segs=4, shape=0.5)").unwrap().0;
    assert_eq!(plain.get_part("p").unwrap().verts, round.get_part("p").unwrap().verts);
}

#[test]
fn shape_moves_the_profile_between_chamfer_and_square() {
    for sel in ["vertical", "top_rim", "bottom_rim", "outer_rim"] {
        let vol = |shape: f64| {
            let (s, obs) = run(&format!("p = box(30, 30, 10) | bevel({sel}, 3, segs=12, shape={shape})")).unwrap();
            assert!(obs.warnings.is_empty(), "{sel} {shape}: {:?}", obs.warnings);
            solid(&s, "p").volume
        };
        let (flat, round, square) = (vol(0.3), vol(0.5), vol(0.85));
        assert!(flat < round && round < square, "{sel}: {flat} {round} {square}");
        // a square-ish profile stays under the unbevelled box
        assert!(square < 9000.0, "{sel}: {square}");
    }
    // a tray's rim (rounded ring by ring) takes the shape as well
    let tray = |shape: f64| solid(&run(&format!("p = tray(60, 40, 15) | fillet(top_rim, 1, segs=6, shape={shape})")).unwrap().0, "p").volume;
    assert!(tray(0.3) < tray(0.5) && tray(0.5) < tray(0.8));
}

#[test]
fn shape_limits_and_selectors_that_keep_the_round_profile() {
    for bad in ["0", "1", "-0.2", "1.5"] {
        for op in ["bevel(vertical, 2, segs=4", "fillet(2"] {
            let e = run(&format!("p = box(20, 20, 10) | {op}, shape={bad})")).unwrap_err();
            assert!(e.contains("shape must be strictly between 0 and 1"), "{op} {bad}: {e}");
        }
    }
    let (s, obs) = run("p = box(20, 20, 20) | bevel(all, 2, segs=4, shape=0.7)").unwrap();
    solid(&s, "p");
    assert!(obs.warnings.iter().any(|w| w.contains("shape=0.7 applies to vertical, top_rim, bottom_rim and outer_rim")), "{:?}", obs.warnings);
    // chamfer has no profile to shape
    assert!(run("p = box(20, 20, 10) | chamfer(vertical, 1, shape=0.7)").unwrap_err().contains("shape"));
}

#[test]
fn rim_and_vertical_bevels_take_up_to_32_segments() {
    let (s, obs) = run("p = box(30, 30, 10) | bevel(vertical, 4, segs=20)").unwrap();
    assert!(obs.warnings.is_empty(), "{:?}", obs.warnings);
    // 4 corners of 21 points each
    assert_eq!(solid(&s, "p").verts, 2 * 4 * 21);
    let (_, obs) = run("p = box(30, 30, 10) | bevel(top_rim, 2, segs=40)").unwrap();
    assert!(obs.warnings.iter().any(|w| w.contains("segs=40 clamped to 32 (supported range 1..=32)")), "{:?}", obs.warnings);
    let (_, obs) = run("p = box(20, 20, 20) | bevel(all, 1, segs=12)").unwrap();
    assert!(obs.warnings.iter().any(|w| w.contains("segs=12 clamped to 8 (supported range 1..=8)")), "{:?}", obs.warnings);
}

#[test]
fn segment_count_for_a_chord_budget() {
    // sagitta r (1 - cos(pi / n)) <= tol
    let (n, capped) = segs_for_chord_tol(40.0, 0.01, 32, MAX_CHORD_SEGS);
    assert!(!capped);
    assert!(40.0 * (1.0 - (std::f64::consts::PI / n as f64).cos()) <= 0.01);
    assert!(40.0 * (1.0 - (std::f64::consts::PI / (n - 1) as f64).cos()) > 0.01);
    // the request is a floor; a loose budget keeps it
    assert_eq!(segs_for_chord_tol(1.0, 0.5, 32, MAX_CHORD_SEGS), (32, false));
    assert_eq!(segs_for_chord_tol(400.0, 1e-4, 32, MAX_CHORD_SEGS), (MAX_CHORD_SEGS, true));
    assert_eq!(segs_for_chord_tol(f64::NAN, 0.01, 32, MAX_CHORD_SEGS), (32, false));
}

#[test]
fn chord_tol_lifts_round_primitives_and_measures_them() {
    let (s, obs) = run("units(\"mm\")\nchord_tol(0.01)\n\
                        a = cyl(40, 10)\n\
                        b = box(100, 100, 5) | cut(cyl(3, 20))\n\
                        c = sphere(20)\n\
                        t = torus(30, 4)\n\
                        p = pipe(20, 18, 10)\n\
                        k = cone(30, 10, 20)")
    .unwrap();
    assert!(obs.ok, "{}", obs.text);
    for name in ["a", "b", "c", "t", "p", "k"] {
        solid(&s, name);
    }
    // a 40 mm circle needs 141 sides for 0.01 mm (32 by default)
    assert_eq!(solid(&s, "a").verts, 2 * 141);
    let kinds: Vec<(&str, &str)> = obs.chord_features.iter().map(|c| (c.part.as_str(), c.kind.as_str())).collect();
    assert!(kinds.contains(&("a", "shaft")) && kinds.contains(&("b", "bore")) && kinds.contains(&("p", "bore")), "{kinds:?}");
    assert!(obs.chord_features.iter().all(|c| c.met && c.achieved_dev <= 0.01 && c.target_tol == 0.01));

    // the JSON field is there only under chord_tol()
    let json = serde_json::to_value(&obs).unwrap();
    assert!(json["chord_features"].is_array());
    let (_, plain) = run("a = cyl(40, 10)").unwrap();
    assert!(serde_json::to_value(&plain).unwrap().get("chord_features").is_none());
}

#[test]
fn chord_tol_misses_fail_a_strict_run_and_say_why() {
    // made before the budget, at 32 sides
    let (_, obs) = run("units(\"mm\")\na = cyl(40, 10)\nchord_tol(0.01)\nb = cyl(5, 2)").unwrap();
    assert!(!obs.ok && obs.text.starts_with("ERR"), "{}", obs.text);
    assert!(obs.warnings.iter().any(|w| w.contains("chord_tol: 'a' shaft r=40.0000") && w.contains("make it after chord_tol() or give it more segs=")), "{:?}", obs.warnings);
    // a non-strict run reports the same, as a warning only
    let mut s = Scene::new();
    let obs = eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\na = cyl(40, 10)\nchord_tol(0.01)").unwrap();
    assert!(obs.ok && obs.chord_features.iter().any(|c| !c.met));

    // past 1024 sides: a warning with the deviation it does reach
    let (_, obs) = run("units(\"mm\")\nchord_tol(0.0001)\nb = cyl(400, 10)").unwrap();
    assert!(obs.warnings.iter().any(|w| w.contains("needs more than 1024 segments")), "{:?}", obs.warnings);
    assert!(!obs.ok);

    // 0 turns it off; a negative budget is an error
    let (_, obs) = run("units(\"mm\")\nchord_tol(0.01)\nchord_tol(0)\na = cyl(40, 10)").unwrap();
    assert!(obs.ok && obs.chord_features.is_empty());
    assert!(run("chord_tol(-1)").unwrap_err().contains("the tolerance must be >= 0"));
    assert!(run("chord_tol()").unwrap_err().contains("topic maker"));
}

#[test]
fn without_chord_tol_segment_limits_are_unchanged() {
    for (src, part, verts, warn) in [
        ("p = cyl(1, 1, segs=500)", "p", 256, "cyl: segs=500 clamped to 128"),
        ("p = cone(1, 0.5, 1, segs=300)", "p", 256, "cone: segs=300 clamped to 128"),
        ("p = pipe(1, 0.8, 1, segs=200)", "p", 512, "pipe: segs=200 clamped to 128"),
    ] {
        let (s, obs) = run(src).unwrap();
        assert_eq!(solid(&s, part).verts, verts, "{src}");
        assert!(obs.warnings.iter().any(|w| w.contains(warn)), "{src}: {:?}", obs.warnings);
    }
    let (s, obs) = run("p = sphere(1, segs=200, rings=100)").unwrap();
    // 96 sectors x 47 inner rings + 2 poles
    assert_eq!(solid(&s, "p").verts, 96 * 47 + 2);
    assert!(obs.warnings.iter().any(|w| w.contains("rings=100 clamped to 48")), "{:?}", obs.warnings);
    let (s, _) = run("p = torus(3, 1, segs=200, rings=90)").unwrap();
    assert_eq!(solid(&s, "p").verts, 96 * 48);
    // the compact dialect keeps its limits too
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Compact, "new p cyl 1 1 500").unwrap();
    assert_eq!(s.get_part("p").unwrap().verts.len(), 256);
}
