//! `part | emboss("Text", on=, at=, height=, depth=)` and `| deboss(...)`: text raised on or cut
//! into curved and flat faces, watertight and reading the right way round.

use codesculpt_core::math::Vec3;
use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

fn run(src: &str) -> (Scene, String) {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, &format!("units(\"mm\")\n{src}")).unwrap_or_else(|e| panic!("{e}\n{src}"));
    assert!(obs.ok, "{}", obs.text);
    (s, obs.text)
}

fn vol(s: &Scene, n: &str) -> f64 {
    let inv = s.get_invariants(n).unwrap_or_else(|_| panic!("no part {n}"));
    assert!(inv.watertight && inv.volume > 0.0, "{n}: {inv:?}");
    inv.volume
}

/// Vertices of `name` that `keep` selects (the letters).
fn letter_verts(s: &Scene, name: &str, keep: impl Fn(Vec3) -> bool) -> Vec<Vec3> {
    let v: Vec<Vec3> = s.get_part(name).expect("part").verts.iter().copied().filter(|&p| keep(p)).collect();
    assert!(v.len() > 10, "no letter vertices on {name}");
    v
}

/// An "L" reads the right way round when its foot (the bottom band) reaches further to the
/// viewer's right than its stem top. `right` and `up` are the viewer's directions.
fn reads_as_l(v: &[Vec3], right: Vec3, up: Vec3) -> bool {
    let ups: Vec<f64> = v.iter().map(|p| p.dot(up)).collect();
    let (lo, hi) = (ups.iter().copied().fold(f64::INFINITY, f64::min), ups.iter().copied().fold(f64::NEG_INFINITY, f64::max));
    let band = |a: f64, b: f64| {
        let r: Vec<f64> = v.iter().filter(|p| (a..=b).contains(&p.dot(up))).map(|p| p.dot(right)).collect();
        r.iter().sum::<f64>() / r.len() as f64
    };
    let q = (hi - lo) / 4.0;
    band(lo, lo + q) > band(hi - q, hi) + 1.0
}

#[test]
fn emboss_wraps_text_round_a_cylinder_and_adds_its_volume() {
    let (s, notes) = run(
        "c = cyl(20, 30, segs=128, z0=0)\n\
         e = c | emboss(\"LAB\", height=8, depth=0.6)\n\
         t = text3d(\"LAB\", height=8, depth=0.6)",
    );
    assert!(notes.contains("emboss: text ") && notes.contains("wrapped on the side (r 20) at 0deg, z=15, raised 0.6 mm"), "{notes}");
    let (c, e, t) = (vol(&s, "c"), vol(&s, "e"), vol(&s, "t"));
    // outside a 20 mm radius the raised band is 1.5% wider than flat
    let added = e - c;
    assert!((added - t * 1.015).abs() / t < 0.05, "added {added}, text {t}");
    assert_eq!(s.get_invariants("e").unwrap().genus, 0);
}

#[test]
fn embossed_letters_face_outward_and_read_left_to_right() {
    let (s, _) = run(
        "c = cyl(20, 30, segs=128, z0=0)\n\
         front = c | emboss(\"L\", height=10)\n\
         right = c | emboss(\"L\", height=10, at=(90, 12))",
    );
    let raised = |p: Vec3| p.x.hypot(p.y) > 20.3;
    let v = letter_verts(&s, "front", raised);
    // on the front (-y), seen from the front: right = +x, up = +z
    assert!(v.iter().all(|p| p.y < -15.0), "letters on the front");
    assert!(reads_as_l(&v, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)), "L mirrored on the front");
    // 90 degrees round (counter-clockwise from above) is the +x side, seen from there right = +y
    let v = letter_verts(&s, "right", raised);
    assert!(v.iter().all(|p| p.x > 15.0), "letters on the right");
    let zs = v.iter().map(|p| p.z);
    let zc = (zs.clone().fold(f64::INFINITY, f64::min) + zs.fold(f64::NEG_INFINITY, f64::max)) / 2.0;
    assert!((zc - 12.0).abs() < 0.2, "centre z {zc}");
    assert!(reads_as_l(&v, Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)), "L mirrored on the right side");
}

#[test]
fn deboss_cuts_the_text_into_the_side() {
    let (s, notes) = run(
        "c = cyl(20, 30, segs=128, z0=0)\n\
         d = c | deboss(\"LAB\", height=8, depth=0.6)\n\
         t = text3d(\"LAB\", height=8, depth=0.6)",
    );
    assert!(notes.contains("deboss: ") && notes.contains("sunk 0.6 mm"), "{notes}");
    let (c, d, t) = (vol(&s, "c"), vol(&s, "d"), vol(&s, "t"));
    let removed = c - d;
    assert!((removed - t * 0.985).abs() / t < 0.05, "removed {removed}, text {t}");
    // the letters' floor sits 0.6 mm inside the wall
    let m = s.get_part("d").unwrap();
    let inner = m.verts.iter().filter(|p| p.z > 1.0 && p.z < 29.0).map(|p| p.x.hypot(p.y)).fold(f64::INFINITY, f64::min);
    assert!((inner - 19.4).abs() < 0.1, "{inner}");
}

#[test]
fn emboss_follows_a_vase_and_flat_faces() {
    let (s, notes) = run(
        "v = pot(60, 50, wall=0) | emboss(\"ADA\", height=8)\n\
         b = box(60, 30, 20) | move(0, 0, 10)\n\
         top = b | emboss(\"L\", on=\"top\", height=10)\n\
         front = b | emboss(\"L\", on=\"front\", at=(15, 8), height=8)\n\
         back = b | deboss(\"L\", on=\"back\", height=8)",
    );
    for n in ["v", "top", "front", "back"] {
        vol(&s, n);
    }
    assert!(notes.contains("emboss: ") && notes.contains("on the front at (15, 8)"), "{notes}");
    // top: seen from above, right = +x, up = +y
    let v = letter_verts(&s, "top", |p| p.z > 20.3);
    assert!(reads_as_l(&v, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)), "L mirrored on top");
    // front: centred where at= says
    let v = letter_verts(&s, "front", |p| p.y < -15.3);
    let xc = v.iter().map(|p| p.x).sum::<f64>() / v.len() as f64;
    assert!(xc > 12.0 && xc < 18.0, "front text centre x {xc}");
    assert!(reads_as_l(&v, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)), "L mirrored on the front");
    // back, seen from behind: right = -x
    let v = letter_verts(&s, "back", |p| p.y < 14.7 && p.y > 14.0);
    assert!(reads_as_l(&v, Vec3::new(-1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)), "L mirrored on the back");
}

#[test]
fn emboss_errors_say_how_to_fix() {
    let mut s = Scene::new();
    let e = eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nc = cyl(5, 10, z0=0) | emboss(\"A LONG NAME\", height=8)").unwrap_err();
    assert!(e.contains("make height= smaller"), "{e}");
    let e = eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nc = box(20, 20, 20) | emboss(\"A\", on=\"front\", at=(50, 0))").unwrap_err();
    assert!(e.contains("off the part's front"), "{e}");
    let e = eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nc = box(20, 20, 20) | emboss(\"A\", on=\"inside\")").unwrap_err();
    assert!(e.contains("side") && e.contains("top"), "{e}");
}
