//! codesculpt-print never writes over a `.3mf` that a slicer saved or that CodeSculpt did not
//! write (`codesculpt_core::overwrite_guard`), from the CLI or from MCP, and never writes a
//! heatmap PNG over any existing `.3mf`. Every run here starts the binary with the override env
//! var removed (or set, for the override test), so the result does not depend on the caller's env.

use codesculpt_core::overwrite_guard::{self, OVERRIDE_ENV};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_codesculpt-print");
/// What a slicer leaves in a saved project: the guard looks for this zip entry name.
const SLICER_SAVED: &[u8] = b"PK\x03\x04 3D/3dmodel.model Metadata/project_settings.config (user's tuned plate)";

fn temp_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("cs_print_guard_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create test dir");
    std::fs::write(dir.join("part.sculpt"), "units(\"mm\")\npart = box(20, 20, 5)\n").expect("write part");
    dir
}

fn s(p: &Path) -> &str {
    p.to_str().expect("utf-8 path")
}

fn cli(args: &[&str], allow_override: bool) -> Output {
    let mut cmd = Command::new(BIN);
    cmd.args(args);
    if allow_override {
        cmd.env(OVERRIDE_ENV, "1");
    } else {
        cmd.env_remove(OVERRIDE_ENV);
    }
    cmd.output().expect("run codesculpt-print")
}

/// One `tools/call` through `codesculpt-print --mcp --root DIR`: (isError, text).
fn mcp(root: &Path, tool: &str, args: Value, allow_override: bool) -> (bool, String) {
    let mut cmd = Command::new(BIN);
    cmd.args(["--mcp", "--root", s(root)]).stdin(Stdio::piped()).stdout(Stdio::piped());
    if allow_override {
        cmd.env(OVERRIDE_ENV, "1");
    } else {
        cmd.env_remove(OVERRIDE_ENV);
    }
    let mut child = cmd.spawn().expect("start codesculpt-print --mcp");
    let req = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } });
    child.stdin.take().expect("stdin").write_all(format!("{req}\n").as_bytes()).expect("send request");
    let out = child.wait_with_output().expect("mcp reply");
    let line = String::from_utf8_lossy(&out.stdout);
    let resp: Value = serde_json::from_str(line.lines().next().expect("one reply")).expect("json reply");
    let text = resp["result"]["content"][0]["text"].as_str().expect("text").to_string();
    (resp["result"]["isError"].as_bool().expect("isError"), text)
}

/// The guard's own message for `path` (computed with the override off).
fn guard_message(path: &Path) -> String {
    assert!(
        std::env::var(OVERRIDE_ENV).is_err(),
        "unset {OVERRIDE_ENV} to run this test"
    );
    overwrite_guard::check(path).expect_err("guard refuses")
}

#[test]
fn slicer_saved_3mf_is_never_overwritten_by_cli_or_mcp() {
    let dir = temp_dir("slicer");
    let input = dir.join("part.sculpt");
    let saved = dir.join("saved.3mf");
    std::fs::write(&saved, SLICER_SAVED).unwrap();
    let want = guard_message(&saved);

    let out = cli(&["export", s(&input), "--out", s(&saved)], false);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), format!("ERR: {want}"));
    let out = cli(&["export", s(&input), "--out", s(&saved), "--orient", "--placement", "auto"], false);
    assert_eq!(out.status.code(), Some(1), "{}", String::from_utf8_lossy(&out.stderr));
    let out = cli(&["orient", s(&input), "--out", s(&saved)], false);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), format!("ERR: {want}"));
    assert_eq!(std::fs::read(&saved).unwrap(), SLICER_SAVED, "CLI changed the saved project");

    let (err, text) = mcp(&dir, "print_export", json!({ "input": s(&input), "out": s(&saved) }), false);
    assert!(err);
    assert_eq!(text, format!("ERR: {want}"));
    let (err, text) = mcp(&dir, "print_prep", json!({ "input": s(&input), "out": s(&saved) }), false);
    assert!(err);
    assert_eq!(text, format!("ERR: {want}"));
    assert_eq!(std::fs::read(&saved).unwrap(), SLICER_SAVED, "MCP changed the saved project");

    // a .3mf another program wrote is refused too
    let other = dir.join("other.3mf");
    std::fs::write(&other, b"PK\x03\x04 3D/3dmodel.model <metadata name=\"Application\">SomeTool</metadata>").unwrap();
    let out = cli(&["export", s(&input), "--out", s(&other)], false);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not written by CodeSculpt"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fresh_paths_are_written_and_a_print_3mf_is_not_replaced() {
    let dir = temp_dir("fresh");
    let input = dir.join("part.sculpt");
    let cli_out = dir.join("cli.3mf");
    let out = cli(&["export", s(&input), "--out", s(&cli_out)], false);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let first = std::fs::read(&cli_out).unwrap();
    assert!(first.starts_with(b"PK"));

    let mcp_out = dir.join("mcp.3mf");
    let (err, text) = mcp(&dir, "print_export", json!({ "input": s(&input), "out": s(&mcp_out) }), false);
    assert!(!err, "{text}");
    assert!(std::fs::read(&mcp_out).unwrap().starts_with(b"PK"));
    let stl = dir.join("part.stl");
    let (err, text) = mcp(&dir, "print_export", json!({ "input": s(&input), "out": s(&stl) }), false);
    assert!(!err, "{text}");
    // other formats are not 3MF projects: writing them again is fine
    let (err, text) = mcp(&dir, "print_export", json!({ "input": s(&input), "out": s(&stl) }), false);
    assert!(!err, "{text}");

    // the print 3MF carries slicer settings, so the guard treats it as a saved project
    let want = guard_message(&cli_out);
    let out = cli(&["export", s(&input), "--out", s(&cli_out)], false);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), format!("ERR: {want}"));
    assert_eq!(std::fs::read(&cli_out).unwrap(), first);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn override_env_still_allows_the_overwrite() {
    let dir = temp_dir("override");
    let input = dir.join("part.sculpt");
    let saved = dir.join("saved.3mf");
    std::fs::write(&saved, SLICER_SAVED).unwrap();
    let out = cli(&["export", s(&input), "--out", s(&saved)], true);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(std::fs::read(&saved).unwrap().len() > SLICER_SAVED.len());

    std::fs::write(&saved, SLICER_SAVED).unwrap();
    let (err, text) = mcp(&dir, "print_export", json!({ "input": s(&input), "out": s(&saved) }), true);
    assert!(!err, "{text}");
    assert_ne!(std::fs::read(&saved).unwrap(), SLICER_SAVED);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn heatmap_png_never_goes_over_an_existing_3mf() {
    let dir = temp_dir("heatmap");
    let input = dir.join("part.sculpt");
    let saved = dir.join("saved.3mf");
    std::fs::write(&saved, SLICER_SAVED).unwrap();
    for allow_override in [false, true] {
        let out = cli(&["check", s(&input), "--heatmap", s(&saved)], allow_override);
        assert_eq!(out.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&out.stderr).contains("heatmap PNG will not be written"));
        let (err, text) = mcp(&dir, "print_check", json!({ "input": s(&input), "heatmap_out": s(&saved) }), allow_override);
        assert!(err && text.contains("heatmap PNG will not be written"), "{text}");
        let (err, text) = mcp(&dir, "print_prep", json!({ "input": s(&input), "heatmap_out": s(&saved) }), allow_override);
        assert!(err && text.contains("heatmap PNG will not be written"), "{text}");
    }
    assert_eq!(std::fs::read(&saved).unwrap(), SLICER_SAVED);

    // a model .3mf and its heatmap at the same new path: the model is written, the PNG is not
    let same = dir.join("same.3mf");
    let (err, text) = mcp(&dir, "print_prep", json!({ "input": s(&input), "out": s(&same), "heatmap_out": s(&same) }), false);
    assert!(err && text.contains("heatmap PNG will not be written"), "{text}");
    assert!(std::fs::read(&same).unwrap().starts_with(b"PK"));

    let png = dir.join("h.png");
    let out = cli(&["check", s(&input), "--heatmap", s(&png)], false);
    assert!(out.status.code().is_some_and(|c| c == 0 || c == 3), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(std::fs::read(&png).unwrap().starts_with(b"\x89PNG"));
    let _ = std::fs::remove_dir_all(&dir);
}
