//! `layer_colors([(z, colour), ...])`: one-nozzle filament swaps by height, written into the
//! `.bambu.3mf` the way Bambu Studio / OrcaSlicer (and PrusaSlicer) store layer-slider changes.

use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, Dialect};

fn run(src: &str) -> (Scene, String) {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, &format!("units(\"mm\")\n{src}")).unwrap_or_else(|e| panic!("{e}\n{src}"));
    assert!(obs.ok, "{}", obs.text);
    (s, obs.text)
}

/// The project's text (the 3MF entries are stored uncompressed).
fn project(s: &Scene) -> String {
    String::from_utf8_lossy(&s.export_bambu_3mf_bytes(true, None).expect("bambu export")).into_owned()
}

const SIGN: &str = "sign = plaque(80, 40, t=3) | union(text3d(\"HI\", height=20, depth=5) | move(0, 0, 2.99))\n";

#[test]
fn swaps_snap_to_layers_and_say_so() {
    let (_, notes) = run(&format!("{SIGN}layer_colors([(0, \"white\"), (3.25, \"red\"), (6, \"black\")])\n"));
    assert!(
        notes.contains("layer_colors: white from the bed, red from z=3.2 (layer 17, asked 3.25), black from z=6 (layer 31); 0.2 mm layers, first 0.2"),
        "{notes}"
    );
}

#[test]
fn bambu_3mf_carries_the_swaps_as_filament_changes() {
    let (s, _) = run(&format!("{SIGN}layer_colors([(0, \"white\"), (3.2, \"red\"), (6, (0, 0, 0))])\n"));
    let p = project(&s);
    // Bambu Studio / OrcaSlicer: a filament change to slot 2, then 3, keyed by the top of the
    // first layer in the new colour
    assert!(p.contains("<layer top_z=\"3.4\" type=\"2\" extruder=\"2\" color=\"#DC1E1E\" extra=\"\" gcode=\"tool_change\"/>"), "{p}");
    assert!(p.contains("<layer top_z=\"6.2\" type=\"2\" extruder=\"3\" color=\"#000000\" extra=\"\" gcode=\"tool_change\"/>"));
    assert!(p.contains("<mode value=\"MultiAsSingle\"/>"));
    // three filament slots, in swap order
    for (k, c) in [(1, "#FFFFFF"), (2, "#DC1E1E"), (3, "#000000")] {
        assert!(p.contains(&format!("<base name=\"filament {k}\" displaycolor=\"{c}FF\"/>")), "slot {k}");
    }
    // PrusaSlicer: M600 colour changes
    assert!(p.contains("<code print_z=\"3.4\" type=\"0\" extruder=\"1\" color=\"#DC1E1E\" extra=\"\" gcode=\"M600\"/>"));
    assert!(p.contains("<mode value=\"SingleExtruder\"/>"));
    // the marker and one object stay as they were
    assert!(p.contains("CodeSculpt"));
    // a part printed at 0.12 mm moves the layer grid
    let (s, notes) = run(&format!("{SIGN}sign = sign | print(layer=0.12)\nlayer_colors([(0, \"white\"), (3.25, \"red\")])\n"));
    assert!(notes.contains("red from z=3.2 (layer 27, asked 3.25); 0.12 mm layers"), "{notes}");
    assert!(project(&s).contains("<layer top_z=\"3.32\" type=\"2\" extruder=\"2\""));
}

#[test]
fn layer_colors_errors_say_how_to_fix() {
    let mut s = Scene::new();
    let e = eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nlayer_colors([(0, \"white\"), (3.21, \"red\"), (3.25, \"blue\")])").unwrap_err();
    assert!(e.contains("same layer") && e.contains("one layer apart"), "{e}");
    let e = eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nlayer_colors([(0, \"plaid\")])").unwrap_err();
    assert!(e.contains("unknown colour") && e.contains("#RRGGBB"), "{e}");
    let e = eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nlayer_colors([3.2, \"red\"])").unwrap_err();
    assert!(e.contains("(z, colour)"), "{e}");
    // two part colours and layer swaps do not mix
    let (s, _) = run("a = box(10, 10, 10) | color(1, 0, 0)\nb = box(10, 10, 10) | move(20, 0, 0) | color(0, 0, 1)\nlayer_colors([(0, \"white\"), (3, \"red\")])\n");
    let e = s.export_bambu_3mf_bytes(true, None).unwrap_err().to_string();
    assert!(e.contains("give them one colour"), "{e}");
}
