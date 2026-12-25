use codesculpt_core::{LintOptions, LintProfile};
use std::io::Write;
use std::process::{Command, Stdio};

fn run_codesculpt(args: &[&str], stdin_data: &str) -> (i32, String, String) {
    run_command(&mut Command::new(env!("CARGO_BIN_EXE_codesculpt")), args, stdin_data)
}

fn run_command(cmd: &mut Command, args: &[&str], stdin_data: &str) -> (i32, String, String) {
    let mut child = cmd
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn codesculpt binary");
    if let Some(mut stdin) = child.stdin.take() {
        match stdin.write_all(stdin_data.as_bytes()) {
            Ok(()) => {}
            // Commands that reject bad flags or paths exit before reading stdin.
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
            Err(e) => panic!("write stdin to codesculpt: {e}"),
        }
    }
    let out = child.wait_with_output().expect("wait for codesculpt process");
    let code = out.status.code().unwrap_or(-1);
    (
        code,
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[cfg(unix)]
#[test]
fn blender_python_exception_fails_json_export() {
    let blender = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/blender-python-error.sh");
    let dest = std::env::temp_dir().join(format!("codesculpt_failed_{}.blend", std::process::id()));
    let (code, stdout, _) = run_command(
        Command::new(env!("CARGO_BIN_EXE_codesculpt")).env("BLENDER_BIN", blender),
        &["eval", "--json", "--out", dest.to_str().unwrap(), "-"],
        "p = box(1,1,1)\n",
    );
    assert_eq!(code, 1, "{stdout}");
    let json: serde_json::Value = serde_json::from_str(&stdout).expect("one JSON object");
    assert_eq!(json["ok"], false);
    assert!(json["error"].as_str().unwrap().contains("Simulated Blender Python exception"));
    assert!(!dest.exists());
}

#[test]
fn issue_84_strict_invariant_failure_exits_with_code_3() {
    // 1. Self-intersecting revolve (bow-tie profile) in --strict mode exits 3
    let (code, _, stderr) = run_codesculpt(&["eval", "--strict", "-"], "a = revolve([(0.2, 0), (1, 0), (0.2, 1), (1, 1)])\n");
    assert_eq!(code, 3, "expected exit code 3 for strict self-intersection, stderr={stderr}");
    assert!(stderr.contains("invariant violation"), "stderr={stderr}");

    // 2. Overlapping multi-shell array in --strict mode exits 3
    let (code2, _, stderr2) = run_codesculpt(
        &["eval", "--strict", "-"],
        "a = box(1, 1, 1) | array(2, step=(0.5, 0, 0), union=false)\n",
    );
    assert_eq!(code2, 3, "expected exit code 3 for overlapping shells, stderr={stderr2}");

    // 3. JSON mode still exits 3 on strict invariant failure
    let (code3, stdout3, _) = run_codesculpt(&["eval", "--strict", "--json", "-"], "a = revolve([(0.2, 0), (1, 0), (0.2, 1), (1, 1)])\n");
    assert_eq!(code3, 3, "expected exit code 3 in --json mode, stdout={stdout3}");
    assert!(stdout3.contains("\"ok\":false"), "stdout={stdout3}");

    // 4. Syntax/script error still exits 1
    let (code_syn, _, _) = run_codesculpt(&["eval", "--strict", "-"], "a = box(1,\n");
    assert_eq!(code_syn, 1, "syntax error must still exit 1");

    // 5. Unknown flag still exits 2
    let (code_flag, _, _) = run_codesculpt(&["eval", "--bogus-flag"], "a = box(1,1,1)\n");
    assert_eq!(code_flag, 2, "unknown flag must still exit 2");

    // 6. Valid solid exits 0
    let (code_ok, stdout_ok, _) = run_codesculpt(&["eval", "--strict", "-"], "a = box(1,1,1)\n");
    assert_eq!(code_ok, 0);
    assert!(stdout_ok.contains("WT=ok"));
}

#[test]
fn output_write_errors_preserve_earlier_files_and_use_the_requested_format() {
    let dir = std::env::temp_dir().join(format!("codesculpt_output_errors_{}", std::process::id()));
    std::fs::create_dir(&dir).expect("create test directory");
    let glb = dir.join("part.glb");
    let png = dir.join("preview.png");
    let missing = dir.join("missing");
    let src = "part=box(1,1,1)\n";

    for (flag, file, message, scene) in [
        ("--out", "part.glb", "export failed", false),
        ("--out", "scene.glb", "scene export failed", true),
        ("--render", "preview.png", "render failed", false),
        ("--draw", "drawing.svg", "draw failed", true),
    ] {
        let dest = missing.join(file);
        for json in [false, true] {
            let mut args = vec!["eval", "--size", "128"];
            if json {
                args.push("--json");
            }
            if scene {
                args.push("--scene");
            }
            if flag != "--out" {
                args.extend(["--out", glb.to_str().expect("GLB path")]);
            }
            if flag == "--draw" {
                args.extend(["--render", png.to_str().expect("PNG path")]);
            }
            args.extend([flag, dest.to_str().expect("output path"), "-"]);
            let (code, stdout, stderr) = run_codesculpt(&args, src);
            assert_eq!(code, 1);
            if json {
                let value: serde_json::Value = serde_json::from_str(&stdout).expect("one JSON object");
                assert_eq!(value["ok"], false);
                assert!(value["error"].as_str().expect("error string").starts_with(message));
                assert!(stderr.is_empty(), "{stderr}");
            } else {
                assert!(stdout.is_empty(), "{stdout}");
                assert!(stderr.starts_with(&format!("ERR: {message}:")), "{stderr}");
            }
            if flag != "--out" {
                assert!(std::fs::read(&glb).expect("earlier GLB").starts_with(b"glTF"));
                std::fs::remove_file(&glb).expect("reset GLB fixture");
            }
            if flag == "--draw" {
                assert!(std::fs::read(&png).expect("earlier PNG").starts_with(b"\x89PNG"));
                std::fs::remove_file(&png).expect("reset PNG fixture");
            }
        }
    }
    std::fs::remove_dir(dir).expect("remove empty test directory");
}

#[test]
fn issue_145_closed_stdout_pipe_exits_cleanly_without_panic() {
    let bin = env!("CARGO_BIN_EXE_codesculpt");

    // 1. `codesculpt spec` with stdout closed before reading must not panic with BrokenPipe.
    let mut child = Command::new(bin)
        .args(["spec", "--gbnf"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn codesculpt spec");
    drop(child.stdout.take());
    let out = child.wait_with_output().expect("wait for codesculpt spec");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains("panicked") && !stderr.contains("Broken pipe"),
        "unexpected BrokenPipe panic on stderr: {stderr}"
    );
    assert_eq!(out.status.code(), Some(0), "expected clean exit 0, stderr={stderr}");

    // 2. Large `--json` eval output into a closed stdout pipe must also exit cleanly without panicking.
    let mut script = String::new();
    for i in 0..80 {
        script.push_str(&format!("p{i} = box(1, 1, 1, at=({}, 0, 0))\n", i * 3));
    }
    let mut child2 = Command::new(bin)
        .args(["eval", "--strict", "--json", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn codesculpt eval --json");
    drop(child2.stdout.take());
    child2
        .stdin
        .as_mut()
        .expect("stdin piped")
        .write_all(script.as_bytes())
        .expect("write script");
    drop(child2.stdin.take());
    let out2 = child2.wait_with_output().expect("wait for codesculpt eval --json");
    let stderr2 = String::from_utf8_lossy(&out2.stderr);
    assert!(
        !stderr2.contains("panicked") && !stderr2.contains("Broken pipe"),
        "unexpected BrokenPipe panic on stderr: {stderr2}"
    );
    assert_eq!(out2.status.code(), Some(0), "expected clean exit 0, stderr={stderr2}");
}

#[test]
fn missing_script_serializes_error_in_json_mode() {
    let bin = env!("CARGO_BIN_EXE_codesculpt");
    let missing = std::env::temp_dir().join(format!(
        "codesculpt_missing_script_{}.codesculpt",
        std::process::id()
    ));
    let missing_str = missing.to_str().expect("missing script path");

    for subcmd in ["eval", "lint"] {
        let out = Command::new(bin)
            .args([subcmd, "--json", missing_str])
            .stdin(Stdio::null())
            .output()
            .expect("run codesculpt with missing script in --json mode");
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stderr.is_empty(), "stderr={}", String::from_utf8_lossy(&out.stderr));
        let val: serde_json::Value =
            serde_json::from_slice(&out.stdout).expect("valid JSON error on stdout");
        assert_eq!(val["ok"], false);
        assert!(
            val["error"]
                .as_str()
                .expect("error string")
                .contains("cannot read"),
            "{val}"
        );
    }

    let out_text = Command::new(bin)
        .args(["eval", missing_str])
        .stdin(Stdio::null())
        .output()
        .expect("run codesculpt with missing script in text mode");
    assert_eq!(out_text.status.code(), Some(1));
    assert!(out_text.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out_text.stderr);
    assert!(stderr.starts_with("ERR: cannot read "), "{stderr}");
}

#[test]
fn min_wall_flag_validates_and_reports() {
    let script = "p = box(10,10,10) | add(box(0.2,20,10))\n";

    let (help_code, help_stdout, help_stderr) = run_codesculpt(&["--help"], "");
    assert_eq!(help_code, 0, "stderr={help_stderr}");
    assert!(
        help_stdout.contains("faceted curved walls"),
        "stdout={help_stdout}"
    );

    let (default_code, default_stdout, default_stderr) = run_codesculpt(&["lint", "-"], script);
    assert_eq!(default_code, 0, "stderr={default_stderr}");
    assert!(
        !default_stdout.contains("THIN_WALL"),
        "stdout={default_stdout}"
    );

    let (code, stdout, stderr) = run_codesculpt(&["lint", "--min-wall", "0.25", "-"], script);
    assert_eq!(code, 0, "stderr={stderr}");
    assert!(stdout.contains("THIN_WALL"), "stdout={stdout}");
    assert!(stdout.contains("min_wall=0.25000"), "stdout={stdout}");

    let (json_code, json_stdout, json_stderr) =
        run_codesculpt(&["lint", "--min-wall", "0.25", "--json", "-"], script);
    assert_eq!(json_code, 0, "stderr={json_stderr}");
    let report: serde_json::Value = serde_json::from_str(&json_stdout).expect("valid lint JSON");
    assert!(report["findings"]
        .as_array()
        .expect("findings array")
        .iter()
        .any(|finding| finding["code"] == "THIN_WALL"));

    for args in [
        vec!["lint", "--min-wall"],
        vec!["lint", "--min-wall", "0"],
        vec!["lint", "--min-wall", "-1"],
        vec!["lint", "--min-wall", "nan"],
        vec!["lint", "--min-wall", "inf"],
        vec!["lint", "--min-wall", "abc"],
        vec!["eval", "--min-wall", "0.25", "-"],
        vec!["render", "--min-wall", "0.25", "--out", "preview.png", "-"],
        vec!["draw", "--min-wall", "0.25", "--out", "blueprint.svg", "-"],
    ] {
        let (bad_code, _, bad_stderr) = run_codesculpt(&args, script);
        assert_eq!(bad_code, 2, "{args:?}: stderr={bad_stderr}");
        assert!(
            bad_stderr.contains("--min-wall"),
            "{args:?}: stderr={bad_stderr}"
        );
    }
}

#[test]
fn help_gives_the_contact_tolerance_default_each_lint_profile_uses() {
    let (code, help, _) = run_codesculpt(&["--help"], "");
    assert_eq!(code, 0);
    let start = help.find("--contact-tolerance L ").unwrap_or_else(|| panic!("no --contact-tolerance in help: {help}"));
    let end = help[start..].find("--report-disjoint").map_or(help.len(), |n| start + n);
    let line = help[start..end].split_whitespace().collect::<Vec<_>>().join(" ");
    let general = LintOptions::for_profile(LintProfile::General).grazing_ratio;
    let mechanical = LintOptions::for_profile(LintProfile::Mechanical).grazing_ratio;
    assert_eq!(mechanical, LintOptions::for_profile(LintProfile::Print).grazing_ratio);
    assert!(line.contains(&format!("default: {general:e} *")), "general default {general:e}: {line}");
    assert!(line.contains(&format!("{mechanical:e} with --profile mechanical|print")), "{line}");
    assert!(line.contains("pair") && !line.contains("scene diagonal"), "the window is per pair: {line}");
}

#[test]
fn render_and_draw_paths_with_the_wrong_extension_are_rejected() {
    let dir = std::env::temp_dir().join(format!("codesculpt_render_draw_ext_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = |name: &str| dir.join(name).to_string_lossy().into_owned();
    // --render always writes PNG and --draw SVG or PDF, so any other name is a usage error.
    let cases: Vec<(Vec<String>, &str, &str)> = vec![
        (vec!["eval".into(), "--render".into(), p("shot.jpg")], "--render expects a .png path", "shot.jpg"),
        (vec!["eval".into(), "--render".into(), p("shot")], "--render expects a .png path", "shot"),
        (vec!["eval".into(), "--draw".into(), p("sheet.png")], "--draw expects a .svg path", "sheet.png"),
        (vec!["eval".into(), "--scene".into(), "--draw".into(), p("scene.dxf")], "--draw expects a .svg path (or .pdf", "scene.dxf"),
        (vec!["render".into(), "--out".into(), p("r.jpg")], "--out expects a .png path", "r.jpg"),
        (vec!["draw".into(), "--out".into(), p("d.png")], "--out expects a .svg path", "d.png"),
    ];
    for (args, msg, file) in cases {
        let args: Vec<&str> = args.iter().map(String::as_str).chain(["-"]).collect();
        let (code, _, stderr) = run_codesculpt(&args, "a = box(1, 1, 1)\n");
        assert_eq!(code, 2, "{args:?}: stderr={stderr}");
        assert!(stderr.contains(msg), "{args:?}: stderr={stderr}");
        assert!(!dir.join(file).exists(), "{args:?} still wrote {file}");
    }

    // The matching extension is accepted in any case.
    let (code, _, stderr) = run_codesculpt(
        &["eval", "--render", &p("ok.PNG"), "--draw", &p("ok.Svg"), "-"],
        "a = box(1, 1, 1)\n",
    );
    assert_eq!(code, 0, "stderr={stderr}");
    assert!(std::fs::read(dir.join("ok.PNG")).unwrap().starts_with(b"\x89PNG"));
    assert!(std::fs::read_to_string(dir.join("ok.Svg")).unwrap().contains("<svg"));
    // and .pdf gives the same drawing on an A4 page, for one part or the scene
    for (args, file) in [(vec!["eval", "--draw"], "one.pdf"), (vec!["eval", "--scene", "--draw"], "all.PDF"), (vec!["draw", "--out"], "d.pdf")] {
        let path = p(file);
        let args: Vec<&str> = args.into_iter().chain([path.as_str(), "-"]).collect();
        let (code, _, stderr) = run_codesculpt(&args, "a = box(1, 1, 1)\nb = sphere(0.5) | move(2, 0, 0)\n");
        assert_eq!(code, 0, "{args:?}: stderr={stderr}");
        let pdf = std::fs::read(dir.join(file)).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.4") && pdf.ends_with(b"%%EOF\n"), "{file}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn max_faces_flag_sets_the_per_part_face_budget() {
    // 1. A budget below the part's face count rejects it
    let (code, _, stderr) = run_codesculpt(&["eval", "--max-faces", "4", "-"], "a = box(1,1,1)\n");
    assert_eq!(code, 1, "stderr={stderr}");
    assert!(stderr.contains("exceeding safety budget (4)") || stderr.contains("(4)"), "stderr={stderr}");

    // 2. 0 disables the budget
    let (code0, stdout0, stderr0) = run_codesculpt(&["eval", "--max-faces", "0", "-"], "a = box(1,1,1)\n");
    assert_eq!(code0, 0, "stderr={stderr0}");
    assert!(stdout0.contains("WT=ok"));

    // 3. A non-numeric value is invalid CLI usage
    let (code_bad, _, _) = run_codesculpt(&["eval", "--max-faces", "lots", "-"], "a = box(1,1,1)\n");
    assert_eq!(code_bad, 2);
}

#[test]
fn repeated_output_flag_is_a_usage_error() {
    // the same output path twice is a usage error; different --out files are all written
    let (code, _, stderr) = run_codesculpt(&["eval", "--out", "a.stl", "--out", "a.stl", "-"], "a = box(1,1,1)\n");
    assert_eq!(code, 2, "stderr={stderr}");
    assert!(stderr.contains("more than once"), "stderr={stderr}");
    let (code, _, stderr) = run_codesculpt(&["eval", "--render", "a.png", "--render", "b.png", "-"], "a = box(1,1,1)\n");
    assert_eq!(code, 2, "stderr={stderr}");
    assert!(stderr.contains("more than once"), "stderr={stderr}");
    let dir = std::env::temp_dir().join(format!("codesculpt_multi_out_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("a.stl"), dir.join("a.obj"));
    let (code, _, stderr) = run_codesculpt(&["eval", "--out", a.to_str().unwrap(), "--out", b.to_str().unwrap(), "-"], "a = box(1,1,1)\n");
    assert_eq!(code, 0, "stderr={stderr}");
    assert!(a.exists() && b.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preview_options_and_dash_prefixed_scripts() {
    for args in [
        ["eval", "--out", "--json"],
        ["eval", "--view", "-o"],
        ["eval", "--size", "4294967296"],
    ] {
        let (code, _, stderr) = run_codesculpt(&args, "");
        assert_eq!(code, 2, "{args:?} {stderr}");
        assert!(stderr.contains(args[1]), "{stderr}");
    }

    let dir = std::env::temp_dir().join(format!("codesculpt-cli-options-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("-part.sculpt"), "a=box(1,2,3)\nb=box(1,1,1)|move(3,0,0)").unwrap();
    for scene in [false, true] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_codesculpt"));
        cmd.current_dir(&dir).arg("eval");
        if scene {
            cmd.arg("--scene");
        }
        let r = cmd.args([
            "--size", "192", "--view", "top", "--out", "direct.PNG", "--render", "reference.png",
            "--", "-part.sculpt",
        ]).output().unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        let direct = std::fs::read(dir.join("direct.PNG")).unwrap();
        assert_eq!(&direct[16..20], &192u32.to_be_bytes());
        assert_eq!(direct, std::fs::read(dir.join("reference.png")).unwrap());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn doctor_reports_the_install_and_checks_the_mcp_root() {
    let dir = std::env::temp_dir().join(format!("codesculpt-doctor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doctor = |root: Option<&std::path::Path>, path: Option<&str>, json: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_codesculpt"));
        cmd.env_remove("CODESCULPT_MCP_ROOT").env_remove("BLENDER_BIN");
        if let Some(r) = root {
            cmd.env("CODESCULPT_MCP_ROOT", r);
        }
        if let Some(p) = path {
            cmd.env("PATH", p);
        }
        let args: &[&str] = if json { &["doctor", "--json"] } else { &["doctor"] };
        run_command(&mut cmd, args, "")
    };

    // a good root: text and JSON
    let (code, stdout, stderr) = doctor(Some(&dir), None, false);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.starts_with("codesculpt doctor (") && stdout.contains("mcp_root:   ok (") && stdout.trim_end().ends_with("OK"), "{stdout}");
    let (code, stdout, _) = doctor(Some(&dir), None, true);
    assert_eq!(code, 0);
    let v: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["mcp_root"]["status"], "ok");
    assert_eq!(v["cli"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(v["slicers"].is_object() && v.get("blender").is_some() && v.get("node").is_some(), "{v}");

    // nothing on PATH: optional programs are missing, still ok
    let (code, stdout, _) = doctor(None, Some(""), true);
    assert_eq!(code, 0, "{stdout}");
    let v: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["node"], serde_json::Value::Null);
    assert_eq!(v["mcp_root"]["status"], "unrestricted");

    // a root that is not a folder fails with exit 1 and says why
    let (code, stdout, _) = doctor(Some(&dir.join("missing")), None, true);
    assert_eq!(code, 1, "{stdout}");
    let v: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["mcp_root"]["status"], "error");
    assert!(v["mcp_root"]["error"].as_str().unwrap().contains("not a folder"), "{v}");
    let (code, stdout, _) = doctor(Some(&dir.join("missing")), None, false);
    assert_eq!(code, 1);
    assert!(stdout.contains("mcp_root:   ERROR") && stdout.contains("ERR: doctor"), "{stdout}");

    // an unknown flag is a usage error; --help prints the usage
    let (code, _, stderr) = run_codesculpt(&["doctor", "--bogus"], "");
    assert_eq!(code, 2);
    assert!(stderr.contains("codesculpt doctor [--json]"), "{stderr}");
    let (code, stdout, _) = run_codesculpt(&["doctor", "--help"], "");
    assert_eq!(code, 0);
    assert!(stdout.contains("codesculpt doctor [--json]"), "{stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}
