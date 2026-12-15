//! `arrange()`, `copies()` and `| print()`: plate packing, multi-plate `.bambu.3mf` and
//! per-object slicer settings.

use codesculpt_core::arrange::{Layout, TOWER_ZONE_MM};
use codesculpt_core::import_3mf::read_3mf_plates;
use codesculpt_core::math::Aabb;
use codesculpt_core::{Scene, Unit};
use codesculpt_lang::{eval_script, Dialect};

/// Two-colour tiles (a group of two parts) in a batch, a box with its lid and a long bar.
const BATCH: &str = "units(\"mm\")
base = plaque(50, 50, t=3) | color(0.83, 0.64, 0.22) | group(\"tile\")
dot = cyl(10, 1.2, z0=2.99) | color(0.8, 0.1, 0.1) | group(\"tile\")
box1, lid = lidbox(90, 60, 30)
bar = box(12, 200, 8) | move(300, 40, 9)
copies(\"tile\", 20)
";

fn run(src: &str) -> Scene {
    run_text(src).0
}

/// The scene and its observation text (notes come back as `query: ...` lines).
fn run_text(src: &str) -> (Scene, String) {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    (s, obs.text)
}

/// World bounds of every slicer object (a group's parts together), in creation order.
fn objects(s: &Scene) -> Vec<(String, Aabb)> {
    let mut out: Vec<(String, Aabb)> = Vec::new();
    for n in s.placed_nodes() {
        let key = n.group.unwrap_or(n.name).to_string();
        let b = n.trs.transform_aabb(n.mesh.aabb());
        match out.iter_mut().find(|o| o.0 == key) {
            Some(o) => {
                o.1.include(b.min);
                o.1.include(b.max);
            }
            None => out.push((key, b)),
        }
    }
    out
}

fn centre_of(s: &Scene, name: &str) -> (f64, f64) {
    let n = s.placed_nodes().find(|n| n.name == name).unwrap_or_else(|| panic!("no node {name}"));
    let c = n.trs.transform_aabb(n.mesh.aabb()).center();
    (c.x, c.y)
}

#[test]
fn arrange_packs_every_object_onto_plates_with_gaps_and_keeps_groups_whole() {
    let (s, notes) = run_text(&format!("{BATCH}n = arrange()\n"));
    let l = s.slicer.layout.clone().expect("arrange() records the layout");
    assert_eq!((l.bed, l.printer.as_deref(), l.gap), ((256.0, 256.0), Some("a1"), 5.0));
    assert!(notes.contains("arrange: 23 parts on 2 plates (a1 256x256): plate 1 "), "{notes}");
    assert!(notes.contains("back-left corner kept for the prime tower"), "{notes}");
    assert_eq!(s.get_scalar("n"), Some(2.0), "arrange() returns the last plate");
    let objs = objects(&s);
    assert_eq!(objs.len(), 23, "20 tiles + box + lid + bar");
    let (hw, hd) = (l.bed.0 / 2.0, l.bed.1 / 2.0);
    for (i, (name, b)) in objs.iter().enumerate() {
        let p = l.plate_of(b.center().x);
        let x0 = b.min.x - l.plate_centre_x(p);
        let x1 = b.max.x - l.plate_centre_x(p);
        assert!(x0 >= -hw + 5.0 - 1e-6 && x1 <= hw - 5.0 + 1e-6 && b.min.y >= -hd + 5.0 - 1e-6 && b.max.y <= hd - 5.0 + 1e-6, "{name} leaves plate {p}: {b:?}");
        assert!(b.min.z.abs() < 1e-9, "{name} stands on the bed: {b:?}");
        // the prime tower corner (back left) stays clear
        assert!(x0 >= -hw + TOWER_ZONE_MM || b.max.y <= hd - TOWER_ZONE_MM, "{name} in the tower corner: {b:?}");
        for (other, c) in objs.iter().skip(i + 1) {
            if l.plate_of(c.center().x) != p {
                continue;
            }
            let gx = (c.min.x - b.max.x).max(b.min.x - c.max.x);
            let gy = (c.min.y - b.max.y).max(b.min.y - c.max.y);
            assert!(gx.max(gy) >= 5.0 - 1e-6, "{name} and {other} closer than the gap: {b:?} {c:?}");
        }
    }
    // a group moves as one: each dot still sits on its own tile's centre
    for k in ["", "_2", "_13", "_20"] {
        let (b, d) = (centre_of(&s, &format!("base{k}")), centre_of(&s, &format!("dot{k}")));
        assert!((b.0 - d.0).abs() < 1e-9 && (b.1 - d.1).abs() < 1e-9, "tile{k}: base {b:?} dot {d:?}");
    }
    // the long bar was turned to lie along x (it fits either way; the bottom-left rule prefers it)
    let bar = objs.iter().find(|o| o.0 == "bar").unwrap().1;
    assert!((bar.size().x - 200.0).abs() < 1e-6 && (bar.size().y - 12.0).abs() < 1e-6, "{bar:?}");
}

#[test]
fn arrange_is_deterministic() {
    let src = format!("{BATCH}arrange(gap=4)\n");
    let (a, b) = (run(&src), run(&src));
    assert_eq!(a.export_bambu_3mf_bytes(true, None).unwrap(), b.export_bambu_3mf_bytes(true, None).unwrap());
    assert_eq!(objects(&a).iter().map(|o| o.1).collect::<Vec<_>>(), objects(&b).iter().map(|o| o.1).collect::<Vec<_>>());
}

#[test]
fn plates_round_trip_through_bambu_3mf() {
    for printer in ["a1", "a1_mini"] {
        let s = run(&format!("{BATCH}arrange(printer=\"{printer}\")\n"));
        let l: Layout = s.slicer.layout.clone().unwrap();
        let plates = objects(&s).iter().map(|o| l.plate_of(o.1.center().x)).max().unwrap();
        assert!(plates >= 2, "{printer}: {plates}");
        let (bytes, notes) = s.export_bambu_3mf(true, None).unwrap();
        assert!(notes.iter().any(|n| n == &format!("bambu: {plates} plates ({})", l.label())), "{notes:?}");
        let text = String::from_utf8_lossy(&bytes);
        assert_eq!(text.matches("<metadata key=\"plater_id\"").count(), plates, "one slicer plate per bed");
        // whole project: plate n comes back at x + (n - 1) * (bed + 20), in bed coordinates
        let all = read_3mf_plates(&bytes, Unit::Millimeter, None).unwrap();
        assert_eq!(all.plates, plates);
        assert!((all.plate_step - l.step()).abs() < 1e-9);
        let objs = objects(&s);
        assert_eq!(all.parts.len(), objs.len());
        for (name, b) in &objs {
            let p = l.plate_of(b.center().x);
            let (_, m) = all.parts.iter().find(|(n, _)| *n == format!("p{p}_{name}")).unwrap_or_else(|| panic!("{printer}: no p{p}_{name}"));
            let got = m.aabb();
            for (g, w) in [(got.min.x, b.min.x + l.bed.0 / 2.0), (got.min.y, b.min.y + l.bed.1 / 2.0), (got.max.x, b.max.x + l.bed.0 / 2.0), (got.max.z, b.max.z)] {
                assert!((g - w).abs() < 2e-3, "{printer} {name}: {got:?} vs {b:?}");
            }
        }
        // one plate: its objects at their place on the bed
        let two = read_3mf_plates(&bytes, Unit::Millimeter, Some(2)).unwrap();
        let on_two: Vec<&(String, Aabb)> = objs.iter().filter(|o| l.plate_of(o.1.center().x) == 2).collect();
        assert_eq!(two.parts.len(), on_two.len());
        for (name, b) in on_two {
            let (_, m) = two.parts.iter().find(|(n, _)| n == name).unwrap();
            assert!((m.aabb().min.x - (b.min.x - l.plate_centre_x(2) + l.bed.0 / 2.0)).abs() < 2e-3, "{printer} {name}");
        }
    }
}

#[test]
fn a_part_alone_and_unarranged_scenes_keep_the_classic_export() {
    let s = run("units(\"mm\")\na = box(10, 10, 2, z0=0)\nb = box(10, 10, 2, z0=0) | move(30, 0, 0)");
    let text = String::from_utf8_lossy(&s.export_bambu_3mf_bytes(true, None).unwrap()).into_owned();
    assert_eq!(text.matches("plater_id").count(), 1);
    assert!(!text.contains("codesculpt_layout"));
    assert!(text.contains("transform=\"1 0 0 0 1 0 0 0 1 113.000 128.000 0.000\""), "centred on a 256 mm bed: {text}");
}

#[test]
fn copies_are_named_after_the_part_and_can_be_replaced() {
    let mut s = run("units(\"mm\")\ntile = box(30, 30, 3, z0=0)\ncopies(tile, 4)");
    let names: Vec<String> = s.placed_nodes().map(|n| n.name.to_string()).collect();
    assert_eq!(names, ["tile", "tile_2", "tile_3", "tile_4"]);
    // side by side, never on top of each other
    let objs = objects(&s);
    for (i, a) in objs.iter().enumerate() {
        for b in objs.iter().skip(i + 1) {
            assert!(!a.1.overlaps(&b.1, -1e-6), "{} {}", a.0, b.0);
        }
    }
    eval_script(&mut s, Dialect::Pipe, "copies(\"tile\", 2)").unwrap();
    assert_eq!(s.placed_nodes().count(), 2);
    eval_script(&mut s, Dialect::Pipe, "copies(tile, 1)").unwrap();
    assert_eq!(s.placed_nodes().count(), 1);
    eval_script(&mut s, Dialect::Pipe, "tile_3 = box(1, 1, 1)").unwrap();
    let err = eval_script(&mut s, Dialect::Pipe, "copies(tile, 3)").unwrap_err();
    assert!(err.contains("copies(): 'tile_3' already exists"), "{err}");
    let err = eval_script(&mut s, Dialect::Pipe, "copies(\"nope\", 3)").unwrap_err();
    assert!(err.contains("no part or group 'nope'"), "{err}");
    // a later part may not take a copy's name
    eval_script(&mut s, Dialect::Pipe, "del(\"tile_3\")\ncopies(tile, 3)").unwrap();
    let err = eval_script(&mut s, Dialect::Pipe, "tile_2 = box(1, 1, 1)").unwrap_err();
    assert!(err.contains("instance set 'tile_copies'"), "{err}");
}

#[test]
fn print_settings_are_written_per_object() {
    let s = run(&format!(
        "{BATCH}lid = lid | print(layer=0.12, infill=15, walls=3, ironing=false)\nprint(\"tile\", pattern=\"Gyroid\", top=5)\ncopies(\"tile\", 3)\narrange(tower=false)\n"
    ));
    let bytes = s.export_bambu_3mf_bytes(true, None).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    let lid = &text[text.find("<metadata key=\"name\" value=\"lid\"/>\n    <metadata key=\"extruder\"").unwrap()..];
    let lid = &lid[..lid.find("<part ").unwrap()];
    for kv in ["\"layer_height\" value=\"0.12\"", "\"sparse_infill_density\" value=\"15%\"", "\"wall_loops\" value=\"3\"", "\"ironing_type\" value=\"no ironing\""] {
        assert!(lid.contains(kv), "{kv} in {lid}");
    }
    // a group's settings go on its object, and copies keep them
    for t in ["tile", "tile_3"] {
        let o = &text[text.find(&format!("<metadata key=\"name\" value=\"{t}\"/>\n    <metadata key=\"extruder\"")).unwrap()..];
        let o = &o[..o.find("<part ").unwrap()];
        assert!(o.contains("\"sparse_infill_pattern\" value=\"gyroid\"") && o.contains("\"top_shell_layers\" value=\"5\""), "{t}: {o}");
    }
    // PrusaSlicer object keys
    assert!(text.contains("<metadata type=\"object\" key=\"fill_density\" value=\"15%\"/>") && text.contains("<metadata type=\"object\" key=\"perimeters\" value=\"3\"/>"), "{text}");
    for (src, want) in [
        ("a = box(1,1,1) | print(layer=2)", "layer=2 is out of range"),
        ("a = box(1,1,1) | print(infil=20)", "infil"),
        ("a = box(1,1,1) | print()", "name a setting"),
        ("a = box(1,1,1) | print(pattern=\"zigzag\")", "is not an infill pattern"),
        ("print(\"ghost\", layer=0.2)", "no part or group 'ghost'"),
    ] {
        let err = eval_script(&mut Scene::new(), Dialect::Pipe, src).unwrap_err();
        assert!(err.contains(want), "{src}: {err}");
    }
}

#[test]
fn a_plate_with_a_prime_tower_gets_one_layer_height() {
    // multi-colour: the fine-layer lid may not share a plate with the tiles
    let s = run(&format!("{BATCH}lid = lid | print(layer=0.12)\narrange()\n"));
    let l = s.slicer.layout.clone().unwrap();
    let objs = objects(&s);
    let lid_plate = l.plate_of(objs.iter().find(|o| o.0 == "lid").unwrap().1.center().x);
    let others: Vec<&String> = objs.iter().filter(|o| o.0 != "lid" && l.plate_of(o.1.center().x) == lid_plate).map(|o| &o.0).collect();
    assert!(others.is_empty(), "lid shares plate {lid_plate} with {others:?}");
    // one colour: no prime tower, so everything may share
    let (s, text) = run_text("units(\"mm\")\na = box(20, 20, 5)\nb = box(20, 20, 5) | print(layer=0.12)\narrange()");
    let l = s.slicer.layout.clone().unwrap();
    assert!(objects(&s).iter().all(|o| l.plate_of(o.1.center().x) == 1));
    assert!(!text.contains("prime tower"), "{text}");
}

#[test]
fn arrange_takes_a_printer_or_bed_some_parts_and_a_first_plate() {
    let (s, notes) = run_text(&format!("{BATCH}arrange(bed=(200, 180), gap=3)\narrange([\"box1\", lid], plate=9)\n"));
    let l = s.slicer.layout.clone().unwrap();
    assert_eq!((l.bed, l.printer.as_deref(), l.gap), ((200.0, 180.0), None, 3.0), "a later call keeps the bed");
    assert!(notes.contains("arrange: 2 parts on 1 plate (bed 200x180): plate 9 2 parts"), "{notes}");
    let objs = objects(&s);
    for o in &objs {
        let p = l.plate_of(o.1.center().x);
        assert!(p < 9 || o.0 == "box1" || o.0 == "lid", "{} on plate {p}", o.0);
        assert_eq!(p == 9, o.0 == "box1" || o.0 == "lid", "{} on plate {p}", o.0);
    }
    for (src, want) in [
        ("arrange(printer=\"ender\")", "unknown printer 'ender'"),
        ("arrange(printer=\"a1\", bed=200)", "not both"),
        ("arrange([\"ghost\"])", "no part or group 'ghost'"),
        ("arrange(gap=200)", "gap must be"),
        ("arrange(plate=0)", "plates count from 1"),
    ] {
        let err = eval_script(&mut run(BATCH), Dialect::Pipe, src).unwrap_err();
        assert!(err.contains(want), "{src}: {err}");
    }
}

#[test]
fn oversize_parts_get_a_plate_of_their_own_and_a_warning() {
    let (s, notes) = run_text("units(\"mm\")\nbig = box(300, 20, 5)\nsmall = box(20, 20, 5)\narrange()");
    assert!(notes.contains("arrange: 2 parts on 2 plates") && notes.contains("larger than the bed: 'big' 300x20 mm"), "{notes}");
    let (_, notes) = s.export_bambu_3mf(true, None).unwrap();
    assert!(notes.iter().any(|n| n.starts_with("bambu: wider than a 256 mm bed (mm): 'big' 300x20")), "{notes:?}");
}

#[test]
fn names_read_the_arranged_parts() {
    let s = run("units(\"mm\")\na = box(20, 20, 5)\nb = box(20, 20, 5)\narrange()\nc = a | move(0, 0, 10)");
    let (a, c) = (centre_of(&s, "a"), centre_of(&s, "c"));
    assert!((a.0 - c.0).abs() < 1e-9 && (a.1 - c.1).abs() < 1e-9, "{a:?} {c:?}");
}
