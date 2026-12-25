//! `inset()` on a flat face that a boolean, a union or `bisect` left in several triangles
//! (upstream issue #799): `box(2, 2, 1) | cut(cyl(0.3, 2)) | inset("top", 0.05, -0.05)` failed
//! with "amount 0.05 does not fit face 15", because every triangle of the cap was inset on its
//! own (a pit per triangle, or an error on the slivers). Selected faces that share edges and lie
//! in one plane are now inset as one region: one border along its outer edge and one round each
//! hole, then the inner region moved by `depth`. Outline edges that shrink to nothing on the way
//! (short edges at the sharp corners a cut leaves where it crosses the cap's edge) drop out.

use codesculpt_core::boolean::{check_self_intersections, BoolOp, OverlapCheck, SELF_INTERSECTION_BUDGET};
use codesculpt_core::invariants::MeshInvariants;
use codesculpt_core::math::Vec3;
use codesculpt_core::mesh::PolyMesh;
use codesculpt_core::selector::FaceSelector;
use codesculpt_core::Scene;
use std::f64::consts::PI;

const SEGS: usize = 32;

/// `p`: a 2 x 2 x `h` box centred on the origin, cut by `SEGS`-sided r = 0.3 through holes at
/// `holes` (x positions on the x axis).
fn holed_box(h: f64, holes: &[f64]) -> Scene {
    let mut s = Scene::new();
    s.strict_manifold = true;
    s.add_box("p", 2.0, 2.0, h, Vec3::ZERO).expect("box");
    for &x in holes {
        s.add_cyl("hole", 0.3, 2.0 * h, SEGS, Vec3::new(x, 0.0, 0.0), 'z').expect("cylinder");
        s.boolean_parts("p", "hole", BoolOp::Difference, false).expect("cut");
    }
    s
}

/// Watertight, manifold, consistently wound and free of self-intersections.
fn assert_solid(m: &PolyMesh, what: &str) {
    let inv = MeshInvariants::compute(m);
    assert!(inv.is_valid_solid(), "{what}: not a valid solid: {inv:?}");
    assert_eq!(check_self_intersections(m, SELF_INTERSECTION_BUDGET), OverlapCheck::Clear, "{what}");
}

/// Volume the sloped rim and the moved floor add (`depth > 0`) or remove: `depth` times the mean
/// area of the region offset by 0..`w`. With mitered corners and no edge shrinking away that
/// area is quadratic in the offset, so Simpson's rule is exact (the prismatoid formula).
fn inset_volume(depth: f64, w: f64, area: impl Fn(f64) -> f64) -> f64 {
    depth * (area(0.0) + 4.0 * area(0.5 * w) + area(w)) / 6.0
}

/// Area of the top of `holed_box` offset by `s`: the square shrinks, each `SEGS`-gon hole grows.
fn holed_top_area(s: f64, holes: usize) -> f64 {
    let apothem = 0.3 * (PI / SEGS as f64).cos();
    let hole = SEGS as f64 * (apothem + s).powi(2) * (PI / SEGS as f64).tan();
    (2.0 - 2.0 * s).powi(2) - holes as f64 * hole
}

fn top_count(m: &PolyMesh) -> usize {
    FaceSelector::Top.select(m).len()
}

#[test]
fn inset_on_a_boolean_cap_borders_the_whole_flat_region() {
    for depth in [-0.05, 0.05, 0.0] {
        let mut s = holed_box(1.0, &[0.0]);
        let before = s.get_part("p").unwrap().signed_volume();
        assert!(top_count(s.get_part("p").unwrap()) > 2, "the cut should leave the top in triangles");
        let inv = s.inset("p", &FaceSelector::Top, 0.05, depth).unwrap_or_else(|e| panic!("depth {depth}: {e}"));
        let m = s.get_part("p").unwrap();
        assert_solid(m, &format!("depth {depth}"));
        let expect = before + inset_volume(depth, 0.05, |s| holed_top_area(s, 1));
        assert!((inv.volume - expect).abs() < 1e-9, "depth {depth}: volume {} expected {expect}", inv.volume);

        // One rim quad per outline edge: 4 along the square, SEGS round the hole.
        assert_eq!(m.faces.iter().filter(|f| f.has_tag("rim")).count(), 4 + SEGS, "depth {depth}");
        let inner: Vec<Vec3> =
            m.faces.iter().filter(|f| f.has_tag("inner")).flat_map(|f| f.verts.iter().map(|&v| m.verts[v])).collect();
        assert!(!inner.is_empty());
        assert!(m.faces.iter().filter(|f| f.has_tag("inner")).all(|f| f.has_tag("top")), "inner faces keep their tags");
        // The floor is flat at depth, 0.05 in from the outer edge and from every side of the hole.
        let (mut max_xy, mut min_r) = (0.0f64, f64::INFINITY);
        for p in &inner {
            assert!((p.z - (0.5 + depth)).abs() < 1e-12, "depth {depth}: floor point {p:?}");
            max_xy = max_xy.max(p.x.abs()).max(p.y.abs());
            min_r = min_r.min(p.x.hypot(p.y));
        }
        assert!((max_xy - 0.95).abs() < 1e-12, "depth {depth}: outer border ends at {max_xy}");
        let hole_corner = 0.3 + 0.05 / (PI / SEGS as f64).cos();
        assert!((min_r - hole_corner).abs() < 1e-9, "depth {depth}: hole border ends at {min_r}, expected {hole_corner}");
    }
}

#[test]
fn inset_region_that_does_not_fit_names_the_region_and_the_largest_amount() {
    let c = (PI / SEGS as f64).cos();
    let apothem = 0.3 * c;
    // (holes, amount, largest amount that fits): a hole whose border meets the outer border, two
    // holes whose borders meet, and a hole 0.08 from the edge.
    let cases: [(&[f64], f64, f64); 3] = [
        (&[0.0], 0.4, (c - apothem) / (1.0 + c)),
        (&[-0.35, 0.35], 0.1, 0.35 * c - apothem),
        (&[0.62], 0.05, 0.08 * c / (1.0 + c)),
    ];
    for (holes, amount, limit) in cases {
        let mut s = holed_box(1.0, holes);
        let err = s.inset("p", &FaceSelector::Top, amount, -0.05).unwrap_err().to_string();
        assert!(err.contains("does not fit the flat region of") && err.contains(&format!("amount {amount}")), "{err}");
        let said: f64 = err.split("narrower than ").nth(1).unwrap().trim_end_matches(')').parse().unwrap();
        assert!((said - limit).abs() < 2e-6, "{holes:?}: said {said}, expected {limit}: {err}");

        // Just under the limit fits and is a clean solid; just over it does not.
        let before = s.get_part("p").unwrap().signed_volume();
        let w = limit * 0.999;
        let inv = s.inset("p", &FaceSelector::Top, w, -0.05).unwrap_or_else(|e| panic!("{holes:?} {w}: {e}"));
        assert_solid(s.get_part("p").unwrap(), &format!("{holes:?} at {w}"));
        if holes.len() == 1 && holes[0] == 0.0 {
            let expect = before + inset_volume(-0.05, w, |s| holed_top_area(s, 1));
            assert!((inv.volume - expect).abs() < 1e-9, "volume {} expected {expect}", inv.volume);
        }
        let mut s = holed_box(1.0, holes);
        assert!(s.inset("p", &FaceSelector::Top, limit * 1.001, -0.05).is_err(), "{holes:?}");
    }
}

#[test]
fn inset_region_after_union_and_bisect() {
    // Two boxes unioned side by side: one 3.5 x 2 top in several triangles.
    let mut s = Scene::new();
    s.strict_manifold = true;
    s.add_box("p", 2.0, 2.0, 1.0, Vec3::ZERO).unwrap();
    s.add_box("q", 2.0, 2.0, 1.0, Vec3::new(1.5, 0.0, 0.0)).unwrap();
    s.boolean_parts("p", "q", BoolOp::Union, false).unwrap();
    assert!(top_count(s.get_part("p").unwrap()) > 1);
    let inv = s.inset("p", &FaceSelector::Top, 0.1, -0.1).unwrap();
    let m = s.get_part("p").unwrap();
    assert_solid(m, "union");
    let expect = 7.0 + inset_volume(-0.1, 0.1, |s| (3.5 - 2.0 * s) * (2.0 - 2.0 * s));
    assert!((inv.volume - expect).abs() < 1e-9, "union: volume {} expected {expect}", inv.volume);
    let xs: Vec<f64> = m.faces.iter().filter(|f| f.has_tag("inner")).flat_map(|f| f.verts.iter().map(|&v| m.verts[v].x)).collect();
    let (lo, hi) = xs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &x| (a.min(x), b.max(x)));
    assert!((lo + 0.9).abs() < 1e-12 && (hi - 2.4).abs() < 1e-12, "union floor spans {lo}..{hi}");

    // A holed bar cut flat by bisect: the cap is one region with a hole, raised and sunk.
    for depth in [-0.2, 0.2] {
        let mut s = holed_box(2.0, &[0.0]);
        let cut = codesculpt_core::remesh::bisect_mesh(s.get_part("p").unwrap(), Vec3::Z, 0.3, false, 99).unwrap();
        s.set_part("p", cut).unwrap();
        let before = s.get_part("p").unwrap().signed_volume();
        assert!(top_count(s.get_part("p").unwrap()) > 2);
        let inv = s.inset("p", &FaceSelector::Top, 0.1, depth).unwrap_or_else(|e| panic!("bisect {depth}: {e}"));
        assert_solid(s.get_part("p").unwrap(), &format!("bisect {depth}"));
        let expect = before + inset_volume(depth, 0.1, |s| holed_top_area(s, 1));
        assert!((inv.volume - expect).abs() < 1e-9, "bisect {depth}: volume {} expected {expect}", inv.volume);
    }

    // A slanted bisect cap (two triangles, not axis-aligned): one border round the rectangle.
    let mut s = Scene::new();
    s.strict_manifold = true;
    s.add_box("p", 2.0, 2.0, 2.0, Vec3::ZERO).unwrap();
    let n = Vec3::new(0.3, 0.0, 1.0);
    let cut = codesculpt_core::remesh::bisect_mesh(s.get_part("p").unwrap(), n, 0.2, false, 99).unwrap();
    s.set_part("p", cut).unwrap();
    let before = s.get_part("p").unwrap().signed_volume();
    let tops = FaceSelector::Top.select(s.get_part("p").unwrap());
    assert!(tops.len() > 1);
    let cap_area: f64 = tops.iter().map(|&fi| s.get_part("p").unwrap().face_area(fi)).sum();
    let slope_len = cap_area / 2.0;
    let inv = s.inset("p", &FaceSelector::Top, 0.1, -0.1).unwrap();
    assert_solid(s.get_part("p").unwrap(), "slanted bisect");
    let expect = before + inset_volume(-0.1, 0.1, |s| (slope_len - 2.0 * s) * (2.0 - 2.0 * s));
    assert!((inv.volume - expect).abs() < 1e-9, "slanted: volume {} expected {expect}", inv.volume);
}

#[test]
fn inset_of_a_lone_face_is_unchanged() {
    // A face with no coplanar selected neighbour is inset as before: one inner quad, four rims.
    let b = codesculpt_core::primitives::make_box(2.0, 2.0, 1.0, 1);
    let m = codesculpt_core::ops::inset_faces(&b, &FaceSelector::Top, 0.3, -0.5, 2).unwrap();
    assert_eq!(m.faces.len(), 10);
    assert_eq!(m.faces.iter().filter(|f| f.has_tag("rim")).count(), 4);
    let inner: Vec<_> = m.faces.iter().filter(|f| f.has_tag("inner")).collect();
    assert_eq!(inner.len(), 1);
    assert_eq!(inner[0].verts.len(), 4);
    assert_solid(&m, "box top");
    // Every side of a box is its own plane: six separate insets.
    let m = codesculpt_core::ops::inset_faces(&b, &FaceSelector::All, 0.1, 0.1, 2).unwrap();
    assert_eq!(m.faces.iter().filter(|f| f.has_tag("inner")).count(), 6);
    assert_solid(&m, "box all");
    // Zero and negative amounts are still refused.
    let mut s = holed_box(1.0, &[0.0]);
    for bad in [0.0, -0.05] {
        let e = s.inset("p", &FaceSelector::Top, bad, -0.05).unwrap_err().to_string();
        assert!(e.contains("inset: amount must be a finite distance > 0"), "{e}");
    }
}

/// A 2 x 1 x 1 box whose top is two 1 x 1 quads (split at x = 0) with materials `mats`.
fn split_top_box(mats: [u16; 2]) -> PolyMesh {
    let mut m = PolyMesh::new();
    for (x, y, z) in [
        (-1.0, -0.5, 0.0),
        (1.0, -0.5, 0.0),
        (1.0, 0.5, 0.0),
        (-1.0, 0.5, 0.0),
        (-1.0, -0.5, 1.0),
        (0.0, -0.5, 1.0),
        (1.0, -0.5, 1.0),
        (1.0, 0.5, 1.0),
        (0.0, 0.5, 1.0),
        (-1.0, 0.5, 1.0),
    ] {
        m.add_vert(Vec3::new(x, y, z));
    }
    let faces: [&[usize]; 7] =
        [&[0, 3, 2, 1], &[4, 5, 8, 9], &[5, 6, 7, 8], &[0, 1, 6, 5, 4], &[2, 3, 9, 8, 7], &[3, 0, 4, 9], &[1, 2, 7, 6]];
    for f in faces {
        m.add_face(f.to_vec(), 1, None);
    }
    m.faces[1].mat_id = mats[0];
    m.faces[2].mat_id = mats[1];
    m
}

#[test]
fn coplanar_faces_of_one_material_inset_together_and_of_two_apart() {
    use codesculpt_core::ops::inset_faces;
    // One material: one 2 x 1 region (6 outline edges, the split points included).
    let m = inset_faces(&split_top_box([0, 0]), &FaceSelector::Top, 0.1, -0.1, 2).unwrap();
    assert_solid(&m, "one material");
    assert_eq!(m.faces.iter().filter(|f| f.has_tag("rim")).count(), 6);
    let expect = 2.0 + inset_volume(-0.1, 0.1, |s| (2.0 - 2.0 * s) * (1.0 - 2.0 * s));
    assert!((m.signed_volume() - expect).abs() < 1e-12, "volume {} expected {expect}", m.signed_volume());
    // Two materials: each quad keeps its own border and colour, as before.
    let m = inset_faces(&split_top_box([0, 1]), &FaceSelector::Top, 0.1, -0.1, 2).unwrap();
    assert_solid(&m, "two materials");
    assert_eq!(m.faces.iter().filter(|f| f.has_tag("rim")).count(), 8);
    let inner: Vec<u16> = m.faces.iter().filter(|f| f.has_tag("inner")).map(|f| f.mat_id).collect();
    assert_eq!(inner, [0, 1]);
    let expect = 2.0 + inset_volume(-0.1, 0.1, |s| 2.0 * (1.0 - 2.0 * s).powi(2));
    assert!((m.signed_volume() - expect).abs() < 1e-12, "volume {} expected {expect}", m.signed_volume());
}

/// 4 x 4 x 1 block with a tetrahedral dimple under the triangle P H1 H2 of its top, P = (2, 0)
/// on the front edge: the flat top region's outline passes P twice (A P H1 H2 P B C D), yet
/// every edge of the solid is manifold. Returns the block and the top outline points.
fn dimpled_block() -> (PolyMesh, Vec<(f64, f64)>) {
    let mut m = PolyMesh::new();
    // top A P B C D H1 H2, bottom A B C D, dimple tip Q
    for (x, y, z) in [
        (0.0, 0.0, 1.0),
        (2.0, 0.0, 1.0),
        (4.0, 0.0, 1.0),
        (4.0, 4.0, 1.0),
        (0.0, 4.0, 1.0),
        (1.5, 1.0, 1.0),
        (2.5, 1.0, 1.0),
        (0.0, 0.0, 0.0),
        (4.0, 0.0, 0.0),
        (4.0, 4.0, 0.0),
        (0.0, 4.0, 0.0),
        (2.0, 0.6, 0.5),
    ] {
        m.add_vert(Vec3::new(x, y, z));
    }
    let faces: [&[usize]; 14] = [
        &[0, 1, 5],
        &[0, 5, 4],
        &[5, 6, 4],
        &[6, 3, 4],
        &[6, 2, 3],
        &[1, 2, 6],
        &[5, 1, 11],
        &[6, 5, 11],
        &[1, 6, 11],
        &[7, 10, 9, 8],
        &[7, 8, 2, 1, 0],
        &[8, 9, 3, 2],
        &[9, 10, 4, 3],
        &[10, 7, 0, 4],
    ];
    for f in faces {
        m.add_face(f.to_vec(), 1, None);
    }
    let outline = [0, 1, 5, 6, 1, 2, 3, 4].iter().map(|&v| (m.verts[v].x, m.verts[v].y)).collect();
    (m, outline)
}

#[test]
fn region_whose_outline_touches_itself_at_one_vertex() {
    use codesculpt_core::ops::inset_faces;
    let (m, outline) = dimpled_block();
    assert_solid(&m, "dimpled block");
    let before = 16.0 - 1.0 / 12.0;
    assert!((m.signed_volume() - before).abs() < 1e-12);
    let floor = |amount: f64| -> f64 {
        let r = inset_faces(&m, &FaceSelector::Top, amount, 0.0, 2).unwrap();
        r.faces.iter().enumerate().filter(|(_, f)| f.has_tag("inner")).map(|(fi, _)| r.face_area(fi)).sum()
    };
    for depth in [-0.3, 0.3] {
        let r = inset_faces(&m, &FaceSelector::Top, 0.1, depth, 2).unwrap();
        assert_solid(&r, &format!("depth {depth}"));
        assert_eq!(r.faces.iter().filter(|f| f.has_tag("rim")).count(), 8);
        let expect = before + depth * (15.5 + 4.0 * floor(0.05) + floor(0.1)) / 6.0;
        assert!((r.signed_volume() - expect).abs() < 1e-9, "depth {depth}: volume {} expected {expect}", r.signed_volume());
        // Every floor point is the full border width from the old outline.
        let seg = |p: (f64, f64), a: (f64, f64), b: (f64, f64)| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
        };
        for f in r.faces.iter().filter(|f| f.has_tag("inner")) {
            for &v in &f.verts {
                let p = (r.verts[v].x, r.verts[v].y);
                assert!((r.verts[v].z - (1.0 + depth)).abs() < 1e-12);
                let d = (0..8).map(|i| seg(p, outline[i], outline[(i + 1) % 8])).fold(f64::INFINITY, f64::min);
                assert!(d > 0.1 - 1e-9, "floor point {p:?} is {d} from the outline");
            }
        }
    }
}

/// Volume added (`depth > 0`) or removed by an inset of `amount` on the top of `m`: `depth` times
/// the mean area of the inset region over offsets 0..`amount`, each area measured as the floor
/// of a flat inset (composite Simpson: the area is quadratic between the points where an edge
/// of the outline shrinks away).
fn inset_volume_measured(m: &PolyMesh, amount: f64, depth: f64) -> f64 {
    let floor = |s: f64| -> f64 {
        if s == 0.0 {
            return FaceSelector::Top.select(m).iter().map(|&fi| m.face_area(fi)).sum();
        }
        let r = codesculpt_core::ops::inset_faces(m, &FaceSelector::Top, s, 0.0, 2).expect("flat inset");
        r.faces.iter().enumerate().filter(|(_, f)| f.has_tag("inner")).map(|(fi, _)| r.face_area(fi)).sum()
    };
    let n = 64;
    let mut sum = floor(0.0) + floor(amount);
    for i in 1..n {
        sum += if i % 2 == 1 { 4.0 } else { 2.0 } * floor(amount * i as f64 / n as f64);
    }
    depth * sum / (3.0 * n as f64)
}

#[test]
fn edges_that_shrink_away_drop_out_of_the_border() {
    // A shallow round notch in the front edge: where the circle meets the edge the corners are
    // sharp and the circle's first segments are short, so they shrink to nothing well before
    // 0.1 (a border that kept every edge would have to be narrower). They drop out: their rim
    // faces end in a point and their neighbours' rims bend there.
    for depth in [-0.1, 0.1] {
        let mut s = Scene::new();
        s.strict_manifold = true;
        s.add_box("p", 2.0, 2.0, 1.0, Vec3::ZERO).unwrap();
        s.add_cyl("notch", 0.3, 2.0, SEGS, Vec3::new(0.0, -1.2, 0.0), 'z').unwrap();
        s.boolean_parts("p", "notch", BoolOp::Difference, false).unwrap();
        let m = s.get_part("p").unwrap().as_ref().clone();
        let expect = m.signed_volume() + inset_volume_measured(&m, 0.1, depth);
        let inv = s.inset("p", &FaceSelector::Top, 0.1, depth).unwrap_or_else(|e| panic!("depth {depth}: {e}"));
        let r = s.get_part("p").unwrap();
        assert_solid(r, &format!("notch {depth}"));
        assert!((inv.volume - expect).abs() < 1e-7, "depth {depth}: volume {} expected {expect}", inv.volume);
        let rims: Vec<usize> = r.faces.iter().filter(|f| f.has_tag("rim")).map(|f| f.verts.len()).collect();
        assert!(rims.contains(&3) && rims.contains(&5), "no edge dropped out: {rims:?}");
    }

    // A strip that closes up is still refused at its half width: two unit boxes side by side
    // make a 2 x 1 top in several triangles.
    let mut s = Scene::new();
    s.strict_manifold = true;
    s.add_box("p", 1.0, 1.0, 1.0, Vec3::new(-0.5, 0.0, 0.0)).unwrap();
    s.add_box("q", 1.0, 1.0, 1.0, Vec3::new(0.5, 0.0, 0.0)).unwrap();
    s.boolean_parts("p", "q", BoolOp::Union, false).unwrap();
    assert!(top_count(s.get_part("p").unwrap()) > 1);
    let err = s.inset("p", &FaceSelector::Top, 0.5, -0.1).unwrap_err().to_string();
    assert!(err.contains("does not fit the flat region of") && err.contains("narrower than 0.500000"), "{err}");
    let inv = s.inset("p", &FaceSelector::Top, 0.49, -0.1).unwrap();
    assert_solid(s.get_part("p").unwrap(), "strip");
    let expect = 2.0 + inset_volume(-0.1, 0.49, |s| (2.0 - 2.0 * s) * (1.0 - 2.0 * s));
    assert!((inv.volume - expect).abs() < 1e-9, "strip: volume {} expected {expect}", inv.volume);
}
