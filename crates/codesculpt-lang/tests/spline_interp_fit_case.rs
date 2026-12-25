//! Docs pass: `spline()`/`nurbs()`/`bspline()` approximate their points (only the ends are on the
//! curve), so `interp=true` draws a curve through every point; `fit()` names match in any case;
//! `gear(bore=)` is a radius, and the spec says so.

use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, spec_topic, Dialect, SPEC_PIPE};

fn run(src: &str) -> Result<Scene, String> {
    let mut scene = Scene::new();
    scene.strict_manifold = true;
    eval_script(&mut scene, Dialect::Pipe, src).map(|_| scene)
}

#[test]
fn spline_interp_passes_through_every_point() {
    // 4 spans x 8 pieces: the points are samples 0, 8, 16, 24 and 32.
    run("pts = [(28, 0), (38, 30), (22, 80), (15, 105), (24, 130)]\n\
         c = spline(pts, interp=true)\n\
         assert len(c) == 33\n\
         assert c[8][0] == 38 and c[8][1] == 30\n\
         assert c[16][0] == 22 and c[16][1] == 80\n\
         assert c[24][0] == 15 and c[24][1] == 105\n\
         assert c[0][0] == 28 and c[32][1] == 130\n\
         a = spline(pts)\n\
         assert sum([1 if abs(p[0] - 38) < 1 and abs(p[1] - 30) < 1 else 0 for p in a]) == 0")
    .unwrap_or_else(|e| panic!("{e}"));
    // 3D paths and the aliases, uneven spacing without loops: stays between the points' x range
    run("c = nurbs([(0, 0, 0), (1, 0, 2), (1.2, 0, 2.1), (5, 0, 0)], interp=true, segs=30)\n\
         assert len(c) == 31\n\
         assert c[10][0] == 1 and c[10][2] == 2\n\
         assert sum([1 if p[0] < 0 or p[0] > 5 else 0 for p in c]) == 0\n\
         b = bspline([(0, 0), (10, 5)], interp=true, segs=4)\n\
         assert len(b) == 5")
    .unwrap_or_else(|e| panic!("{e}"));
    // a lathe profile through its points
    let s = run("v = revolve(spline([(28, 0), (38, 30), (22, 80), (15, 105), (24, 130)], interp=true), segs=96)").unwrap_or_else(|e| panic!("{e}"));
    let bb = s.get_part("v").expect("v").aabb();
    assert!((bb.max.x - 38.0).abs() < 1e-9 && (bb.max.z - 130.0).abs() < 1e-9, "{bb:?}");
    // degree and weights belong to the approximating curve
    for bad in ["c = spline([(0, 0), (1, 1), (2, 0)], interp=true, degree=2)", "c = nurbs([(0, 0), (1, 1), (2, 0)], interp=true, weights=[1, 2, 1])"] {
        let err = run(bad).err().unwrap_or_default();
        assert!(err.contains("interp=true") && err.contains("do not apply"), "{bad}: {err}");
    }
    let curves = spec_topic("curves").expect("curves topic");
    assert!(curves.contains("first and last point only") && curves.contains("interp=true"), "{curves}");
}

#[test]
fn fit_names_match_in_any_case() {
    run("assert fit(\"Slip\") == fit(\"slip\")\nassert fit(\"PRESS\") == 0.1\nassert fit(\" Magnet \") == 0.05\n\
         base, lid = lidbox(46, 46, 18, fit=\"Slip\")")
    .unwrap_or_else(|e| panic!("{e}"));
    let err = run("x = fit(\"Wobbly\")").err().unwrap_or_default();
    assert!(err.contains("unknown kind 'Wobbly'"), "{err}");
}

#[test]
fn gear_bore_is_documented_as_a_radius() {
    assert!(SPEC_PIPE.contains("gear(z,m=,h=,bore=radius,"));
    let s = run("units(\"mm\")\ng = gear(20, module=2, h=6, bore=2.5)").unwrap_or_else(|e| panic!("{e}"));
    // the bore is a 2.5 mm radius hole: no vertex closer to the axis
    let m = s.get_part("g").expect("g");
    let r_min = m.verts.iter().map(|v| v.x.hypot(v.y)).fold(f64::INFINITY, f64::min);
    assert!((r_min - 2.5).abs() < 1e-6, "{r_min}");
}
