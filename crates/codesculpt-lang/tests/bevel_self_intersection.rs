//! #241: check the bevel that previously folded faces on a subdivided gear.

use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

#[test]
fn issue_241_squeezed_bevel_stays_valid_with_gear_sector_caps() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, "x = gear(17, module=0.21, h=0.72) | subsurf(1) | bevel(\"all\", 0.16)")
        .unwrap();
    assert!(obs.ok && obs.parts["x"].is_valid_solid());
    // Bevels with room to spare are unaffected.
    eval_script(&mut s, Dialect::Pipe, "y = gear(12, module=0.5, h=0.5) | bevel(\"all\", 0.05)").unwrap();
    eval_script(&mut s, Dialect::Pipe, "z = box(2, 2, 1) | bevel(\"all\", 0.2)").unwrap();
}
