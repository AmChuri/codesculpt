//! `codesculpt slice`: usage and no-slicer exit codes always; a fake slicer for the timeout and
//! failure paths; real slicing only when OrcaSlicer is installed (Bambu Studio is never run here).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> String {
    env!("CARGO_BIN_EXE_codesculpt").to_string()
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("codesculpt_slice_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("temp dir");
    d
}

fn cube(dir: &Path) -> PathBuf {
    let p = dir.join("cube.sculpt");
    std::fs::write(&p, "units(\"mm\")\nc = box(20, 20, 20)\n").expect("write script");
    p
}

fn slice(args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut c = Command::new(bin());
    c.arg("slice").args(args).env_remove("CODESCULPT_SLICER").env_remove("CODESCULPT_SLICER_PROFILES");
    for (k, v) in env {
        c.env(k, v);
    }
    c.output().expect("run codesculpt")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn slice_usage_errors_exit_2() {
    let d = tmp("usage");
    assert_eq!(slice(&[], &[]).status.code(), Some(2));
    let obj = d.join("m.obj");
    std::fs::write(&obj, "").expect("write");
    let o = slice(&[obj.to_str().expect("utf8")], &[]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    let c = cube(&d);
    assert_eq!(slice(&[c.to_str().expect("utf8"), "--frobnicate"], &[]).status.code(), Some(2));
    assert_eq!(slice(&[c.to_str().expect("utf8"), "--out", "x.png"], &[]).status.code(), Some(2));
    assert_eq!(slice(&[c.to_str().expect("utf8"), "--layer", "abc"], &[]).status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn slice_without_a_slicer_exits_3() {
    let d = tmp("none");
    let c = cube(&d);
    let o = slice(&[c.to_str().expect("utf8"), "--json"], &[("CODESCULPT_SLICER", "/nonexistent/orca-slicer")]);
    assert_eq!(o.status.code(), Some(3), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("json error");
    assert_eq!(v["ok"], false);
    let o = slice(&[c.to_str().expect("utf8"), "--slicer", "cura"], &[]);
    assert_eq!(o.status.code(), Some(3));
    assert!(text(&o).contains("Cura"), "{}", text(&o));
    let _ = std::fs::remove_dir_all(&d);
}

/// A minimal profile tree plus a shell script posing as OrcaSlicer.
#[cfg(unix)]
fn fake_orca(d: &Path, body: &str) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let prof = d.join("profiles/VENDOR");
    for s in ["machine", "process", "filament"] {
        std::fs::create_dir_all(prof.join(s)).expect("mkdir");
    }
    let w = |p: &str, s: &str| std::fs::write(prof.join(p), s).expect("write preset");
    w("machine/Printer X 0.4 nozzle.json", r#"{"name":"Printer X 0.4 nozzle","instantiation":"true","printable_area":["0x0","256x0","256x256","0x256"]}"#);
    w("process/0.20mm Standard @X.json", r#"{"name":"0.20mm Standard @X","instantiation":"true","layer_height":"0.2","compatible_printers":["Printer X 0.4 nozzle"]}"#);
    w("filament/Generic PLA @X.json", r#"{"name":"Generic PLA @X","instantiation":"true","compatible_printers":["Printer X 0.4 nozzle"]}"#);
    let exe = d.join("fake-orca-slicer");
    std::fs::write(&exe, format!("#!/bin/sh\n{body}\n")).expect("write fake slicer");
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    (exe, d.join("profiles"))
}

#[cfg(unix)]
#[test]
fn slice_timeout_kills_only_its_own_child() {
    let d = tmp("timeout");
    let c = cube(&d);
    let pidfile = d.join("pid");
    let (exe, prof) = fake_orca(&d, &format!("echo $$ > '{}'\nexec sleep 30", pidfile.display()));
    let t0 = std::time::Instant::now();
    let o = slice(
        &[c.to_str().expect("utf8"), "--printer", "Printer X", "--timeout", "3"],
        &[("CODESCULPT_SLICER", exe.to_str().expect("utf8")), ("CODESCULPT_SLICER_PROFILES", prof.to_str().expect("utf8"))],
    );
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("timed out"), "{}", text(&o));
    assert!(t0.elapsed().as_secs() < 15, "returned after the timeout, not after the child");
    let pid = std::fs::read_to_string(&pidfile).expect("fake slicer ran").trim().to_string();
    let alive = Command::new("kill").args(["-0", &pid]).status().is_ok_and(|s| s.success());
    assert!(!alive, "fake slicer pid {pid} still running");
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(unix)]
#[test]
fn slice_failure_reports_the_slicer_error() {
    let d = tmp("fail");
    let c = cube(&d);
    let (exe, prof) = fake_orca(&d, "echo 'loading presets'\necho '[error] Nothing to be sliced, either the print is empty' >&2\necho bye\nexit 7");
    let o = slice(
        &[c.to_str().expect("utf8"), "--printer", "Printer X"],
        &[("CODESCULPT_SLICER", exe.to_str().expect("utf8")), ("CODESCULPT_SLICER_PROFILES", prof.to_str().expect("utf8"))],
    );
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("exit 7") && text(&o).contains("Nothing to be sliced"), "{}", text(&o));
    let _ = std::fs::remove_dir_all(&d);
}

/// `n` boxes, one colour each, side by side.
fn boxes(dir: &Path, n: usize) -> PathBuf {
    let p = dir.join(format!("boxes{n}.sculpt"));
    let mut s = String::from("units(\"mm\")\n");
    for i in 0..n {
        let c = [(1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, 0.0, 1.0), (1.0, 1.0, 0.0), (1.0, 0.0, 1.0), (0.0, 1.0, 1.0)][i % 6];
        s.push_str(&format!("b{i} = box(12, 12, 6, z0=0) | move({}, 0, 0) | color({}, {}, {})\n", (i as f64 - (n - 1) as f64 / 2.0) * 16.0, c.0, c.1, c.2));
    }
    std::fs::write(&p, s).expect("write script");
    p
}

/// The process preset a fake slicer was handed (its `wipe_tower_x` / `wipe_tower_y`).
#[cfg(unix)]
fn tower_settings(d: &Path, script: &Path) -> (Option<f64>, Option<f64>) {
    let seen = d.join(format!("process-{}.json", script.file_stem().and_then(|s| s.to_str()).expect("stem")));
    let (exe, prof) = fake_orca(d, &format!("cp process.json '{}'\nexit 9", seen.display()));
    let o = slice(
        &[script.to_str().expect("utf8"), "--printer", "Printer X"],
        &[("CODESCULPT_SLICER", exe.to_str().expect("utf8")), ("CODESCULPT_SLICER_PROFILES", prof.to_str().expect("utf8"))],
    );
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let p: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&seen).expect("fake slicer saw process.json")).expect("json");
    let num = |k: &str| p[k][0].as_str().and_then(|s| s.parse::<f64>().ok());
    (num("wipe_tower_x"), num("wipe_tower_y"))
}

/// A 4-colour plate on a 256 mm bed: OrcaSlicer's preset prime tower spot (15, 220) runs off the
/// back edge ("found gcode in unprintable area"), so the tower is moved onto the bed.
#[cfg(unix)]
#[test]
fn slice_keeps_the_prime_tower_on_the_bed() {
    let d = tmp("tower");
    assert_eq!(tower_settings(&d, &boxes(&d, 2)), (None, None), "2 colours: preset spot fits, nothing written");
    let (x, y) = tower_settings(&d, &boxes(&d, 4));
    let (x, y) = (x.expect("wipe_tower_x set"), y.expect("wipe_tower_y set"));
    // 4 filaments at 0.2 mm: a ~37.5 mm square rib tower plus a 3 mm brim
    assert_eq!(x, 15.0);
    assert!(y + 37.5 + 3.0 <= 256.0 && y > 150.0, "tower y {y}");
    let (_, y6) = tower_settings(&d, &boxes(&d, 6));
    assert!(y6.expect("6 colours") < y, "more filaments, deeper tower, lower spot");
    let _ = std::fs::remove_dir_all(&d);
}

fn orca() -> Option<PathBuf> {
    let mac = PathBuf::from("/Applications/OrcaSlicer.app/Contents/MacOS/OrcaSlicer");
    if mac.is_file() {
        return Some(mac);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join("orca-slicer")).find(|p| p.is_file())
}

/// Real OrcaSlicer runs (skipped when it is not installed).
#[test]
fn slice_with_orca_when_installed() {
    let Some(_) = orca() else {
        eprintln!("skipped: OrcaSlicer not installed");
        return;
    };
    let d = tmp("orca");
    let c = cube(&d);
    let out = d.join("cube.gcode");
    let o = slice(&[c.to_str().expect("utf8"), "--slicer", "orca", "--json", "--out", out.to_str().expect("utf8")], &[]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("json");
    assert_eq!(v["layers"], 100, "20 mm at 0.2 mm: {v}");
    assert_eq!(v["colour_changes"], 0);
    assert_eq!(v["printer"], "Bambu Lab A1 0.4 nozzle");
    let g = v["grams"].as_f64().expect("grams");
    assert!(g > 2.5 && g < 6.0, "20 mm cube at 15% infill: {g} g");
    assert!(v["time_s"].as_f64().expect("time") > 300.0);
    let gcode = std::fs::read_to_string(&out).expect("gcode written");
    assert!(gcode.contains("; total layer number: 100"));

    // two colours: the nametag example (cream plaque + gold letters)
    let tag = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/maker/nametag.sculpt");
    let o = slice(&[tag.to_str().expect("utf8"), "--slicer", "orca"], &[]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let s = String::from_utf8_lossy(&o.stdout);
    assert!(s.starts_with("print ") && s.contains("slot1 ") && s.contains("slot2 ") && s.contains("colour change"), "{s}");

    // four colours on the A1 (the prime tower used to run off the bed): every slot used
    let o = slice(&[boxes(&d, 4).to_str().expect("utf8"), "--slicer", "orca", "--json"], &[]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("json");
    let slots = v["slots"].as_array().expect("slots");
    assert_eq!(slots.len(), 4, "{v}");
    assert!(slots.iter().all(|s| s["grams"].as_f64().is_some_and(|g| g > 0.5)), "{v}");
    let _ = std::fs::remove_dir_all(&d);
}

/// Real OrcaSlicer: an `arrange()`d two-colour batch slices plate by plate where it was placed,
/// a fine-layer object keeps its own layer height, and `--plate N` slices one plate (skipped when
/// OrcaSlicer is not installed).
#[test]
fn slice_arranged_plates_with_orca_when_installed() {
    let Some(_) = orca() else {
        eprintln!("skipped: OrcaSlicer not installed");
        return;
    };
    let d = tmp("plates");
    let p = d.join("batch.sculpt");
    std::fs::write(
        &p,
        "units(\"mm\")\nt = plaque(60, 60, t=2) | color(0.9, 0.2, 0.2)\nu = plaque(60, 60, t=2) | color(0.2, 0.2, 0.9)\n\
         lid = box(40, 30, 3) | print(layer=0.12)\ncopies(t, 9)\ncopies(u, 9)\narrange()\n",
    )
    .expect("write script");
    let o = slice(&[p.to_str().expect("utf8"), "--slicer", "orca", "--json"], &[]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("json");
    let plates = v["per_plate"].as_array().expect("per_plate");
    assert!(plates.len() >= 3, "18 tiles of 60 mm and a fine-layer lid: {v}");
    let objects: u64 = plates.iter().map(|p| p["objects"].as_u64().expect("objects")).sum();
    assert_eq!(objects, 19, "every object sliced once: {v}");
    let grams: f64 = plates.iter().map(|p| p["grams"].as_f64().expect("grams")).sum();
    assert!((grams - v["grams"].as_f64().expect("grams")).abs() < 0.05, "{v}");
    assert!(v["summary"].as_str().expect("summary").contains(&format!("{} plates (1: ", plates.len())), "{v}");
    // the last plate holds the 0.12 mm lid alone: 3 mm at 0.12 mm after a 0.2 mm first layer
    let last = plates.len();
    let o = slice(&[p.to_str().expect("utf8"), "--slicer", "orca", "--json", "--plate", &last.to_string()], &[]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("json");
    assert_eq!(v["per_plate"][0]["plate"], last as u64, "{v}");
    assert_eq!(v["per_plate"][0]["objects"], 1, "{v}");
    let layers = v["layers"].as_u64().expect("layers");
    assert!((23..=25).contains(&layers), "0.12 mm layers, not the preset's 0.2 mm (15): {v}");
    let o = slice(&[p.to_str().expect("utf8"), "--slicer", "orca", "--plate", "99"], &[]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("--plate 99: the project has"), "{}", text(&o));
    let _ = std::fs::remove_dir_all(&d);
}

/// Real OrcaSlicer: `layer_colors()` swaps reach the G-code as filament changes at the snapped
/// heights (skipped when OrcaSlicer is not installed).
#[test]
fn slice_layer_colors_with_orca_when_installed() {
    let Some(_) = orca() else {
        eprintln!("skipped: OrcaSlicer not installed");
        return;
    };
    let d = tmp("layer_colors");
    let p = d.join("sign.sculpt");
    std::fs::write(&p, "units(\"mm\")\nc = box(30, 30, 10) | move(0, 0, 5)\nlayer_colors([(0, \"white\"), (3.25, \"red\"), (6, \"black\")])\n").expect("write script");
    let out = d.join("sign.gcode");
    let o = slice(&[p.to_str().expect("utf8"), "--slicer", "orca", "--json", "--out", out.to_str().expect("utf8")], &[]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("json");
    assert_eq!(v["colour_changes"], 2, "{v}");
    // the first T1 / T2 after each layer's Z_HEIGHT marker: red from the layer topping at 3.4,
    // black from 6.2
    let gcode = std::fs::read_to_string(&out).expect("gcode written");
    let (mut z, mut seen) = (String::new(), Vec::new());
    for line in gcode.lines() {
        if let Some(h) = line.strip_prefix("; Z_HEIGHT: ") {
            z = h.trim().to_string();
        } else if matches!(line.trim(), "T1" | "T2") && !seen.iter().any(|(t, _)| t == line.trim()) {
            seen.push((line.trim().to_string(), z.clone()));
        }
    }
    assert_eq!(seen, vec![("T1".to_string(), "3.4".to_string()), ("T2".to_string(), "6.2".to_string())], "filament changes");
    let _ = std::fs::remove_dir_all(&d);
}
