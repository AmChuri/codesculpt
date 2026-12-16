//! A closed sweep along a path that does not lie in a plane (a trefoil knot) used to pinch where
//! the path closes: the parallel-transport frame comes back turned about the tangent, and the
//! whole turn landed in the closing segment. The turn is now spread evenly over the loop.

use codesculpt_core::boolean::has_self_intersections;
use codesculpt_core::curves::make_sweep_advanced;
use codesculpt_core::invariants::MeshInvariants;
use codesculpt_core::math::Vec3;
use codesculpt_core::primitives::{make_sweep, make_tube};
use codesculpt_core::PolyMesh;
use std::f64::consts::PI;

const N: usize = 240;
const NP: usize = 24;
const R: f64 = 9.0;

/// The (2, 3) torus knot of `examples/gallery/art/trefoil-knot.sculpt`, starting at `t0`.
fn trefoil(t0: f64, n: usize) -> Vec<Vec3> {
    (0..n)
        .map(|i| {
            let t = t0 + i as f64 * 2.0 * PI / N as f64;
            let r = 40.0 + 18.0 * (3.0 * t).cos();
            Vec3::new(r * (2.0 * t).cos(), r * (2.0 * t).sin(), 18.0 * (3.0 * t).sin())
        })
        .collect()
}

fn circle() -> Vec<(f64, f64)> {
    (0..NP)
        .map(|k| {
            let a = k as f64 * 2.0 * PI / NP as f64;
            (R * a.cos(), R * a.sin())
        })
        .collect()
}

fn loop_length(path: &[Vec3]) -> f64 {
    (0..path.len()).map(|k| (path[(k + 1) % path.len()] - path[k]).len()).sum()
}

/// Roll of the cross-section between ring `k` and ring `k + 1`, in degrees: the angle about the
/// segment direction between their first vertices, both seen across the segment.
fn roll_steps(m: &PolyMesh, path: &[Vec3], np: usize) -> Vec<f64> {
    let n = path.len();
    (0..n)
        .map(|k| {
            let (a, b) = (path[k], path[(k + 1) % n]);
            let d = (b - a).normalized();
            let across = |v: Vec3| (v - d * v.dot(d)).normalized();
            let u = across(m.verts[k * np] - a);
            let w = across(m.verts[((k + 1) % n) * np] - b);
            d.dot(u.cross(w)).atan2(u.dot(w)).to_degrees()
        })
        .collect()
}

fn check_closed_loop(m: &PolyMesh, path: &[Vec3], np: usize, area: f64, what: &str) {
    let inv = MeshInvariants::compute(m);
    assert!(inv.watertight && inv.boundary_edges == 0 && inv.non_manifold_edges == 0, "{what}: {inv:?}");
    assert_eq!(inv.components, 1, "{what}");
    assert!(!has_self_intersections(m), "{what}: self-intersects");
    let want = area * loop_length(path);
    let got = m.signed_volume();
    assert!((got / want - 1.0).abs() < 0.002, "{what}: volume {got:.1}, profile area x length {want:.1}");

    // The seam is a twist step like every other one, not a jump.
    let steps = roll_steps(m, path, np);
    let seam = steps[path.len() - 1];
    let worst_other = steps[..path.len() - 1].iter().fold(0.0f64, |w, s| w.max(s.abs()));
    assert!(seam.abs() < 1.0, "{what}: the cross-section rolls {seam:.2} deg across the seam");
    assert!(seam.abs() <= worst_other + 0.1, "{what}: seam roll {seam:.3} deg, elsewhere at most {worst_other:.3} deg");
    // Every closing-segment edge runs along the path like the others (a pinch stretches them).
    let n = path.len();
    let seg = (path[0] - path[n - 1]).len();
    for j in 0..np {
        let e = (m.verts[j] - m.verts[(n - 1) * np + j]).len();
        assert!(e < 1.6 * seg, "{what}: seam edge {j} is {e:.3} long over a {seg:.3} segment");
    }
}

#[test]
fn closed_trefoil_sweep_has_no_seam_pinch() {
    let path = trefoil(1.18, N);
    let prof = circle();
    let area = 0.5 * NP as f64 * R * R * (2.0 * PI / NP as f64).sin();
    let plain = make_sweep(&prof, &path, true, 1).expect("sweep");
    check_closed_loop(&plain, &path, NP, area, "sweep");
    let adv = make_sweep_advanced(&prof, &path, 1.0, 0.0, true, 1).expect("sweep_advanced");
    check_closed_loop(&adv, &path, NP, area, "sweep_advanced");
    // tube() builds its rings the same way.
    let mut back = path.clone();
    back.push(path[0]);
    let tube = make_tube(&back, R, NP, false, 1).expect("tube");
    check_closed_loop(&tube, &path, NP, area, "tube");
    // Another start point: the seam moves, the result stays clean.
    let path = trefoil(0.0, N);
    check_closed_loop(&make_sweep(&prof, &path, true, 1).expect("sweep"), &path, NP, area, "sweep at t = 0");
}

#[test]
fn a_loop_that_repeats_its_first_point_is_welded_at_the_seam() {
    let path = trefoil(0.0, N);
    let prof = circle();
    let mut back = path.clone();
    back.push(path[0]);
    let closed = make_sweep(&prof, &path, true, 1).expect("closed sweep");
    for (what, m) in [
        ("closed=true", make_sweep(&prof, &back, true, 1).expect("repeated end, closed")),
        ("closed=false", make_sweep(&prof, &back, false, 1).expect("repeated end, open")),
        ("advanced", make_sweep_advanced(&prof, &back, 1.0, 0.0, true, 1).expect("repeated end, advanced")),
    ] {
        assert_eq!(m.verts.len(), N * NP, "{what}: one ring per distinct point");
        assert_eq!(m.faces.len(), closed.faces.len(), "{what}: no caps");
        for (a, b) in m.verts.iter().zip(&closed.verts) {
            assert!((*a - *b).len() < 1e-9, "{what}: {a:?} vs {b:?}");
        }
        assert!(MeshInvariants::compute(&m).watertight, "{what}");
    }
}

#[test]
fn a_closed_twist_of_one_turn_steps_evenly_round_the_loop() {
    let path: Vec<Vec3> = (0..48)
        .map(|i| {
            let a = i as f64 * 2.0 * PI / 48.0;
            Vec3::new(30.0 * a.cos(), 30.0 * a.sin(), 0.0)
        })
        .collect();
    let bar = [(-4.0, -1.0), (4.0, -1.0), (4.0, 1.0), (-4.0, 1.0)];
    let m = make_sweep_advanced(&bar, &path, 1.0, 360.0, true, 1).expect("twisted ring");
    let steps = roll_steps(&m, &path, 4);
    for (k, s) in steps.iter().enumerate() {
        assert!((s - 7.5).abs() < 0.05, "segment {k} rolls {s:.3} deg, want 360 / 48");
    }
    assert!(!has_self_intersections(&m));
}
