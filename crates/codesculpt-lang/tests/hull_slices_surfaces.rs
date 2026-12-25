//! hull(), slices and string indexing, list equality, exp/log/hypot/sign/linspace, 2D outlines
//! (ellipse, superellipse, lens), nurbs_surface() and helical gears. From upstream Sculta e7f914b
//! (#354, #247, #780, #759, #466), on our parser and names.

use codesculpt_core::{MeshInvariants, Scene};
use codesculpt_lang::{eval_script, spec_topic, Dialect, SPEC_PIPE};

fn run(src: &str) -> Result<Scene, String> {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, src).map(|_| s)
}

fn solid(s: &Scene, name: &str) -> MeshInvariants {
    let inv = MeshInvariants::compute(s.get_part(name).expect("part exists"));
    assert!(inv.is_valid_solid(), "{name}: {inv:?}");
    inv
}

#[test]
fn hull_of_parts_lists_and_points() {
    let s = run("a = cyl(0.5, 1.0, segs=24, at=(-1.5, 0, 0))\n\
                 b = cyl(0.5, 1.0, segs=24, at=(1.5, 0, 0))\n\
                 slot = hull(a, b)\n\
                 piped = [a, b] | hull()\n\
                 cloud = hull([(0, 0, 0), (2, 0, 0), (0, 2, 0), (0, 0, 2), (0.5, 0.5, 0.5)])\n\
                 ball = sphere(1, segs=24) | hull()")
    .unwrap();
    let slot = solid(&s, "slot");
    // a stadium: pi r^2 h + 3 x 1 x 1 (a little under, as the circles are 24-gons)
    assert!((slot.volume - 3.78).abs() < 0.05, "{}", slot.volume);
    assert_eq!(slot.genus, 0);
    assert!((solid(&s, "piped").volume - slot.volume).abs() < 1e-9);
    assert!((solid(&s, "cloud").volume - 8.0 / 6.0).abs() < 1e-9);
    // a convex part's hull has its volume
    let ball = s.get_invariants("ball").unwrap();
    assert!((ball.volume - MeshInvariants::compute(&codesculpt_core::primitives::make_sphere(1.0, 24, 12, 0)).volume).abs() < 1e-6);

    // the same points give the same mesh, face for face
    let again = run("a = cyl(0.5, 1.0, segs=24, at=(-1.5, 0, 0))\nb = cyl(0.5, 1.0, segs=24, at=(1.5, 0, 0))\nslot = hull(a, b)").unwrap();
    let (m1, m2) = (s.get_part("slot").unwrap(), again.get_part("slot").unwrap());
    assert_eq!(m1.verts, m2.verts);
    assert!(m1.faces.iter().zip(&m2.faces).all(|(f, g)| f.verts == g.verts));

    let e = run("p = hull([(0,0,0), (1,0,0), (0,1,0), (1,1,0)])").unwrap_err();
    assert!(e.contains("one plane") && e.contains("topic curves"), "{e}");
    assert!(run("p = hull(1, 2)").unwrap_err().contains("hull takes parts"));
}

#[test]
fn slices_string_indexing_and_list_equality() {
    let s = run("xs = [1, 2, 3, 4, 5]\n\
                 assert xs[1:4] == [2, 3, 4]\n\
                 assert xs[::-1] == [5, 4, 3, 2, 1]\n\
                 assert xs[-2:] == (4, 5) and xs[:-3] == [1, 2] and xs[::2] == [1, 3, 5]\n\
                 assert xs[10:] == [] and xs[3:1] == [] and xs[4:1:-1] == [5, 4, 3]\n\
                 assert xs[1 if true else 2 : 3] == [2, 3]\n\
                 assert \"hello\"[1:4] == \"ell\" and \"hello\"[-1] == \"o\" and \"hello\"[::-1] == \"olleh\"\n\
                 assert [(1, 2), (3, 4)] == [[1, 2], [3, 4]] and [1, 2] != [1, 2, 3]\n\
                 n = len(xs[1:])")
    .unwrap();
    assert_eq!(s.get_scalar("n"), Some(4.0));
    assert!(run("xs = [1, 2]\ny = xs[::0]").unwrap_err().contains("step cannot be 0"));
    assert!(run("xs = [1, 2]\ny = xs[0.5:]").unwrap_err().contains("whole number"));
    assert!(run("v = 1 if [1] < [2] else 0").unwrap_err().contains("only with == or !="));
    assert!(run("n = 5\ny = n[0:1]").unwrap_err().contains("only lists and strings can be sliced"));
    // a ':' outside an index is still an error, with a pointer to slices
    assert!(run("xs = [1:2 for x in []]").unwrap_err().contains("only goes in a slice"));
    assert!(run("for x in [1:2]:\n  a = 1").unwrap_err().contains("no 'for' statement"));
}

#[test]
fn maths_helpers_and_shadowing() {
    let s = run("assert abs(log(exp(2.5)) - 2.5) < 1e-12\n\
                 assert hypot(3, 4) == 5 and sign(-7) == -1 and sign(0) == 0 and sign(2) == 1\n\
                 ls = linspace(0, 10, 5)\n\
                 assert ls == [0, 2.5, 5, 7.5, 10] and linspace(3, 9, 1) == [3]\n\
                 p = box(hypot(3, 4), 2, 1)")
    .unwrap();
    assert!((solid(&s, "p").volume - 10.0).abs() < 1e-9);
    assert!(run("v = log(0)").unwrap_err().contains("x > 0"));
    assert!(run("v = linspace(0, 1, 0)").unwrap_err().contains("n must be 1 to"));
    // a script's own def of a new helper name still works
    let s = run("def sign(x) = 7\nv = sign(-1)\ndef hull(a) = a | move(1, 0, 0)\np = hull(box(1, 1, 1))").unwrap();
    assert_eq!(s.get_scalar("v"), Some(7.0));
    assert!((s.get_part("p").unwrap().aabb().center().x - 1.0).abs() < 1e-9);
    // hints for names we do not have
    assert!(run("v = rev([1, 2])").unwrap_err().contains("xs[::-1]"));
    assert!(run("v = concat([1], [2])").unwrap_err().contains("xs + ys"));
}

#[test]
fn outlines_for_extrusion() {
    let s = run("e = extrude2d(ellipse(2, 1, segs=64), 0, 1)\n\
                 c = extrude2d(ellipse(1, at=(5, 0)), 0, 1)\n\
                 sq = extrude2d(superellipse(2, 1.5, n=4, segs=96), 0, 1)\n\
                 l = extrude2d(lens(4, 1.6, segs=48), 0, 1)\n\
                 round = extrude2d(lens(2, 2, segs=96), 0, 1)")
    .unwrap();
    assert!((solid(&s, "e").volume - std::f64::consts::PI * 2.0).abs() < 0.02);
    assert!((s.get_part("c").unwrap().aabb().center().x - 5.0).abs() < 1e-9);
    let sq = solid(&s, "sq").volume;
    // between the ellipse (pi a b = 9.42) and the rectangle (4 x 3 = 12)
    assert!(sq > 9.6 && sq < 12.0, "{sq}");
    let l = solid(&s, "l").volume;
    let bb = s.get_part("l").unwrap().aabb();
    assert!((bb.size().x - 4.0).abs() < 1e-9 && (bb.size().y - 1.6).abs() < 1e-3, "{bb:?}");
    assert!(l > 0.5 * 4.0 * 1.6 && l < 4.0 * 1.6, "{l}");
    assert!((solid(&s, "round").volume - std::f64::consts::PI).abs() < 0.01);
    assert!(run("p = lens(1, 3)").unwrap_err().contains("may not exceed"));
    assert!(run("p = superellipse(1, 1, n=0)").unwrap_err().contains("exponent n"));
}

#[test]
fn nurbs_surface_panel_and_sleeve() {
    let s = run("panel = nurbs_surface([\n\
                   [(1,0,0), (1,1,0), (0,1,0)],\n\
                   [(1,0,2), (1,1,2), (0,1,2)]\n\
                 ], degree_u=2, degree_v=1, weights=[[1, sqrt(0.5), 1], [1, sqrt(0.5), 1]], tol=0.005, thickness=0.04)\n\
                 sleeve = nurbs_surface([\n\
                   [(1,0,0), (0,1,0), (-1,0,0), (0,-1,0)],\n\
                   [(1.3,0,1), (0,1.3,1), (-1.3,0,1), (0,-1.3,1)],\n\
                   [(1,0,2), (0,1,2), (-1,0,2), (0,-1,2)]\n\
                 ], degree_u=2, degree_v=2, tol=0.02, t=0.08, wrap_u=true)")
    .unwrap();
    solid(&s, "panel");
    assert_eq!(solid(&s, "sleeve").genus, 1);
    // the weighted quadratic is an exact quarter circle of radius 1: every sample on the mid-surface
    // of the 0.04 shell lies within it
    let panel = s.get_part("panel").unwrap();
    for v in &panel.verts {
        let r = v.x.hypot(v.y);
        assert!((r - 1.0).abs() < 0.021 + 0.005, "r={r}");
    }
    let e = run("p = nurbs_surface([[(0,0,0), (1,0,0)]])").unwrap_err();
    assert!(e.contains("at least 2 rows") && e.contains("topic curves"), "{e}");
    assert!(run("p = nurbs_surface([[(0,0,0), (1,0,0)], [(0,1,0)]])").unwrap_err().contains("row 1 has 1 points"));
}

#[test]
fn helical_gear_pair() {
    let s = run("units(\"mm\")\n\
                 pinion = gear(20, module=2, h=10, bore=4, helix=15)\n\
                 wheel = gear(30, module=2, h=10, bore=5, helix=-15) | rot(0, 0, 180 / 30) | move(50, 0, 0)\n\
                 spur = gear(20, module=2, h=10, bore=4)\n\
                 solid_hub = gear(12, m=1, h=6, helix=30, helix_steps=6)")
    .unwrap();
    for name in ["pinion", "wheel", "spur"] {
        assert_eq!(solid(&s, name).genus, 1, "{name}");
    }
    assert_eq!(solid(&s, "solid_hub").genus, 0);
    let p = s.get_part("pinion").unwrap();
    assert!(p.faces.len() < 5_000, "{}", p.faces.len());
    // the same tooth area at every height, so the volume is the spur gear's (up to the flat
    // triangles that stand in for the twisted flanks)
    let (vp, vs) = (s.get_invariants("pinion").unwrap().volume, s.get_invariants("spur").unwrap().volume);
    assert!((vp - vs).abs() < 5e-3 * vs, "{vp} vs {vs}");
    // the top is turned against the bottom by h tan(helix) / pitch radius
    let top_max_y = p.verts.iter().filter(|v| (v.z - 5.0).abs() < 1e-9).map(|v| v.y).fold(f64::MIN, f64::max);
    assert!(top_max_y > 0.0);
    assert!(run("g = gear(20, helix=61)").unwrap_err().contains("-60..=60"));
    assert!(SPEC_PIPE.contains("helix="));
    let curves = spec_topic("curves").unwrap();
    for f in ["hull(", "nurbs_surface(", "superellipse(", "lens(", "ellipse(", "helix="] {
        assert!(curves.contains(f), "curves topic misses {f}");
    }
}
