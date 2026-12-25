//! Checks for our adaptations of the upstream CAD M2 port (workplanes, joints, analytic solids):
//! exact values are only claimed when the faces prove them, placements move analytic surfaces
//! with the mesh, and the `cad_resolve_workplane` MCP tool explains bad references.

use codesculpt_cad::{
    mcp, place_by_joint, AnalyticFaceSummary, AnalyticSolid, FaceReference, JointFrame, JointKind, ReferenceStatus,
};
use codesculpt_core::analytic::AnalyticSurface;
use codesculpt_core::boolean::{boolean_op, BoolOp};
use codesculpt_core::math::Vec3;
use codesculpt_core::primitives::{make_box, make_cylinder};
use serde_json::{json, Value};
use std::f64::consts::PI;

fn cylinder_axes(mesh: &codesculpt_core::PolyMesh) -> Vec<Vec3> {
    mesh.surfaces
        .iter()
        .filter_map(|s| match *s {
            AnalyticSurface::Cylinder { axis, .. } => Some(axis),
            _ => None,
        })
        .collect()
}

#[test]
fn exact_volume_is_only_claimed_for_shapes_the_formula_covers() {
    // A ring: complete bands, exact cap areas, cylinder areas 2 pi r h.
    let ring = AnalyticSolid::cylinder(16.0, 8.0, 32).unwrap().cut_cylinder(Vec3::ZERO, Vec3::Z, 10.0, 12.0, 32).unwrap();
    let cap = PI * (16.0 * 16.0 - 10.0 * 10.0);
    for f in ring.faces() {
        match f {
            AnalyticFaceSummary::Cylinder { radius, arc_deg, exact_area, .. } => {
                assert_eq!(*arc_deg, Some(360.0));
                assert!((exact_area - 2.0 * PI * radius * 8.0).abs() < 1e-9);
            }
            AnalyticFaceSummary::Plane { exact_area, .. } => assert!((exact_area - cap).abs() < 1e-9),
            AnalyticFaceSummary::OtherAnalytic { .. } => panic!("unexpected surface"),
        }
    }
    assert!((ring.exact_area() - (2.0 * cap + 2.0 * PI * (16.0 + 10.0) * 8.0)).abs() < 1e-6);

    // A box with one through-bore: box minus the bore, and the two pierced faces lose pi r^2.
    let plate = AnalyticSolid::box_solid(40.0, 20.0, 8.0).unwrap().cut_cylinder(Vec3::ZERO, Vec3::Z, 3.0, 20.0, 24).unwrap();
    let v = plate.exact_volume().expect("bored box is covered");
    assert!((v - (40.0 * 20.0 * 8.0 - PI * 9.0 * 8.0)).abs() < 1e-9);
    let top_area = 40.0 * 20.0 - PI * 9.0;
    let pierced = plate
        .faces()
        .iter()
        .filter(|f| matches!(f, AnalyticFaceSummary::Plane { exact_area, .. } if (exact_area - top_area).abs() < 1e-9))
        .count();
    assert_eq!(pierced, 2);

    // An L-shaped bracket with a bore is not a box: no bounding-box "exact" volume.
    let mut upright = make_box(8.0, 20.0, 30.0, 4);
    upright.translate(Vec3::new(-16.0, 0.0, 15.0));
    let l_mesh = boolean_op(&make_box(40.0, 20.0, 8.0, 1), &upright, BoolOp::Union, None, 5).unwrap();
    let bracket = AnalyticSolid::from_mesh(l_mesh).unwrap().cut_cylinder(Vec3::new(8.0, 0.0, 0.0), Vec3::Z, 3.0, 20.0, 24).unwrap();
    assert_eq!(bracket.exact_volume(), None, "L-bracket volume is not its bounding box minus the bore");
    assert!(bracket.audit_consistency().step_ready);

    // Two crossing bores share volume: box - both bores would subtract it twice.
    let crossed = AnalyticSolid::box_solid(30.0, 30.0, 30.0)
        .unwrap()
        .cut_cylinder(Vec3::ZERO, Vec3::X, 5.0, 40.0, 24)
        .unwrap()
        .cut_cylinder(Vec3::ZERO, Vec3::Y, 5.0, 40.0, 24)
        .unwrap();
    assert_eq!(crossed.exact_volume(), None);
    assert!(crossed
        .faces()
        .iter()
        .any(|f| matches!(f, AnalyticFaceSummary::Cylinder { arc_deg: None, .. })));
}

#[test]
fn placements_move_analytic_surfaces_with_the_mesh() {
    // A boss cut along X keeps an X-axis cylinder record.
    let solid = AnalyticSolid::box_solid(20.0, 20.0, 20.0).unwrap().cut_cylinder(Vec3::ZERO, Vec3::X, 4.0, 30.0, 24).unwrap();
    assert!(cylinder_axes(solid.mesh()).iter().any(|a| a.dot(Vec3::X).abs() > 1.0 - 1e-9));

    // A revolute joint turning 90 degrees about X carries a Z-axis cylinder onto Y.
    let frame = |name: &str| JointFrame {
        name: name.into(),
        part: name.into(),
        origin: [0.0, 0.0, 0.0],
        axis: [1.0, 0.0, 0.0],
        ref_dir: [0.0, 1.0, 0.0],
    };
    let kind = JointKind::Revolute { min_deg: 0.0, max_deg: 90.0 };
    let pin = make_cylinder(2.0, 10.0, 24, 1);
    let turned = place_by_joint(&pin, &frame("host"), &frame("child"), &kind, 90.0).unwrap();
    let axes = cylinder_axes(&turned);
    assert!(!axes.is_empty());
    assert!(axes.iter().all(|a| a.dot(Vec3::Y).abs() > 1.0 - 1e-9), "{axes:?}");
    let bb = turned.aabb();
    assert!((bb.size().y - 10.0).abs() < 1e-9 && (bb.size().z - 4.0).abs() < 1e-6);
}

#[test]
fn resolve_workplane_tool_resolves_and_explains_bad_references() {
    let call = |args: Value| {
        let req = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "cad_resolve_workplane", "arguments": args } });
        let resp = mcp::handle_request(&req).expect("response");
        let text = resp["result"]["content"][0]["text"].as_str().expect("text").to_string();
        (resp["result"]["isError"].as_bool().unwrap_or(false), serde_json::from_str::<Value>(&text).expect("json"))
    };
    let script = "pad = box(30, 24, 12)\n";
    let (is_err, out) = call(json!({
        "input": script,
        "references": [
            { "id": "top", "part": "pad", "face_tag": "top", "expected_normal": [0, 0, 1], "dependent_features": ["boss"] },
            { "id": "gone", "part": "lid", "dependent_features": ["hinge"] }
        ]
    }));
    assert!(!is_err, "{out}");
    let res = out["resolutions"].as_array().unwrap();
    assert_eq!(res[0]["result"]["status"], "resolved");
    let wp = &res[0]["result"]["workplane"];
    assert!((wp["origin"][2].as_f64().unwrap() - 6.0).abs() < 1e-9, "{wp}");
    assert_eq!(res[1]["result"]["status"], "missing");
    assert_eq!(res[1]["result"]["affected_features"][0], "hinge");
    assert_eq!(out["parts"][0], "pad");

    // A zero normal hint is refused with the reference id instead of matching nothing.
    let (is_err, out) = call(json!({
        "input": script,
        "references": [{ "id": "flat", "part": "pad", "expected_normal": [0, 0, 0] }]
    }));
    assert!(is_err);
    let msg = out["error"].as_str().unwrap();
    assert!(msg.contains("'flat'") && msg.contains("expected_normal"), "{msg}");

    // A reference without `part` names the expected shape.
    let (is_err, out) = call(json!({ "input": script, "references": [{ "id": "x" }] }));
    assert!(is_err);
    assert!(out["error"].as_str().unwrap().contains("{id, part"), "{out}");

    // Library callers get the same check as a `missing` status.
    let bad = FaceReference {
        id: "tilt".into(),
        part: "pad".into(),
        face_tag: None,
        expected_normal: None,
        normal_tol_deg: 400.0,
        anchor_hint: None,
        edge_axis_hint: None,
        dependent_features: vec![],
    };
    let mut scene = codesculpt_core::Scene::new();
    scene.set_part("pad", make_box(1.0, 1.0, 1.0, 1)).unwrap();
    assert!(matches!(
        codesculpt_cad::resolve_face_reference(&scene, &bad),
        ReferenceStatus::Missing { message, .. } if message.contains("normal_tol_deg")
    ));
}
