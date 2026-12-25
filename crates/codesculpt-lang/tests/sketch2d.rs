//! 2D sketches in CodeSculpt-Pipe (rect2d, circle2d, poly2d, slot2d, text2d, the 2D booleans,
//! offset2d / fillet2d / chamfer2d, the 2D moves, and the solids made from sketches), plus the
//! smooth_add / smooth_cut / smooth_intersect names for the seam fillet.

use codesculpt_core::{MeshInvariants, Scene};
use codesculpt_lang::{eval_script, op_usage_hint, spec_topic, Dialect, SPEC_PIPE};
use std::f64::consts::PI;

fn run(src: &str) -> Result<Scene, String> {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, src).map(|_| s)
}

fn solid(s: &Scene, name: &str) -> MeshInvariants {
    let inv = MeshInvariants::compute(s.get_part(name).expect("part exists"));
    assert!(inv.is_valid_solid() && inv.watertight && inv.non_manifold_edges == 0, "{name}: {inv:?}");
    inv
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn the_plate_example_is_a_watertight_plate_with_a_hole() {
    let s = run("plate = extrude2d(rect2d(60, 40) | fillet2d(6) | cut2d(circle2d(5, at=(20, 10))), 0, 5)").unwrap();
    let inv = solid(&s, "plate");
    assert_eq!(inv.genus, 1);
    // each rounded corner is 8 chords of a quarter circle of radius 6; the hole a 32-gon of radius 5
    let corner = 36.0 - 8.0 * 0.5 * 36.0 * (PI / 16.0).sin();
    let area = 60.0 * 40.0 - 4.0 * corner - 0.5 * 32.0 * 25.0 * (2.0 * PI / 32.0).sin();
    assert!(close(inv.volume, area * 5.0, 1e-6), "{} vs {}", inv.volume, area * 5.0);
    let bb = s.get_part("plate").unwrap().aabb();
    assert!(close(bb.min.x, -30.0, 1e-9) && close(bb.max.y, 20.0, 1e-9) && close(bb.max.z, 5.0, 1e-9));
}

#[test]
fn booleans_keep_holes_and_take_copies() {
    let s = run("a = extrude2d(rect2d(20, 20) | cut2d(circle2d(2), at=[(-5, -5), (5, -5), (5, 5), (-5, 5)]), 0, 1)\n\
                 b = extrude2d(union2d(rect2d(10, 2), rect2d(2, 10)), 0, 1)\n\
                 c = extrude2d(rect2d(10, 10) | intersect2d(rect2d(10, 10, at=(5, 5))), 0, 1)\n\
                 d = extrude2d([rect2d(4, 4), rect2d(4, 4, at=(4, 0))] | union2d(), 0, 1)\n\
                 e = extrude2d(ellipse(10, 5) | cut2d(circle2d(2)), 0, 1)")
    .unwrap();
    assert_eq!(solid(&s, "a").genus, 4);
    assert!(close(solid(&s, "b").volume, 36.0, 1e-9));
    assert!(close(solid(&s, "c").volume, 25.0, 1e-9));
    // touching squares join into one 8 x 4 block
    let d = solid(&s, "d");
    assert!(close(d.volume, 32.0, 1e-9) && d.components == 1);
    assert_eq!(solid(&s, "e").genus, 1);
}

#[test]
fn fillet_on_a_boolean_rounds_only_where_the_shapes_meet() {
    let s = run("l = rect2d(40, 8, at=(20, 4)) | union2d(rect2d(8, 30, at=(4, 15)), fillet=5)\n\
                 a = extrude2d(l, 0, 1)")
    .unwrap();
    // the L plus the fillet in its inner corner: r^2 less 8 chords of a quarter circle
    let want = 40.0 * 8.0 + 8.0 * 22.0 + 25.0 - 8.0 * 0.5 * 25.0 * (PI / 16.0).sin();
    assert!(close(solid(&s, "a").volume, want, 1e-6), "{} vs {want}", solid(&s, "a").volume);
}

#[test]
fn offset_fillet_and_chamfer_shape_the_outline() {
    let s = run("a = extrude2d(rect2d(10, 10) | offset2d(2), 0, 1)\n\
                 b = extrude2d(rect2d(10, 10) | offset2d(2, round=false), 0, 1)\n\
                 c = extrude2d(rect2d(10, 10) | offset2d(-2), 0, 1)\n\
                 d = extrude2d(rect2d(10, 10) | chamfer2d(1), 0, 1)\n\
                 e = extrude2d(rect2d(20, 10) | cut2d(rect2d(4, 6, at=(0, 3))) | fillet2d(1), 0, 1)")
    .unwrap();
    assert!(close(solid(&s, "a").volume, 100.0 + 40.0 * 2.0 + PI * 4.0, 0.1));
    assert!(close(solid(&s, "b").volume, 196.0, 1e-9));
    assert!(close(solid(&s, "c").volume, 36.0, 1e-9));
    assert!(close(solid(&s, "d").volume, 98.0, 1e-9));
    // the notch (5 deep inside) leaves 180; six convex corners lose a corner each, the notch's
    // two concave corners gain one each
    let corner = 1.0 - 8.0 * 0.5 * (PI / 16.0).sin();
    let e = solid(&s, "e").volume;
    assert!(close(e, 180.0 - 4.0 * corner, 1e-6), "{e}");
}

#[test]
fn moves_mirror_and_patterns() {
    let s = run("a = extrude2d(rect2d(2, 2, at=(3, 0)) | mirror2d(x), 0, 1)\n\
                 b = extrude2d(circle2d(1) | array2d(3, (4, 0)) | rot2d(90) | move2d(10, 0), 0, 1)\n\
                 c = extrude2d(circle2d(1) | radial2d(6, r=5), 0, 1)\n\
                 d = extrude2d(rect2d(2, 1) | scale2d(-2, 3), 0, 1)\n\
                 f = extrude2d(slot2d(10, 4, angle=90), 0, 1)")
    .unwrap();
    let a = solid(&s, "a");
    assert!(close(a.volume, 8.0, 1e-9) && a.components == 2);
    let bb = s.get_part("b").unwrap().aabb();
    assert!(close(bb.min.x, 9.0, 1e-9) && close(bb.max.y, 9.0, 1e-9));
    assert_eq!(solid(&s, "c").components, 6);
    assert!(close(solid(&s, "d").volume, 12.0, 1e-9));
    let f = s.get_part("f").unwrap().aabb();
    assert!(close(f.max.y - f.min.y, 14.0, 1e-9) && close(f.max.x - f.min.x, 4.0, 0.01));
}

#[test]
fn poly2d_fill_rules_and_text() {
    let s = run("a = extrude2d(poly2d([[(0, 0), (10, 0), (10, 10), (0, 10)], [(2, 2), (8, 2), (8, 8), (2, 8)]]), 0, 1)\n\
                 b = extrude2d(poly2d([(0, 0), (10, 10), (10, 0), (0, 10)], fill=\"nonzero\"), 0, 1)\n\
                 t = extrude2d(text2d(\"Bob\", height=10), 0, 1)")
    .unwrap();
    let a = solid(&s, "a");
    assert!(close(a.volume, 64.0, 1e-9) && a.genus == 1);
    assert!(close(solid(&s, "b").volume, 50.0, 1e-9));
    // B has two holes, o and b one each
    assert_eq!(solid(&s, "t").genus, 4);
}

#[test]
fn sketches_make_every_kind_of_solid() {
    let s = run("r = revolve(rect2d(4, 10, at=(12, 5)) | cut2d(circle2d(1, at=(12, 5))), segs=48)\n\
                 l = loft([(0, rect2d(20, 20) | cut2d(circle2d(5))), (20, circle2d(12) | cut2d(rect2d(6, 6)))])\n\
                 w = sweep(circle2d(3) | cut2d(circle2d(1.5)), [(0, 0, 0), (0, 0, 10), (10, 0, 20)])\n\
                 h = extrude2d(rect2d(10, 10), 0, 2, holes=[circle2d(2)])")
    .unwrap();
    let r = solid(&s, "r");
    // a ring with a buried round channel: two closed surfaces
    assert!(r.volume > 0.0);
    assert_eq!(solid(&s, "l").genus, 1);
    assert_eq!(solid(&s, "w").genus, 1);
    assert_eq!(solid(&s, "h").genus, 1);
}

#[test]
fn smooth_booleans_round_their_seam_and_stay_watertight() {
    let s = run("a = box(20, 20, 10) | smooth_cut(cyl(4, 20), 1.5)\n\
                 b = cyl(10, 20, segs=48) | smooth_intersect(sphere(12, segs=48), 1)\n\
                 c = smooth_add(box(10, 10, 10), cyl(3, 20), r=1)\n\
                 d = box(10, 10, 10) | add(cyl(3, 20), fillet=1)")
    .unwrap();
    assert_eq!(solid(&s, "a").genus, 1);
    solid(&s, "b");
    // smooth_add is add with fillet=: the same solid
    assert!(close(solid(&s, "c").volume, solid(&s, "d").volume, 1e-9));
    let tags = s.get_part("c").unwrap().tag_histogram();
    assert!(tags.contains_key("fillet"), "{tags:?}");
}

#[test]
fn errors_say_what_went_wrong_and_name_the_topic() {
    let err = |src: &str| run(src).expect_err(src);
    let e = err("a = extrude2d(poly2d([(0, 0), (10, 10), (10, 0), (0, 10)]), 0, 1)");
    assert!(e.contains("crosses itself at (5, 5)") && e.contains("fill=") && e.contains("topic sketch"), "{e}");
    let e = err("a = extrude2d(rect2d(10, 10) | cut2d(rect2d(20, 20)), 0, 1)");
    assert!(e.contains("nothing is left") && e.contains("topic sketch"), "{e}");
    let e = err("a = extrude2d(rect2d(10, 10) | intersect2d(circle2d(1, at=(30, 0))), 0, 1)");
    assert!(e.contains("do not overlap"), "{e}");
    let e = err("a = extrude2d(rect2d(10, 10) | offset2d(-6), 0, 1)");
    assert!(e.contains("nothing is left"), "{e}");
    let e = err("a = rect2d(10, 10) | move(1, 0, 0)");
    assert!(e.contains("2D sketch") && e.contains("extrude2d(s, z0, z1)") && e.contains("move2d"), "{e}");
    let e = err("a = box(1, 1, 1) | cut2d(rect2d(1, 1))");
    assert!(e.contains("got a mesh") && e.contains("topic sketch"), "{e}");
    let e = err("a = revolve(rect2d(10, 10))");
    assert!(e.contains("crosses the axis") && e.contains("topic sketch"), "{e}");
    let e = err("a = loft([(0, rect2d(10, 10)), (5, rect2d(10, 10) | cut2d(circle2d(2)))])");
    assert!(e.contains("same outlines and holes") && e.contains("topic sketch"), "{e}");
    let e = err("a = box(4, 4, 4) | smooth_add(cyl(1, 8))");
    assert!(e.contains("missing radius") && e.contains("smooth_add(b, r)") && e.contains("topic sketch"), "{e}");
    let e = err("a = extrude2d(rect2d(10, 10, rr=2), 0, 1)");
    assert!(e.contains("'rr'") && e.contains("rect2d(w, h=w"), "{e}");
    let e = err("a = extrude2d(fillet2d(), 0, 1)");
    assert!(e.contains("needs the sketch first"), "{e}");
}

#[test]
fn warnings_report_corners_and_sketches_left_unused() {
    let warnings = |src: &str| {
        let mut s = Scene::new();
        eval_script(&mut s, Dialect::Pipe, src).unwrap().warnings
    };
    let w = warnings("a = extrude2d(rect2d(10, 10) | fillet2d(8), 0, 1)");
    assert!(w.iter().any(|w| w.contains("4 corner(s) made smaller")), "{w:?}");
    let w = warnings("a = extrude2d(rect2d(10, 10) | union2d(rect2d(2, 2, at=(20, 0)), fillet=1), 0, 1)");
    assert!(w.iter().any(|w| w.contains("no corners where the two shapes meet")), "{w:?}");
    let w = warnings("a = rect2d(10, 10)");
    assert!(w.iter().any(|w| w.contains("'a' is a 2D sketch") && w.contains("topic sketch")), "{w:?}");
}

#[test]
fn a_def_may_still_use_a_sketch_name() {
    let s = run("def rect2d(w) = box(w, w, 1)\na = rect2d(3)").unwrap();
    assert!(close(solid(&s, "a").volume, 9.0, 1e-9));
}

#[test]
fn the_spec_lists_the_sketch_topic_and_its_recipes_run() {
    let line = SPEC_PIPE.lines().find(|l| l.starts_with("Topics (inspect):")).unwrap();
    assert!(line.contains("sketch(rect2d,circle2d,cut2d,fillet2d,smooth_add)"), "{line}");
    let topic = spec_topic("sketch").unwrap();
    for name in ["rect2d", "poly2d", "offset2d", "fillet2d", "chamfer2d", "radial2d", "smooth_cut", "revolve(s", "loft([(z, s)"] {
        assert!(topic.contains(name), "{name} missing from the sketch topic");
    }
    // every recipe line runs as written
    let recipes: Vec<String> = topic
        .lines()
        .skip_while(|l| !l.contains("Recipes:"))
        .skip(1)
        .flat_map(|l| l.split('`').skip(1).step_by(2).map(str::to_string).collect::<Vec<_>>())
        .collect();
    assert!(recipes.len() >= 3, "{recipes:?}");
    let s = run(&recipes.join("\n")).unwrap();
    for name in ["plate", "f", "b"] {
        solid(&s, name);
    }
    assert!(op_usage_hint("smooth_intersect").unwrap().contains("topic sketch"));
}
