//! `split_for_bed(part, printer=, pegs=, clearance=)`: a part too big for the bed becomes pieces
//! that fit, with matching dowel holes and pins, arranged onto plates.

use codesculpt_core::math::{Aabb, Vec3};
use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

fn run(src: &str) -> (Scene, String) {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, &format!("units(\"mm\")\n{src}")).unwrap_or_else(|e| panic!("{e}\n{src}"));
    assert!(obs.ok, "{}", obs.text);
    (s, obs.text)
}

/// World bounds of every placed part.
fn placed(s: &Scene) -> Vec<(String, Aabb)> {
    s.placed_nodes().map(|n| (n.name.to_string(), n.trs.transform_aabb(n.mesh.aabb()))).collect()
}

/// A slab 1.5 times the A1 bed (256 mm) each way, rounded corners and a dome on top.
const BIG: &str = "big = plaque(384, 300, t=24, r=20) | union(sphere(60) | scale(1, 1, 0.4) | move(0, 0, 24))\n";

#[test]
fn pieces_fit_the_bed_and_add_back_up_to_the_part() {
    let (whole, _) = run(BIG);
    let want = whole.get_invariants("big").unwrap().volume;
    let (s, notes) = run(&format!("{BIG}n = split_for_bed(big, pegs=false, label=false)\n"));
    assert!(notes.contains("split_for_bed: 'big' 384x300x48 mm -> 4 pieces (2x2x1) big_1..big_4 for a1 256x256x256"), "{notes}");
    assert_eq!(s.get_scalar("n"), Some(4.0));
    assert!(s.get_part("big").is_err(), "the part is replaced by its pieces");
    let mut sum = 0.0;
    for k in 1..=4 {
        let inv = s.get_invariants(&format!("big_{k}")).unwrap();
        assert!(inv.watertight && inv.genus == 0, "big_{k}: {inv:?}");
        sum += inv.volume;
    }
    assert!((sum - want).abs() / want < 1e-6, "pieces {sum} vs part {want}");
    // every piece inside its plate, 5 mm from the edges, on the bed
    let l = s.slicer.layout.clone().expect("split_for_bed arranges the plates");
    let (hw, hd) = (l.bed.0 / 2.0, l.bed.1 / 2.0);
    for (name, b) in placed(&s) {
        let p = l.plate_of(b.center().x);
        let (x0, x1) = (b.min.x - l.plate_centre_x(p), b.max.x - l.plate_centre_x(p));
        assert!(x0 >= -hw + 5.0 - 1e-6 && x1 <= hw - 5.0 + 1e-6 && b.min.y >= -hd + 5.0 - 1e-6 && b.max.y <= hd - 5.0 + 1e-6, "{name} leaves plate {p}: {b:?}");
        assert!(b.min.z.abs() < 1e-9 && b.max.z <= 256.0, "{name}: {b:?}");
    }
}

/// Smallest width across each dowel hole of a piece: the hole's diameter (a teardrop's point and
/// the hole's depth are both longer).
fn hole_widths(s: &Scene, name: &str) -> Vec<f64> {
    let m = s.get_part(name).expect("part");
    let mut pts: Vec<Vec3> = Vec::new();
    for f in m.faces.iter().filter(|f| f.tags.iter().any(|t| t.as_str() == "dowel")) {
        pts.extend(f.verts.iter().map(|&i| m.verts[i]));
    }
    let mut clusters: Vec<Vec<Vec3>> = Vec::new();
    for p in pts {
        match clusters.iter_mut().find(|c| (c[0] - p).len() < 12.0) {
            Some(c) => c.push(p),
            None => clusters.push(vec![p]),
        }
    }
    clusters
        .iter()
        .map(|c| {
            let ext = |f: fn(&Vec3) -> f64| c.iter().map(f).fold(f64::NEG_INFINITY, f64::max) - c.iter().map(f).fold(f64::INFINITY, f64::min);
            ext(|p| p.x).min(ext(|p| p.y)).min(ext(|p| p.z))
        })
        .collect()
}

#[test]
fn dowel_holes_match_the_pins_with_the_clearance() {
    let (s, notes) = run(&format!("{BIG}split_for_bed(big, printer=\"a1\")\n"));
    assert!(notes.contains("4 pieces (2x2x1)") && notes.contains("dowel pins d5x11 (part big_pin; holes 6 deep, 0.25/side clearance)"), "{notes}");
    assert!(notes.contains("numbered on a cut face"), "{notes}");
    let pin = s.get_invariants("big_pin").unwrap().clone();
    assert!(pin.watertight && (pin.size[0] - 5.0).abs() < 1e-6 && (pin.size[2] - 11.0).abs() < 1e-6, "{pin:?}");
    let pins = placed(&s).iter().filter(|(n, _)| n.starts_with("big_pin")).count();
    let mut holes = 0;
    for k in 1..=4 {
        let inv = s.get_invariants(&format!("big_{k}")).unwrap();
        assert!(inv.watertight, "big_{k}: {inv:?}");
        for w in hole_widths(&s, &format!("big_{k}")) {
            // hole radius - pin radius = the clearance per side
            assert!((w / 2.0 - 2.5 - 0.25).abs() < 0.01, "big_{k}: hole {w}");
            holes += 1;
        }
    }
    // every pin has a hole in each of its two pieces
    assert!(pins >= 4 && holes == 2 * pins, "{pins} pins, {holes} holes");
    // a tighter fit by name
    let (s, notes) = run(&format!("{BIG}split_for_bed(big, clearance=\"snug\", label=false)\n"));
    assert!(notes.contains("0.15/side clearance"), "{notes}");
    for w in hole_widths(&s, "big_1") {
        assert!((w / 2.0 - 2.5 - 0.15).abs() < 0.01, "hole {w}");
    }
}

#[test]
fn split_for_bed_says_what_it_did_or_how_to_fix() {
    let (s, notes) = run("small = box(100, 100, 20)\nsplit_for_bed(small)\n");
    assert!(notes.contains("fits the a1 256x256x256 bed as it is: nothing cut"), "{notes}");
    assert!(s.get_part("small").is_ok());
    // a tall part is cut across z too
    let (_, notes) = run("tower = box(60, 60, 300) | move(0, 0, 150)\nsplit_for_bed(tower, printer=\"a1_mini\", pegs=false)\n");
    assert!(notes.contains("-> 2 pieces (1x1x2)"), "{notes}");
    let mut s = Scene::new();
    let e = eval_script(&mut s, Dialect::Pipe, &format!("units(\"mm\")\n{BIG}split_for_bed(big, max_parts=2)")).unwrap_err();
    assert!(e.contains("max_parts=2") && e.contains("scale it down"), "{e}");
    let e = eval_script(&mut s, Dialect::Pipe, &format!("units(\"mm\")\n{BIG}split_for_bed(big, printer=\"ender\")")).unwrap_err();
    assert!(e.contains("unknown printer") && e.contains("a1"), "{e}");
}
