//! Upstream Sculta issue #765: the 5 x 7 pixel font has capitals only and drew "Hello" as
//! "HELLO" without a word, even under `--strict --critique`. It now says so in one WARN line;
//! the default outline font keeps lowercase and stays quiet.

use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

fn warnings(src: &str) -> (Vec<String>, f64) {
    let mut scene = Scene::new();
    scene.strict_manifold = true;
    let obs = eval_script(&mut scene, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    let vol = obs.parts["a"].volume;
    (obs.warnings, vol)
}

#[test]
fn issue_765_pixel_font_warns_when_lowercase_changes() {
    let (w, lower) = warnings("units(\"mm\")\na = text3d(\"Hello 5 mm\", height=10, depth=2, font=\"pixel\")");
    let hits: Vec<&String> = w.iter().filter(|m| m.contains("text3d")).collect();
    assert_eq!(hits.len(), 1, "{w:?}");
    let msg = hits[0];
    assert!(!msg.contains('\n'), "one line: {msg}");
    assert!(msg.contains("\"Hello 5 mm\" is drawn as \"HELLO 5 MM\""), "{msg}");
    assert!(msg.contains("capitals only") && msg.contains("default font"), "{msg}");

    // The glyphs themselves are unchanged: same solid as the capitals.
    let (w, upper) = warnings("units(\"mm\")\na = text3d(\"HELLO 5 MM\", height=10, depth=2, font=\"pixel\")");
    assert!(w.iter().all(|m| !m.contains("text3d")), "{w:?}");
    assert!((lower - upper).abs() < 1e-9);
}

#[test]
fn default_font_keeps_lowercase_without_warning() {
    let (w, lower) = warnings("units(\"mm\")\na = text3d(\"Hello\", height=10, depth=2)");
    assert!(w.iter().all(|m| !m.contains("text3d")), "{w:?}");
    let (_, upper) = warnings("units(\"mm\")\na = text3d(\"HELLO\", height=10, depth=2)");
    assert!((lower - upper).abs() > 1.0, "lowercase should differ: {lower} vs {upper}");
}
