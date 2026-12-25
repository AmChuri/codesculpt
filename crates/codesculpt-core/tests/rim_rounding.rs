//! Rounded rims on hollow parts: both edges of a thin wall round to a bullnose instead of the
//! whole fillet being squeezed to a sliver by the other rim.

use codesculpt_core::boolean::{
    boolean_op, check_self_intersections_with_witness, BoolOp, OverlapCheck, SELF_INTERSECTION_BUDGET,
};
use codesculpt_core::maker::{self, PotOpts};
use codesculpt_core::mesh::PolyMesh;
use codesculpt_core::ops::{bevel_edges_with_warning, round_top_rims};
use codesculpt_core::primitives::make_cylinder;
use codesculpt_core::selector::EdgeSelector;
use codesculpt_core::MeshInvariants;

fn clean(m: &PolyMesh) -> MeshInvariants {
    let inv = MeshInvariants::compute(m);
    assert!(inv.is_valid_solid(), "{inv:?}");
    let (c, at) = check_self_intersections_with_witness(m, SELF_INTERSECTION_BUDGET);
    assert_eq!(c, OverlapCheck::Clear, "self-intersection near {at:?}");
    inv
}

/// Area of the flat left on top.
fn top_cap_area(m: &PolyMesh) -> f64 {
    let zmax = m.aabb().max.z;
    (0..m.faces.len())
        .filter(|&fi| {
            m.face_normal(fi).z > 0.99 && m.faces[fi].verts.iter().all(|&v| (m.verts[v].z - zmax).abs() < 1e-9)
        })
        .map(|fi| m.face_area(fi))
        .sum()
}

#[test]
fn tray_rim_rounds_both_edges_of_the_wall() {
    let sharp = maker::tray(60.0, 40.0, 20.0, 2.0, 4.0, 2.0, 0.0, 1).unwrap();
    let s = clean(&sharp);
    // rim = wall / 2: a full bullnose, no clamping reported
    let (round, used) = round_top_rims(&sharp, 1.0, 6, 1).unwrap();
    assert!(used.is_none(), "{used:?}");
    let r = clean(&round);
    assert!((r.size[2] - 20.0).abs() < 1e-9 && (r.size[0] - 60.0).abs() < 1e-9, "{r:?}");
    // each unit of wall loses two corners of (1 - pi/4) r^2; the wall's mid line is ~187 mm long
    let lost = s.volume - r.volume;
    let expect = 2.0 * (1.0 - std::f64::consts::FRAC_PI_4) * 186.85;
    assert!((lost - expect).abs() < 0.1 * expect, "lost {lost} vs {expect}");
    // the flat on top is (almost) gone
    assert!(top_cap_area(&round) < 0.05 * top_cap_area(&sharp), "{} vs {}", top_cap_area(&round), top_cap_area(&sharp));
    // the recipe option gives the same part
    let rim = maker::tray(60.0, 40.0, 20.0, 2.0, 4.0, 2.0, 1.0, 1).unwrap();
    assert!((clean(&rim).volume - r.volume).abs() < 0.05 * lost, "{} vs {}", clean(&rim).volume, r.volume);
    // more than half the wall does not fit
    let e = maker::tray(60.0, 40.0, 20.0, 2.0, 4.0, 2.0, 1.5, 1).unwrap_err();
    assert!(e.contains("half the wall"), "{e}");
}

#[test]
fn top_rim_fillet_on_a_tray_is_a_real_rounding() {
    let tray = maker::tray(60.0, 40.0, 20.0, 2.0, 4.0, 2.0, 0.0, 1).unwrap();
    let before = MeshInvariants::compute(&tray).volume;
    // a radius under half the wall is used as asked (no 0.14 mm chamfer fallback)
    let (m, warn) = bevel_edges_with_warning(&tray, &EdgeSelector::TopRim, 0.5, 4, 1).unwrap();
    assert!(warn.is_none(), "{warn:?}");
    let after = clean(&m).volume;
    let expect = 2.0 * (1.0 - std::f64::consts::FRAC_PI_4) * 0.25 * 186.85;
    assert!(((before - after) - expect).abs() < 0.15 * expect, "{} vs {expect}", before - after);
    // a larger radius is clamped to the bullnose, and says so
    let (m, warn) = bevel_edges_with_warning(&tray, &EdgeSelector::TopRim, 3.0, 4, 1).unwrap();
    clean(&m);
    assert!(warn.as_deref().is_some_and(|w| w.contains("clamped to 0.9")), "{warn:?}");
    // the bottom edge rounds too, up to just under the floor
    let (m, warn) = bevel_edges_with_warning(&tray, &EdgeSelector::BottomRim, 1.0, 4, 1).unwrap();
    assert!(warn.is_none(), "{warn:?}");
    assert!(clean(&m).volume < before);
    // a one-segment chamfer works the same way
    let (m, _) = bevel_edges_with_warning(&tray, &EdgeSelector::TopRim, 0.6, 1, 1).unwrap();
    clean(&m);
}

#[test]
fn tube_pot_and_lidbox_rims() {
    // a tube: the outer edge of the top rounds; the bore rim is left sharp, and the warning says so
    // (upstream #839)
    let tube = boolean_op(&make_cylinder(10.0, 20.0, 64, 1), &make_cylinder(8.0, 30.0, 64, 1), BoolOp::Difference, None, 1)
        .unwrap();
    let before = clean(&tube).volume;
    let (m, warn) = bevel_edges_with_warning(&tube, &EdgeSelector::TopRim, 0.9, 4, 1).unwrap();
    assert!(warn.as_deref().is_some_and(|w| w.contains("top_rim skipped 1 hole rim")), "{warn:?}");
    assert!(clean(&m).volume < before);
    // a pot's flared lip: the walls lean, the rounding follows them
    let o = PotOpts { h: 40.0, d: 45.0, base: 27.0, neck: 29.25, lip: 2.0, belly: 0.45, wall: 2.0, segs: 64, rim: 0.0 };
    let pot = maker::pot(&o, 1).unwrap();
    let (m, _) = bevel_edges_with_warning(&pot, &EdgeSelector::TopRim, 0.4, 4, 1).unwrap();
    let r = clean(&m);
    assert!((r.size[2] - 40.0).abs() < 1e-9 && r.volume < MeshInvariants::compute(&pot).volume);
    // the recipe rounds the lip in its profile, hollow or solid
    let rim = clean(&maker::pot(&PotOpts { rim: 1.0, ..o }, 1).unwrap());
    assert!((rim.size[2] - 40.0).abs() < 1e-9);
    let solid = clean(&maker::pot(&PotOpts { rim: 3.0, wall: 0.0, ..o }, 1).unwrap());
    assert!(solid.volume < clean(&maker::pot(&PotOpts { wall: 0.0, ..o }, 1).unwrap()).volume);
    // lidbox: the box's rim
    let (b, l) = maker::lidbox(50.0, 40.0, 16.0, 2.0, 4.0, 6.0, 0.25, true, 1.0, 1).unwrap();
    clean(&b);
    clean(&l);
}
