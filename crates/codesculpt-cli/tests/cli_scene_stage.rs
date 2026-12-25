//! `camera()`, `lights()` and `world()` through the CLI: the default view, `--view`, the one-line
//! scene summary and the `.glb` warning.
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const PARTS: &str = "units(\"mm\")\nbase = box(40, 30, 6, z0=0)\nknob = cyl(8, 14, z0=6)\n";

fn run(args: &[&str], script: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_codesculpt"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn codesculpt binary");
    child.stdin.take().expect("piped stdin").write_all(script.as_bytes()).expect("write the script");
    child.wait_with_output().expect("wait for codesculpt")
}

fn png_size(path: &Path) -> (u32, u32) {
    let b = std::fs::read(path).expect("png written");
    (u32::from_be_bytes(b[16..20].try_into().expect("PNG width")), u32::from_be_bytes(b[20..24].try_into().expect("PNG height")))
}

fn tmp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("codesculpt-cli-stage-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn the_script_camera_is_the_default_view_and_a_named_view_wins() {
    let dir = tmp("views");
    let shot = format!("{PARTS}camera(\"hero\")\nlights(\"studio\")\nworld(\"sky\")\n");
    let (cam, quad, iso) = (dir.join("cam.png"), dir.join("quad.png"), dir.join("iso.png"));
    let s = |p: &Path| p.to_string_lossy().into_owned();
    let out = run(&["eval", "--scene", "--render", &s(&cam), "--size", "256", "-"], &shot);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout.lines().filter(|l| l.starts_with("scene:")).collect();
    assert_eq!(lines.len(), 1, "{stdout}");
    assert!(lines[0].starts_with("scene: camera hero fov=35 | 3 lights (area key ~") && lines[0].ends_with("| world sky"), "{}", lines[0]);
    assert_eq!(png_size(&cam), (256, 199), "one camera view, 7/9 as tall");
    assert!(run(&["eval", "--scene", "--render", &s(&quad), "--view", "quad", "--size", "256", "-"], &shot).status.success());
    assert_eq!(png_size(&quad), (256, 256), "--view quad is still the sheet");
    // the same script without its shot gives the same iso picture as before
    assert!(run(&["eval", "--scene", "--render", &s(&iso), "--view", "iso", "--size", "128", "-"], &shot).status.success());
    let plain = dir.join("plain.png");
    assert!(run(&["eval", "--scene", "--render", &s(&plain), "--view", "iso", "--size", "128", "-"], PARTS).status.success());
    assert_eq!(std::fs::read(&iso).unwrap(), std::fs::read(&plain).unwrap(), "a named view ignores the camera");
    // --view camera needs a camera
    let out = run(&["eval", "--scene", "--render", &s(&dir.join("x.png")), "--view", "camera", "-"], PARTS);
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("needs a camera"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn glb_export_warns_once_about_area_lights_and_the_world() {
    let dir = tmp("glb");
    let glb = dir.join("x.glb");
    let out = run(
        &["eval", "--scene", "--out", &glb.to_string_lossy(), "-"],
        &format!("{PARTS}camera(\"iso\")\nlight(\"area\", name=\"key\")\nlight(\"point\")\nworld(\"white\")\n"),
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let err = String::from_utf8_lossy(&out.stderr);
    let warns: Vec<&str> = err.lines().filter(|l| l.starts_with("WARN: glb:")).collect();
    assert_eq!(warns.len(), 1, "{err}");
    assert!(warns[0].contains("key") && warns[0].contains("spot") && warns[0].contains("world()"), "{}", warns[0]);
    let bytes = std::fs::read(&glb).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("KHR_lights_punctual") && text.contains("\"light_light1\"") && text.contains("\"cameras\""));
    let _ = std::fs::remove_dir_all(&dir);
}
