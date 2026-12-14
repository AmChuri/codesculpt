//! `--pivot` / `--smooth` export defaults on `codesculpt eval`.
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
fn invalid_export_flag_values_exit_2() {
    for args in [
        &["eval", "--pivot", "sideways", "-"][..],
        &["eval", "--pivot"][..],
        &["eval", "--smooth", "-5", "-"][..],
        &["eval", "--smooth", "soft", "-"][..],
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
