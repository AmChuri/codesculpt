use std::process::Command;

fn bin() -> String {
    env!("CARGO_BIN_EXE_codesculpt").to_string()
}

#[test]
fn view_builds_a_gallery_from_a_script_and_an_stl() {
    let dir = std::env::temp_dir().join(format!("codesculpt_view_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("cube.sculpt");
    std::fs::write(&script, "units(\"mm\")\ncube = box(10, 10, 10) | color(0.8, 0.2, 0.2)\n").unwrap();
    let stl = dir.join("cyl.stl");
    let out = Command::new(bin())
        .args(["eval", "--out", stl.to_str().unwrap(), "-"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            use std::io::Write;
            c.stdin.take().unwrap().write_all(b"units(\"mm\")\nc = cyl(5, 8)\n")?;
            c.wait_with_output()
        })
        .unwrap();
    assert!(out.status.success());
    let html = dir.join("gallery.html");
    let out = Command::new(bin())
        .args(["view", "-o", html.to_str().unwrap(), "--title", "T", script.to_str().unwrap(), stl.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let page = std::fs::read_to_string(&html).unwrap();
    assert!(page.contains("\"name\":\"cube\"") && page.contains("\"name\":\"cyl\""));
    assert!(page.contains("\"t\":\"1.00 cm³\""), "volume badge of the 10 mm cube");
    assert!(page.contains("\"glb\":\"Z2xURg")); // base64 of "glTF"
    assert!(page.contains("<title>T</title>"));
    // no files -> usage error
    let bad = Command::new(bin()).arg("view").output().unwrap();
    assert_eq!(bad.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn eval_out_html_writes_a_viewer() {
    let dir = std::env::temp_dir().join(format!("codesculpt_view_html_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let html = dir.join("one.html");
    let out = Command::new(bin())
        .args(["eval", "--scene", "--out", html.to_str().unwrap(), "-"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            use std::io::Write;
            c.stdin.take().unwrap().write_all(b"a = box(1,1,1)\nb = sphere(0.5) | move(2,0,0)\n")?;
            c.wait_with_output()
        })
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let page = std::fs::read_to_string(&html).unwrap();
    assert!(page.contains("\"glb\":\"Z2xURg"));
    // check badges measured at export: both parts are closed solids
    assert!(page.contains("\"badges\":[{\"t\":\"watertight\",\"ok\":true}"), "badges missing");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn terse_output_is_short_for_healthy_parts() {
    let run = |flag: Option<&str>| {
        let mut args = vec!["eval"];
        if let Some(f) = flag {
            args.push(f);
        }
        args.push("-");
        let out = Command::new(bin())
            .args(&args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut c| {
                use std::io::Write;
                c.stdin.take().unwrap().write_all(b"units(\"mm\")\na = box(10, 20, 30)\nb = cyl(5, 8) | move(30, 0, 0)\n")?;
                c.wait_with_output()
            })
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    };
    let full = run(None);
    let terse = run(Some("--terse"));
    assert!(terse.contains("- a ok size=[10,20,30] at=[-5,-10,-15]"), "terse output: {terse:?} / full: {full:?}");
    assert!(!terse.contains("tags:") && !terse.contains("F="));
    assert!(terse.len() * 2 < full.len() + 40, "terse {} vs full {}", terse.len(), full.len());
}

#[test]
fn view_and_inspect_read_a_bambu_3mf() {
    let dir = std::env::temp_dir().join(format!("codesculpt_view_3mf_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("pair.bambu.3mf");
    let out = Command::new(bin())
        .args(["eval", "--scene", "--out", project.to_str().unwrap(), "-"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            use std::io::Write;
            c.stdin.take().unwrap().write_all(b"units(\"mm\")\nbase = box(20, 20, 4) | color(0.8, 0.2, 0.2)\npin = cyl(3, 10) | color(0.83, 0.64, 0.22)\n")?;
            c.wait_with_output()
        })
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let html = dir.join("pair.html");
    let out = Command::new(bin()).args(["view", "-o", html.to_str().unwrap(), project.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let page = std::fs::read_to_string(&html).unwrap();
    assert!(page.contains("\"name\":\"pair\""), "model named after the file without .bambu");
    let out = Command::new(bin()).args(["inspect", "--unit", "mm", "--json", project.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let vol = report["invariants"]["volume"].as_f64().unwrap();
    assert!(vol > 1600.0 && vol < 1600.0 + 300.0, "box 1600 mm^3 + pin ~280 mm^3: {vol}");
    let _ = std::fs::remove_dir_all(&dir);
}
