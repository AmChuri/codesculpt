//! `lithophane("photo.png", width=, t_min=, t_max=, shape=)`: a picture to a backlit panel, through
//! the language and in-memory assets (like the WASM build).

use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

/// Binary PGM (P5), 8-bit grey.
fn pgm(w: usize, h: usize, px: impl Fn(usize, usize) -> u8) -> Vec<u8> {
    let mut out = format!("P5 {w} {h} 255\n").into_bytes();
    for y in 0..h {
        for x in 0..w {
            out.push(px(x, y));
        }
    }
    out
}

fn scene_with(name: &str, bytes: Vec<u8>) -> Scene {
    let mut s = Scene::new();
    s.strict_manifold = true;
    s.allow_fs_import = false;
    s.insert_asset(name, bytes);
    s
}

fn run(s: &mut Scene, src: &str) -> String {
    let obs = eval_script(s, Dialect::Pipe, &format!("units(\"mm\")\n{src}")).unwrap_or_else(|e| panic!("{e}\n{src}"));
    assert!(obs.ok, "{}", obs.text);
    obs.text
}

/// Panel thickness (y extent of the relief side) at the samples whose x is in `xr`.
fn thickness(s: &Scene, name: &str, xr: std::ops::Range<f64>) -> (f64, f64) {
    let m = s.get_part(name).expect("part");
    let front = m.aabb().min.y;
    let ys: Vec<f64> = m.verts.iter().filter(|v| xr.contains(&v.x) && v.y > front + 1e-6).map(|v| v.y - front).collect();
    assert!(!ys.is_empty(), "no relief samples in {xr:?}");
    (ys.iter().copied().fold(f64::INFINITY, f64::min), ys.iter().copied().fold(0.0, f64::max))
}

#[test]
fn flat_panel_spans_the_thickness_range_and_is_watertight() {
    // left to right: black to white
    let mut s = scene_with("ramp.pgm", pgm(200, 100, |x, _| (x * 255 / 199) as u8));
    let notes = run(&mut s, "p = lithophane(\"ramp.pgm\", width=100, t_min=0.8, t_max=3, border=0, stand=false)");
    assert!(notes.contains("lithophane: 100x50 mm flat, "), "{notes}");
    assert!(notes.contains("0.8-3 mm thick; print it standing"), "{notes}");
    let inv = s.get_invariants("p").unwrap().clone();
    assert!(inv.watertight && inv.genus == 0 && inv.volume > 0.0, "{inv:?}");
    assert!((inv.size[0] - 100.0).abs() < 1e-6 && (inv.size[2] - 50.0).abs() < 1e-6, "{inv:?}");
    assert!((inv.size[1] - 3.0).abs() < 1e-6, "{inv:?}");
    let (lo, hi) = thickness(&s, "p", -50.1..50.1);
    assert!((lo - 0.8).abs() < 0.02 && (hi - 3.0).abs() < 0.02, "{lo} {hi}");
    // dark (left) end thick, bright (right) end thin
    assert!(thickness(&s, "p", -50.1..-49.0).1 > 2.9 && thickness(&s, "p", 49.0..50.1).0 < 0.9);
    // the volume sits between the two extremes
    assert!(inv.volume > 100.0 * 50.0 * 0.8 && inv.volume < 100.0 * 50.0 * 3.0, "{inv:?}");
}

#[test]
fn invert_swaps_thick_and_thin() {
    let mut s = scene_with("half.pgm", pgm(60, 40, |x, _| if x < 30 { 0 } else { 255 }));
    run(&mut s, "a = lithophane(\"half.pgm\", width=60, border=0, stand=false)\nb = lithophane(\"half.pgm\", width=60, border=0, stand=false, invert=true)");
    let (a_left, a_right) = (thickness(&s, "a", -29.0..-5.0), thickness(&s, "a", 5.0..29.0));
    let (b_left, b_right) = (thickness(&s, "b", -29.0..-5.0), thickness(&s, "b", 5.0..29.0));
    assert!(a_left.0 > 2.9 && a_right.1 < 0.9, "{a_left:?} {a_right:?}");
    assert!(b_left.1 < 0.9 && b_right.0 > 2.9, "{b_left:?} {b_right:?}");
    let (va, vb) = (s.get_invariants("a").unwrap().volume, s.get_invariants("b").unwrap().volume);
    assert!((va - vb).abs() / va < 0.02, "{va} {vb}");
}

#[test]
fn samples_are_capped_by_res_pitch_and_the_picture() {
    // big picture: the sample count stays inside the part face budget (200k faces)
    let big = pgm(2000, 1000, |x, y| ((x / 50 + y / 50) % 2 * 255) as u8);
    let mut s = scene_with("big.pgm", big.clone());
    let notes = run(&mut s, "p = lithophane(\"big.pgm\", width=200, border=0, stand=false)");
    assert!(notes.contains("lithophane: 200x100 mm flat, "), "{notes}");
    let faces = s.get_part("p").unwrap().faces.len();
    assert!(faces > 150_000 && faces <= 200_000, "{faces}");
    // with no face budget, the 600-sample cap on the long side wins over the 0.2 mm pitch
    let mut s = scene_with("big.pgm", big);
    s.max_faces_per_part = 0;
    let notes = run(&mut s, "p = lithophane(\"big.pgm\", width=200, border=0, stand=false)");
    assert!(notes.contains("lithophane: 200x100 mm flat, 600x301 samples"), "{notes}");
    // small picture: never finer than its own pixels
    let mut s = scene_with("small.pgm", pgm(40, 20, |x, _| (x * 6) as u8));
    let notes = run(&mut s, "p = lithophane(\"small.pgm\", width=100, border=0, stand=false)");
    let line = notes.lines().find(|l| l.contains("lithophane:")).unwrap();
    let samples: Vec<usize> = line.split(", ").nth(1).unwrap().split(' ').next().unwrap().split('x').map(|v| v.parse().unwrap()).collect();
    assert!(samples[0] <= 41 && samples[1] <= 21, "{line}");
    // res= lowers the cap
    let notes = run(&mut s, "q = lithophane(\"small.pgm\", width=100, border=0, stand=false, res=10)");
    assert!(notes.contains("10x6 samples"), "{notes}");
}

#[test]
fn curved_cylinder_and_stand_are_watertight() {
    let mut s = scene_with("dot.pgm", pgm(80, 60, |x, y| if (x as f64 - 40.0).hypot(y as f64 - 30.0) < 15.0 { 0 } else { 230 }));
    let notes = run(
        &mut s,
        "flat = lithophane(\"dot.pgm\", width=80)\ncurved = lithophane(\"dot.pgm\", width=80, shape=\"curved\", angle=120)\nring = lithophane(\"dot.pgm\", shape=\"cylinder\", d=60)",
    );
    for n in ["flat", "curved", "ring"] {
        let inv = s.get_invariants(n).unwrap();
        assert!(inv.watertight && inv.volume > 0.0, "{n}: {inv:?}");
        assert!(s.get_part(n).unwrap().aabb().min.z.abs() < 1e-9, "{n} sits on z=0");
    }
    assert_eq!(s.get_invariants("ring").unwrap().genus, 1);
    // the stand makes the flat panel deeper than its thickness so it stands up
    assert!(s.get_invariants("flat").unwrap().size[1] >= 10.0);
    let ring = s.get_invariants("ring").unwrap();
    assert!((ring.size[0] - 60.0).abs() < 0.2, "{ring:?}");
    assert!(notes.contains("cylinder d60"), "{notes}");
    // errors say how to fix
    let e = eval_script(&mut s, Dialect::Pipe, "x = lithophane(\"dot.pgm\", width=80, shape=\"heart\")").unwrap_err();
    assert!(e.contains("flat") && e.contains("cylinder"), "{e}");
    let e = eval_script(&mut s, Dialect::Pipe, "x = lithophane(\"dot.pgm\", width=80, t_min=3, t_max=1)").unwrap_err();
    assert!(e.contains("t_min"), "{e}");
}
