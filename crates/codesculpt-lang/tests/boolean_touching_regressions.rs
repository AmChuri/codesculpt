//! Regressions from the #377 port (exact booleans for solids touching at an edge or vertex).
//!
//! Conforming touching edges split an ordinary seam where nothing touches, and the seam repairs
//! after it could no longer close a slot pocket next to a row of drilled holes (non-manifold under
//! `--strict`). Both scripts below failed in CodeSculpt 0.5.0 and pass at the fork point.

use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

fn strict(src: &str) -> Scene {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{e}"));
    s
}

#[test]
fn slot_pocket_then_row_of_holes_stays_closed() {
    let s = strict(
        "p = box(10, 6, 2, z0=0)\n\
         p = p | cut(box(0.25, 4, 1, at=(3.60, 0, 1.8)))\n\
         p = p | cut(cyl(0.2, 3, at=(4.5, -0.85, 1)))\n\
         p = p | cut(cyl(0.2, 3, at=(4.5, -0.30, 1)))\n\
         p = p | cut(cyl(0.2, 3, at=(4.5, 0.25, 1)))",
    );
    let inv = s.get_invariants("p").unwrap();
    assert!(inv.is_valid_solid(), "{inv:?}");
    assert_eq!(inv.genus, 3, "{inv:?}");
    // 120 - slot 0.25 x 4 x 0.7 - three polygonal r=0.2 bores through 2 mm
    assert!((inv.volume - 118.551).abs() < 2e-3, "{}", inv.volume);
}

#[test]
fn milling_chain_of_slots_and_bores_stays_closed() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../bench/csg/mill_slots_bores.sculpt"))
        .expect("bench script");
    let s = strict(&src);
    let inv = s.get_invariants("p").unwrap();
    assert!(inv.is_valid_solid(), "{inv:?}");
    assert!((inv.volume - 103.503).abs() < 2e-3, "{}", inv.volume);
}
