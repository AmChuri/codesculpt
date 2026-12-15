//! `shell(t, open_top=true)` on a wall that is not vertical used to move the open rim off the
//! part's top: each rim vertex was offset along its normal, which on a flaring wall points down,
//! so the inner edge rose by `t * sin(flare)` (`cone(20, 30, 50) | shell(2, open_top=true)` came
//! out 50.39 tall, the playground vase 130.51 instead of 130), and on a tapering wall it sank.
//! The inner rim now slides back along the wall to the original top: the opening is flat there.

use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

/// Height of `cup`, and the lowest and highest z of its rim faces.
fn rim(src: &str) -> (f64, f64, f64, f64) {
    let mut scene = Scene::new();
    scene.strict_manifold = true;
    let obs = eval_script(&mut scene, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    let p = &obs.parts["cup"];
    assert!(obs.ok && p.watertight && p.consistent_winding && p.non_manifold_edges == 0, "{src}");
    let mesh = scene.get_part("cup").expect("the script builds `cup`");
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut n = 0;
    for f in mesh.faces.iter().filter(|f| f.has_tag("rim")) {
        n += 1;
        for &vi in &f.verts {
            lo = lo.min(mesh.verts[vi].z);
            hi = hi.max(mesh.verts[vi].z);
        }
    }
    assert!(n > 0, "no rim faces\n{src}");
    (p.bbox_min[2], p.bbox_max[2], lo, hi)
}

#[test]
fn open_rim_stays_at_the_original_top() {
    let cases = [
        // flaring and tapering cones
        ("units(\"mm\")\ncup = cone(20, 30, 50, z0=0) | shell(2, open_top=true)", 50.0),
        ("units(\"mm\")\ncup = cone(30, 20, 50, z0=0) | shell(2, open_top=true)", 50.0),
        // the playground vase: a revolved spline that flares out to the rim
        (
            "units(\"mm\")\ncup = revolve(spline([(28, 0), (38, 30), (22, 80), (15, 105), (24, 130)]), segs=96) | shell(1.6, open_top=true)",
            130.0,
        ),
        // a pot: straight-ish body, rolled-out lip
        (
            "units(\"mm\")\ncup = revolve([(0, 0), (30, 0), (36, 40), (34, 70), (42, 80), (0, 80)], segs=64) | shell(2.5, open_top=true)",
            80.0,
        ),
        // a twisted loft that widens towards the top
        (
            "units(\"mm\")\n\
             def turn(x, y, a) = (x * cos(a) - y * sin(a), x * sin(a) + y * cos(a))\n\
             def sq(z, w, r) = (z, [turn(x, y, z / 90) for (x, y) in rrect(w, w, r)])\n\
             cup = loft([sq(z, 40 + 0.3 * z, 8) for z in range(0, 81, 20)]) | shell(2, open_top=true)",
            80.0,
        ),
    ];
    for (src, top) in cases {
        let (z0, z1, rim_lo, rim_hi) = rim(src);
        assert!(z0.abs() < 1e-6, "bottom {z0}\n{src}");
        assert!((z1 - top).abs() < 1e-6, "height {z1} vs {top}\n{src}");
        assert!((rim_lo - top).abs() < 1e-6 && (rim_hi - top).abs() < 1e-6, "rim z {rim_lo}..{rim_hi}\n{src}");
    }
}
