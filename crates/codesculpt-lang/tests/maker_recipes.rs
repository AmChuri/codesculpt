use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, spec_topic, Dialect};

#[test]
fn recipes_build_watertight_parts_in_a_few_lines() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let src = "units(\"mm\")\n\
        matki = pot(60, 70)\n\
        base, lid = lidbox(50, 40, 16, fit=\"slip\")\n\
        dish = tray(60, 40, 12, r=8) | move(0, 80, 0)\n\
        tag = plaque(80, 30, border=2) | move(-90, 0, 0)\n\
        s = star(10, 6) | cut(teardrop(4.3, 12) | move(0, -12, 3)) | move(-90, 50, 0)\n\
        gap = fit(\"slip\")\n\
        pts = rrect(20, 10, 3)\n\
        r = extrude2d(pts, 0, 2) | move(0, -60, 0)";
    eval_script(&mut s, Dialect::Pipe, src).unwrap();
    for p in ["matki", "base", "lid", "dish", "tag", "s", "r"] {
        let inv = s.get_invariants(p).unwrap();
        assert!(inv.watertight && inv.volume > 0.0, "{p}: {inv:?}");
    }
    assert_eq!(s.get_scalar("gap"), Some(0.25));
    assert!(spec_topic("maker").unwrap().contains("lidbox("));
}

#[test]
fn repair_closes_a_box_with_a_missing_face() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    // build a box, delete its top faces through bisect, then repair closes it again
    eval_script(&mut s, Dialect::Pipe, "b = box(2, 2, 2) | bisect(normal=(0,0,1), offset=0.5) | repair()").unwrap();
    let inv = s.get_invariants("b").unwrap();
    assert!(inv.watertight && inv.volume > 0.0, "{inv:?}");
}

#[test]
fn polyhedron_from_lists_with_mixed_winding() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, "p = polyhedron([(0,0,0),(10,0,0),(0,10,0),(0,0,10)], [(0,1,2),(0,1,3),(1,2,3),(0,2,3)])").unwrap();
    let inv = s.get_invariants("p").unwrap();
    assert!(inv.watertight && (inv.volume - 1000.0 / 6.0).abs() < 1e-6, "{inv:?}");
    let mut s = Scene::new();
    assert!(eval_script(&mut s, Dialect::Pipe, "p = polyhedron([(0,0,0)], [(0,1,2)])").unwrap_err().contains("index"));
}

#[test]
fn string_escapes_and_font_text() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, "t = \"a\\nb\"\nn = len(t)").unwrap();
    assert_eq!(s.get_scalar("n"), Some(3.0));
    if std::path::Path::new("/System/Library/Fonts/Supplemental/Arial.ttf").exists() {
        let mut s = Scene::new();
        s.strict_manifold = true;
        eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nw = text3d(\"AB\\nC\", height=10, depth=1, font=\"/System/Library/Fonts/Supplemental/Arial.ttf\")").unwrap();
        let inv = s.get_invariants("w").unwrap();
        assert!(inv.watertight && inv.size[1] > 20.0, "{inv:?}");
    }
}

#[test]
fn fillet_and_chamfer_aliases() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\na = box(20,20,10) | chamfer(vertical, 2)\nb = box(20,20,10) | fillet(vertical, 2)").unwrap();
    let (a, b) = (s.get_invariants("a").unwrap(), s.get_invariants("b").unwrap());
    // chamfer removes 4 x (2*2/2) x 10 = 80; a round fillet removes 4 x (4 - pi) x 10 ~ 34.3
    assert!((a.volume - 3920.0).abs() < 1e-6, "{}", a.volume);
    assert!(b.volume > a.volume && (b.volume - (4000.0 - 4.0 * (4.0 - std::f64::consts::PI) * 10.0)).abs() < 3.0, "{}", b.volume);
}

#[test]
fn displace_patterns_on_recipes() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nb = pot(40, 45) | displace(\"weave\", depth=0.6, repeat=(12, 5))\nk = cyl(8, 10, z0=0) | displace(\"knurl\", depth=0.4, repeat=(20, 4)) | move(40, 0, 0)").unwrap();
    for p in ["b", "k"] {
        let inv = s.get_invariants(p).unwrap();
        assert!(inv.watertight && inv.bbox_min[2].abs() < 1e-9, "{p}: {inv:?}");
    }
    let mut s = Scene::new();
    assert!(eval_script(&mut s, Dialect::Pipe, "b = box(1,1,1) | displace(\"zebra\")").unwrap_err().contains("unknown pattern"));
}

#[test]
fn displace_flat_maps_and_box_edges() {
    // map=planar / map=top are the flat map, so they texture the top by default (not the sides)
    for map in ["planar", "top", "xy"] {
        let mut s = Scene::new();
        s.strict_manifold = true;
        eval_script(&mut s, Dialect::Pipe, &format!("units(\"mm\")\nb = box(30,30,3,z0=0) | displace(\"dots\", depth=0.4, map={map}, repeat=6)")).unwrap();
        let inv = s.get_invariants("b").unwrap();
        assert!(inv.watertight && (inv.size[2] - 3.4).abs() < 0.05 && inv.volume > 2701.0, "{map}: {inv:?}");
    }
    // a displace that moves nothing is an error that says what to change
    let mut s = Scene::new();
    let e = eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nb = box(30,30,3,z0=0) | displace(\"dots\", depth=0.4, map=xy, where=bottom, repeat=6)").unwrap_err();
    assert!(e.contains("bed") && e.contains("negative depth"), "{e}");
    // box map on every face of a box: raised and engraved, watertight and not self-intersecting
    let mut s = Scene::new();
    s.strict_manifold = true;
    let src = "units(\"mm\")\n\
        a = box(30,30,30,z0=0) | displace(\"brick\", depth=0.6, map=box, where=all, repeat=(3,3))\n\
        b = box(30,30,30,z0=0) | displace(\"brick\", depth=-0.6, map=box, where=all, repeat=(3,3)) | move(40,0,0)";
    eval_script(&mut s, Dialect::Pipe, src).unwrap();
    let (a, b) = (s.get_invariants("a").unwrap(), s.get_invariants("b").unwrap());
    assert!(a.watertight && a.volume > 27500.0 && a.bbox_min[2].abs() < 1e-9, "{a:?}");
    assert!(b.watertight && b.volume < 26500.0, "{b:?}");
}

#[test]
fn fillet_auto_segments_and_hollow_parts() {
    // auto segments stay inside bevel's 1..=8, so a 3 mm fillet does not warn about clamping
    let mut s = Scene::new();
    s.strict_manifold = true;
    // warnings come back in the observation (the scene clears them after each eval)
    let w = eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nb = box(20,20,10) | fillet(vertical, 3)").unwrap().warnings;
    assert!(!w.iter().any(|w| w.contains("clamped")), "{w:?}");
    let v = s.get_invariants("b").unwrap().volume;
    assert!((v - (4000.0 - 4.0 * (9.0 - 9.0 * std::f64::consts::PI / 4.0) * 10.0)).abs() < 3.0, "{v}");
    // a thin-walled tray: fillet(r) rounds the top rim to a bullnose (half the wall) and the
    // bottom edge, instead of a 0.0002 sliver chamfer or leaving it unchanged
    let mut s = Scene::new();
    s.strict_manifold = true;
    let w = eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nt = tray(60,40,20)\nf = tray(60,40,20) | fillet(2)").unwrap().warnings.join("\n");
    assert!(w.contains("clamped to 0.9") && !w.contains("0.0002") && !w.contains("left unchanged"), "{w}");
    let (t, f) = (s.get_invariants("t").unwrap(), s.get_invariants("f").unwrap());
    assert!(f.watertight && f.volume < t.volume - 100.0 && (f.size[2] - 20.0).abs() < 1e-9, "{} vs {}", f.volume, t.volume);
    // named rims on hollow parts, the recipes' own rim, and a selector with nothing to round
    let mut s = Scene::new();
    s.strict_manifold = true;
    let src = "units(\"mm\")\n\
        a = tray(60,40,20) | fillet(top_rim, 0.5)\n\
        b = tray(60,40,20, rim=1)\n\
        c = pot(40,45, rim=1)\n\
        d = pot(40,45) | fillet(2)\n\
        e, _lid = lidbox(50,40,16, rim=1)\n\
        g = tray(60,40,20) | fillet(vertical, 2)";
    let w = eval_script(&mut s, Dialect::Pipe, src).unwrap().warnings.join("\n");
    assert!(w.contains("no sharp vertical edges") && !w.contains("fell back"), "{w}");
    for p in ["a", "b", "c", "d", "e"] {
        let inv = s.get_invariants(p).unwrap();
        assert!(inv.watertight && inv.volume > 0.0, "{p}: {inv:?}");
    }
    let mut s = Scene::new();
    let e = eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nb = tray(60,40,20, rim=1.5)").unwrap_err();
    assert!(e.contains("half the wall"), "{e}");
    // a plain box still rounds every edge
    let mut s = Scene::new();
    s.strict_manifold = true;
    assert!(eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nb = box(20,20,10) | fillet(2)").unwrap().warnings.is_empty());
    assert!(s.get_invariants("b").unwrap().volume < 3900.0);
}

#[test]
fn fillet_tries_every_edge_first_only_where_that_can_round() {
    // fillet(r) with no selector keeps bevel(all) only when it rounds, and with more than one
    // segment only a box rounds: on a pot it falls back to a whole-mesh chamfer that is thrown
    // away, so the rims are tried first there (it was 0.3 s of the 0.53 s `pot(40,45) | fillet(2)` took)
    use codesculpt_core::ops::{bevel_all_can_round, bevel_edges_with_warning};
    use codesculpt_core::EdgeSelector;
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\np = pot(40,45)\nb = box(20,20,10)").unwrap();
    let (pot, bx) = (s.get_part("p").unwrap(), s.get_part("b").unwrap());
    let all = EdgeSelector::parse_simple("all").unwrap();
    assert!(!bevel_all_can_round(pot, 6) && bevel_all_can_round(pot, 1) && bevel_all_can_round(bx, 6));
    let (_, warn) = bevel_edges_with_warning(pot, &all, 2.0, 6, 1).unwrap();
    assert!(warn.is_some_and(|w| w.contains("fell back")), "bevel(all) on a pot must still chamfer, or the shortcut is wrong");
    let (_, warn) = bevel_edges_with_warning(bx, &all, 2.0, 6, 1).unwrap();
    assert!(warn.is_none(), "a box rounds every edge");
    // the result is the rims, as before
    let mut s = Scene::new();
    s.strict_manifold = true;
    let w = eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nd = pot(40,45) | fillet(2)").unwrap().warnings.join("\n");
    assert!(w.contains("clamped to 0.4699") && w.contains("clamped to 1.8000") && !w.contains("fell back"), "{w}");
    let d = s.get_invariants("d").unwrap();
    assert!(d.watertight && (d.volume - 10618.983).abs() < 0.01, "{d:?}");
    // a sphere has no rims: the every-edge attempt, now made last, still says how little room there is
    // (0.1891 since bevel(all) skips edges between near-coplanar faces, upstream #838; was 0.1561)
    let w = eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\ns = sphere(10) | fillet(1)").unwrap().warnings.join("\n");
    assert!(w.contains("left unchanged") && w.contains("room for only 0.1891"), "{w}");
}

#[test]
fn joints_come_in_matching_pairs() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let src = "units(\"mm\")\n\
        pin, _hole = peg(5, 8)\n\
        block = box(20, 20, 10, z0=0) | cut(_hole | move(0, 0, 10)) | cut(magnet(15, 1) | rot(180, 0, 0))\n\
        tail, _socket = dovetail(10, 5, 20)\n\
        lid = box(30, 24, 8, z0=0) | cut(_socket | move(0, -12, 0)) | move(0, 40, 0)\n\
        hook = snap_hook(6, 1.2, 10) | move(-30, 0, 0)";
    eval_script(&mut s, Dialect::Pipe, src).unwrap();
    for p in ["pin", "block", "tail", "lid", "hook"] {
        assert!(s.get_invariants(p).unwrap().watertight, "{p}");
    }
    // the hole is the peg plus clearance
    assert!(s.get_invariants("block").unwrap().volume < 4000.0 - std::f64::consts::PI * 2.5 * 2.5 * 8.0);
}

#[test]
fn bambu_project_export_assigns_filaments() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nb = tray(40, 30, 20) | color(0.71, 0.33, 0.16)\ncolor_change(18.2, 2)").unwrap();
    let bytes = s.export_bambu_3mf_bytes(true, None).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    // the tray is split at 18.2 mm: the top piece prints with filament 2
    assert!(text.contains("value=\"b_1\"") && text.contains("<metadata key=\"extruder\" value=\"2\"/>"), "{text}");
    assert!(text.contains("Metadata/model_settings.config") && text.contains("Metadata/Slic3r_PE_model.config"));
    let (_, notes) = s.export_bambu_3mf(true, None).unwrap();
    assert!(notes[0] == "bambu slots: 1=#B55429 (b) 2=#D4A437 (color_change)", "{notes:?}");
    // slots and objects follow script order, not part names: zz (red) is filament 1
    let mut s = Scene::new();
    s.strict_manifold = true;
    let src = "units(\"mm\")\nzz = box(10,10,2,z0=0) | color(1,0,0)\naa = box(10,10,2,z0=0) | move(20,0,0) | color(0,0,1)";
    eval_script(&mut s, Dialect::Pipe, src).unwrap();
    let (bytes, notes) = s.export_bambu_3mf(true, None).unwrap();
    assert_eq!(notes, ["bambu slots: 1=#FF0000 (zz) 2=#0000FF (aa)"]);
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("<metadata key=\"name\" value=\"zz\"/>\n    <metadata key=\"extruder\" value=\"1\"/>"), "{text}");
    assert!(text.find("value=\"zz\"").unwrap() < text.find("value=\"aa\"").unwrap());
}
