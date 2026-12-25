//! Fixed placement and the checked 3MF pose, the bore spec gate, and measured fit calibration
//! (ported from upstream Sculta c2c8c92, printers and fit defaults adapted to CodeSculpt).

use codesculpt_core::export::write_stl_binary_bytes;
use codesculpt_core::import::import_mesh_bytes;
use codesculpt_core::scene::Scene;
use codesculpt_lang::{eval_script, Dialect};
use codesculpt_print::calibration::{radial_clearance_from_str, DEFAULT_FIT};
use codesculpt_print::{
    compute_checked_pose, default_material_for_printer, export_3mf_bytes, get_printer,
    load_codesculpt_script, mcp, resolve_bore_fit, verify_spec_on_mesh, BoreOrientation,
    CalibrationStatus, DfmCheckStatus, DfmOptions, Export3mfOptions, FeatureCheckStatus,
    FitCalibrationProfile, PlacementMode, SpecContract, SpecEvalContext,
};
use serde_json::{json, Value};
use std::process::Command;

fn tool_json(name: &str, args: Value) -> (bool, Value) {
    tool_json_in(name, args, &[])
}

fn tool_json_in(name: &str, args: Value, roots: &[std::path::PathBuf]) -> (bool, Value) {
    let req = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": name, "arguments": args }
    });
    let resp = mcp::handle_jsonrpc_value_with_roots(&req, roots).expect("response");
    let is_err = resp["result"]["isError"].as_bool().expect("isError");
    let text = resp["result"]["content"][0]["text"].as_str().expect("text").to_string();
    if is_err {
        return (true, Value::String(text));
    }
    (false, serde_json::from_str(&text).expect("json text"))
}

#[test]
fn fixed_placement_checks_coordinates_as_given_and_3mf_keeps_the_checked_pose() {
    let a1 = get_printer("bambu_a1").expect("bambu_a1");
    // H2D dual nozzle: both nozzles reach only X >= 25 mm (usable origin offset 25 mm).
    let dual = get_printer("bambu_h2d_dual").expect("bambu_h2d_dual");
    let pla = default_material_for_printer(a1);
    let box_at = |x: f64| {
        load_codesculpt_script(&format!("units(\"mm\")\npart = box(20, 20, 5, at=({x}, 100, 2.5))"), "edge")
            .expect("eval box")
    };
    let fixed = DfmOptions { placement: PlacementMode::Fixed, ..Default::default() };
    let auto = DfmOptions { placement: PlacementMode::Auto, ..Default::default() };

    // X = 0..20 is on the A1 bed as given: nothing moves.
    let edge = box_at(10.0);
    let rep = edge.audit(a1, pla, &fixed);
    assert!(rep.printable, "{:?}", rep.issues);
    assert_eq!(rep.checked_pose.mode, PlacementMode::Fixed);
    assert_eq!(rep.checked_pose.translation_mm, [0.0, 0.0, 0.0]);
    assert!(rep.checked_pose.transform_3mf.is_none());

    // auto (the default) centres the part on the dual envelope and says by how much
    let rep_auto = edge.audit(dual, pla, &auto);
    assert!(rep_auto.printable, "{:?}", rep_auto.issues);
    assert_eq!(rep_auto.checked_pose.mode, PlacementMode::Auto);
    assert!(rep_auto.checked_pose.translation_mm[0] > 25.0, "{:?}", rep_auto.checked_pose);
    assert!(rep_auto.checked_pose.transform_3mf.is_some());
    assert_eq!(DfmOptions::default().placement, PlacementMode::Auto);

    // fixed: X = 0..20 is outside the dual envelope
    let rep_fixed = edge.audit(dual, pla, &fixed);
    assert!(!rep_fixed.printable);
    assert_eq!(rep_fixed.checks.get("build_volume"), Some(&DfmCheckStatus::Fail));

    // the envelope edge, as given: min X 24.9 fails, min X 25.5 passes
    assert!(!box_at(34.9).audit(dual, pla, &fixed).printable, "min X 24.9 must fail on the dual envelope");
    let inside = box_at(35.5).audit(dual, pla, &fixed);
    assert!(inside.printable, "min X 25.5 must pass: {:?}", inside.issues);

    // negative coordinates fail fixed placement even on a plain bed
    let neg = box_at(-5.0).audit(a1, pla, &fixed);
    assert!(!neg.printable);
    assert_eq!(neg.checks.get("build_volume"), Some(&DfmCheckStatus::Fail));
    // the issue says where the part is and how to fix it, not that it is too big
    let msg = &neg.issues.iter().find(|i| i.check == "build_volume").expect("build_volume issue").message;
    assert!(msg.contains("X -15.00..5.00") && msg.contains("usable area X 0.00..256.00"), "{msg}");
    assert!(msg.contains("placement auto") && !msg.contains("exceed"), "{msg}");

    // a .3mf written with the checked auto pose places the part where it was checked
    let mesh = edge.to_merged_mesh();
    let bb = mesh.aabb();
    let pose = compute_checked_pose(bb.min.to_array(), bb.max.to_array(), dual, &auto);
    let tf = pose.transform_3mf.clone().expect("non-identity transform");
    let opts = Export3mfOptions {
        build_transform_mm: Some(pose.translation_mm),
        include_thumbnail: false,
        ..Default::default()
    };
    let bytes = export_3mf_bytes(&mesh, dual, pla, &opts).expect("export 3mf");
    let rt = import_mesh_bytes(&bytes, "3mf").expect("re-read 3mf");
    let rbb = rt.aabb(); // the importer reads millimetres into metres
    for k in 0..3 {
        assert!(
            (rbb.min.to_array()[k] * 1000.0 - pose.checked_bbox_min_mm[k]).abs() < 1e-3
                && (rbb.max.to_array()[k] * 1000.0 - pose.checked_bbox_max_mm[k]).abs() < 1e-3,
            "3MF box {:?}..{:?} must match the checked pose {:?}..{:?} (transform '{tf}')",
            rbb.min,
            rbb.max,
            pose.checked_bbox_min_mm,
            pose.checked_bbox_max_mm
        );
    }
}

#[test]
fn bore_spec_checks_position_diameter_through_blind_and_one_hole_per_requirement() {
    let stl_part = |script: &str| {
        let mut s = Scene::new();
        eval_script(&mut s, Dialect::Pipe, script).expect("eval");
        let stl = write_stl_binary_bytes(s.get_part("part").expect("part")).expect("stl");
        import_mesh_bytes(&stl, "stl").expect("reload stl")
    };
    let spec = SpecContract::from_json_str(
        r#"{"units": "mm", "bores": [{"id": "mount_a", "axis": "z", "center_mm": [5.0, 4.0], "pos_tol_mm": 0.05,
            "diameter_mm": 6.0, "diameter_tol_mm": 0.05, "kind": "through"}]}"#,
    )
    .expect("valid spec");

    // the right plate: a Ø6 through hole at (5, 4)
    let good = stl_part("units(\"mm\")\npart = box(40,30,6,z0=0) | cut(cyl(3,10,at=(5,4,3)))");
    let r = verify_spec_on_mesh(&good, &spec, None);
    assert!(r.passed, "{r:?}");
    assert_eq!((r.passed_count, r.failed_count, r.unchecked_count), (1, 0, 0));

    // the hole 2 mm off in X
    let shifted = stl_part("units(\"mm\")\npart = box(40,30,6,z0=0) | cut(cyl(3,10,at=(7,4,3)))");
    let r = verify_spec_on_mesh(&shifted, &spec, None);
    assert!(!r.passed);
    let f = &r.features[0];
    assert_eq!((f.id.as_str(), f.status, f.units.as_str()), ("mount_a", FeatureCheckStatus::Fail, "mm"));
    let errs = f.errors.as_ref().expect("errors");
    assert!((errs.delta_mm[0] - 2.0).abs() < 0.05, "{:?}", errs.delta_mm);
    assert!((errs.position_error_mm - 2.0).abs() < 0.05);

    // a 4 mm deep pocket is not a through hole, and passes as a blind one
    let blind = stl_part("units(\"mm\")\npart = box(40,30,6,z0=0) | cut(cyl(3,6,z0=2,at=(5,4,0)))");
    let r = verify_spec_on_mesh(&blind, &spec, None);
    assert!(!r.passed);
    assert!(!r.features[0].measured.as_ref().expect("measured").through);
    assert!(r.features[0].reason.as_deref().unwrap_or("").contains("blind"));
    let blind_spec = SpecContract::from_json_str(
        r#"{"bores": [{"id": "pocket_a", "axis": "z", "center_mm": [5.0, 4.0], "diameter_mm": 6.0,
            "kind": "blind", "depth_mm": 4.0, "depth_tol_mm": 0.1}]}"#,
    )
    .expect("blind spec");
    let r = verify_spec_on_mesh(&blind, &blind_spec, None);
    assert!(r.passed, "{r:?}");

    // two requirements never share one hole
    let dup = SpecContract::from_json_str(
        r#"{"bores": [{"id": "h1", "center_mm": [5.0, 4.0], "diameter_mm": 6.0},
                      {"id": "h2", "center_mm": [5.0, 4.0], "diameter_mm": 6.0}]}"#,
    )
    .expect("dup spec");
    let r = verify_spec_on_mesh(&good, &dup, None);
    assert!(!r.passed);
    assert_eq!((r.passed_count, r.failed_count), (1, 1));

    // an empty mesh is unchecked with a reason, never a pass
    let r = verify_spec_on_mesh(&codesculpt_core::PolyMesh::new(), &spec, None);
    assert!(!r.passed);
    assert_eq!(r.unchecked_count, 1);
    assert_eq!(r.features[0].status, FeatureCheckStatus::Unchecked);
    assert!(!r.unchecked[0].reason.is_empty());

    // bad contracts are refused with the field named
    for (bad, want) in [
        (r#"{"bores": []}"#, "at least one"),
        (r#"{"units": "in", "bbox_mm": {"size_mm": [1, 1, 1]}}"#, "units"),
        (r#"{"bores": [{"id": "a", "center_mm": [0, 0]}]}"#, "diameter_mm or nominal_shaft_diameter_mm"),
        (r#"{"bores": [{"id": "a", "center_mm": [0, 0], "nominal_shaft_diameter_mm": 8, "fit": "wobbly"}]}"#, "fit name"),
        (r#"{"bores": [{"id": "a", "center_mm": [0, 0], "nominal_shaft_diameter_mm": 8, "fit": "slip", "radial_clearance_mm": 0.2}]}"#, "give one"),
    ] {
        let err = SpecContract::from_json_str(bad).expect_err(bad);
        assert!(err.contains(want), "{bad}: {err}");
    }
}

#[test]
fn measured_fit_corrections_never_cross_orientations() {
    let profile = FitCalibrationProfile::from_json_str(
        r#"{"units": "mm", "entries": [
            {"printer": "bambu_p1s", "nozzle_mm": 0.4, "material": "PLA", "orientation": "vertical",
             "bore_undersize_diameter_mm": 0.20, "notes": "coupon 12"},
            {"printer": "bambu_x1c", "nozzle_mm": 0.4, "material": "PLA", "orientation": "vertical",
             "bore_undersize_diameter_mm": 0.0}]}"#,
    )
    .expect("valid profile");

    // 10 mm shaft + 0.15 per side = 10.30 finished bore; +0.20 measured undersize = 10.50 cutter
    let v = resolve_bore_fit(Some(&profile), "bambu_p1s", 0.4, "PLA", BoreOrientation::Vertical, 10.0, 0.15).unwrap();
    assert_eq!(v.calibration_status, CalibrationStatus::Calibrated);
    assert!((v.target_finished_bore_diameter_mm - 10.30).abs() < 1e-12);
    assert_eq!(v.diametral_correction_mm, Some(0.20));
    assert!((v.compensated_cutter_diameter_mm - 10.50).abs() < 1e-12);

    // a zero correction is still calibrated
    let z = resolve_bore_fit(Some(&profile), "bambu_x1c", 0.4, "pla", BoreOrientation::Vertical, 10.0, 0.15).unwrap();
    assert_eq!(z.calibration_status, CalibrationStatus::Calibrated);
    assert!((z.compensated_cutter_diameter_mm - 10.30).abs() < 1e-12);

    // a horizontal bore does not borrow the vertical number
    let h = resolve_bore_fit(Some(&profile), "bambu_p1s", 0.4, "PLA", BoreOrientation::Horizontal, 10.0, 0.15).unwrap();
    assert_eq!(h.calibration_status, CalibrationStatus::Missing);
    assert_eq!(h.diametral_correction_mm, None);
    assert!((h.compensated_cutter_diameter_mm - 10.30).abs() < 1e-12);
    assert!(h.note.as_deref().unwrap_or("").contains("missing calibration"));

    // end to end: a Ø10.50 bore passes a calibrated 10 mm shaft requirement
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\npart = box(30,30,8,z0=0) | cut(cyl(5.25,12,at=(0,0,4)))").unwrap();
    let mesh = s.get_part("part").unwrap();
    let spec = SpecContract::from_json_str(
        r#"{"bores": [{"id": "bearing", "axis": "z", "center_mm": [0, 0], "nominal_shaft_diameter_mm": 10.0,
            "radial_clearance_mm": 0.15, "diameter_tol_mm": 0.05}]}"#,
    )
    .unwrap();
    let ctx = SpecEvalContext { printer_id: "bambu_p1s", nozzle_mm: 0.4, material_id: "PLA", calibration: Some(&profile) };
    let rep = verify_spec_on_mesh(mesh, &spec, Some(ctx));
    assert!(rep.passed, "{rep:?}");
    let fit = rep.features[0].fit.as_ref().expect("fit");
    assert!((fit.compensated_cutter_diameter_mm - 10.50).abs() < 1e-12);
}

#[test]
fn fit_names_are_the_same_numbers_as_fit_and_expect() {
    // One table: codesculpt_core::maker::fit, which fit() and expect(clearance=) read too.
    for name in ["press", "snug", "slip", "loose", "magnet", "hole", "Slip"] {
        assert_eq!(radial_clearance_from_str(name), codesculpt_core::maker::fit(name), "{name}");
    }
    // the default is slip: 0.25 mm per side, the measured A1 PLA slide fit
    assert_eq!(DEFAULT_FIT, "slip");
    assert_eq!(radial_clearance_from_str(DEFAULT_FIT), Ok(0.25));
    assert_eq!(radial_clearance_from_str("0.3"), Ok(0.3));
    let err = radial_clearance_from_str("wobbly").unwrap_err();
    assert!(err.contains("slip") && err.contains("0.25"), "{err}");

    // a spec bore with a shaft and no clearance uses slip; a named fit uses its number
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\npart = box(30,30,8,z0=0) | cut(cyl(4.25,12,at=(0,0,4)))").unwrap();
    let mesh = s.get_part("part").unwrap();
    for (bore, clearance) in [(r#""nominal_shaft_diameter_mm": 8"#, 0.25), (r#""nominal_shaft_diameter_mm": 8, "fit": "loose""#, 0.40)] {
        let spec = SpecContract::from_json_str(&format!(r#"{{"bores": [{{"id": "pin", "center_mm": [0, 0], {bore}}}]}}"#)).unwrap();
        let rep = verify_spec_on_mesh(mesh, &spec, None);
        let fit = rep.features[0].fit.as_ref().expect("fit");
        assert!((fit.radial_clearance_mm - clearance).abs() < 1e-12, "{bore}: {fit:?}");
        assert_eq!(rep.passed, clearance == 0.25, "{bore}: Ø8.50 bore is 8 + 2 x 0.25: {rep:?}");
    }
}

#[test]
fn mcp_and_cli_take_placement_spec_and_calibration() {
    // fixed placement on the dual envelope fails and says so
    let (err, body) = tool_json(
        "print_check",
        json!({ "input": "units(\"mm\")\npart = box(20,20,5,at=(10,100,2.5))", "printer": "bambu_h2d_dual", "placement": "fixed" }),
    );
    assert!(!err, "{body}");
    assert_eq!(body["printable"], false);
    assert_eq!(body["checked_pose"]["mode"], "fixed");

    // an inline spec catches the misplaced bore and makes the part not printable
    let (err, body) = tool_json(
        "print_check",
        json!({
            "input": "units(\"mm\")\npart = box(40,30,6,z0=0) | cut(cyl(3,10,at=(7,4,3)))",
            "spec": { "bores": [{ "id": "m1", "axis": "z", "center_mm": [5.0, 4.0], "diameter_mm": 6.0 }] }
        }),
    );
    assert!(!err, "{body}");
    assert_eq!(body["printable"], false);
    assert_eq!(body["spec_report"]["passed"], false);
    assert_eq!(body["spec_report"]["features"][0]["id"], "m1");

    // print_profiles with fit and an inline calibration
    let (err, body) = tool_json(
        "print_profiles",
        json!({
            "printer": "bambu_p1s", "material": "PLA", "nozzle": 0.4,
            "calibration": { "entries": [{ "printer": "bambu_p1s", "nozzle_mm": 0.4, "material": "PLA",
                "orientation": "vertical", "bore_undersize_diameter_mm": 0.20 }] },
            "fit": { "shaft_mm": 10.0, "radial_clearance_mm": 0.15, "orientation": "vertical" }
        }),
    );
    assert!(!err, "{body}");
    assert_eq!(body["calibration_status"], "calibrated");
    assert_eq!(body["target_finished_bore_diameter_mm"], 10.3);
    assert_eq!(body["compensated_cutter_diameter_mm"], 10.5);

    // a fit without a clearance is slip, and a named one is fit()'s number
    let (_, body) = tool_json("print_profiles", json!({ "fit": { "shaft_mm": 8 } }));
    assert_eq!(body["radial_clearance_mm"], 0.25);
    assert_eq!(body["calibration_status"], "missing");
    let (_, body) = tool_json("print_profiles", json!({ "fit": { "shaft_mm": 8, "clearance": "snug" } }));
    assert_eq!(body["radial_clearance_mm"], 0.15);
    let (err, text) = tool_json("print_profiles", json!({ "fit": { "clearance": "slip" } }));
    assert!(err && text.as_str().unwrap().contains("shaft_mm"), "{text}");

    // the CLI agrees
    let bin = env!("CARGO_BIN_EXE_codesculpt-print");
    let out = Command::new(bin)
        .args(["fit", "--shaft", "10.0", "--clearance", "0.15", "--orientation", "horizontal", "--json"])
        .output()
        .expect("run codesculpt-print fit");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let fit: Value = serde_json::from_slice(&out.stdout).expect("fit json");
    assert_eq!(fit["calibration_status"], "missing");
    assert_eq!(fit["target_finished_bore_diameter_mm"], 10.3);
    assert_eq!(fit["compensated_cutter_diameter_mm"], 10.3);
    let out = Command::new(bin).args(["fit", "--shaft", "8"]).output().expect("run fit");
    let line = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && line.contains("radial_clearance=0.250mm") && line.contains("target_bore=8.500mm"), "{line}");
    let out = Command::new(bin).args(["fit", "--clearance", "slip"]).output().expect("run fit");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--shaft"));
}

#[test]
fn mcp_spec_and_calibration_files_stay_inside_the_roots() {
    let base = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("cs_spec_roots_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let root = base.join("root");
    let outside = base.join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let spec = r#"{"bores": [{"id": "m1", "center_mm": [5.0, 4.0], "diameter_mm": 6.0}]}"#;
    std::fs::write(root.join("spec.json"), spec).unwrap();
    std::fs::write(outside.join("spec.json"), spec).unwrap();
    std::fs::write(outside.join("cal.json"), r#"{"entries": []}"#).unwrap();
    let roots = codesculpt_core::fs_roots::parse_roots_from(["--root", root.to_str().unwrap()], None).unwrap();
    let input = "units(\"mm\")\npart = box(40,30,6,z0=0) | cut(cyl(3,10,at=(5,4,3)))";

    let inside = root.join("spec.json");
    let (err, body) = tool_json_in("print_check", json!({ "input": input, "spec": inside.to_str().unwrap() }), &roots);
    assert!(!err, "{body}");
    assert_eq!(body["spec_report"]["passed"], true, "{body}");

    for (key, path) in [("spec", outside.join("spec.json")), ("calibration", outside.join("cal.json"))] {
        let (err, text) = tool_json_in("print_check", json!({ "input": input, key: path.to_str().unwrap() }), &roots);
        assert!(err, "{key} outside the root must be refused: {text}");
        assert!(text.as_str().unwrap().contains("outside the allowed --root"), "{text}");
    }
    let dotdot = root.join("..").join("outside").join("cal.json");
    let (err, _) = tool_json_in(
        "print_profiles",
        json!({ "fit": { "shaft_mm": 8 }, "calibration": dotdot.to_str().unwrap() }),
        &roots,
    );
    assert!(err, "a .. path out of the root must be refused");
    let _ = std::fs::remove_dir_all(&base);
}
