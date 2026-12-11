//! One `cut()` whose tool is a single instanced mesh of many holes (`cyl(..., at=[...])`) on a
//! large plate. Run as one boolean, every plate face met hundreds of tool pieces at once and the
//! result was non-manifold under `--strict` from about 70 holes on (issue #193 follow-up); the
//! disjoint pieces now go through the batched, localized path.

use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

fn grid(n: i32, pitch: i32) -> String {
    let half = (n - 1) * pitch / 2;
    let mut pts = Vec::new();
    for i in 0..n {
        for j in 0..n {
            pts.push(format!("({},{},0)", i * pitch - half, j * pitch - half));
        }
    }
    pts.join(",")
}

#[test]
fn four_hundred_instanced_holes_in_one_cut_stay_closed_and_exact() {
    let src = format!("units(\"mm\")\nplate = box(400,400,5) | cut(cyl(3, 20, at=[{}]))", grid(20, 20));
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, &src).unwrap_or_else(|e| panic!("{e}"));
    let inv = s.get_invariants("plate").unwrap();
    assert!(inv.is_valid_solid(), "{inv:?}");
    assert_eq!(inv.genus, 400, "{inv:?}");

    // Same holes cut through the batched `cut(tool, at=[...])` form: same solid.
    let src2 = format!("units(\"mm\")\nplate = box(400,400,5) | cut(cyl(3, 20), at=[{}])", grid(20, 20));
    let mut s2 = Scene::new();
    s2.strict_manifold = true;
    eval_script(&mut s2, Dialect::Pipe, &src2).unwrap_or_else(|e| panic!("{e}"));
    let inv2 = s2.get_invariants("plate").unwrap();
    assert!((inv.volume - inv2.volume).abs() < 1e-6 * inv2.volume, "{} vs {}", inv.volume, inv2.volume);
}

