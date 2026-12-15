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

/// A stored (uncompressed) zip archive.
fn zip_stored(files: &[(&str, &[u8])]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let (crc, len, off) = (crc32(data), data.len() as u32, out.len() as u32);
        let head = |sig: u32, central: bool| {
            let mut h = sig.to_le_bytes().to_vec();
            if central {
                h.extend_from_slice(&20u16.to_le_bytes());
            }
            for v in [20u16, 0, 0, 0, 0] {
                h.extend_from_slice(&v.to_le_bytes());
            }
            for v in [crc, len, len] {
                h.extend_from_slice(&v.to_le_bytes());
            }
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            if central {
                // comment length, disk, internal and external attributes, then the entry offset
                h.extend_from_slice(&[0u8; 10]);
                h.extend_from_slice(&off.to_le_bytes());
            }
            h.extend_from_slice(name.as_bytes());
            h
        };
        out.extend(head(0x0403_4B50, false));
        out.extend_from_slice(data);
        central.extend(head(0x0201_4B50, true));
    }
    let (cd_off, cd_len) = (out.len() as u32, central.len() as u32);
    out.extend(central);
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    for v in [0u16, 0, files.len() as u16, files.len() as u16] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for v in [cd_len, cd_off] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// A two-plate Bambu-style project: a 10 mm cube on plate 1 and one on plate 2 (307.2 mm right).
fn two_plate_project() -> Vec<u8> {
    let mut mesh = String::from("<mesh><vertices>");
    for i in 0..8 {
        mesh.push_str(&format!(r#"<vertex x="{}" y="{}" z="{}"/>"#, (i & 1) * 10, ((i >> 1) & 1) * 10, ((i >> 2) & 1) * 10));
    }
    mesh.push_str("</vertices><triangles>");
    for t in [[0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4], [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5]] {
        mesh.push_str(&format!(r#"<triangle v1="{}" v2="{}" v3="{}"/>"#, t[0], t[1], t[2]));
    }
    mesh.push_str("</triangles></mesh>");
    let model = format!(
        r#"<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources><object id="1" type="model">{mesh}</object><object id="2" type="model">{mesh}</object></resources><build><item objectid="1" transform="1 0 0 0 1 0 0 0 1 100 100 0"/><item objectid="2" transform="1 0 0 0 1 0 0 0 1 407.2 120 0"/></build></model>"#
    );
    let cfg = r#"<config><object id="1"><metadata key="name" value="base"/></object><object id="2"><metadata key="name" value="lid"/></object><plate><metadata key="plater_id" value="1"/><model_instance><metadata key="object_id" value="1"/><metadata key="instance_id" value="0"/></model_instance></plate><plate><metadata key="plater_id" value="2"/><model_instance><metadata key="object_id" value="2"/><metadata key="instance_id" value="0"/></model_instance></plate></config>"#;
    zip_stored(&[("3D/3dmodel.model", model.as_bytes()), ("Metadata/model_settings.config", cfg.as_bytes())])
}

#[test]
fn multi_plate_projects_are_laid_out_and_read_by_plate() {
    let dir = std::env::temp_dir().join(format!("codesculpt_plates_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("kit.3mf");
    std::fs::write(&project, two_plate_project()).unwrap();
    let note = "kit.3mf: 2 plates, laid left to right 276 mm apart (parts p1_, p2_ ...); load(\"kit.3mf\", plate=N) reads one plate";
    // inspect: one mesh of both plates side by side, and the note
    let out = Command::new(bin()).args(["inspect", "--unit", "mm", project.to_str().unwrap()]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success() && text.contains(&format!("NOTE: {note}")), "{text}");
    assert!(text.contains("bbox=[100.00,100.00,0.00]..[386.00,130.00,10.00]"), "lid at 407.2 - 307.2 + 276: {text}");
    let out = Command::new(bin()).args(["inspect", "--unit", "mm", "--json", project.to_str().unwrap()]).output().unwrap();
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["plates"], 2);
    // view: parts p1_base and p2_lid, the note on stderr
    let html = dir.join("kit.html");
    let out = Command::new(bin()).args(["view", "-o", html.to_str().unwrap(), project.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success() && String::from_utf8_lossy(&out.stderr).contains(&format!("NOTE: {note}")), "{}", String::from_utf8_lossy(&out.stderr));
    // scripts: load_scene() names parts by plate; plate=2 reads the lid at its bed position
    let script = dir.join("kit.sculpt");
    std::fs::write(&script, "units(\"mm\")\nload_scene(\"kit.3mf\")\nlid_only = load(\"kit.3mf\", plate=2)\n").unwrap();
    let out = Command::new(bin()).args(["eval", "--terse", script.to_str().unwrap()]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "{text}{}", String::from_utf8_lossy(&out.stderr));
    assert!(text.contains("- p1_base ok") && text.contains("- p2_lid ok size=[10,10,10] at=[376,120,0]"), "{text}");
    assert!(text.contains("- lid_only ok size=[10,10,10] at=[100,120,0]") && text.contains(&format!("query: {note}")), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}
