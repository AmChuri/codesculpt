//! Upstream Sculta issue #763: a valid many-point outline (a five-lobed 360-point knob) could not
//! be added to or cut from a plain box. Two things sent the box's top face to the plane splitter,
//! which cannot close a face crossed by hundreds of outline edges: an outline vertex lying a hair
//! off the face diagonal (the issue's `0.017453293` for one degree) made a sub-weld segment the
//! exact split refused, and a face holding more than 192 crossing points was refused outright.

use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

/// The issue's outline: `8 + amp * sin(5 * angle)`, angles rounded to nine digits as in the
/// issue, starting `shift` points later (which changes the cap triangulation only).
fn outline(n: usize, amp: f64, shift: usize) -> (String, f64) {
    let round9 = |x: f64| (x * 1e9).round() / 1e9;
    let da = round9(std::f64::consts::TAU / n as f64);
    let lobe = round9(5.0 * std::f64::consts::TAU / n as f64);
    let src = format!(
        "[((8 + {amp}*sin((i+{shift})*{lobe}))*cos((i+{shift})*{da}), \
         (8 + {amp}*sin((i+{shift})*{lobe}))*sin((i+{shift})*{da})) for i in range({n})]"
    );
    let pts: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let k = (i + shift) as f64;
            let r = 8.0 + amp * (k * lobe).sin();
            (r * (k * da).cos(), r * (k * da).sin())
        })
        .collect();
    let area = 0.5
        * (0..n)
            .map(|i| {
                let (a, b) = (pts[i], pts[(i + 1) % n]);
                a.0 * b.1 - b.0 * a.1
            })
            .sum::<f64>();
    (src, area.abs())
}

fn check(src: &str, ideal: f64) {
    let mut scene = Scene::new();
    scene.strict_manifold = true;
    let obs = eval_script(&mut scene, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    let p = &obs.parts["a"];
    assert!(
        obs.ok && p.watertight && p.consistent_winding && p.non_manifold_edges == 0 && p.boundary_edges == 0,
        "WT={} CW={} NM={} B={}\n{src}",
        p.watertight,
        p.consistent_winding,
        p.non_manifold_edges,
        p.boundary_edges
    );
    assert_eq!(p.components, 1, "{src}");
    assert!((p.volume - ideal).abs() < 1e-6 * ideal, "vol {} vs {ideal}\n{src}", p.volume);
}

#[test]
fn issue_763_knob_script_adds_exactly() {
    let src = "units(\"mm\")\n\
        knob = extrude2d([((8 + 0.3*sin(i*0.087266463))*cos(i*0.017453293), (8 + 0.3*sin(i*0.087266463))*sin(i*0.017453293)) for i in range(360)], 2.5, 4.5)\n\
        a = box(30, 30, 3, z0=0) | add(knob)";
    let mut scene = Scene::new();
    scene.strict_manifold = true;
    let obs = eval_script(&mut scene, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{e}"));
    let knob = obs.parts["knob"].volume;
    check(src, 2700.0 + 0.75 * knob);
}

#[test]
fn issue_763_point_count_and_lobe_matrix() {
    // The issue's table (and the commenter's start offsets): resting on the top face, sunk
    // 0.5 mm, and cut from z 2.2 to 4, each exact against the outline's shoelace area.
    for n in [180, 240, 360, 480] {
        for amp in [0.0, 0.3, 1.0] {
            for shift in [0, 1, 72] {
                let (pts, area) = outline(n, amp, shift);
                for (z0, z1, op, ideal) in [
                    (3.0, 5.0, "add", 2700.0 + 2.0 * area),
                    (2.5, 4.5, "add", 2700.0 + 1.5 * area),
                    (2.2, 4.0, "cut", 2700.0 - 0.8 * area),
                ] {
                    let src = format!(
                        "units(\"mm\")\nknob = extrude2d({pts}, {z0}, {z1})\na = box(30, 30, 3, z0=0) | {op}(knob)"
                    );
                    check(&src, ideal);
                }
            }
        }
    }
}
