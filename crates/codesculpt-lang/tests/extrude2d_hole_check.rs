//! Upstream Sculta issue #775: `extrude2d(..., holes=)` did not check its holes. A hole outside
//! the outline, touching it, or two overlapping holes built a broken solid, and `--strict`
//! blamed it on a cutter, bevel, shell or solidify the script did not have. The holes are now
//! checked first, and the error names the hole and what to do.

use codesculpt_core::invariants::MeshInvariants;
use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

const SQUARE: &str = "[(0,0),(4,0),(4,4),(0,4)]";
const INSIDE: &str = "must lie strictly inside the outline (it touches, crosses or lies outside it)";
const APART: &str = "overlap or touch; merge them into one hole or move them apart";

fn eval(outline: &str, holes: &str, strict: bool) -> Result<MeshInvariants, String> {
    let mut scene = Scene::new();
    scene.strict_manifold = strict;
    let src = format!("a = extrude2d({outline}, 0, 1, holes={holes})");
    eval_script(&mut scene, Dialect::Pipe, &src).map(|obs| obs.parts["a"].clone())
}

/// The error with and without `--strict` (the same: the holes are checked before any mesh).
fn err(outline: &str, holes: &str) -> String {
    let [strict, loose] = [true, false].map(|strict| match eval(outline, holes, strict) {
        Ok(inv) => panic!("holes={holes} (strict={strict}) should fail, built {inv:?}"),
        Err(e) => e,
    });
    assert_eq!(strict, loose);
    strict
}

#[test]
fn issue_775_hole_outside_the_outline() {
    let e = err(SQUARE, "[[(5,5),(6,5),(6,6),(5,6)]]");
    assert_eq!(e, format!("line 1: extrude2d(): hole 0 {INSIDE}"));
    // a hole round the whole outline is outside it too
    let e = err(SQUARE, "[[(-1,-1),(5,-1),(5,5),(-1,5)]]");
    assert!(e.ends_with(&format!("hole 0 {INSIDE}")), "{e}");
}

#[test]
fn issue_775_hole_touching_or_crossing_the_outline() {
    // an edge on the outline
    let e = err(SQUARE, "[[(0,1),(1,1),(1,2),(0,2)]]");
    assert_eq!(e, format!("line 1: extrude2d(): hole 0 {INSIDE}"));
    // one vertex on the outline, a vertex on an outline vertex, and a hole that crosses it
    for h in ["[(0,2),(1,1.5),(1,2.5)]", "[(0,0),(1,0.5),(0.5,1)]", "[(3,1),(5,1),(5,2),(3,2)]"] {
        let e = err(SQUARE, &format!("[[(1,3),(2,3),(2,3.5)], {h}]"));
        assert!(e.ends_with(&format!("hole 1 {INSIDE}")), "{h}: {e}");
    }
}

#[test]
fn issue_775_overlapping_holes() {
    let e = err(SQUARE, "[[(1,1),(2.5,1),(2.5,2),(1,2)],[(2,1),(3,1),(3,2),(2,2)]]");
    assert_eq!(e, format!("line 1: extrude2d(): holes 0 and 1 {APART}"));
    // sharing an edge or a single corner is touching
    let e = err(SQUARE, "[[(1,1),(2,1),(2,2),(1,2)],[(2,1),(3,1),(3,2),(2,2)]]");
    assert!(e.ends_with(&format!("holes 0 and 1 {APART}")), "{e}");
    let e = err(SQUARE, "[[(0.5,0.5),(1,0.5),(1,1)],[(1,1),(2,1),(2,2),(1,2)],[(2.5,2.5),(3,2.5),(3,3)]]");
    assert!(e.ends_with(&format!("holes 0 and 1 {APART}")), "{e}");
}

#[test]
fn nested_hole_counts_as_overlapping() {
    let e = err(SQUARE, "[[(0.5,0.5),(3.5,0.5),(3.5,3.5),(0.5,3.5)],[(1,1),(2,1),(2,2),(1,2)]]");
    assert_eq!(e, format!("line 1: extrude2d(): holes 0 and 1 {APART}"));
    // the inner hole first
    let e = err(SQUARE, "[[(1,1),(2,1),(2,2),(1,2)],[(3,3),(3.5,3),(3.5,3.5)],[(0.5,0.5),(3.5,0.5),(3.5,2.5),(0.5,2.5)]]");
    assert!(e.ends_with(&format!("holes 0 and 2 {APART}")), "{e}");
}

#[test]
fn a_hole_off_the_outline_is_reported_before_overlapping_holes() {
    let e = err(SQUARE, "[[(1,1),(2,1),(2,2),(1,2)],[(1.5,1.5),(2.5,1.5),(2.5,2.5)],[(9,9),(10,9),(10,10)]]");
    assert!(e.ends_with(&format!("hole 2 {INSIDE}")), "{e}");
}

#[test]
fn valid_holes_still_extrude() {
    // A concave outline; a hole in the notch of an L-shaped hole (inside its box, not inside it);
    // holes 0.001 apart from each other and from the outline, one just under the outline's notch.
    let outline = "[(0,0),(10,0),(10,10),(5,6),(0,10)]";
    let holes = [
        "[(1,1),(4,1),(4,2),(2,2),(2,4),(1,4)]",
        "[(2.5,2.5),(3.5,2.5),(3.5,3.5),(2.5,3.5)]",
        "[(4.001,1),(5,1),(5,2),(4.001,2)]",
        "[(8,0.001),(9,0.001),(9,1),(8,1)]",
        "[(4.9,3),(5.1,3),(5,5.9)]",
    ];
    let inv = eval(outline, &format!("[{}]", holes.join(",")), true).unwrap_or_else(|e| panic!("{e}"));
    assert!(inv.watertight && inv.non_manifold_edges == 0 && inv.boundary_edges == 0, "{inv:?}");
    assert_eq!(inv.genus, 5, "one tunnel per hole");
    let want = 80.0 - (5.0 + 1.0 + 0.999 + 0.999 + 0.29);
    assert!((inv.volume - want).abs() < 1e-6, "volume {} vs {want}", inv.volume);
}

#[test]
fn a_wall_too_thin_to_build_is_named() {
    // A hole 1e-6 from a 10 wide outline built, but --strict took its wall and the outline's for
    // one face passing through the other and blamed a bevel, shell or solidify.
    const THIN: &str = "the wall is too thin to build (keep holes at least 1.0e-5 from the outline and from each other)";
    let square = "[(0,0),(10,0),(10,10),(0,10)]";
    let e = err(square, "[[(8,0.000001),(9,0.000001),(9,1),(8,1)]]");
    assert_eq!(e, format!("line 1: extrude2d(): hole 0 is 1.0e-6 from the outline; {THIN}"));
    // a concave outline with the tip of a second hole under its notch
    let e = err("[(0,0),(10,0),(10,10),(5,6),(0,10)]", "[[(1,1),(2,1),(2,2),(1,2)],[(4.9,3),(5.1,3),(5,5.999999)]]");
    assert_eq!(e, format!("line 1: extrude2d(): hole 1 is 1.0e-6 from the outline; {THIN}"));
    let e = err(square, "[[(2,2),(3,2),(3,3),(2,3)],[(3.0000005,2),(4,2),(4,3),(3.0000005,3)]]");
    assert_eq!(e, format!("line 1: extrude2d(): holes 0 and 1 are 5.0e-7 apart; {THIN}"));
    // the limit is 1e-6 of the part's largest size: twice it builds and passes --strict
    let inv = eval(square, "[[(8,0.00002),(9,0.00002),(9,1),(8,1)]]", true).unwrap_or_else(|e| panic!("{e}"));
    assert!(inv.watertight && inv.non_manifold_edges == 0 && inv.boundary_edges == 0, "{inv:?}");
    assert!((inv.volume - 99.00002).abs() < 1e-9, "volume {}", inv.volume);
}
