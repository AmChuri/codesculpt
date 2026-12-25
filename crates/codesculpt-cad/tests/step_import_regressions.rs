use codesculpt_cad::step_import::inspect_step_bytes;
use codesculpt_core::scene::Scene;
use codesculpt_lang::{eval_script, Dialect};
use std::time::Instant;

#[test]
fn issue_906_color_fanout_dag_completes_instantly() {
    // Layered reference DAG from #906: W=12 entities across 8 layers -> 12^8 = 430M paths
    // without memoization/visited tracking.
    let w = 12usize;
    let layers = 8usize;
    let mut step = String::from(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('DAG'),'2;1');\nFILE_NAME('dag.step','','','','','','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n",
    );
    let layer0_refs: Vec<String> = (0..w).map(|j| format!("#{}", 100 + j)).collect();
    step.push_str(&format!(
        "#1 = PRESENTATION_STYLE_ASSIGNMENT(({}));\n",
        layer0_refs.join(",")
    ));
    for l in 0..layers {
        let next_refs: Vec<String> = if l + 1 < layers {
            (0..w)
                .map(|j| format!("#{}", 100 + (l + 1) * w + j))
                .collect()
        } else {
            Vec::new()
        };
        let args = next_refs.join(",");
        for j in 0..w {
            let id = 100 + l * w + j;
            step.push_str(&format!("#{id} = SURFACE_STYLE_USAGE(.BOTH.,({args}));\n"));
        }
    }
    step.push_str("ENDSEC;\nEND-ISO-10303-21;\n");

    let start = Instant::now();
    let summary = inspect_step_bytes(step.as_bytes()).expect("inspect DAG");
    let elapsed = start.elapsed();
    assert!(
        elapsed.as_millis() < 500,
        "inspect_step_bytes took {:?} on W=12 8-layer color DAG (expected < 500 ms)",
        elapsed
    );
    assert!(summary.colors.is_empty());
}

#[test]
fn issue_906_memo_keeps_colour_of_style_chain_shared_by_two_assignments() {
    // The #906 memo is shared by every style lookup. Two PRESENTATION_STYLE_ASSIGNMENTs that
    // point at the same SURFACE_STYLE_USAGE chain must both still resolve to its colour.
    let mut scene = Scene::new();
    eval_script(
        &mut scene,
        Dialect::Pipe,
        "units(\"mm\")\na = box(10,10,10) | mat(\"red\", color=(1,0,0))\nb = box(10,10,10, at=(20,0,0)) | mat(\"red\", color=(1,0,0))",
    )
    .expect("eval two red boxes");
    let step = String::from_utf8(scene.export_scene_bytes("step").expect("export STEP")).unwrap();
    // The exporter shares one PRESENTATION_STYLE_ASSIGNMENT; give the second STYLED_ITEM its
    // own assignment that reuses the same SURFACE_STYLE_USAGE.
    let line_of = |kind: &str| -> Vec<String> {
        step.lines()
            .filter(|l| l.contains(&format!("={kind}(")))
            .map(str::to_string)
            .collect()
    };
    let psa = line_of("PRESENTATION_STYLE_ASSIGNMENT");
    assert_eq!(psa.len(), 1, "{psa:?}");
    let psa_id = psa[0].split('=').next().unwrap().to_string();
    let styled = line_of("STYLED_ITEM");
    assert_eq!(styled.len(), 2, "{styled:?}");
    let new_psa_line = psa[0].replacen(&psa_id, "#990001", 1);
    let new_styled = styled[1].replace(&format!("({psa_id})"), "(#990001)");
    assert_ne!(new_styled, styled[1]);
    let edited = step.replace(&styled[1], &new_styled).replace(
        "ENDSEC;\nEND-ISO-10303-21;",
        &format!("{new_psa_line}\nENDSEC;\nEND-ISO-10303-21;"),
    );
    let summary = inspect_step_bytes(edited.as_bytes()).expect("inspect STEP");
    assert_eq!(summary.solids.len(), 2);
    for s in &summary.solids {
        let c = s.color.as_ref().unwrap_or_else(|| panic!("solid {} lost its colour", s.name));
        assert_eq!(c.rgb, [1.0, 0.0, 0.0], "{}", s.name);
    }
}
