//! Kernel invariant tests for multi-shell overlap checks, extreme-ratio CSG,
//! self-intersection guards, exact inset geometry, text3d glyph validation, and revolve bounds.
use codesculpt_core::boolean::{check_overlapping_components, has_overlapping_components, OverlapCheck};
use codesculpt_core::invariants::MeshInvariants;
use codesculpt_core::math::Vec3;
use codesculpt_core::mesh::PolyMesh;
use codesculpt_core::Scene;
use std::time::Instant;

fn add_tet(m: &mut PolyMesh, a: Vec3, b: Vec3, c: Vec3, d: Vec3) {
    let base = m.verts.len();
    for p in [a, b, c, d] {
        m.add_vert(p);
    }
    // Outward winding when (b-a) x (c-a) points away from d.
    let flip = (b - a).cross(c - a).dot(d - a) > 0.0;
    let tris = [[0, 1, 2], [0, 3, 1], [1, 3, 2], [2, 3, 0]];
    for t in tris {
        let (i, j, k) = if flip { (t[0], t[2], t[1]) } else { (t[0], t[1], t[2]) };
        m.add_face(vec![base + i, base + j, base + k], 0, None);
    }
}

/// N long thin parallel tetrahedra along (1,1,0): no two intersect, though every pair of
/// axis-aligned shell bounding boxes overlaps.
fn sliver_mesh(n: usize) -> PolyMesh {
    let mut m = PolyMesh::new();
    let l = 10.0;
    let w = (0.25 * l * 0.5 / n as f64).min(0.001);
    for k in 0..n {
        let c = k as f64 * (l * 0.5 / n as f64);
        add_tet(
            &mut m,
            Vec3::new(c, 0.0, 0.0),
            Vec3::new(c + w, 0.0, 0.0),
            Vec3::new(c + l, l, 0.0),
            Vec3::new(c, 0.0, w),
        );
    }
    m
}

/// Thousands of small loose shells, as in an import made of many separate pieces: a jittered grid of tets.
fn loose_shell_mesh(n: usize) -> PolyMesh {
    let mut m = PolyMesh::new();
    let side = (n as f64).cbrt().ceil() as usize;
    let mut s: u64 = 0x9E3779B97F4A7C15;
    let mut rnd = move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    };
    for k in 0..n {
        let (i, j, l) = (k % side, (k / side) % side, k / (side * side));
        let o = Vec3::new(i as f64 + rnd() * 0.2, j as f64 + rnd() * 0.2, l as f64 + rnd() * 0.2);
        add_tet(
            &mut m,
            o,
            o + Vec3::new(0.5, 0.05, 0.0),
            o + Vec3::new(0.1, 0.5, 0.05),
            o + Vec3::new(0.2, 0.2, 0.6),
        );
    }
    m
}

#[test]
fn overlap_check_is_near_linear_on_thousands_of_shells() {
    // Parallel diagonal slivers (overlapping AABBs) and jittered loose shells must both clear rapidly.
    let slivers = sliver_mesh(8000);
    let t0 = Instant::now();
    let r = check_overlapping_components(&slivers);
    let dt_sliver = t0.elapsed().as_secs_f64();
    assert_eq!(r, OverlapCheck::Clear, "parallel slivers do not overlap");

    let loose = loose_shell_mesh(6000);
    let t1 = Instant::now();
    let r2 = check_overlapping_components(&loose);
    let dt_loose = t1.elapsed().as_secs_f64();
    assert_eq!(r2, OverlapCheck::Clear, "jittered grid shells do not overlap");

    println!("overlap_check: 8000 slivers {dt_sliver:.3}s, 6000 loose shells {dt_loose:.3}s");
    let sliver_limit = if cfg!(debug_assertions) { 5.0 } else { 1.0 };
    let loose_limit = if cfg!(debug_assertions) { 5.0 } else { 1.0 };
    assert!(dt_sliver < sliver_limit, "8000 slivers took {dt_sliver:.2}s (limit {sliver_limit:.1}s)");
    assert!(dt_loose < loose_limit, "6000 loose shells took {dt_loose:.2}s (limit {loose_limit:.1}s)");
}

#[test]
fn strict_eval_path_on_slivers_is_fast_and_ok() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let t0 = Instant::now();
    let inv = s.set_part("m", sliver_mesh(4000)).expect("valid disjoint slivers pass strict");
    let obs = s.observe(0.0, None);
    let dt = t0.elapsed().as_secs_f64();
    assert_eq!(inv.components, 4000);
    assert!(obs.warnings.iter().all(|w| !w.contains("overlap")), "{:?}", obs.warnings);
    let eval_limit = if cfg!(debug_assertions) { 15.0 } else { 2.0 };
    assert!(dt < eval_limit, "strict set_part + observe on 4000 slivers took {dt:.2}s (limit {eval_limit:.1}s)");
}

#[test]
fn overlap_check_detects_crossing_contained_and_coplanar_shells() {
    // Crossing shells among thousands of clean ones.
    let mut m = loose_shell_mesh(3000);
    let o = Vec3::new(0.05, 0.05, 0.05);
    add_tet(&mut m, o, o + Vec3::new(0.5, 0.05, 0.0), o + Vec3::new(0.1, 0.5, 0.05), o + Vec3::new(0.2, 0.2, 0.6));
    assert!(has_overlapping_components(&m), "a shell crossing another must be reported");

    // A small solid fully inside a large one (no triangle crossings at all).
    let mut big = PolyMesh::new();
    add_tet(&mut big, Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0), Vec3::new(0.0, 10.0, 0.0), Vec3::new(0.0, 0.0, 10.0));
    add_tet(&mut big, Vec3::new(1.0, 1.0, 1.0), Vec3::new(2.0, 1.0, 1.0), Vec3::new(1.0, 2.0, 1.0), Vec3::new(1.0, 1.0, 2.0));
    assert_eq!(check_overlapping_components(&big), OverlapCheck::Overlap, "contained solid must be reported");

    // Same two shells far apart: clear.
    let mut apart = PolyMesh::new();
    add_tet(&mut apart, Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0), Vec3::new(0.0, 10.0, 0.0), Vec3::new(0.0, 0.0, 10.0));
    add_tet(&mut apart, Vec3::new(21.0, 1.0, 1.0), Vec3::new(22.0, 1.0, 1.0), Vec3::new(21.0, 2.0, 1.0), Vec3::new(21.0, 1.0, 2.0));
    assert_eq!(check_overlapping_components(&apart), OverlapCheck::Clear);

    // Slivers with one crossing sliver: the dominant-frame retry must still see it.
    let mut sl = sliver_mesh(8000);
    add_tet(&mut sl, Vec3::new(4.0, 6.0, -1.0), Vec3::new(4.2, 6.0, -1.0), Vec3::new(9.0, 2.0, 1.0), Vec3::new(4.0, 6.2, -1.0));
    assert_eq!(check_overlapping_components(&sl), OverlapCheck::Overlap, "crossing sliver must be reported");

    // Two shells with overlapping coplanar faces (identical Z=0 base plane, overlapping interiors).
    let mut coplanar = PolyMesh::new();
    add_tet(&mut coplanar, Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0), Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 0.0, 2.0));
    add_tet(&mut coplanar, Vec3::new(0.2, 0.2, 0.0), Vec3::new(1.5, 0.2, 0.0), Vec3::new(0.2, 1.5, 0.0), Vec3::new(0.2, 0.2, -1.5));
    assert_eq!(check_overlapping_components(&coplanar), OverlapCheck::Overlap, "coplanar overlapping faces must be reported");

    // A valid closed shell (negative-volume inner cavity) stays clear.
    let mut s = Scene::new();
    s.strict_manifold = true;
    s.add_box("b", 2.0, 2.0, 2.0, Vec3::ZERO).unwrap();
    let inv = s.shell("b", 0.2, false).expect("closed shell is a valid two-shell solid");
    assert_eq!(inv.components, 2);
    assert_eq!(check_overlapping_components(s.get_part("b").unwrap()), OverlapCheck::Clear);
}

// ---------------------------------------------------------------------------------------------
// Extreme part-to-cutter size ratios in boolean difference
// ---------------------------------------------------------------------------------------------

#[test]
fn cut_resolves_small_cutter_in_large_part() {
    use codesculpt_core::boolean::BoolOp;
    // 32-gon prism area for r = 1.
    let ngon_area = 0.5 * 32.0 * (2.0 * std::f64::consts::PI / 32.0).sin();
    for size in [1.0e3, 1.0e4, 1.0e5, 1.0e6] {
        let mut s = Scene::new();
        s.strict_manifold = true;
        s.add_box("p", size, size, size, Vec3::ZERO).unwrap();
        s.add_cyl("c", 1.0, 2.0 * size, 32, Vec3::ZERO, 'z').unwrap();
        let inv = s
            .boolean_parts("p", "c", BoolOp::Difference, false)
            .unwrap_or_else(|e| panic!("cut at ratio {size:e} must succeed: {e}"));
        assert_eq!(inv.genus, 1, "through hole must exist at ratio {size:e}");
        let removed = size * size * size - inv.volume;
        let expect = ngon_area * size;
        assert!(
            (removed - expect).abs() <= expect * 1e-3 + size * size * size * 1e-12,
            "ratio {size:e}: removed {removed} expected {expect}"
        );
        assert_eq!(inv.degenerate_faces, 0, "no slivers at ratio {size:e}");
    }
}

#[test]
fn millimetre_plate_small_hole_is_clean() {
    use codesculpt_core::boolean::{has_self_intersections, BoolOp};
    let mut s = Scene::new();
    s.strict_manifold = true;
    s.add_box("p", 500.0, 300.0, 4.0, Vec3::ZERO).unwrap();
    s.add_cyl("c", 0.5, 10.0, 32, Vec3::ZERO, 'z').unwrap();
    let inv = s.boolean_parts("p", "c", BoolOp::Difference, false).unwrap();
    assert_eq!(inv.genus, 1);
    assert_eq!(inv.degenerate_faces, 0, "plate hole must not leave micro-sliver faces");
    assert!(!has_self_intersections(s.get_part("p").unwrap()));
}

#[test]
fn unresolvable_ratio_fails_loudly_never_silently() {
    use codesculpt_core::boolean::BoolOp;
    // Far past f64-resolvable ratios the cut must either work or say why: never return the box.
    for size in [1.0e9, 1.0e12, 1.0e15] {
        let mut s = Scene::new();
        s.add_box("p", size, size, size, Vec3::ZERO).unwrap();
        // The tool is a needle a billion times longer than wide, which strict mode refuses as a
        // part of its own (negligible volume). The cut is what is under test, so strict goes on
        // once the tool exists.
        s.add_cyl("c", 1.0, 2.0 * size, 32, Vec3::ZERO, 'z').unwrap();
        s.strict_manifold = true;
        match s.boolean_parts("p", "c", BoolOp::Difference, false) {
            Ok(inv) => assert_eq!(inv.genus, 1, "ratio {size:e}: OK result must contain the hole"),
            Err(e) => {
                let msg = e.to_string();
                assert!(!msg.contains("components overlap"), "ratio {size:e}: misleading error: {msg}");
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Single-shell self-intersection guards (deformed meshes, negative extrude, tube paths, empty CSG)
// ---------------------------------------------------------------------------------------------

#[test]
fn strict_rejects_single_shell_self_intersection() {
    use codesculpt_core::boolean::has_self_intersections;
    // One closed, consistently wound shell whose corner is dragged through the opposite faces.
    let mut m = codesculpt_core::primitives::make_box(2.0, 2.0, 2.0, 1);
    let corner = m
        .verts
        .iter()
        .position(|v| v.x > 0.0 && v.y > 0.0 && v.z > 0.0)
        .unwrap();
    m.verts[corner] = Vec3::new(-3.0, -3.0, -0.2);
    let inv = MeshInvariants::compute(&m);
    assert!(inv.watertight && inv.non_manifold_edges == 0 && inv.components == 1);
    assert!(has_self_intersections(&m));

    let mut s = Scene::new();
    s.strict_manifold = true;
    let err = s.set_part("p", m.clone()).expect_err("strict must reject a self-intersecting shell").to_string();
    assert!(err.contains("self-intersecting"), "{err}");

    // Non-strict keeps the part but must warn.
    let mut loose = Scene::new();
    loose.strict_manifold = false;
    loose.set_part("p", m).unwrap();
    let obs = loose.observe(0.0, None);
    assert!(obs.warnings.iter().any(|w| w.contains("self-intersecting")), "{:?}", obs.warnings);
}

#[test]
fn negative_extrude_cuts_a_pocket_instead_of_folding_walls() {
    use codesculpt_core::boolean::has_self_intersections;
    use codesculpt_core::selector::FaceSelector;
    let mut s = Scene::new();
    s.strict_manifold = true;
    s.add_box("p", 2.0, 2.0, 1.0, Vec3::ZERO).unwrap();
    let inv = s.extrude("p", &FaceSelector::Top, -0.5, None).expect("push the top face down by 0.5");
    assert!((inv.volume - 2.0).abs() < 1e-6, "vol {}", inv.volume);
    assert!((inv.bbox_max[2] - 0.0).abs() < 1e-9, "top must now sit at z=0, got {}", inv.bbox_max[2]);
    assert!((inv.bbox_min[2] + 0.5).abs() < 1e-9);
    assert!(!has_self_intersections(s.get_part("p").unwrap()));

    // Past the opposite face nothing would remain: a named error, never a folded solid.
    let mut s2 = Scene::new();
    s2.strict_manifold = true;
    s2.add_box("p", 2.0, 2.0, 1.0, Vec3::ZERO).unwrap();
    let err = s2.extrude("p", &FaceSelector::Top, -2.0, None).expect_err("extrude through the part").to_string();
    assert!(err.contains("extrude") && err.contains("-2"), "{err}");

    // Same rule without strict: the kernel op itself refuses.
    let b = codesculpt_core::primitives::make_box(2.0, 2.0, 1.0, 1);
    assert!(codesculpt_core::ops::extrude_faces(&b, &FaceSelector::Top, -2.0, None, 2).is_err());
    let pocket = codesculpt_core::ops::extrude_faces(&b, &FaceSelector::Top, -0.25, None, 2).unwrap();
    assert!(!has_self_intersections(&pocket));
    assert!((pocket.signed_volume() - 3.0).abs() < 1e-6);
}

#[test]
fn extrude_zero_distance_is_rejected() {
    use codesculpt_core::selector::FaceSelector;
    // A zero distance used to return the part with four zero-area wall quads and a
    // duplicated cap (V=12 F=10 for a box), and it still passed --strict.
    let b = codesculpt_core::primitives::make_box(1.0, 1.0, 1.0, 1);
    for d in [0.0, -0.0] {
        let err = codesculpt_core::ops::extrude_faces(&b, &FaceSelector::Top, d, None, 2).expect_err("zero extrude");
        assert!(err.contains("extrude") && err.contains("non-zero"), "{err}");
    }

    let mut s = Scene::new();
    s.strict_manifold = true;
    s.add_box("p", 1.0, 1.0, 1.0, Vec3::ZERO).unwrap();
    assert!(s.extrude("p", &FaceSelector::Top, 0.0, None).is_err());
    assert_eq!(s.get_part("p").unwrap().faces.len(), 6, "a failed extrude leaves the part unchanged");
}

#[test]
fn tube_repeated_closing_and_foldback_paths() {
    use codesculpt_core::boolean::has_self_intersections;
    use codesculpt_core::primitives::make_tube;
    let p = |x: f64, y: f64| Vec3::new(x, y, 0.0);
    // Repeated point: same solid as the path without it.
    let dup = make_tube(&[p(0.0, 0.0), p(1.0, 0.0), p(1.0, 0.0), p(1.0, 1.0)], 0.1, 12, false, 1).unwrap();
    let plain = make_tube(&[p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0)], 0.1, 12, false, 1).unwrap();
    assert_eq!(dup.verts.len(), plain.verts.len());
    assert!(!has_self_intersections(&dup));
    // End == start: a closed loop without caps (genus 1), not two overlapping end caps.
    let ring = make_tube(&[p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0), p(0.0, 0.0)], 0.1, 12, false, 1).unwrap();
    let inv = MeshInvariants::compute(&ring);
    assert!(inv.watertight && inv.genus == 1, "closed loop must be a torus-like shell: {inv:?}");
    assert!(!has_self_intersections(&ring));
    // Fold-back tighter than the radius: named error.
    let err = make_tube(&[p(0.0, 0.0), p(1.0, 0.0), p(0.0, 0.05)], 0.2, 12, false, 1).unwrap_err();
    assert!(err.starts_with("tube:") && err.contains("self-intersects"), "{err}");
    // All points identical.
    assert!(make_tube(&[p(1.0, 1.0), p(1.0, 1.0), p(1.0, 1.0)], 0.1, 12, false, 1).is_err());
    // Controls stay valid.
    for path in [
        vec![p(0.0, 0.0), p(1.0, 0.0), p(2.0, 1.0)],
        vec![p(0.0, 0.0), p(2.0, 0.0)],
        vec![p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0), p(0.0, 1.0)],
    ] {
        let t = make_tube(&path, 0.1, 12, false, 1).unwrap();
        assert!(!has_self_intersections(&t));
    }
}

// Issues #42 and #71: every corner of a tube or sweep is a miter joint. The expected values are
// worked out by hand: a mitred band of half-width r along a centreline of length L covers 2rL in
// the path plane, and a profile centred on the path sweeps (profile area) x L. A 12-gon ring of
// radius r has area 3r^2 and its in-plane extremes are vertices.

const SQUARE_R02: [(f64, f64); 4] = [(-0.2, -0.2), (0.2, -0.2), (0.2, 0.2), (-0.2, 0.2)];

fn xyz(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn assert_near(got: f64, want: f64, what: &str) {
    assert!((got - want).abs() < 1e-9, "{what}: got {got}, want {want}");
}

fn has_vertex(m: &PolyMesh, p: Vec3) -> bool {
    m.verts.iter().any(|v| (*v - p).len() < 1e-9)
}

/// `make_sweep` and `make_sweep_advanced` without taper or twist, which must build the same rings.
fn both_sweeps(profile: &[(f64, f64)], path: &[Vec3], closed: bool) -> [PolyMesh; 2] {
    let plain = codesculpt_core::primitives::make_sweep(profile, path, closed, 1)
        .expect("make_sweep succeeds");
    let adv = codesculpt_core::curves::make_sweep_advanced(profile, path, 1.0, 0.0, closed, 1)
        .expect("make_sweep_advanced succeeds");
    assert_eq!(plain.verts.len(), adv.verts.len());
    for (i, (a, b)) in plain.verts.iter().zip(&adv.verts).enumerate() {
        assert!((*a - *b).len() < 1e-12, "sweep and sweep_advanced differ at vertex {i}: {a:?} vs {b:?}");
    }
    [plain, adv]
}

#[test]
fn tube_and_sweep_keep_their_full_width_through_a_right_angle() {
    use codesculpt_core::primitives::make_tube;
    use codesculpt_core::spatial::section_z;
    let l_path = [xyz(0.0, 0.0, 0.0), xyz(2.0, 0.0, 0.0), xyz(2.0, 2.0, 0.0)];
    let tube = make_tube(&l_path, 0.2, 12, false, 1).unwrap();
    assert_near(section_z(&tube, 0.0).area, 1.6, "tube L section"); // 0.4 wide, 4 long
    assert_near(tube.signed_volume(), 0.48, "tube L volume"); // 3 * 0.2^2 * 4
    // Miter corners: outer at (2 + r, -r), inner at (2 - r, r).
    assert!(has_vertex(&tube, xyz(2.2, -0.2, 0.0)) && has_vertex(&tube, xyz(1.8, 0.2, 0.0)));
    for sweep in both_sweeps(&SQUARE_R02, &l_path, false) {
        assert_near(section_z(&sweep, 0.0).area, 1.6, "sweep L section");
        assert_near(sweep.signed_volume(), 0.64, "sweep L volume"); // 0.4^2 * 4
    }
}

#[test]
fn closed_square_tube_and_sweep_reach_full_radius_at_every_corner() {
    use codesculpt_core::primitives::make_tube;
    let square = [xyz(0.0, 0.0, 0.0), xyz(2.0, 0.0, 0.0), xyz(2.0, 2.0, 0.0), xyz(0.0, 2.0, 0.0)];
    let mut back_to_start = square.to_vec();
    back_to_start.push(square[0]);
    let tube = make_tube(&back_to_start, 0.2, 12, false, 1).unwrap();
    let [plain, adv] = both_sweeps(&SQUARE_R02, &square, true);
    // Perimeter 8: tube 3 * 0.2^2 * 8, sweep 0.4^2 * 8.
    for (m, volume) in [(&tube, 0.96), (&plain, 1.28), (&adv, 1.28)] {
        let bb = m.aabb();
        assert_near(bb.min.x, -0.2, "min x");
        assert_near(bb.min.y, -0.2, "min y");
        assert_near(bb.max.x, 2.2, "max x");
        assert_near(bb.max.y, 2.2, "max y");
        assert_near(m.signed_volume(), volume, "closed square volume");
    }
}

#[test]
fn corners_sit_on_the_true_bisector_for_unequal_legs_and_sharp_turns() {
    use codesculpt_core::primitives::make_tube;
    use codesculpt_core::spatial::section_z;
    // Legs of 2 and 0.6: the inner corner is r in from both walls, not tilted toward the long leg.
    let t = make_tube(&[xyz(0.0, 0.0, 0.0), xyz(2.0, 0.0, 0.0), xyz(2.0, 0.6, 0.0)], 0.1, 12, false, 1).unwrap();
    assert_near(section_z(&t, 0.0).area, 0.52, "unequal legs section"); // 0.2 * 2.6
    assert!(has_vertex(&t, xyz(1.9, 0.1, 0.0)) && has_vertex(&t, xyz(2.1, -0.1, 0.0)));
    // A 120-degree turn stretches the miter 1 / cos(60) = 2 times in the bend plane.
    let sharp = [xyz(0.0, 0.0, 0.0), xyz(1.0, 0.0, 0.0), xyz(0.5, 0.75f64.sqrt(), 0.0)];
    let t = make_tube(&sharp, 0.1, 12, false, 1).unwrap();
    assert_near(section_z(&t, 0.0).area, 0.4, "120-degree turn section"); // 0.2 * 2
    // Issue #71: a 50 x 200 mm moulding swept inside a 6 x 4 m room.
    let room = [xyz(0.0, 0.0, 0.0), xyz(0.0, 4.0, 0.0), xyz(6.0, 4.0, 0.0), xyz(6.0, 0.0, 0.0)];
    let moulding = [(0.0, 0.0), (0.05, 0.0), (0.05, -0.2), (0.0, -0.2)];
    for sweep in both_sweeps(&moulding, &room, true) {
        assert_near(sweep.signed_volume(), 0.198, "moulding volume"); // (24 - 5.9 * 3.9) * 0.2
        for (x, y) in [(0.05, 0.05), (0.05, 3.95), (5.95, 3.95), (5.95, 0.05)] {
            for z in [0.0, 0.2] {
                assert!(has_vertex(&sweep, xyz(x, y, z)), "inner corner ({x}, {y}, {z}) is not 0.05 from both walls");
            }
        }
    }
}

/// Pins the frame convention: on a straight path every ring is the plain cross-section, tube rings
/// start at +Z and turn toward -Y, and sweep profiles map x to -Y and y to -Z.
#[test]
fn straight_paths_keep_their_rings_and_frame_orientation() {
    use codesculpt_core::primitives::make_tube;
    use std::f64::consts::PI;
    let line = [xyz(0.0, 0.0, 0.0), xyz(1.0, 0.0, 0.0), xyz(3.0, 0.0, 0.0)];
    let tube = make_tube(&line, 0.2, 12, false, 1).unwrap();
    let bar = [(-0.3, -0.1), (0.3, -0.1), (0.3, 0.1), (-0.3, 0.1)];
    let sweeps = both_sweeps(&bar, &line, false);
    for (i, p) in line.iter().enumerate() {
        for j in 0..12 {
            let (s, c) = (2.0 * PI * j as f64 / 12.0).sin_cos();
            let v = tube.verts[i * 12 + j];
            assert!((v - xyz(p.x, -0.2 * s, 0.2 * c)).len() < 1e-12, "tube ring {i} vertex {j}: {v:?}");
        }
        for (j, &(px, py)) in bar.iter().enumerate() {
            let v = sweeps[0].verts[i * 4 + j];
            assert!((v - xyz(p.x, -px, -py)).len() < 1e-12, "sweep ring {i} vertex {j}: {v:?}");
        }
    }
}

/// Pins the first frame of a closed path: it is built for the direction at point 0
/// (`p[1] - p[n-1]`), so on a vertical loop the bar's wide side faces out of the loop's plane.
#[test]
fn closed_vertical_loops_keep_their_profile_roll() {
    let bar = [(-0.3, -0.1), (0.3, -0.1), (0.3, 0.1), (-0.3, 0.1)];
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let walls = [
        ([xyz(0.0, 0.0, 0.0), xyz(0.0, 0.0, 2.0), xyz(0.0, 2.0, 2.0), xyz(0.0, 2.0, 0.0)], xyz(1.0, 0.0, 0.0)),
        ([xyz(0.0, 0.0, 0.0), xyz(0.0, 0.0, 2.0), xyz(1.0, 1.0, 2.0), xyz(1.0, 1.0, 0.0)], xyz(s, -s, 0.0)),
    ];
    for (loop_path, wall_normal) in walls {
        for sweep in both_sweeps(&bar, &loop_path, true) {
            let off_wall: Vec<f64> = sweep.verts.iter().map(|v| v.dot(wall_normal)).collect();
            let (lo, hi) = off_wall.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &d| (lo.min(d), hi.max(d)));
            assert_near(lo, -0.3, "wide side behind the wall");
            assert_near(hi, 0.3, "wide side in front of the wall");
        }
    }
}

#[test]
fn a_finely_segmented_arc_keeps_its_section() {
    use codesculpt_core::primitives::make_tube;
    use codesculpt_core::spatial::section_z;
    use std::f64::consts::PI;
    // 16 chords of a quarter circle of radius 2; every joint turns 5.625 degrees.
    let arc: Vec<Vec3> = (0..=16)
        .map(|i| {
            let a = PI / 2.0 * i as f64 / 16.0;
            xyz(2.0 * a.cos(), 2.0 * a.sin(), 0.0)
        })
        .collect();
    let tube = make_tube(&arc, 0.1, 12, false, 1).unwrap();
    let chords = 16.0 * 4.0 * (PI / 64.0).sin(); // 16 chords of length 2 * 2 * sin(pi / 64)
    let area = section_z(&tube, 0.0).area;
    assert_near(area, 0.2 * chords, "arc section"); // 0.628066
    assert!((area / (0.2 * PI) - 1.0).abs() < 5e-4, "arc section {area} drifts from the true 0.2 * pi");
}

#[test]
fn a_non_planar_sweep_keeps_the_exact_profile_along_every_run() {
    // A 0.6 x 0.2 bar along +X, then +Y, then +Z. Each run must be a plain prism of the profile:
    // every edge parallel to its run, so the profile neither twists nor shrinks between corners.
    let bar = [(-0.3, -0.1), (0.3, -0.1), (0.3, 0.1), (-0.3, 0.1)];
    let path = [xyz(0.0, 0.0, 0.0), xyz(2.0, 0.0, 0.0), xyz(2.0, 2.0, 0.0), xyz(2.0, 2.0, 2.0)];
    for sweep in both_sweeps(&bar, &path, false) {
        assert_near(sweep.signed_volume(), 0.72, "bar volume"); // 0.12 * 6
        for k in 0..3 {
            let run = (path[k + 1] - path[k]).normalized();
            for j in 0..4 {
                let edge = sweep.verts[(k + 1) * 4 + j] - sweep.verts[k * 4 + j];
                assert!(edge.cross(run).len() < 1e-12, "run {k}, profile point {j} is not parallel to its run: {edge:?}");
            }
        }
        // The frame starts as x -> -Y, y -> -Z; turning +X to +Y rolls it about Z and +Y to +Z
        // about X, so the last ring carries profile x along +X and y along +Y.
        for (j, &(px, py)) in bar.iter().enumerate() {
            let v = sweep.verts[3 * 4 + j];
            assert!((v - xyz(2.0 + px, 2.0 + py, 2.0)).len() < 1e-12, "end ring vertex {j}: {v:?}");
        }
    }
}

#[test]
fn a_path_that_turns_straight_back_is_a_named_error() {
    use codesculpt_core::curves::make_sweep_advanced;
    use codesculpt_core::primitives::{make_sweep, make_tube};
    // A 180-degree turn has no miter plane; it must not become a spike or a self-intersection.
    let back = [xyz(0.0, 0.0, 0.0), xyz(2.0, 0.0, 0.0), xyz(1.0, 0.0, 0.0)];
    let err = make_tube(&back, 0.1, 12, false, 1).unwrap_err();
    assert!(err.starts_with("tube:") && err.contains("turns back") && err.contains("(2, 0, 0)"), "{err}");
    let err = make_sweep(&SQUARE_R02, &back, false, 1).unwrap_err();
    assert!(err.starts_with("sweep:") && err.contains("turns back") && err.contains("(2, 0, 0)"), "{err}");
    let err = make_sweep_advanced(&SQUARE_R02, &back, 0.5, 30.0, false, 1).unwrap_err();
    assert!(err.starts_with("sweep:") && err.contains("turns back") && err.contains("(2, 0, 0)"), "{err}");
    // The joint where a closed path wraps around counts too.
    let line = [xyz(0.0, 0.0, 0.0), xyz(1.0, 0.0, 0.0), xyz(2.0, 0.0, 0.0)];
    let err = make_sweep(&SQUARE_R02, &line, true, 1).unwrap_err();
    assert!(err.starts_with("sweep:") && err.contains("turns back"), "{err}");
    let err = make_tube(&line, 0.1, 12, true, 1).unwrap_err();
    assert!(err.starts_with("tube:") && err.contains("turns back"), "{err}");
}

#[test]
fn a_segment_too_short_for_its_miter_is_a_named_error() {
    use codesculpt_core::curves::make_sweep_advanced;
    use codesculpt_core::primitives::{make_sweep, make_tube};
    // After a 120-degree turn the miter's inner corner sits r * tan(60) = 0.346 along the next
    // segment, which is only 0.3 long: that edge would run backwards and fold the solid over
    // itself, a fold the triangle-pair self-intersection test can miss.
    let short_leg = [xyz(0.0, 0.0, 0.0), xyz(1.0, 0.0, 0.0), xyz(0.85, 0.75f64.sqrt() * 0.3, 0.0)];
    let err = make_tube(&short_leg, 0.2, 12, false, 1).unwrap_err();
    assert!(err.starts_with("tube:") && err.contains("self-intersects") && err.contains("from (1, 0, 0)"), "{err}");
    let err = make_sweep(&SQUARE_R02, &short_leg, false, 1).unwrap_err();
    assert!(err.starts_with("sweep:") && err.contains("self-intersects") && err.contains("from (1, 0, 0)"), "{err}");
    // A hairpin whose middle segment is shorter than the two 90-degree miters need (2r).
    let hairpin = [xyz(0.0, 0.0, 0.0), xyz(2.0, 0.0, 0.0), xyz(2.0, 0.15, 0.0), xyz(0.0, 0.15, 0.0)];
    let err = make_sweep_advanced(&SQUARE_R02.map(|(x, y)| (x / 2.0, y / 2.0)), &hairpin, 1.0, 0.0, false, 1).unwrap_err();
    assert!(err.starts_with("sweep:") && err.contains("from (2, 0, 0) to (2, 0.15, 0)"), "{err}");
    // Just long enough: the same turns with room for the miters stay valid.
    assert!(make_tube(&[xyz(0.0, 0.0, 0.0), xyz(1.0, 0.0, 0.0), xyz(0.8, 0.75f64.sqrt() * 0.4, 0.0)], 0.2, 12, false, 1).is_ok());
    let roomy = [xyz(0.0, 0.0, 0.0), xyz(2.0, 0.0, 0.0), xyz(2.0, 0.25, 0.0), xyz(0.0, 0.25, 0.0)];
    assert!(make_sweep(&SQUARE_R02.map(|(x, y)| (x / 2.0, y / 2.0)), &roomy, false, 1).is_ok());
}

/// A cut or intersect whose true result is empty must return an empty mesh rather than a
/// zero-thickness perturbation skin.
#[test]
fn cut_or_intersect_with_empty_result_never_returns_a_skin() {
    use codesculpt_core::boolean::{boolean_op, BoolOp};
    let a = codesculpt_core::primitives::make_box(2.0, 2.0, 2.0, 1);
    let same = boolean_op(&a, &a.clone(), BoolOp::Difference, None, 2).unwrap();
    assert!(same.faces.is_empty(), "box minus itself is empty, got {} faces", same.faces.len());
    let bigger = codesculpt_core::primitives::make_box(3.0, 3.0, 3.0, 1);
    assert!(boolean_op(&a, &bigger, BoolOp::Difference, None, 2).unwrap().faces.is_empty());
    let mut touching = a.clone();
    touching.translate(Vec3::new(2.0, 0.0, 0.0));
    let t = boolean_op(&a, &touching, BoolOp::Intersect, None, 2).unwrap();
    assert!(t.faces.is_empty(), "face-touching boxes share no volume, got {} faces", t.faces.len());

    let mut s = Scene::new();
    s.strict_manifold = true;
    s.add_box("a", 2.0, 2.0, 2.0, Vec3::ZERO).unwrap();
    s.add_box("b", 2.0, 2.0, 2.0, Vec3::ZERO).unwrap();
    let err = s.boolean_parts("a", "b", BoolOp::Difference, true).expect_err("empty cut").to_string();
    assert!(err.contains("empty result"), "{err}");
}

// ---------------------------------------------------------------------------------------------
// Exact edge-offset inset geometry and bounds validation
// ---------------------------------------------------------------------------------------------

#[test]
fn inset_border_is_exactly_amount_wide_on_every_side() {
    use codesculpt_core::selector::FaceSelector;
    // 4 x 1 top face, border 0.3, floor 0.5 down: the floor is exactly 3.4 x 0.4 and the rim
    // slopes from the face outline to it, so the pocket is a prismatoid.
    let mut s = Scene::new();
    s.strict_manifold = true;
    s.add_box("p", 4.0, 1.0, 1.0, Vec3::new(0.0, 0.0, 0.5)).unwrap();
    let inv = s.inset("p", &FaceSelector::Top, 0.3, -0.5).unwrap();
    let expect_vol = 4.0 - 0.5 / 6.0 * (4.0 * 1.0 + 4.0 * (3.7 * 0.7) + 3.4 * 0.4);
    assert!((inv.volume - expect_vol).abs() < 1e-9, "vol {} expected {expect_vol}", inv.volume);
    let sec = s.section_z("p", 0.75).unwrap();
    // Halfway down the opening is 3.7 x 0.7 (wall area = 1.41).
    assert!((sec.area - (4.0 - 3.7 * 0.7)).abs() < 1e-6, "wall area {} expected {}", sec.area, 4.0 - 3.7 * 0.7);

    // The inner face corners sit exactly 0.3 from both adjacent edges.
    let m = s.get_part("p").unwrap();
    let inner: Vec<Vec3> = m
        .faces
        .iter()
        .filter(|f| f.has_tag("inner"))
        .flat_map(|f| f.verts.iter().map(|&v| m.verts[v]))
        .collect();
    assert_eq!(inner.len(), 4);
    for p in inner {
        assert!((p.x.abs() - 1.7).abs() < 1e-12 && (p.y.abs() - 0.2).abs() < 1e-12, "{p:?}");
    }

    // Small positive inset amounts are preserved verbatim without silent clamping.
    let b = codesculpt_core::primitives::make_box(2.0, 2.0, 2.0, 1);
    let tiny = codesculpt_core::ops::inset_faces(&b, &FaceSelector::Top, 1e-4, 0.0, 2).unwrap();
    let max_x = tiny.faces.iter().filter(|f| f.has_tag("inner")).flat_map(|f| f.verts.iter().map(|&v| tiny.verts[v].x)).fold(0.0, f64::max);
    assert!((max_x - (1.0 - 1e-4)).abs() < 1e-12, "inner corner x {max_x}");
}

#[test]
fn inset_that_cannot_fit_or_is_not_positive_is_an_error() {
    use codesculpt_core::selector::FaceSelector;
    let b = codesculpt_core::primitives::make_box(4.0, 1.0, 1.0, 1);
    // 0.5 collapses the 1-wide face completely and must return an error.
    let err = codesculpt_core::ops::inset_faces(&b, &FaceSelector::Top, 0.5, 0.0, 2).unwrap_err();
    assert!(err.starts_with("inset:") && err.contains("does not fit") && err.contains("0.5"), "{err}");
    assert!(codesculpt_core::ops::inset_faces(&b, &FaceSelector::Top, 0.49, 0.0, 2).is_ok());
    for bad in [0.0, -0.1, f64::NAN, f64::INFINITY] {
        let e = codesculpt_core::ops::inset_faces(&b, &FaceSelector::Top, bad, 0.0, 2).unwrap_err();
        assert!(e.starts_with("inset: amount"), "{bad}: {e}");
    }
    assert!(codesculpt_core::ops::inset_faces(&b, &FaceSelector::Top, 0.1, f64::NAN, 2).is_err());
}

// ---------------------------------------------------------------------------------------------
// Input validation for text3d glyphs and revolve radii
// ---------------------------------------------------------------------------------------------

#[test]
fn text3d_names_unsupported_characters() {
    use codesculpt_core::primitives::make_text_3d;
    assert!(make_text_3d("Acao 12-3.4_5:6", 0.5, 0.1, 1).is_ok());
    let err = make_text_3d("A\u{e7}\u{e3}o \u{f1} \u{20ac}", 0.5, 0.1, 1).unwrap_err();
    assert!(err.starts_with("text3d: unsupported character"), "{err}");
    for c in ["\u{e7}", "\u{e3}", "\u{f1}", "\u{20ac}"] {
        assert!(err.contains(c), "error must list {c}: {err}");
    }
    assert!(make_text_3d("A~B", 0.5, 0.1, 1).unwrap_err().contains("'~'"));
    assert!(make_text_3d("AB", f64::NAN, 0.1, 1).is_err());
    assert!(make_text_3d("AB", 0.5, f64::INFINITY, 1).is_err());
}

#[test]
fn loft_rejects_duplicate_section_elevations() {
    use codesculpt_core::primitives::make_loft;
    let sq = || vec![(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let err = make_loft(&[(0.0, sq()), (1.0, sq()), (1.0, sq())], 24, 1).unwrap_err();
    assert!(
        err.contains("loft requires distinct section elevations")
            && err.contains("z=1 is repeated"),
        "{err}"
    );
    let err = make_loft(&[(2.0, sq()), (0.0, sq()), (2.0, sq())], 24, 2).unwrap_err();
    assert!(err.contains("z=2 is repeated"), "{err}");
    assert!(make_loft(&[(0.0, sq()), (2.0, sq())], 24, 3).is_ok());
}

#[test]
fn text3d_punctuation_glyphs_are_watertight() {
    use codesculpt_core::MeshInvariants;
    use codesculpt_core::primitives::make_text_3d;
    let symbols = "/,'!?()[]+=%#&;<>*$";
    for c in symbols.chars() {
        let m = make_text_3d(&c.to_string(), 0.7, 0.1, 1).unwrap_or_else(|e| panic!("{c}: {e}"));
        let inv = MeshInvariants::compute(&m);
        assert!(inv.watertight && inv.non_manifold_edges == 0 && inv.volume > 0.0, "{c}: {inv:?}");
    }
    // A label mixing every class of character builds as one watertight part.
    let label = make_text_3d("F/2.8 (1:1) 50% +/- 3*4=12 #1 & $5; <A> [B]? IT'S, OK!", 0.3, 0.05, 1)
        .expect("mixed label");
    let inv = MeshInvariants::compute(&label);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
}

#[test]
fn revolve_rejects_negative_and_non_finite_radii() {
    use codesculpt_core::primitives::make_revolve;
    let err = make_revolve(&[(0.0, 0.0), (1.0, 0.0), (-0.5, 1.0), (0.0, 1.0)], 32, 1).unwrap_err();
    assert!(err.starts_with("revolve:") && err.contains("negative radius") && err.contains("point 2"), "{err}");
    assert!(make_revolve(&[(0.0, 0.0), (f64::NAN, 0.0), (0.5, 1.0)], 32, 1).is_err());
    assert!(make_revolve(&[(0.0, 0.0), (1.0, f64::INFINITY), (0.5, 1.0)], 32, 1).is_err());
    assert!(make_revolve(&[(0.0, 0.0), (1.0, 0.0), (0.5, 1.0), (0.0, 1.0)], 32, 1).is_ok());
}

#[test]
fn remesh_bisect_direct_watertight_across_offsets_and_hollow_shells() {
    use codesculpt_core::boolean::{boolean_op, BoolOp};
    use codesculpt_core::ops::shell_solid;
    use codesculpt_core::primitives::{make_box, make_sphere};
    use codesculpt_core::remesh::{bisect_mesh, remesh_voxel};

    let b = make_box(2.0, 2.0, 2.0, 1);
    let sp = make_sphere(1.25, 24, 16, 2);
    let combined = boolean_op(&b, &sp, BoolOp::Union, Some("sp"), 3).unwrap();
    let rem = remesh_voxel(&combined, 0.14, 4).unwrap();

    // Previously failed strict manifold checks with NM=5..9 at offset=0.4 and NM=1/B=3 at offset=0.35.
    for (offset, clear_inner) in [(0.4, false), (0.35, false), (0.4, true), (0.0, false), (-0.4, true)] {
        let cut = bisect_mesh(&rem, Vec3::Z, offset, clear_inner, 5).unwrap();
        let inv = MeshInvariants::compute(&cut);
        assert!(
            inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0 && inv.boundary_edges == 0,
            "remesh(0.14)|bisect(z={offset}, clear={clear_inner}) invalid: WT={} CW={} NM={} B={}",
            inv.watertight,
            inv.consistent_winding,
            inv.non_manifold_edges,
            inv.boundary_edges
        );
        assert!(inv.volume > 0.5, "unexpected tiny volume {}", inv.volume);
    }

    // Hollow shell bisect (multi-hole planar cap) and dual orthogonal bisect (quarter cutaway)
    let hollow = shell_solid(&make_sphere(1.4, 24, 16, 1), 0.18, false, 2).unwrap();
    let half_dome = bisect_mesh(&hollow, Vec3::Z, 0.0, false, 3).unwrap();
    let hd_inv = MeshInvariants::compute(&half_dome);
    assert!(
        hd_inv.watertight && hd_inv.non_manifold_edges == 0 && hd_inv.boundary_edges == 0,
        "hollow dome bisect invalid: {hd_inv:?}"
    );
    let quarter = bisect_mesh(&half_dome, Vec3::X, 0.0, false, 4).unwrap();
    let q_inv = MeshInvariants::compute(&quarter);
    assert!(
        q_inv.watertight && q_inv.non_manifold_edges == 0 && q_inv.boundary_edges == 0,
        "quarter dome bisect invalid: {q_inv:?}"
    );
    assert!(
        (q_inv.volume - 0.5 * hd_inv.volume).abs() / hd_inv.volume < 0.02,
        "quarter volume {} should be ~half of dome volume {}",
        q_inv.volume,
        hd_inv.volume
    );
}


#[test]
fn issue_188_blueprint_draws_outlines_of_smooth_surfaces() {
    use codesculpt_core::primitives::{make_cylinder, make_sphere};
    use codesculpt_core::render::render_blueprint_svg_string;
    let geometry_lines = |svg: &str| {
        let g = svg.split(r##"<g stroke="#0f172a""##).skip(1).map(|chunk| chunk.split("</g>").next().unwrap_or(""));
        g.map(|c| c.matches("<line").count()).collect::<Vec<_>>()
    };
    let sphere = render_blueprint_svg_string(&make_sphere(1.0, 32, 16, 1), "a").unwrap();
    let per_view = geometry_lines(&sphere);
    assert_eq!(per_view.len(), 4);
    assert!(per_view.iter().all(|&n| n >= 16), "every view outlines the sphere: {per_view:?}");
    let cyl_old_style = render_blueprint_svg_string(&make_cylinder(0.5, 2.0, 32, 1), "a").unwrap();
    let front = geometry_lines(&cyl_old_style)[0];
    // Front view: two cap edges (seen edge-on) plus the two side outlines.
    assert!(front >= 4, "cylinder front view has side outlines: {front}");
}

/// Signed area of a 2D loop (shoelace).
fn loop_area(p: &[(f64, f64)]) -> f64 {
    let n = p.len();
    (0..n).map(|i| p[i].0 * p[(i + 1) % n].1 - p[(i + 1) % n].0 * p[i].1).sum::<f64>() * 0.5
}

fn assert_plate(outer: &[(f64, f64)], holes: &[Vec<(f64, f64)>], label: &str) {
    use codesculpt_core::curves::make_extrude_2d_with_holes;
    let m = make_extrude_2d_with_holes(outer, holes, 0.0, 1.0, 1).unwrap_or_else(|e| panic!("{label}: {e}"));
    let inv = codesculpt_core::MeshInvariants::compute(&m);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "{label}: {inv:?}");
    assert_eq!(inv.genus as usize, holes.len(), "{label}: one tunnel per hole");
    let want = loop_area(outer).abs() - holes.iter().map(|h| loop_area(h).abs()).sum::<f64>();
    assert!((inv.volume - want).abs() < 1e-6 * want.max(1.0), "{label}: volume {} vs {want}", inv.volume);
}

#[test]
fn issue_184_hole_bridge_never_runs_through_its_own_hole() {
    // The closest outer vertex (-1, 5) is straight left of the diamond, so a bridge to it would
    // cross the hole itself.
    assert_plate(
        &[(0.0, 0.0), (20.0, 0.0), (20.0, 10.0), (0.0, 10.0), (-1.0, 5.0)],
        &[vec![(0.5, 5.0), (1.5, 4.0), (2.5, 5.0), (1.5, 6.0)]],
        "#184",
    );
}

#[test]
fn second_hole_bridges_into_the_correct_copy_of_a_shared_vertex() {
    // Both holes bridge to the same outer vertex; the second must enter the copy that faces it.
    assert_plate(
        &[(4.618, 5.779), (-0.224, 7.113), (-4.054, 6.747), (-6.022, -2.691), (-4.696, -4.525), (-0.833, -6.961), (1.295, -6.661), (5.167, -7.62)],
        &[
            vec![(0.459, 1.226), (0.847, 1.844), (0.229, 2.232), (-0.159, 1.614)],
            vec![(0.899, -0.779), (0.12, -0.509), (0.275, -1.319)],
        ],
        "shared bridge vertex",
    );
}

#[test]
fn seeded_plates_with_many_holes_stay_watertight() {
    // Deterministic LCG so the cases are identical on every run.
    let mut state: u64 = 0x5EED_F0F0;
    let mut rnd = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((state >> 11) as f64) / ((1u64 << 53) as f64)
    };
    for case in 0..300 {
        // Evenly spaced outer vertices with radius in [8, 10] keep every chord farther than 6.9
        // from the centre, so holes within radius 5.5 are always inside.
        let m = 6 + (rnd() * 7.0) as usize;
        let outer: Vec<(f64, f64)> = (0..m)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / m as f64;
                let r = 8.0 + 2.0 * rnd();
                (r * a.cos(), r * a.sin())
            })
            .collect();
        let mut circles: Vec<(f64, f64, f64)> = Vec::new();
        for _ in 0..40 {
            if circles.len() >= 5 {
                break;
            }
            let (cx, cy, r) = (rnd() * 8.0 - 4.0, rnd() * 8.0 - 4.0, 0.3 + rnd() * 0.9);
            if (cx * cx + cy * cy).sqrt() + r > 5.5 || circles.iter().any(|c| ((cx - c.0).powi(2) + (cy - c.1).powi(2)).sqrt() < c.2 + r + 0.3) {
                continue;
            }
            circles.push((cx, cy, r));
        }
        let holes: Vec<Vec<(f64, f64)>> = circles
            .iter()
            .map(|&(cx, cy, r)| {
                let s = 3 + (rnd() * 5.0) as usize;
                let ph = rnd() * std::f64::consts::TAU;
                (0..s).map(|j| {
                    let a = ph + std::f64::consts::TAU * j as f64 / s as f64;
                    (cx + r * a.cos(), cy + r * a.sin())
                }).collect()
            })
            .collect();
        assert_plate(&outer, &holes, &format!("case {case}"));
    }
}

/// `n` points round a circle, the first at angle 0.
fn circle_pts(cx: f64, cy: f64, r: f64, n: usize) -> Vec<(f64, f64)> {
    (0..n)
        .map(|i| {
            let a = 2.0 * std::f64::consts::PI * i as f64 / n as f64;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// [`assert_plate`] for a part of any size, `h` high: volume to 1e-9 of itself, no cap triangle
/// turned over, and no self-intersection (what `--strict` checks).
fn assert_small_plate(outer: &[(f64, f64)], holes: &[Vec<(f64, f64)>], h: f64, label: &str) {
    use codesculpt_core::boolean::{check_self_intersections, SELF_INTERSECTION_BUDGET};
    use codesculpt_core::curves::make_extrude_2d_with_holes;
    let m = make_extrude_2d_with_holes(outer, holes, 0.0, h, 1).unwrap_or_else(|e| panic!("{label}: {e}"));
    let inv = MeshInvariants::compute(&m);
    assert!(
        inv.watertight && inv.non_manifold_edges == 0 && inv.non_manifold_verts == 0 && inv.boundary_edges == 0,
        "{label}: {inv:?}"
    );
    assert_eq!(inv.genus as usize, holes.len(), "{label}: one tunnel per hole");
    let want = h * (loop_area(outer).abs() - holes.iter().map(|h| loop_area(h).abs()).sum::<f64>());
    assert!((inv.volume - want).abs() < 1e-9 * want, "{label}: volume {} vs {want}", inv.volume);
    for f in m.faces.iter().filter(|f| f.has_tag("top")) {
        let [a, b, c] = [0, 1, 2].map(|k| m.verts[f.verts[k]]);
        assert!((b - a).cross(c - a).z > 0.0, "{label}: a top triangle is turned over");
    }
    assert_eq!(check_self_intersections(&m, SELF_INTERSECTION_BUDGET), OverlapCheck::Clear, "{label}");
}

#[test]
fn fine_round_holes_on_a_small_plate_keep_flat_caps() {
    // Plates in metres with 0.1 mm round holes: the ear clipper's fixed tolerances (1e-11 of
    // area) took points near its tiny triangles for points inside them, ran out of ears and
    // clipped a corner over other triangles, and --strict blamed a bevel, shell or solidify.
    // One 64-point hole in a 64-gon 30 mm round:
    let outer = circle_pts(0.0, 0.0, 0.03, 64);
    assert_small_plate(&outer, &[circle_pts(-0.012, -0.012, 1e-4, 64)], 0.002, "one fine hole");
    // A 512-point disc 10 mm round with 32 holes of 32 to 125 points:
    let outer = circle_pts(0.0, 0.0, 0.01, 512);
    let holes: Vec<Vec<(f64, f64)>> = (0..32)
        .map(|k| circle_pts(0.01 * (0.13 * (k % 6) as f64 - 0.33), 0.01 * (0.11 * (k / 6) as f64 - 0.3), 1e-4, 32 + 3 * k))
        .collect();
    assert_small_plate(&outer, &holes, 0.001, "32 fine holes");
    // the same plate in millimetres was always fine
    let mm = |l: &[(f64, f64)]| -> Vec<(f64, f64)> { l.iter().map(|&(x, y)| (x * 1e3, y * 1e3)).collect() };
    assert_small_plate(&mm(&outer), &holes.iter().map(|h| mm(h)).collect::<Vec<_>>(), 1.0, "32 holes in mm");
}


#[test]
fn bisect_preserves_the_open_boundary_of_a_missing_face() {
    use codesculpt_core::primitives::make_box;
    use codesculpt_core::remesh::bisect_mesh;

    let solid = make_box(2.0, 2.0, 2.0, 1);
    let mut open = solid.clone();
    open.faces.retain(|face| !face.has_tag("top"));
    assert_eq!(MeshInvariants::compute(&open).boundary_edges, 4);

    for clear_inner in [false, true] {
        let clipped = bisect_mesh(&open, Vec3::X, 0.0, clear_inner, 2).unwrap();
        let inv = MeshInvariants::compute(&clipped);
        assert!(inv.boundary_edges > 0 && !inv.watertight, "{inv:?}");
        assert_eq!(inv.non_manifold_edges, 0);
        assert!(inv.consistent_winding);
        assert!((inv.surface_area - 10.0).abs() < 1e-9, "{inv:?}");
        assert!(clipped.faces.iter().all(|face| !face.has_tag("bisect_cap")));
        if clear_inner {
            assert_eq!(clipped.aabb().min.x, 0.0);
        } else {
            assert_eq!(clipped.aabb().max.x, 0.0);
        }

        let capped = bisect_mesh(&solid, Vec3::X, 0.0, clear_inner, 2).unwrap();
        let inv = MeshInvariants::compute(&capped);
        assert!(inv.watertight && inv.boundary_edges == 0, "{inv:?}");
        assert!((inv.volume - 4.0).abs() < 1e-9, "{inv:?}");
        let cap_faces: Vec<_> = capped
            .faces
            .iter()
            .filter(|face| face.has_tag("bisect_cap"))
            .collect();
        assert!(!cap_faces.is_empty());
        assert!(cap_faces
            .iter()
            .flat_map(|face| &face.verts)
            .all(|&vi| capped.verts[vi].x == 0.0));
    }

    // A horizontal cut removes the entire original opening, so it can still be capped.
    let capped = bisect_mesh(&open, Vec3::Z, 0.0, false, 2).unwrap();
    let inv = MeshInvariants::compute(&capped);
    assert!(inv.watertight && inv.boundary_edges == 0, "{inv:?}");
    assert!((inv.volume - 4.0).abs() < 1e-9, "{inv:?}");
}

#[test]
fn stl_over_face_budget_says_too_many_triangles() {
    // A valid binary STL one triangle over the import budget must name the budget,
    // not claim the file is neither binary nor ASCII.
    let n: usize = 200_001;
    let mut bytes = vec![0u8; 84 + n * 50];
    bytes[80..84].copy_from_slice(&(n as u32).to_le_bytes());
    let err = codesculpt_core::import::read_stl_bytes(&bytes).unwrap_err();
    assert!(err.contains("max face budget") && err.contains("200001"), "{err}");
}


/// Two unit cubes as two GLB primitives: the first has no material, the second is red.
fn mixed_material_glb() -> Vec<u8> {
    let faces: [[u16; 3]; 12] = [[0,2,1],[1,2,3],[4,5,6],[5,7,6],[0,1,4],[1,5,4],[2,6,3],[3,6,7],[0,4,2],[2,4,6],[1,3,5],[3,7,5]];
    let mut bin: Vec<u8> = Vec::new();
    let (mut views, mut accs, mut prims) = (Vec::new(), Vec::new(), Vec::new());
    for (k, ox) in [0.0f32, 3.0].into_iter().enumerate() {
        let start = bin.len();
        for x in [0.0, 1.0] { for y in [0.0f32, 1.0] { for z in [0.0f32, 1.0] {
            for c in [ox + x, y, z] { bin.extend_from_slice(&c.to_le_bytes()); }
        }}}
        views.push(serde_json::json!({"buffer":0,"byteOffset":start,"byteLength":96,"target":34962}));
        accs.push(serde_json::json!({"bufferView":views.len()-1,"componentType":5126,"count":8,"type":"VEC3","min":[ox,0,0],"max":[ox+1.0,1,1]}));
        let istart = bin.len();
        for f in faces { for i in f { bin.extend_from_slice(&i.to_le_bytes()); } }
        views.push(serde_json::json!({"buffer":0,"byteOffset":istart,"byteLength":72,"target":34963}));
        accs.push(serde_json::json!({"bufferView":views.len()-1,"componentType":5123,"count":36,"type":"SCALAR"}));
        let mut p = serde_json::json!({"attributes":{"POSITION":accs.len()-2},"indices":accs.len()-1});
        if k == 1 { p["material"] = serde_json::json!(0); }
        prims.push(p);
    }
    let j = serde_json::json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
        "meshes":[{"primitives":prims}],"materials":[{"pbrMetallicRoughness":{"baseColorFactor":[1,0,0,1]}}],
        "accessors":accs,"bufferViews":views,"buffers":[{"byteLength":bin.len()}]});
    let mut js = j.to_string().into_bytes();
    while js.len() % 4 != 0 { js.push(b' '); }
    let mut out = Vec::new();
    for v in [0x4654_6C67u32, 2, (12 + 8 + js.len() + 8 + bin.len()) as u32, js.len() as u32, 0x4E4F_534A] { out.extend_from_slice(&v.to_le_bytes()); }
    out.extend_from_slice(&js);
    for v in [bin.len() as u32, 0x004E_4942] { out.extend_from_slice(&v.to_le_bytes()); }
    out.extend_from_slice(&bin);
    out
}


#[test]
fn issue_187_glb_primitive_without_material_keeps_the_default() {
    let m = codesculpt_core::import::import_mesh_bytes_with_opts(&mixed_material_glb(), "glb", None).unwrap();
    assert_eq!(m.materials.len(), 2, "default slot + red");
    assert_eq!(m.materials[0], codesculpt_core::Material::default());
    assert!((m.materials[1].color[0] - 1.0).abs() < 1e-5 && m.materials[1].color[1] < 1e-5, "{:?}", m.materials[1].color);
    let red = m.faces.iter().filter(|f| f.mat_id == 1).count();
    let plain = m.faces.iter().filter(|f| f.mat_id == 0).count();
    assert_eq!((plain, red), (12, 12));

    // The per-part reader (scene import) keeps the default slot too.
    let parts = codesculpt_core::import::read_glb_parts(&mixed_material_glb(), None).unwrap();
    assert_eq!(parts.len(), 1);
    let p = &parts[0].1;
    assert_eq!(p.materials.len(), 2, "default slot + red");
    assert_eq!(p.materials[0], codesculpt_core::Material::default());
    assert_eq!(p.faces.iter().filter(|f| f.mat_id == 0).count(), 12);
}

#[test]
fn issue_282_shell_open_top_on_cone_is_byte_deterministic() {
    use codesculpt_core::export::export_mesh_bytes;
    use codesculpt_core::ops::shell_solid;
    use codesculpt_core::primitives::{make_cone, make_loft};

    let cone = make_cone(0.6, 1.6, 2.4, 32, 1);
    let loft = make_loft(
        &[
            (0.0, vec![(0.0, 0.0), (2.0, 0.0), (2.0, 2.0)]),
            (2.0, vec![(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0)]),
        ],
        16,
        2,
    )
    .unwrap();

    for (label, mesh, open_top) in [
        ("cone open_top", &cone, true),
        ("cone closed", &cone, false),
        ("tapered loft open_top", &loft, true),
        ("tapered loft closed", &loft, false),
    ] {
        let baseline =
            export_mesh_bytes(&shell_solid(mesh, 0.08, open_top, 3).unwrap(), "glb").unwrap();
        for run in 0..5 {
            let shelled = shell_solid(mesh, 0.08, open_top, 3).unwrap();
            let inv = MeshInvariants::compute(&shelled);
            assert!(
                inv.watertight && inv.non_manifold_edges == 0 && inv.boundary_edges == 0,
                "{label} run {run}: {inv:?}"
            );
            let glb = export_mesh_bytes(&shelled, "glb").unwrap();
            assert_eq!(glb, baseline, "{label} run {run} must produce byte-identical GLBs");
        }
    }
}

#[test]
fn test_issue_183_concave_quad_triangulation_and_glb() {
    let build_prism = |pts: [(f64, f64); 4]| -> PolyMesh {
        let mut m = PolyMesh::new();
        for &(x, y) in &pts {
            m.add_vert(Vec3::new(x, y, 0.0));
        }
        for &(x, y) in &pts {
            m.add_vert(Vec3::new(x, y, 1.0));
        }
        m.add_face(vec![3, 2, 1, 0], 0, Some("bottom"));
        m.add_face(vec![4, 5, 6, 7], 0, Some("top"));
        m.add_face(vec![0, 1, 5, 4], 0, Some("side"));
        m.add_face(vec![1, 2, 6, 5], 0, Some("side"));
        m.add_face(vec![2, 3, 7, 6], 0, Some("side"));
        m.add_face(vec![3, 0, 4, 7], 0, Some("side"));
        m
    };

    let signed_xy_area = |a: Vec3, b: Vec3, c: Vec3| -> f64 {
        0.5 * ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x))
    };

    // Outside diagonal (length 4) is shorter than the interior diagonal (length 5).
    // Test both cyclic rotations so both (true, false) and (false, true) branches run.
    let base = [(0.0, 5.0), (-2.0, -1.0), (0.0, 0.0), (2.0, -1.0)];
    let rotated = [(-2.0, -1.0), (0.0, 0.0), (2.0, -1.0), (0.0, 5.0)];

    for pts in [base, rotated] {
        let prism = build_prism(pts);
        let direct_tris = prism.triangulate_face(1);
        assert_eq!(direct_tris.len(), 2);
        for [ia, ib, ic] in direct_tris {
            let area = signed_xy_area(prism.verts[ia], prism.verts[ib], prism.verts[ic]);
            assert_near(area, 5.0, "direct concave quad triangle area");
        }

        let glb = codesculpt_core::export::write_glb_bytes(&prism, true).expect("write glb");
        let imported = codesculpt_core::import::read_glb_bytes(&glb).expect("read glb");
        let mut top_areas = Vec::new();
        for fi in 0..imported.faces.len() {
            for [ia, ib, ic] in imported.triangulate_face(fi) {
                let (a, b, c) = (imported.verts[ia], imported.verts[ib], imported.verts[ic]);
                if (a.z - 1.0).abs() < 1e-4 && (b.z - 1.0).abs() < 1e-4 && (c.z - 1.0).abs() < 1e-4 {
                    top_areas.push(signed_xy_area(a, b, c));
                }
            }
        }
        assert_eq!(top_areas.len(), 2, "expected 2 top triangles in GLB");
        for area in top_areas {
            assert!((area - 5.0).abs() < 1e-4, "GLB top triangle area {area} expected 5.0");
        }
    }
}

#[test]
fn test_issue_186_section_loops_scale_invariant() {
    use codesculpt_core::boolean::{boolean_op, BoolOp};
    use codesculpt_core::primitives::make_cylinder;
    use codesculpt_core::spatial::section_z;

    let rod_m = make_cylinder(0.001, 0.02, 64, 1);
    let rod_mm = make_cylinder(1.0, 20.0, 64, 1);
    let sec_rod_m = section_z(&rod_m, 0.0);
    let sec_rod_mm = section_z(&rod_mm, 0.0);
    assert_eq!(sec_rod_m.loops, 1, "metre rod loops");
    assert_eq!(sec_rod_mm.loops, 1, "millimetre rod loops");
    assert_near(sec_rod_m.area * 1e6, sec_rod_mm.area, "rod area unit scale");
    assert_near(sec_rod_m.perimeter * 1e3, sec_rod_mm.perimeter, "rod perimeter unit scale");

    let pipe_m = boolean_op(
        &make_cylinder(0.001, 0.02, 64, 1),
        &make_cylinder(0.0005, 0.03, 64, 2),
        BoolOp::Difference,
        None,
        3,
    )
    .expect("metre pipe boolean");
    let pipe_mm = boolean_op(
        &make_cylinder(1.0, 20.0, 64, 1),
        &make_cylinder(0.5, 30.0, 64, 2),
        BoolOp::Difference,
        None,
        3,
    )
    .expect("millimetre pipe boolean");
    let sec_pipe_m = section_z(&pipe_m, 0.0);
    let sec_pipe_mm = section_z(&pipe_mm, 0.0);
    assert_eq!(sec_pipe_m.loops, 2, "metre pipe loops");
    assert_eq!(sec_pipe_mm.loops, 2, "millimetre pipe loops");

    let big = make_cylinder(1000.0, 2000.0, 64, 1);
    assert_eq!(section_z(&big, 0.0).loops, 1, "large cylinder loops");
}

#[test]
fn issue_281_gear_shell_top_tear() {
    let gear26 = codesculpt_core::primitives::make_gear(26, 0.81, 0.27, 20.0, 0.0, 1).unwrap();
    for t in [0.07, 0.08, 0.09, 0.10, 0.105, 0.11, 0.115, 0.12, 0.13, 0.14, 0.15] {
        let shelled = codesculpt_core::ops::shell_solid(&gear26, t, true, 2).unwrap();
        let inv = MeshInvariants::compute(&shelled);
        assert!(
            inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0 && inv.boundary_edges == 0,
            "gear(26)|shell({t}) failed: WT={} CW={} NM={} B={}",
            inv.watertight,
            inv.consistent_winding,
            inv.non_manifold_edges,
            inv.boundary_edges,
        );
        assert!(inv.volume > 0.0, "gear(26)|shell({t}) non-positive volume {}", inv.volume);
    }
    for z in [12_usize, 20, 21, 30, 40] {
        let g = codesculpt_core::primitives::make_gear(z, 0.81, 0.27, 20.0, 0.0, 1).unwrap();
        for open in [true, false] {
            let shelled = codesculpt_core::ops::shell_solid(&g, 0.11, open, 2).unwrap();
            let inv = MeshInvariants::compute(&shelled);
            assert!(
                inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0 && inv.boundary_edges == 0,
                "gear({z})|shell(0.11, open={open}) failed: WT={} CW={} NM={} B={}",
                inv.watertight,
                inv.consistent_winding,
                inv.non_manifold_edges,
                inv.boundary_edges,
            );
            assert!(inv.volume > 0.0);
        }
    }

}

#[test]
fn decimate_preserves_a_closed_cavity() {
    use codesculpt_core::boolean::{check_overlapping_components, OverlapCheck};
    use codesculpt_core::ops::{decimate_mesh, shell_solid};
    use codesculpt_core::primitives::make_box;

    let cube = make_box(2.0, 2.0, 2.0, 1);
    let hollow = shell_solid(&cube, 0.2, false, 2).unwrap();
    let result = decimate_mesh(&hollow, 0.5, None, 3).unwrap();
    let inv = MeshInvariants::compute(&result);
    assert!(inv.watertight && inv.components == 2, "{inv:?}");
    assert_eq!(check_overlapping_components(&result), OverlapCheck::Clear);
    // The guarded decimation (upstream #417) may simplify the cavity too, but it stays a closed,
    // separate void inside the outer box (volume below the 8.0 of the solid cube).
    assert!(inv.volume >= MeshInvariants::compute(&hollow).volume - 1e-9 && inv.volume < 8.0 - 1e-6, "{inv:?}");
    let simple = decimate_mesh(&cube, 0.5, None, 3).unwrap();
    assert!(MeshInvariants::compute(&simple).tris < 12);
}

#[test]
fn subdivided_spur_gear_accepts_a_hub_cut() {
    use codesculpt_core::boolean::{boolean_op, BoolOp};
    use codesculpt_core::ops::subsurf_catmull_clark;
    use codesculpt_core::primitives::{make_box, make_gear};

    let gear = make_gear(21, 0.55, 0.5, 20.0, 0.0, 1).unwrap();
    let smoothed = subsurf_catmull_clark(&gear, 1, 2);
    let tool = make_box(0.5, 0.5, 2.0, 3);
    let cut = boolean_op(&smoothed, &tool, BoolOp::Difference, None, 4).unwrap();
    let inv = MeshInvariants::compute(&cut);
    assert!(inv.watertight && inv.consistent_winding, "{inv:?}");
    assert_eq!(inv.genus, 1);
    assert!(inv.volume < MeshInvariants::compute(&smoothed).volume);
}

#[test]
fn box_all_edge_bevel_uses_the_requested_number_of_segments() {
    use codesculpt_core::ops::bevel_edges_with_warning;
    use codesculpt_core::primitives::make_box;
    use codesculpt_core::selector::EdgeSelector;

    let mesh = make_box(2.0, 3.0, 4.0, 1);
    let (chamfer, _) = bevel_edges_with_warning(&mesh, &EdgeSelector::All, 0.25, 1, 2).unwrap();
    let (rounded, warn) = bevel_edges_with_warning(&mesh, &EdgeSelector::All, 0.25, 3, 2).unwrap();
    let inv = MeshInvariants::compute(&rounded);
    assert_eq!(warn, None);
    assert!(inv.watertight && inv.consistent_winding, "{inv:?}");
    assert_eq!(inv.faces, 6 + 12 * 3 + 8 * 9);
    assert!(inv.volume > MeshInvariants::compute(&chamfer).volume);
    assert_eq!(inv.size, [2.0, 3.0, 4.0]);
}

#[test]
fn revolve_does_not_cap_hollow_bowl_or_same_z_annular_profiles() {
    use codesculpt_core::boolean::has_self_intersections;
    use codesculpt_core::primitives::make_revolve;
    use codesculpt_core::spatial::section_z;

    let check_matches_closed = |label: &str, open_prof: &[(f64, f64)], sample_z: f64, max_axis_z: Option<f64>| {
        let mut closed_prof = open_prof.to_vec();
        closed_prof.push(open_prof[0]);

        let actual = make_revolve(open_prof, 48, 1).unwrap();
        let expected = make_revolve(&closed_prof, 48, 1).unwrap();

        let inv = MeshInvariants::compute(&actual);
        let exp_inv = MeshInvariants::compute(&expected);

        assert!(
            inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0 && inv.boundary_edges == 0,
            "{label}: non-manifold or open mesh: {inv:?}"
        );
        assert_eq!(
            inv.components, 1,
            "{label}: expected 1 shell, got {} (cavity was sealed into disconnected shells)",
            inv.components
        );
        assert!(
            !has_self_intersections(&actual),
            "{label}: revolve produced self-intersecting coplanar caps"
        );
        assert!(
            (inv.volume - exp_inv.volume).abs() / exp_inv.volume.max(1e-9) < 1e-6,
            "{label}: volume {} != expected closed-profile volume {}",
            inv.volume,
            exp_inv.volume
        );

        let sec = section_z(&actual, sample_z);
        let exp_sec = section_z(&expected, sample_z);
        assert_eq!(sec.loops, 2, "{label}: section at z={sample_z} should have 2 hollow wall loops, got {}", sec.loops);
        assert!(
            (sec.area - exp_sec.area).abs() / exp_sec.area.max(1e-9) < 1e-6,
            "{label}: section area {} != expected {}",
            sec.area,
            exp_sec.area
        );

        for v in &actual.verts {
            let r = v.x.hypot(v.y);
            if r < 1e-6 {
                match max_axis_z {
                    None => panic!("{label}: unexpected axis cap vertex at z={}", v.z),
                    Some(limit) => assert!(
                        v.z <= limit + 1e-6,
                        "{label}: unexpected upper cap vertex at z={} (floor ends at z={limit})",
                        v.z
                    ),
                }
            }
        }
    };

    // 1. Rim-to-rim hollow bowl with flat top rim (previously inserted two overlapping coplanar cap disks at z=5).
    check_matches_closed(
        "flat_rim_hollow_bowl",
        &[(10.0, 5.0), (10.0, 0.0), (0.0, 0.0), (0.0, 1.0), (9.0, 1.0), (9.0, 5.0)],
        3.0,
        Some(1.0),
    );

    // 2. Rim-to-rim hollow stadium bowl with sloped rim (previously sealed the cavity into 2 disconnected shells).
    check_matches_closed(
        "sloped_rim_stadium_bowl",
        &[(55.0, 20.0), (50.0, 0.0), (0.0, 0.0), (0.0, 2.0), (32.0, 2.0), (48.0, 18.0)],
        10.0,
        Some(2.0),
    );

    // 3. Open-center annular stadium wall starting and ending at z=0 (previously capped the pitch with 2 overlapping disks).
    check_matches_closed(
        "ground_annular_stadium_ring",
        &[(30.0, 0.0), (32.0, 5.0), (48.0, 20.0), (55.0, 20.0), (50.0, 0.0)],
        10.0,
        None,
    );

    // Preserved auto-cap contracts:
    // 4. Open solid shaft (different-Z endpoints, no interior axis contact) still auto-caps to r=0 at both ends.
    let shaft = make_revolve(&[(0.9, 0.0), (0.9, 0.4), (0.5, 0.4), (0.25, 3.6)], 32, 1).unwrap();
    let shaft_inv = MeshInvariants::compute(&shaft);
    assert!(shaft_inv.watertight && shaft_inv.consistent_winding && !has_self_intersections(&shaft));
    assert!(shaft.verts.iter().any(|v| v.x.hypot(v.y) < 1e-6 && v.z.abs() < 1e-6));
    assert!(shaft.verts.iter().any(|v| v.x.hypot(v.y) < 1e-6 && (v.z - 3.6).abs() < 1e-6));
    assert_eq!(section_z(&shaft, 1.5).loops, 1);

    // 5. Stacked solids on opposite sides of interior axis contacts still auto-cap both ends.
    let stacked = make_revolve(
        &[(1.0, 0.0), (1.0, 0.8), (0.0, 0.8), (0.0, 1.2), (1.0, 1.2), (1.0, 2.0)],
        32,
        1,
    )
    .unwrap();
    let st_inv = MeshInvariants::compute(&stacked);
    assert!(st_inv.watertight && st_inv.consistent_winding && !has_self_intersections(&stacked));
    assert_eq!(st_inv.components, 2);
    assert!(stacked.verts.iter().any(|v| v.x.hypot(v.y) < 1e-6 && v.z.abs() < 1e-6));
    assert!(stacked.verts.iter().any(|v| v.x.hypot(v.y) < 1e-6 && (v.z - 2.0).abs() < 1e-6));
}



#[test]
fn glb_import_accepts_indexed_and_nonindexed_triangle_strips() {
    use codesculpt_core::import::read_glb_bytes_with_opts;
    use serde_json::{json, Value};

    for indexed in [true, false] {
        let positions: [[f32; 3]; 4] = [
            [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0],
        ];
        let strip = [0u16, 1, 2, 3, 0, 1];
        let sequence = if indexed { &strip[..4] } else { &strip[..] };
        let mut bin = Vec::new();
        for &index in sequence {
            for coord in positions[usize::from(index)] {
                bin.extend_from_slice(&coord.to_le_bytes());
            }
        }
        let position_bytes = bin.len();
        let mut views = vec![json!({"buffer":0, "byteLength":position_bytes})];
        let mut accessors = vec![json!({"bufferView":0,"componentType":5126,
            "count":sequence.len(),"type":"VEC3","min":[0,0,0],"max":[1,1,1]})];
        let mut primitive = json!({"mode":5, "attributes":{"POSITION":0}});
        if indexed {
            for index in strip {
                bin.extend_from_slice(&index.to_le_bytes());
            }
            views.push(json!({"buffer":0,"byteOffset":position_bytes,"byteLength":12}));
            accessors.push(json!({"bufferView":1,"componentType":5123,"count":6,"type":"SCALAR"}));
            primitive["indices"] = Value::from(1);
        }
        let gltf = json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
            "nodes":[{"mesh":0}],"meshes":[{"primitives":[primitive]}],
            "buffers":[{"byteLength":bin.len()}],"bufferViews":views,"accessors":accessors});
        let mut metadata = gltf.to_string().into_bytes();
        metadata.resize(metadata.len().next_multiple_of(4), b' ');
        let mut glb = Vec::from(*b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&((28 + metadata.len() + bin.len()) as u32).to_le_bytes());
        glb.extend_from_slice(&(metadata.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(&metadata);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        glb.extend_from_slice(&bin);

        let mesh = read_glb_bytes_with_opts(&glb, Some(false)).unwrap();
        let inv = MeshInvariants::compute(&mesh);
        assert_eq!(inv.faces, 4);
        assert!(inv.watertight && inv.consistent_winding, "{inv:?}");
        assert!((inv.volume - 1.0 / 6.0).abs() < 1e-9);
    }
}

#[test]
fn issue_398_loft_preserves_profile_corners() {
    use codesculpt_core::ops::bevel_edges;
    use codesculpt_core::primitives::{make_extrude_2d, make_loft};
    use codesculpt_core::selector::EdgeSelector;

    let tray = vec![
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 47.6),
        (38.2, 47.6),
        (38.2, 15.0),
        (2.0, 4.0),
        (2.0, 8.0),
        (0.0, 8.0),
    ];
    let ref_ext = make_extrude_2d(&tray, 0.0, 10.0, 1).unwrap();
    let lofted = make_loft(&[(0.0, tray.clone()), (10.0, tray)], 24, 2).unwrap();

    let inv_ref = MeshInvariants::compute(&ref_ext);
    let inv_loft = MeshInvariants::compute(&lofted);
    assert!(inv_loft.watertight && inv_loft.non_manifold_edges == 0 && inv_loft.boundary_edges == 0);
    assert!(
        (inv_loft.volume - inv_ref.volume).abs() < 1e-6,
        "loft vol {} must match extrude2d vol {}",
        inv_loft.volume,
        inv_ref.volume
    );
    assert!((inv_loft.bbox_max[0] - 40.0).abs() < 1e-9 && (inv_loft.bbox_max[1] - 47.6).abs() < 1e-9);
    assert_eq!(lofted.verts.len(), 16);
    assert_eq!(lofted.faces.len(), 10);

    // Subsequent sharp multi-segment bevel must succeed without short corner resampling slivers.
    let beveled = bevel_edges(&lofted, &EdgeSelector::Sharp { min_deg: 30.0 }, 0.22, 3, 3).unwrap();
    let binv = MeshInvariants::compute(&beveled);
    assert!(binv.watertight && binv.non_manifold_edges == 0 && binv.boundary_edges == 0, "{binv:?}");

    // Mixed section counts (4-pt square -> 8-pt octagon, segs=24) must also keep exact input corners.
    let sq = vec![(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)];
    let mut oct = Vec::with_capacity(8);
    for i in 0..8 {
        let a = (i as f64) * std::f64::consts::FRAC_PI_4;
        oct.push((8.0 * a.cos(), 8.0 * a.sin()));
    }
    let mixed = make_loft(&[(0.0, sq.clone()), (5.0, oct.clone())], 24, 4).unwrap();
    let minv = MeshInvariants::compute(&mixed);
    assert!(minv.watertight && minv.non_manifold_edges == 0 && minv.boundary_edges == 0);
    for &(x, y) in &sq {
        assert!(mixed.verts.iter().any(|v| (v.x - x).abs() < 1e-9 && (v.y - y).abs() < 1e-9 && v.z.abs() < 1e-9));
    }
    for &(x, y) in &oct {
        assert!(mixed.verts.iter().any(|v| (v.x - x).abs() < 1e-9 && (v.y - y).abs() < 1e-9 && (v.z - 5.0).abs() < 1e-9));
    }
}

#[test]
fn relief_band_keeps_both_cut_planes() {
    use codesculpt_core::boolean::{boolean_op, BoolOp};
    use codesculpt_core::import::read_obj_bytes;
    use codesculpt_core::primitives::make_box;

    // #455. One seam left open edges, the other produced a closed but displaced band.
    let tile = read_obj_bytes(include_bytes!("fixtures/relief-grid.obj")).unwrap();
    for z in [12.893, 12.933, 13.1] {
        let mut tool = make_box(152.0, 152.0, 4.0, 1);
        tool.translate(Vec3::new(75.0, 75.0, z + 2.0));
        let band = boolean_op(&tile, &tool, BoolOp::Intersect, None, 2).unwrap();
        let inv = MeshInvariants::compute(&band);
        assert!(inv.watertight && inv.consistent_winding, "z={z}");
        assert!(
            (inv.bbox_min[2] - z).abs() < 1e-8,
            "z={z}, min={:?}",
            inv.bbox_min
        );
        assert!(
            (inv.bbox_max[2] - (z + 4.0)).abs() < 1e-8,
            "z={z}, max={:?}",
            inv.bbox_max
        );
    }
}

/// Faces whose normal points along `dir` (the box face on that side).
fn faces_facing(m: &PolyMesh, dir: Vec3) -> Vec<usize> {
    (0..m.faces.len()).filter(|&fi| m.face_normal(fi).normalized().dot(dir) > 0.99).collect()
}

#[test]
fn extreme_selectors_scale_with_sub_millimetre_parts() {
    use codesculpt_core::primitives::make_box;
    use codesculpt_core::selector::{EdgeSelector, FaceSelector};

    // Upstream #795: `max_z` and the rim selectors used a fixed 1e-3 tolerance, so a 1 mm
    // plate in a metre scene had every face "at the top" and every edge on the top rim.
    let z_edges = |m: &PolyMesh, edges: &[(usize, usize)], z: f64| {
        edges.iter().all(|&(u, v)| (m.verts[u].z - z).abs() < 1e-12 && (m.verts[v].z - z).abs() < 1e-12)
    };
    for (sx, sy, sz) in [(0.01, 0.01, 0.001), (0.5, 0.5, 0.001), (10.0, 10.0, 1.0), (0.002, 0.003, 0.0005)] {
        let b = make_box(sx, sy, sz, 1);
        let what = format!("box({sx}, {sy}, {sz})");
        for (sel, dir) in [
            (FaceSelector::MaxZ, Vec3::new(0.0, 0.0, 1.0)),
            (FaceSelector::MinZ, Vec3::new(0.0, 0.0, -1.0)),
            (FaceSelector::MaxX, Vec3::new(1.0, 0.0, 0.0)),
            (FaceSelector::MinX, Vec3::new(-1.0, 0.0, 0.0)),
            (FaceSelector::MaxY, Vec3::new(0.0, 1.0, 0.0)),
            (FaceSelector::MinY, Vec3::new(0.0, -1.0, 0.0)),
        ] {
            assert_eq!(sel.select(&b), faces_facing(&b, dir), "{what}: {sel:?}");
        }
        let top = EdgeSelector::TopRim.select(&b);
        let bottom = EdgeSelector::BottomRim.select(&b);
        assert_eq!((top.len(), bottom.len()), (4, 4), "{what}: rims {top:?} {bottom:?}");
        assert!(z_edges(&b, &top, 0.5 * sz) && z_edges(&b, &bottom, -0.5 * sz), "{what}");
        assert_eq!(EdgeSelector::OuterRim.select(&b).len(), 8, "{what}");
        // The same edges, selected through the faces they border.
        assert_eq!(EdgeSelector::OnFaces(FaceSelector::MaxZ).select(&b), top, "{what}");
    }

    // The exact report: colour `max_z` of a 10 x 10 x 1 mm plate modelled in metres.
    let mut plate = make_box(0.01, 0.01, 0.001, 1);
    plate.assign_material(codesculpt_core::Material { name: "red".into(), ..Default::default() }, Some("max_z"));
    let red: Vec<usize> = (0..plate.faces.len()).filter(|&fi| plate.faces[fi].mat_id != 0).collect();
    assert_eq!(red, faces_facing(&plate, Vec3::new(0.0, 0.0, 1.0)));

    // Millimetre parts keep the old 1e-3 slack: a top corner 0.5 um low is still on the rim.
    let mut b = make_box(10.0, 10.0, 10.0, 1);
    let corner = b.verts.iter().position(|v| v.z > 4.9).expect("a top corner");
    b.verts[corner].z -= 5e-4;
    assert_eq!(EdgeSelector::TopRim.select(&b).len(), 4);
    assert_eq!(FaceSelector::MaxZ.select(&b), faces_facing(&b, Vec3::new(0.0, 0.0, 1.0)));
}

#[test]
fn coordinate_selectors_accept_upper_case_axes() {
    use codesculpt_core::primitives::make_box;
    use codesculpt_core::selector::FaceSelector;

    // Upstream #795: `X>0` fell through to a tag named "X>0" and silently matched nothing.
    let b = make_box(10.0, 10.0, 10.0, 1);
    for (lower, upper, dir) in [
        ("x>0", "X>0", Vec3::new(1.0, 0.0, 0.0)),
        ("x<0", "X<0", Vec3::new(-1.0, 0.0, 0.0)),
        ("y>0", "Y>0", Vec3::new(0.0, 1.0, 0.0)),
        ("y<0", "Y< 0", Vec3::new(0.0, -1.0, 0.0)),
        ("z>4.5", "Z>4.5", Vec3::new(0.0, 0.0, 1.0)),
        ("z<-4.5", "Z<-4.5", Vec3::new(0.0, 0.0, -1.0)),
    ] {
        let want = faces_facing(&b, dir);
        assert_eq!(want.len(), 1, "{lower}");
        for s in [lower, upper] {
            let sel = FaceSelector::parse_simple(s).unwrap_or_else(|e| panic!("{s}: {e}"));
            assert!(matches!(sel, FaceSelector::CoordGt { .. } | FaceSelector::CoordLt { .. }), "{s}: {sel:?}");
            assert_eq!(sel.select(&b), want, "{s}");
        }
    }
    assert!(FaceSelector::parse_simple("X>wide").is_err(), "a bad number is an error, not a tag");
    // A selector built directly (or deserialised) with an upper-case axis filters that axis too.
    let gt = FaceSelector::CoordGt { axis: 'Y', val: 0.0 };
    assert_eq!(gt.select(&b), faces_facing(&b, Vec3::new(0.0, 1.0, 0.0)));
    // Tags stay case-sensitive.
    assert!(matches!(FaceSelector::parse_simple("Lid"), Ok(FaceSelector::Tag(t)) if t == "Lid"));
    assert!(matches!(FaceSelector::parse_simple("tag:X>0"), Ok(FaceSelector::Tag(t)) if t == "X>0"));
}

#[test]
fn issue_845_obj_import_handles_cr_only_records() {
    use codesculpt_core::import::{read_obj_bytes, read_obj_bytes_with_opts};

    for eol in ["\r", "\n", "\r\n"] {
        let obj = ["v 0 0 0", "v 1 0 0", "v 0 1 0", "f 1 2 3"].join(eol);
        let mesh = read_obj_bytes(obj.as_bytes()).unwrap_or_else(|e| panic!("eol={eol:?}: {e}"));
        assert_eq!(mesh.verts.len(), 3);
        assert_eq!(mesh.faces.len(), 1);
    }

    // CR-only `# up: Y` directive is also detected properly.
    let cr_yup = "# up: Y\rv 0 0 0\rv 1 0 0\rv 0 3 0\rf 1 2 3\r";
    let m = read_obj_bytes_with_opts(cr_yup.as_bytes(), None).expect("cr-only yup header");
    assert!((m.aabb().size().z - 3.0).abs() < 1e-6);
}

#[test]
fn issue_838_839_bevel_all_skips_flat_diagonals_and_rim_warns_skipped_holes() {
    use codesculpt_core::curves::make_extrude_2d_with_holes;
    use codesculpt_core::ops::bevel_edges_with_warning;
    use codesculpt_core::selector::EdgeSelector;

    let outer = vec![(0.0, 0.0), (4.0, 0.0), (4.0, 3.0), (0.0, 3.0)];
    let hole = vec![(1.0, 1.0), (1.0, 2.0), (3.0, 2.0), (3.0, 1.0)];
    let plate = make_extrude_2d_with_holes(&outer, &[hole], 0.0, 0.6, 1).expect("plate");
    let orig_vol = MeshInvariants::compute(&plate).volume;

    // #838: EdgeSelector::All and Horizontal skip coplanar (<2 deg) triangulation diagonals,
    // so bevel(all) matches bevel(sharp) on a holed plate.
    let (bev_all, _) = bevel_edges_with_warning(&plate, &EdgeSelector::All, 0.02, 1, 2).expect("all");
    let (bev_sharp, _) =
        bevel_edges_with_warning(&plate, &EdgeSelector::Sharp { min_deg: 35.0 }, 0.02, 1, 2)
            .expect("sharp");
    let inv_all = MeshInvariants::compute(&bev_all);
    let inv_sharp = MeshInvariants::compute(&bev_sharp);
    assert!(inv_all.watertight && inv_all.non_manifold_edges == 0);
    assert_eq!(inv_all.verts, inv_sharp.verts);
    assert_eq!(inv_all.faces, inv_sharp.faces);
    assert!((inv_all.volume - inv_sharp.volume).abs() < 1e-9);
    assert!(((orig_vol - inv_all.volume) - 0.008).abs() < 1e-4);

    let (bev_h, _) =
        bevel_edges_with_warning(&plate, &EdgeSelector::Horizontal, 0.02, 1, 3).expect("horiz");
    let inv_h = MeshInvariants::compute(&bev_h);
    assert!(inv_h.watertight);
    assert!(((orig_vol - inv_h.volume) - 0.008).abs() < 1e-4);

    // #839: top_rim / bottom_rim / outer_rim report a helpful warning when skipping hole rims.
    for (sel, expected_sel, expected_hint) in [
        (EdgeSelector::TopRim, "top_rim", "horizontal also takes hole rims"),
        (EdgeSelector::BottomRim, "bottom_rim", "horizontal also takes hole rims"),
        (EdgeSelector::OuterRim, "outer_rim", "horizontal also takes hole rims"),
    ] {
        let (m, warn) = bevel_edges_with_warning(&plate, &sel, 0.02, 1, 4).expect("rim bevel");
        assert!(MeshInvariants::compute(&m).watertight);
        let msg = warn.expect("expected skipped-hole warning");
        assert!(
            msg.contains(expected_sel) && msg.contains("skipped 1 hole rim") && msg.contains(expected_hint),
            "unexpected warning: {msg}"
        );
    }
}

#[test]
fn issue_897_obj_export_writes_normals() {
    use codesculpt_core::export::{write_obj_bytes, write_obj_bytes_yup, write_scene_obj_bytes};
    use codesculpt_core::import::{read_obj_bytes, read_obj_bytes_with_opts};
    use codesculpt_core::primitives::{make_box, make_cylinder};

    // A smoothed cylinder writes vn records and `v//vn` faces, and reads back.
    let mut cyl = make_cylinder(0.3, 0.1, 32, 1);
    cyl.smooth_angle_deg = Some(35.0);
    let obj_bytes = write_obj_bytes(&cyl).expect("write_obj_bytes");
    let text = std::str::from_utf8(&obj_bytes).expect("utf8");
    assert!(text.contains("\nvn "), "OBJ must emit vn records");
    assert!(text.contains("//"), "OBJ must emit f v//vn indices");
    let rt = read_obj_bytes(&obj_bytes).expect("read_obj_bytes roundtrip");
    assert_eq!(rt.faces.len(), cyl.faces.len());
    // smooth sides: the normal at the seam vertex (0.3, 0, z) is radial
    assert!(text.contains("\nvn 1.000000 0.000000 0.000000\n"), "{text}");
    // flat(): face normals only, so no radial vertex normal
    cyl.smooth_angle_deg = None;
    let flat = String::from_utf8(write_obj_bytes(&cyl).expect("flat obj")).expect("utf8");
    assert!(!flat.contains("\nvn 1.000000 0.000000 0.000000\n"), "{flat}");
    assert_ne!(text, flat);

    // Y-up export turns the normals with the vertices: +Z -> +Y, +Y -> -Z (no "-0").
    let bx = make_box(1.0, 2.0, 3.0, 1);
    let yup = String::from_utf8(write_obj_bytes_yup(&bx, true).expect("yup obj")).expect("utf8");
    assert!(yup.contains("# up: Y"));
    assert!(yup.contains("\nvn 0.000000 1.000000 0.000000\n"), "{yup}");
    assert!(yup.contains("\nvn 0.000000 0.000000 -1.000000\n"), "{yup}");
    assert!(!yup.contains("-0.000000"), "{yup}");
    let back = read_obj_bytes_with_opts(yup.as_bytes(), None).expect("Y-up read back");
    let s = back.aabb().size();
    assert!((s.x - 1.0).abs() < 1e-9 && (s.y - 2.0).abs() < 1e-9 && (s.z - 3.0).abs() < 1e-9, "{s:?}");

    // Multi-object scene OBJ offsets v and vn per object.
    let scene_bytes = write_scene_obj_bytes(&[("cyl", &cyl), ("box", &bx)]).expect("scene obj");
    let scene_text = std::str::from_utf8(&scene_bytes).expect("utf8");
    assert!(scene_text.contains("o cyl") && scene_text.contains("o box"));
    let n_v = scene_text.lines().filter(|l| l.starts_with("v ")).count();
    let n_vn = scene_text.lines().filter(|l| l.starts_with("vn ")).count();
    let mut max_v = 0;
    let mut max_vn = 0;
    for l in scene_text.lines().filter(|l| l.starts_with("f ")) {
        for c in l.split_whitespace().skip(1) {
            let (v, vn) = c.split_once("//").expect("v//vn corner");
            max_v = max_v.max(v.parse::<usize>().unwrap());
            max_vn = max_vn.max(vn.parse::<usize>().unwrap());
        }
    }
    assert_eq!((max_v, max_vn), (n_v, n_vn));
    let rt = read_obj_bytes(&scene_bytes).expect("scene roundtrip");
    assert_eq!(rt.faces.len(), cyl.faces.len() + bx.faces.len());
}

#[test]
fn issue_819_strict_rejects_inverted_outer_shell_but_allows_cavities() {
    use codesculpt_core::boolean::{boolean_op, has_inverted_outer_shell, BoolOp};
    use codesculpt_core::primitives::make_box;

    // 1. Two disjoint boxes where the second outer shell is inverted (net volume stays > 0).
    let mut big = make_box(4.0, 4.0, 4.0, 1);
    let mut small = make_box(1.0, 1.0, 1.0, 2);
    small.translate(Vec3::new(6.0, 0.0, 0.0));
    for f in &mut small.faces {
        f.verts.reverse();
    }
    big.append_mesh(&small);
    assert!(big.signed_volume() > 0.0);
    assert!(
        has_inverted_outer_shell(&big),
        "disjoint inverted shell must be flagged"
    );

    let mut scene = Scene::new();
    scene.strict_manifold = true;
    let err = scene
        .set_part("bad", big)
        .expect_err("strict mode must reject inverted outer shell")
        .to_string();
    assert!(err.contains("inside-out"), "{err}");

    // 2. Legitimate internal cavity (negative-volume shell enclosed inside positive shell) is allowed.
    let outer = make_box(4.0, 4.0, 4.0, 1);
    let inner = make_box(2.0, 2.0, 2.0, 2);
    let hollow = boolean_op(&outer, &inner, BoolOp::Difference, None, 3).expect("hollow box");
    assert!(
        !has_inverted_outer_shell(&hollow),
        "enclosed cavity must not be mistaken for an inverted outer shell"
    );
    scene
        .set_part("hollow", hollow)
        .expect("strict mode accepts enclosed cavity");
}

#[test]
fn issue_818_invariants_tri_fast_path_matches_general_path() {
    use codesculpt_core::primitives::make_box;

    // Adding a disjoint valid quad cube forces the general path while shifting counts by exact constants.
    let assert_matches_general = |tri_mesh: &PolyMesh, label: &str| {
        let inv_tri = MeshInvariants::compute(tri_mesh);
        let mut with_quad = tri_mesh.clone();
        let mut qbox = make_box(1.0, 1.0, 1.0, 99);
        qbox.translate(Vec3::new(1000.0, 1000.0, 1000.0));
        with_quad.append_mesh(&qbox);
        let inv_gen = MeshInvariants::compute(&with_quad);
        assert_eq!(inv_tri.edges + 12, inv_gen.edges, "{label}: edges");
        assert_eq!(inv_tri.boundary_edges, inv_gen.boundary_edges, "{label}: boundary");
        assert_eq!(inv_tri.non_manifold_edges, inv_gen.non_manifold_edges, "{label}: nm_edges");
        assert_eq!(inv_tri.non_manifold_verts, inv_gen.non_manifold_verts, "{label}: nm_verts");
        assert_eq!(inv_tri.consistent_winding, inv_gen.consistent_winding, "{label}: cw");
        assert_eq!(inv_tri.components + 1, inv_gen.components, "{label}: components");
        assert_eq!(inv_tri.watertight, inv_gen.watertight, "{label}: watertight");
    };

    // 1. Closed triangulated box.
    let mut closed = PolyMesh::new();
    add_tet(&mut closed, Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z);
    assert_matches_general(&closed, "closed_tet");

    // 2. Open mesh (missing one face -> 3 boundary edges).
    let mut open = closed.clone();
    open.faces.pop();
    assert_matches_general(&open, "open_tet");

    // 3. Pinched vertex (two tets sharing one corner).
    let mut pinched = closed.clone();
    add_tet(
        &mut pinched,
        Vec3::ZERO,
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(0.0, -1.0, 0.0),
        Vec3::new(0.0, 0.0, -1.0),
    );
    pinched.weld_and_clean(1e-9);
    let p_inv = MeshInvariants::compute(&pinched);
    assert_eq!(p_inv.non_manifold_verts, 1);
    assert_eq!(p_inv.boundary_edges, 0);
    assert_eq!(p_inv.non_manifold_edges, 0);
    assert!(p_inv.consistent_winding);
    assert!(!p_inv.watertight);
    assert_matches_general(&pinched, "pinched_tets");

    // 4. Non-manifold edge (3 triangles sharing one edge).
    let mut fin = closed.clone();
    let v_extra = fin.add_vert(Vec3::new(0.5, 0.5, -1.0));
    fin.add_face(vec![0, 1, v_extra], 0, None);
    assert_matches_general(&fin, "nm_edge_fin");

    // 5. Flipped face winding on closed shell.
    let mut flipped = closed.clone();
    flipped.faces[0].verts.reverse();
    assert_matches_general(&flipped, "flipped_tet");
}

#[test]
fn issue_829_pinched_vertex_skips_bad_edge_diagnosis_with_identical_message() {
    let mut pinched = PolyMesh::new();
    add_tet(&mut pinched, Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z);
    add_tet(
        &mut pinched,
        Vec3::ZERO,
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(0.0, -1.0, 0.0),
        Vec3::new(0.0, 0.0, -1.0),
    );
    pinched.weld_and_clean(1e-9);

    let mut strict_scene = Scene::new();
    strict_scene.strict_manifold = true;
    let err = strict_scene.set_part("p", pinched.clone()).unwrap_err().to_string();
    assert!(err.contains("NMV=1") && err.contains("B=0") && err.contains("NM=0"), "{err}");
    assert!(!err.contains("bad edge"), "pinched vertex has no bad edges: {err}");

    let mut loose = Scene::new();
    loose.strict_manifold = false;
    loose.set_part("p", pinched).unwrap();
    let obs = loose.observe(0.0, None);
    assert!(!obs.ok);
    let w = obs.warnings.join(" | ");
    assert!(w.contains("invalid solid") && !w.contains("bad edge"), "{w}");
}

#[test]
fn issue_828_817_823_self_intersection_check_on_boxes_and_dense_meshes() {
    // Upstream's face_pairs_self_intersect (#828) is a wasm-only API we did not take; the
    // full check part of its test is kept.
    use codesculpt_core::boolean::{check_self_intersections_with_witness, SELF_INTERSECTION_BUDGET};
    use codesculpt_core::primitives::make_box;

    // Quad box + triangulated box: clean.
    let qbox = make_box(2.0, 2.0, 2.0, 1);
    let mut tbox = PolyMesh::new();
    for &v in &qbox.verts {
        tbox.add_vert(v);
    }
    for fi in 0..qbox.faces.len() {
        for tri in qbox.triangulate_face(fi) {
            tbox.add_face(tri.to_vec(), 0, None);
        }
    }
    for (label, m) in [("quad_box", &qbox), ("tri_box", &tbox)] {
        assert_eq!(check_self_intersections_with_witness(m, SELF_INTERSECTION_BUDGET).0, OverlapCheck::Clear, "{label}");
    }

    // Two overlapping boxes in one mesh: the full check finds the crossing.
    let mut crossing = make_box(2.0, 2.0, 2.0, 1);
    let mut other = make_box(2.0, 2.0, 2.0, 2);
    other.translate(Vec3::new(0.5, 0.5, 0.5));
    crossing.append_mesh(&other);
    assert_eq!(
        check_self_intersections_with_witness(&crossing, SELF_INTERSECTION_BUDGET).0,
        OverlapCheck::Overlap
    );

    // Subdivided clean mesh (~6k tris) clears through the BVH self-walk.
    let dense = codesculpt_core::ops::subsurf_catmull_clark(&qbox, 4, 2);
    let (ov, wit) = check_self_intersections_with_witness(&dense, SELF_INTERSECTION_BUDGET);
    assert_eq!(ov, OverlapCheck::Clear);
    assert!(wit.is_none());
}

#[test]
fn issue_826_827_stl_binary_and_ascii_fast_paths_preserve_weld_and_errors() {
    use codesculpt_core::export::write_stl_binary_bytes;
    use codesculpt_core::import::read_stl_bytes;
    use codesculpt_core::primitives::make_box;

    // 1. Binary STL roundtrip preserves exact vertex count and watertightness.
    let cube = make_box(2.0, 2.0, 2.0, 1);
    let bin = write_stl_binary_bytes(&cube).expect("write binary STL");
    let loaded = read_stl_bytes(&bin).expect("binary STL");
    let inv = MeshInvariants::compute(&loaded);
    assert!(inv.watertight && inv.verts == 8 && inv.faces == 12, "{inv:?}");

    // Binary STL with -0.0 and +0.0 welds them to the same vertex.
    let mut neg_zero_bin = vec![0u8; 84 + 50];
    neg_zero_bin[80..84].copy_from_slice(&1u32.to_le_bytes());
    let put_v = |buf: &mut [u8], off: usize, v: [f32; 3]| {
        for (i, c) in v.into_iter().enumerate() {
            buf[off + i * 4..off + i * 4 + 4].copy_from_slice(&c.to_le_bytes());
        }
    };
    put_v(&mut neg_zero_bin, 84 + 12, [-0.0, 0.0, 0.0]);
    put_v(&mut neg_zero_bin, 84 + 24, [1.0, 0.0, 0.0]);
    put_v(&mut neg_zero_bin, 84 + 36, [0.0, 1.0, 0.0]);
    let m0 = read_stl_bytes(&neg_zero_bin).expect("-0.0 binary STL");
    assert_eq!(m0.verts.len(), 3);

    // 2. ASCII STL edge cases: CRLF, tabs, mixed case, Unicode whitespace, vertical tab, no trailing newline.
    let ascii = "SOLID s\r\n\
        \tFaCeT normal 0 0 1\r\n\
        \t  OUTER loop\r\n\
        \t    VERTEX\t0\u{00A0}0\t0\r\n\
        \x0b   vertex 1 0 0\r\n\
        \t    vertex 0 1 0\r\n\
        \t  ENDLOOP\r\n\
        \tEndFacet\r\n\
        facet normal 0 0 1\n\
          outer loop\n\
            vertex 1 0 0\n\
            vertex 1 1 0\n\
            vertex 0 1 0\n\
          endloop\n\
        endfacet\n\
        endsolid s";
    let ma = read_stl_bytes(ascii.as_bytes()).expect("exotic ASCII STL");
    assert_eq!(ma.verts.len(), 4);
    assert_eq!(ma.faces.len(), 2);

    // Error paths stay intact.
    assert!(read_stl_bytes(b"solid s\nvertex 0 0 0\nendsolid\n").is_err());
    assert!(read_stl_bytes(b"solid s\nfacet normal 0 0 1\nvertex 0 0 0\nendsolid\n").is_err());
    assert!(read_stl_bytes(b"solid s\nfacet normal 0 0 1\nvertex NaN 0 0\nvertex 1 0 0\nvertex 0 1 0\nendfacet\nendsolid\n").is_err());
    assert!(read_stl_bytes(&[0xff, 0xfe, 0xfd]).is_err());
}

#[test]
fn issue_820_glb_roundtrip_with_right_sized_group_buffers() {
    // Upstream's indexed-triangle export API (#820) is wasm-only and not taken; the GLB part is.
    use codesculpt_core::export::write_glb_bytes;
    use codesculpt_core::import::read_glb_bytes;
    use codesculpt_core::primitives::make_box;

    let glb = write_glb_bytes(&make_box(2.0, 2.0, 2.0, 1), true).expect("glb");
    let reloaded = read_glb_bytes(&glb).expect("reload glb");
    let inv = MeshInvariants::compute(&reloaded);
    assert!(inv.watertight && (inv.volume - 8.0).abs() < 1e-4, "{inv:?}");

    // A dense smooth mesh emits more GLB vertices than the reservation; the tables grow.
    let dense = codesculpt_core::ops::subsurf_catmull_clark(&make_box(2.0, 2.0, 2.0, 1), 3, 2);
    let glb = write_glb_bytes(&dense, true).expect("dense glb");
    let reloaded = read_glb_bytes(&glb).expect("reload dense glb");
    let inv = MeshInvariants::compute(&reloaded);
    assert!(inv.watertight && inv.faces >= dense.faces.len(), "{inv:?}");
}
