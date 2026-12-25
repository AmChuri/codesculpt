//! `--pivot` / `--smooth` / `--obj-up` export defaults on `codesculpt eval`.
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn run_codesculpt(args: &[&str], stdin_data: &str) -> (i32, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_codesculpt"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn codesculpt binary");
    // On a usage error codesculpt exits before it reads the script, and the write then meets a closed pipe.
    if let Err(e) = child.stdin.as_mut().expect("test setup").write_all(stdin_data.as_bytes()) {
        assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe, "{e}");
    }
    let out = child.wait_with_output().expect("test setup");
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn tmp_glb(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("codesculpt_cli_flags_{tag}_{}.glb", std::process::id()))
}

fn glb_json(path: &PathBuf) -> serde_json::Value {
    let glb = std::fs::read(path).expect("test setup");
    let _ = std::fs::remove_file(path);
    let len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    serde_json::from_slice(&glb[20..20 + len]).expect("test setup")
}

#[test]
fn pivot_flag_sets_the_default_and_scripts_can_override_it() {
    let out = tmp_glb("base");
    let (code, err) = run_codesculpt(
        &["eval", "--strict", "--scene", "--pivot", "base", "--smooth", "35", "--out", out.to_str().unwrap(), "-"],
        "crate = box(2, 2, 1) | move(0, 0, 3)\n",
    );
    assert_eq!(code, 0, "{err}");
    let json = glb_json(&out);
    assert_eq!(json["nodes"][0]["translation"], serde_json::json!([0.0, 2.5, 0.0]));
    assert_eq!(json["nodes"][0]["extras"]["codesculpt"]["pivot"], "base");
    assert_eq!(json["asset"]["extras"]["codesculpt_version"], env!("CARGO_PKG_VERSION"));

    let out = tmp_glb("override");
    let (code, err) = run_codesculpt(
        &["eval", "--scene", "--pivot", "base", "--out", out.to_str().unwrap(), "-"],
        "pivot(\"origin\")\ncrate = box(2, 2, 1) | move(0, 0, 3)\n",
    );
    assert_eq!(code, 0, "{err}");
    assert!(glb_json(&out)["nodes"][0].get("translation").is_none(), "script pivot(\"origin\") wins over --pivot");
}

#[test]
fn obj_up_flag_writes_y_up_obj_and_scripts_can_override_it() {
    let out = std::env::temp_dir().join(format!("codesculpt_cli_flags_objup_{}.obj", std::process::id()));
    let out_s = out.to_str().unwrap();
    let max_on = |text: &str, axis: usize| {
        text.lines()
            .filter_map(|l| l.strip_prefix("v "))
            .map(|l| l.split_whitespace().nth(axis).unwrap().parse::<f64>().unwrap())
            .fold(f64::MIN, f64::max)
    };
    for (flags, script, header, tall_axis) in [
        (&["--obj-up", "y"][..], "p = box(1, 1, 3, z0=0)\n", "# up: Y", 1),
        (&["--obj-up", "Y", "--scene"][..], "p = box(1, 1, 3, z0=0)\n", "# up: Y", 1),
        (&[][..], "p = box(1, 1, 3, z0=0)\n", "# up: Z", 2),
        (&["--obj-up", "y"][..], "obj_up(\"z\")\np = box(1, 1, 3, z0=0)\n", "# up: Z", 2),
    ] {
        let mut args = vec!["eval"];
        args.extend_from_slice(flags);
        args.extend_from_slice(&["--out", out_s, "-"]);
        let (code, err) = run_codesculpt(&args, script);
        assert_eq!(code, 0, "{args:?}: {err}");
        let text = std::fs::read_to_string(&out).expect("test setup");
        let _ = std::fs::remove_file(&out);
        assert_eq!(text.lines().nth(1), Some(header), "{args:?} {script:?}");
        assert_eq!(max_on(&text, tall_axis), 3.0, "{args:?}: the 3-high side is on the file's up axis");
    }
}

#[test]
fn invalid_export_flag_values_exit_2() {
    for args in [
        &["eval", "--pivot", "sideways", "-"][..],
        &["eval", "--pivot"][..],
        &["eval", "--smooth", "-5", "-"][..],
        &["eval", "--smooth", "soft", "-"][..],
        &["eval", "--obj-up", "x", "-"][..],
        &["eval", "--obj-up"][..],
    ] {
        let (code, err) = run_codesculpt(args, "a = box(1, 1, 1)\n");
        assert_eq!(code, 2, "{args:?} should be a usage error: {err}");
    }
}

#[test]
fn json_output_says_when_only_the_last_part_was_written() {
    let eval_json = |extra: &[&str], tag: &str| {
        let out = tmp_glb(tag);
        let mut args = vec!["eval", "--json", "--out", out.to_str().unwrap()];
        args.extend_from_slice(extra);
        args.push("-");
        let mut child = Command::new(env!("CARGO_BIN_EXE_codesculpt"))
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn codesculpt binary");
        child
            .stdin
            .as_mut()
            .expect("test setup")
            .write_all(b"a = box(1,1,1)\nb = box(1,1,1, at=(3,0,0))\n")
            .expect("test setup");
        let res = child.wait_with_output().expect("test setup");
        let _ = std::fs::remove_file(&out);
        assert_eq!(res.status.code(), Some(0));
        let json: serde_json::Value = serde_json::from_slice(&res.stdout).expect("one JSON object");
        json["warnings"].as_array().expect("warnings array").clone()
    };
    let warnings = eval_json(&[], "last_part");
    assert!(
        warnings.iter().any(|w| w.as_str().is_some_and(|w| w.contains("only the last part ('b')"))),
        "a --json caller must learn that only 'b' was exported: {warnings:?}"
    );
    assert!(eval_json(&["--scene"], "whole_scene").is_empty());
}

#[test]
fn instance_only_scene_exports_bambu_3mf_without_scene_flag() {
    // `_rock` is a helper, so the scene has no part, only the three instances (gallery rocks.sculpt)
    let script = "units(\"mm\")\n_rock = box(10, 10, 6) | mat(\"stone\", color=(0.5, 0.5, 0.55))\n\
                  rocks = inst(_rock, at=[(0, 0, 0), (30, 0, 0), (0, 30, 0)])\n";
    let out = std::env::temp_dir().join(format!("codesculpt_cli_inst_only_{}.bambu.3mf", std::process::id()));
    let (code, err) = run_codesculpt(&["eval", "--out", out.to_str().unwrap(), "-"], script);
    assert_eq!(code, 0, "{err}");
    assert!(!err.contains("only the last part"), "nothing was left out: {err}");
    let bytes = std::fs::read(&out).expect("bambu project written");
    let _ = std::fs::remove_file(&out);
    let marker: &[u8] = b"<metadata name=\"Application\">CodeSculpt</metadata>";
    assert!(bytes.windows(marker.len()).any(|w| w == marker));
    let objects = codesculpt_core::import_3mf::read_3mf_parts(&bytes, codesculpt_core::Unit::Millimeter).expect("3mf");
    assert_eq!(objects.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["rock_0", "rock_1", "rock_2"]);
}

#[test]
fn out_svg_without_scene_writes_the_draw_blueprint() {
    // `--out x.svg` without --scene used to fail with an unsupported-extension error
    let script = "units(\"mm\")\na = box(10, 10, 2)\nb = cyl(3, 8)\n";
    let dir = std::env::temp_dir();
    let out = dir.join(format!("codesculpt_cli_out_svg_{}.svg", std::process::id()));
    let draw = dir.join(format!("codesculpt_cli_draw_svg_{}.svg", std::process::id()));
    let (code, err) = run_codesculpt(&["eval", "--out", out.to_str().unwrap(), "-"], script);
    assert_eq!(code, 0, "{err}");
    let (code, err) = run_codesculpt(&["eval", "--draw", draw.to_str().unwrap(), "-"], script);
    assert_eq!(code, 0, "{err}");
    let (a, b) = (std::fs::read(&out).expect("--out svg"), std::fs::read(&draw).expect("--draw svg"));
    let _ = (std::fs::remove_file(&out), std::fs::remove_file(&draw));
    assert!(a.starts_with(b"<svg"), "an SVG blueprint");
    assert_eq!(a, b, "--out x.svg writes the same blueprint as --draw");
}

#[test]
fn issue_808_cli_export_note_lists_omitted_parts_and_instances() {
    let out_mix = tmp_glb("808_mix");
    let (code, err) = run_codesculpt(
        &["eval", "--strict", "--out", out_mix.to_str().unwrap(), "-"],
        "a = box(1,1,1)\n_s = box(0.5,0.5,0.5)\ninst(_s, at=[(2,0,0), (4,0,0)])\n",
    );
    let _ = std::fs::remove_file(&out_mix);
    assert_eq!(code, 0, "{err}");
    assert!(
        err.contains("only the last part ('a')")
            && err.contains("omitted: s_0, s_1")
            && err.contains("--scene"),
        "{err}"
    );

    let out_inst = tmp_glb("808_instonly");
    let (code, err) = run_codesculpt(
        &["eval", "--strict", "--out", out_inst.to_str().unwrap(), "-"],
        "_s = box(0.5,0.5,0.5)\ninst(_s, at=[(2,0,0), (4,0,0)])\n",
    );
    let _ = std::fs::remove_file(&out_inst);
    assert_eq!(code, 0, "{err}");
    assert!(!err.contains("NOTE:"), "instance-only scene already exports all instances: {err}");
}
