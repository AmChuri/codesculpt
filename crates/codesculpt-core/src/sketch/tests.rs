use super::round::{chamfer, fillet, offset};
use super::*;
use crate::math::Vec3;
use crate::MeshInvariants;
use std::f64::consts::PI;

fn sq(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Pt> {
    vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

fn sk(rings: &[Vec<Pt>]) -> Sketch {
    Sketch::from_rings(rings, Fill::NonZero)
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

fn solid_ok(m: &crate::PolyMesh) -> MeshInvariants {
    let inv = MeshInvariants::compute(m);
    assert!(inv.watertight && inv.non_manifold_edges == 0 && inv.boundary_edges == 0, "{inv:?}");
    assert!(inv.signed_volume > 0.0, "{inv:?}");
    inv
}

#[test]
fn constructors_have_their_areas() {
    assert!(close(rect(6.0, 4.0, 1.0, 1.0, 0.0, 32).unwrap().area(), 24.0, 1e-12));
    let rounded = rect(10.0, 10.0, 0.0, 0.0, 2.0, 256).unwrap().area();
    assert!(close(rounded, 100.0 - (4.0 - PI) * 4.0, 1e-2), "{rounded}");
    let c = circle(1.0, 0.0, 0.0, 512).unwrap().area();
    assert!(close(c, PI, 1e-3), "{c}");
    let s = slot(10.0, 4.0, 0.0, 0.0, 256).unwrap();
    assert!(close(s.area(), 40.0 + PI * 4.0, 1e-2), "{}", s.area());
    assert!(rect(0.0, 1.0, 0.0, 0.0, 0.0, 8).is_err());
}

#[test]
fn union_cut_and_intersect_of_overlapping_squares() {
    let a = sk(&[sq(0.0, 0.0, 2.0, 2.0)]);
    let b = sk(&[sq(1.0, 1.0, 3.0, 3.0)]);
    let u = a.boolean(&b, BoolOp2::Union);
    assert_eq!(u.rings.len(), 1);
    assert!(close(u.area(), 7.0, 1e-12));
    assert_eq!(u.rings[0].len(), 8);
    let d = a.boolean(&b, BoolOp2::Difference);
    assert!(close(d.area(), 3.0, 1e-12) && d.rings[0].len() == 6);
    let i = a.boolean(&b, BoolOp2::Intersection);
    assert!(close(i.area(), 1.0, 1e-12) && i.rings[0].len() == 4);
    // the seam corners are where the two outlines cross
    assert_eq!(u.seams[0].iter().filter(|&&s| s).count(), 2);
}

#[test]
fn touching_edges_join_and_part_cleanly() {
    // side by side: one rectangle with no point left in the shared edge
    let a = sk(&[sq(0.0, 0.0, 1.0, 1.0)]);
    let b = sk(&[sq(1.0, 0.0, 2.0, 1.0)]);
    let u = a.boolean(&b, BoolOp2::Union);
    assert_eq!(u.rings.len(), 1);
    assert_eq!(u.rings[0].len(), 4, "{:?}", u.rings);
    assert!(close(u.area(), 2.0, 1e-12));
    // a cut that shares part of an edge, and one that shares a whole side
    let big = sk(&[sq(0.0, 0.0, 4.0, 2.0)]);
    let d = big.boolean(&sk(&[sq(2.0, 0.0, 6.0, 1.0)]), BoolOp2::Difference);
    assert!(close(d.area(), 6.0, 1e-12) && d.rings.len() == 1 && d.rings[0].len() == 6, "{:?}", d.rings);
    let half = big.boolean(&sk(&[sq(2.0, 0.0, 4.0, 2.0)]), BoolOp2::Difference);
    assert!(close(half.area(), 4.0, 1e-12) && half.rings[0].len() == 4, "{:?}", half.rings);
    // the same square twice, and a square inside another sharing two sides
    assert!(close(a.boolean(&a, BoolOp2::Union).area(), 1.0, 1e-12));
    assert!(a.boolean(&a, BoolOp2::Difference).is_empty());
    let corner = sk(&[sq(0.0, 0.0, 0.5, 0.5)]);
    assert!(close(a.boolean(&corner, BoolOp2::Difference).area(), 0.75, 1e-12));
    assert!(close(a.boolean(&corner, BoolOp2::Intersection).area(), 0.25, 1e-12));
    // squares meeting at one corner stay two areas
    let diag = sk(&[sq(1.0, 1.0, 2.0, 2.0)]);
    assert!(close(a.boolean(&diag, BoolOp2::Union).area(), 2.0, 1e-12));
    assert!(a.boolean(&diag, BoolOp2::Intersection).is_empty());
}

#[test]
fn holes_are_clockwise_and_belong_to_their_outline() {
    let plate = sk(&[sq(0.0, 0.0, 10.0, 10.0)]);
    let holes = Sketch::union_all(&[circle(1.0, 3.0, 3.0, 32).unwrap(), circle(1.0, 7.0, 7.0, 32).unwrap()]);
    let s = plate.boolean(&holes, BoolOp2::Difference);
    assert_eq!(s.counts(), (1, 2));
    assert!(s.rings.iter().filter(|r| area(r) < 0.0).count() == 2);
    let regions = s.regions();
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].1.len(), 2);
    // an island inside the hole is its own region
    let island = s.boolean(&circle(0.5, 3.0, 3.0, 16).unwrap(), BoolOp2::Union);
    assert_eq!(island.regions().len(), 2);
}

#[test]
fn fill_rules_and_crossing_outlines() {
    let outer = sq(0.0, 0.0, 6.0, 6.0);
    let inner = sq(2.0, 2.0, 4.0, 4.0);
    let nz = Sketch::from_rings(&[outer.clone(), inner.clone()], Fill::NonZero);
    let eo = Sketch::from_rings(&[outer, inner], Fill::EvenOdd);
    assert!(close(nz.area(), 36.0, 1e-12) && close(eo.area(), 32.0, 1e-12));
    let bowtie = vec![(0.0, 0.0), (2.0, 2.0), (2.0, 0.0), (0.0, 2.0)];
    let err = Sketch::from_outline(&bowtie).unwrap_err();
    assert!(err.contains("crosses itself at (1, 1)"), "{err}");
    let filled = Sketch::from_rings(&[bowtie], Fill::NonZero);
    assert_eq!(filled.rings.len(), 2);
    assert!(close(filled.area(), 2.0, 1e-12));
    // a clockwise outline is turned counter-clockwise
    let cw: Vec<Pt> = sq(0.0, 0.0, 1.0, 1.0).into_iter().rev().collect();
    assert!(Sketch::from_outline(&cw).unwrap().area() > 0.0);
}

#[test]
fn offsets_grow_round_and_shrink_sharp() {
    let s = sk(&[sq(0.0, 0.0, 2.0, 2.0)]);
    let grown = offset(&s, 1.0, true, 1024);
    assert!(close(grown.area(), 4.0 + 8.0 + PI, 1e-3), "{}", grown.area());
    let mitred = offset(&s, 1.0, false, 32);
    assert!(close(mitred.area(), 16.0, 1e-9) && mitred.rings[0].len() == 4);
    let shrunk = offset(&sk(&[sq(0.0, 0.0, 4.0, 4.0)]), -1.0, true, 32);
    assert!(close(shrunk.area(), 4.0, 1e-9) && shrunk.rings[0].len() == 4, "{:?}", shrunk.rings);
    assert!(offset(&s, -1.5, true, 32).is_empty());
    // a hole shrinks as the plate grows, and closes when the offset passes its radius
    let plate = s.boolean(&sk(&[sq(0.5, 0.5, 1.5, 1.5)]), BoolOp2::Difference);
    assert_eq!(offset(&plate, 0.2, true, 32).counts(), (1, 1));
    assert_eq!(offset(&plate, 0.6, true, 32).counts(), (1, 0));
    // an L's inner corner grows round on the outside only
    let l = sk(&[vec![(0.0, 0.0), (4.0, 0.0), (4.0, 1.0), (1.0, 1.0), (1.0, 4.0), (0.0, 4.0)]]);
    let lo = offset(&l, 0.5, true, 64);
    assert!(lo.rings.len() == 1 && lo.area() > l.area());
}

#[test]
fn fillets_round_corners_and_keep_holes() {
    let s = sk(&[sq(0.0, 0.0, 10.0, 10.0)]);
    let (f, rep) = fillet(&s, 2.0, false, 1024);
    assert_eq!((rep.done, rep.reduced, rep.skipped), (4, 0, 0));
    assert!(close(f.area(), 100.0 - (4.0 - PI) * 4.0, 1e-3), "{}", f.area());
    // too big for the 4-wide side: the radius shrinks to fit
    let (thin, rep) = fillet(&sk(&[sq(0.0, 0.0, 10.0, 4.0)]), 3.0, false, 256);
    assert_eq!(rep.reduced, 4);
    assert!(thin.area() > 30.0 && thin.area() < 40.0, "{}", thin.area());
    // a small hole is kept (no offsetting in and out)
    let holed = s.boolean(&circle(1.0, 5.0, 5.0, 32).unwrap(), BoolOp2::Difference);
    let (fh, _) = fillet(&holed, 3.0, false, 64);
    assert_eq!(fh.counts(), (1, 1));
    // an inner corner gains (1 - pi/4) r^2
    let l = sk(&[vec![(0.0, 0.0), (4.0, 0.0), (4.0, 1.0), (1.0, 1.0), (1.0, 4.0), (0.0, 4.0)]]);
    let (inner_only, _) = fillet(&l, 0.4, false, 2048);
    let convex_loss = 5.0 * (1.0 - PI / 4.0) * 0.16;
    let concave_gain = (1.0 - PI / 4.0) * 0.16;
    assert!(close(inner_only.area(), 7.0 - convex_loss + concave_gain, 1e-3), "{}", inner_only.area());
    // a curve is not a corner
    let c = circle(5.0, 0.0, 0.0, 64).unwrap();
    assert_eq!(fillet(&c, 1.0, false, 32).1.done, 0);
}

#[test]
fn seam_fillet_rounds_only_where_the_operands_meet() {
    let a = sk(&[sq(0.0, 0.0, 10.0, 4.0)]);
    let b = sk(&[sq(3.0, 0.0, 7.0, 8.0)]);
    let u = a.boolean(&b, BoolOp2::Union);
    let (f, rep) = fillet(&u, 1.0, true, 512);
    assert_eq!(rep.done, 2);
    assert!(close(f.area(), u.area() + 2.0 * (1.0 - PI / 4.0), 1e-3), "{}", f.area());
    // the rectangles' own corners stay sharp
    assert!(f.rings[0].contains(&(0.0, 0.0)) && f.rings[0].contains(&(7.0, 8.0)));
    // a notch cut in the top edge: its rim corners are seams, its floor corners the cutter's own
    let notch = a.boolean(&sk(&[sq(4.0, 2.0, 6.0, 6.0)]), BoolOp2::Difference);
    let (n, rep) = fillet(&notch, 0.5, true, 256);
    assert_eq!(rep.done, 2);
    assert!(close(n.area(), notch.area() - 2.0 * (1.0 - PI / 4.0) * 0.25, 1e-3), "{}", n.area());
    assert!(n.rings[0].contains(&(4.0, 2.0)) && n.rings[0].contains(&(6.0, 2.0)));
}

#[test]
fn chamfers_cut_corners() {
    let (c, rep) = chamfer(&sk(&[sq(0.0, 0.0, 10.0, 10.0)]), 1.0, false);
    assert_eq!(rep.done, 4);
    assert!(close(c.area(), 98.0, 1e-9) && c.rings[0].len() == 8);
}

#[test]
fn transforms_keep_the_material_on_the_left() {
    let s = sk(&[vec![(0.0, 0.0), (3.0, 0.0), (0.0, 1.0)]]);
    let m = s.scaled(-1.0, 1.0);
    assert!(m.area() > 0.0 && close(m.area(), 1.5, 1e-12));
    let r = s.rotated(90.0, 0.0, 0.0);
    assert!(close(r.bbox()[3], 3.0, 1e-12) && r.area() > 0.0);
    assert!(close(s.translated(1.0, 2.0).bbox()[0], 1.0, 1e-12));
}

#[test]
fn solids_are_watertight_with_their_holes() {
    let plate = rect(60.0, 40.0, 0.0, 0.0, 6.0, 32).unwrap().boolean(&circle(5.0, 20.0, 10.0, 32).unwrap(), BoolOp2::Difference);
    let e = solid_ok(&solid::extrude(&plate, 0.0, 5.0, 1).unwrap());
    assert!(close(e.volume, plate.area() * 5.0, 1e-6), "{}", e.volume);
    assert_eq!(e.genus, 1);
    // many holes (a grille) in one region
    let holes: Vec<Sketch> = (0..10).flat_map(|i| (0..6).map(move |j| circle(1.0, -27.0 + 6.0 * i as f64, -15.0 + 6.0 * j as f64, 12).unwrap())).collect();
    let grille = plate.boolean(&Sketch::union_all(&holes), BoolOp2::Difference);
    let g = solid_ok(&solid::extrude(&grille, 0.0, 2.0, 1).unwrap());
    assert!(g.genus >= 40, "{}", g.genus);
    // a ring section revolved: Pappus' volume, and its hole is a sealed hollow
    let ring = sk(&[sq(10.0, 0.0, 14.0, 4.0)]).boolean(&sk(&[sq(11.0, 1.0, 13.0, 3.0)]), BoolOp2::Difference);
    let r = solid_ok(&solid::revolve(&ring, 256, 1).unwrap());
    let want = 2.0 * PI * 12.0 * ring.area();
    assert!(close(r.volume, want, want * 2e-3), "{} vs {want}", r.volume);
    let err = solid::revolve(&sk(&[sq(-1.0, 0.0, 1.0, 1.0)]), 32, 1).unwrap_err();
    assert!(err.contains("crosses the axis"), "{err}");
    // loft from a holed square to a holed circle
    let a = sk(&[sq(-10.0, -10.0, 10.0, 10.0)]).boolean(&circle(3.0, 0.0, 0.0, 24).unwrap(), BoolOp2::Difference);
    let b = circle(8.0, 0.0, 0.0, 48).unwrap().boolean(&circle(2.0, 0.0, 0.0, 24).unwrap(), BoolOp2::Difference);
    let l = solid_ok(&solid::loft(&[(0.0, a.clone()), (20.0, b.clone())], 1).unwrap());
    assert_eq!(l.genus, 1);
    let err = solid::loft(&[(0.0, a), (10.0, circle(8.0, 0.0, 0.0, 32).unwrap())], 1).unwrap_err();
    assert!(err.contains("same outlines and holes"), "{err}");
    // sweep along a bent path, and round a closed loop
    let path = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 20.0), Vec3::new(10.0, 0.0, 30.0)];
    let tube = circle(3.0, 0.0, 0.0, 24).unwrap().boolean(&circle(2.0, 0.0, 0.0, 24).unwrap(), BoolOp2::Difference);
    assert_eq!(solid_ok(&solid::sweep(&tube, &path, false, 1.0, 0.0, 1).unwrap()).genus, 1);
    let lp: Vec<Vec3> = (0..24).map(|i| {
        let a = i as f64 * PI / 12.0;
        Vec3::new(20.0 * a.cos(), 20.0 * a.sin(), 0.0)
    }).collect();
    // a hollow ring: the outer and inner walls are two closed surfaces
    let torus = solid_ok(&solid::sweep(&tube, &lp, true, 1.0, 0.0, 1).unwrap());
    assert_eq!(torus.components, 2);
    assert!(solid::extrude(&Sketch::default(), 0.0, 1.0, 1).unwrap_err().contains("empty"));
}

/// A 400-point toothed outline: 50 teeth of 8 points.
fn gear_outline() -> Vec<Pt> {
    let mut pts = Vec::new();
    for t in 0..50 {
        for (k, r) in [(0.0, 30.0), (0.15, 30.0), (0.3, 33.0), (0.45, 33.5), (0.55, 33.5), (0.7, 33.0), (0.85, 30.0), (0.95, 30.0)] {
            let a = (t as f64 + k) * std::f64::consts::TAU / 50.0;
            pts.push((r * a.cos(), r * a.sin()));
        }
    }
    pts
}

#[test]
fn offset_and_fillet_of_a_400_point_outline_are_fast() {
    let s = Sketch::from_outline(&gear_outline()).unwrap();
    assert_eq!(s.point_count(), 400);
    let mut best = f64::INFINITY;
    for _ in 0..3 {
        let t0 = std::time::Instant::now();
        let o = offset(&s, 0.8, true, 32);
        let (f, rep) = fillet(&o, 0.3, false, 32);
        best = best.min(t0.elapsed().as_secs_f64() * 1000.0);
        assert!(rep.done > 0 && f.rings.len() == 1 && f.area() > s.area());
    }
    // release builds only: debug builds are many times slower
    if !cfg!(debug_assertions) {
        assert!(best < 50.0, "offset + fillet took {best:.1} ms");
    }
}
